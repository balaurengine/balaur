//! Accepting connections: the server half, so two engines meet without a
//! server between them.
//!
//! A [`WebsocketListener`] binds a port, does the
//! server side of the upgrade on a worker thread, and hands back a
//! [`Connection`] per peer — the same type the client side produces, so a
//! caller cannot tell which end it is on. A session wraps each in a
//! [`crate::transport::WebsocketTransport`].
//!
//! The accepting thread sleeps in a `mio::Poll` until a peer knocks or the
//! listener is dropped; each peer's upgrade runs on that peer's own thread,
//! so a slow client holds up nobody else, and the open link moves to the
//! hub's one thread. A peer whose upgrade request has
//! not arrived by its deadline is let go at the next
//! [`WebsocketListener::accept`].
//!
//! No TLS and no `permessage-deflate` here. A listener is what a game's own
//! host process or a loopback test runs; anything public belongs behind a
//! proxy that already terminates both.

use std::net::{SocketAddr, TcpListener};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

use anyhow::{Context, Result, bail};
use balaur_core::Engine;
use balaur_core::replay;
use balaur_core::wake::{Commands, Worker};
use mio::{Events, Interest, Token};
use tungstenite::handshake::derive_accept_key;
use tungstenite::protocol::frame::FrameSocket;
use tungstenite::stream::MaybeTlsStream;

use crate::connection::Connection;
use crate::frames::{Abandoned, Handshake};
use crate::{Deadline, SocketCommand, SocketEvent, WebsocketConfig};

/// A bound port, accepting peers until it is dropped.
pub struct WebsocketListener {
    addr: SocketAddr,
    arrivals: Receiver<Peer>,
    /// Each peer still upgrading: its queue, and when it is let go.
    upgrading: Vec<(u64, Commands<SocketCommand>, Deadline)>,
    /// Dropping this ends the accepting thread: its queue disconnects.
    _stop: Commands<()>,
}

/// One peer that finished the upgrade, as its two channel ends.
pub(crate) struct Accepted {
    pub commands: Commands<SocketCommand>,
    pub events: Receiver<SocketEvent>,
}

/// What the accepting side tells the listener about one peer, in order: it
/// knocked, then, if it sent its request in time, it upgraded.
enum Peer {
    Knocked {
        peer: u64,
        commands: Commands<SocketCommand>,
        deadline: Deadline,
    },
    Upgraded {
        peer: u64,
        events: Receiver<SocketEvent>,
    },
}

/// The listening socket, among the accepting thread's poll sources.
const LISTENING: Token = Token(0);

impl WebsocketListener {
    /// Bind and start accepting, giving each peer `[websocket]
    /// handshake_timeout_seconds` to send its upgrade request.
    ///
    /// `addr` takes a port of 0 to let the OS choose, which is what a test
    /// wants; [`WebsocketListener::addr`] reports what it got.
    ///
    /// # Errors
    /// When the port cannot be bound, or while a recording is playing or a
    /// tick is being re-simulated — neither of which may reach a network.
    pub fn bind(eng: &Engine, addr: &str) -> Result<Self> {
        let seconds = WebsocketConfig::from_settings(eng).handshake_timeout;
        Self::bind_with_timeout(eng, addr, seconds)
    }

    /// [`Self::bind`], giving each peer `handshake_timeout` seconds.
    ///
    /// # Errors
    /// As [`Self::bind`].
    pub fn bind_with_timeout(eng: &Engine, addr: &str, handshake_timeout: f64) -> Result<Self> {
        if replay::suppressed(eng) {
            bail!("a replayed or re-simulated tick does not accept connections");
        }
        let listener = TcpListener::bind(addr).with_context(|| format!("binding {addr}"))?;
        let bound = listener.local_addr()?;
        listener.set_nonblocking(true)?;
        let mut listener = mio::net::TcpListener::from_std(listener);
        let (stop, worker) = balaur_core::wake::worker()?;
        worker
            .poll
            .registry()
            .register(&mut listener, LISTENING, Interest::READABLE)?;
        let (sender, arrivals) = channel();
        std::thread::spawn(move || {
            accept_until_dropped(&listener, worker, handshake_timeout, &sender);
        });
        Ok(Self {
            addr: bound,
            arrivals,
            upgrading: Vec::new(),
            _stop: stop,
        })
    }

    /// The address actually bound.
    #[must_use]
    pub const fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// A url a [`Connection`] can dial.
    #[must_use]
    pub fn url(&self) -> String {
        format!("ws://{}", self.addr)
    }

    /// Every peer that finished its upgrade since the last call. A peer
    /// still upgrading past its deadline is let go here.
    ///
    /// Polled like everything else, so an accept lands between ticks rather
    /// than in the middle of one.
    pub fn accept(&mut self) -> Vec<Connection> {
        let mut out = Vec::new();
        while let Ok(arrival) = self.arrivals.try_recv() {
            match arrival {
                Peer::Knocked {
                    peer,
                    commands,
                    deadline,
                } => self.upgrading.push((peer, commands, deadline)),
                Peer::Upgraded { peer, events } => {
                    // A peer let go already has no queue left to hand over.
                    let Some(at) = self.upgrading.iter().position(|(id, ..)| *id == peer) else {
                        continue;
                    };
                    let (_, commands, _) = self.upgrading.remove(at);
                    out.push(Connection::from_accepted(Accepted { commands, events }));
                }
            }
        }
        self.upgrading.retain(|(_, commands, deadline)| {
            let late = deadline.passed();
            if late {
                let _ = commands.send(SocketCommand::Abandon);
            }
            !late
        });
        out
    }
}

impl Drop for WebsocketListener {
    fn drop(&mut self) {
        for (_, commands, _) in &self.upgrading {
            let _ = commands.send(SocketCommand::Abandon);
        }
    }
}

/// Hand every knocking peer its own thread, sleeping between knocks, until
/// the listener's queue disconnects.
fn accept_until_dropped(
    listener: &mio::net::TcpListener,
    mut worker: Worker<()>,
    handshake_timeout: f64,
    arrivals: &Sender<Peer>,
) {
    let mut ready = Events::with_capacity(4);
    let mut knocks = 0;
    loop {
        if matches!(worker.commands.try_recv(), Err(TryRecvError::Disconnected)) {
            return;
        }
        loop {
            match listener.accept() {
                Ok((stream, _)) => {
                    knocks += 1;
                    let peer = knocks;
                    let (commands, worker) = match balaur_core::wake::worker() {
                        Ok(queue) => queue,
                        Err(err) => {
                            tracing::warn!(error = %err, "no worker for a peer");
                            continue;
                        }
                    };
                    let knocked = Peer::Knocked {
                        peer,
                        commands,
                        deadline: Deadline::after(handshake_timeout),
                    };
                    if arrivals.send(knocked).is_err() {
                        return;
                    }
                    let arrivals = arrivals.clone();
                    std::thread::spawn(move || serve(peer, stream, worker, &arrivals));
                }
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                // A peer gone before its accept, or no descriptor left: the
                // next knock tries again.
                Err(err) => {
                    tracing::warn!(error = %err, "accepting a peer failed");
                    break;
                }
            }
        }
        if let Err(err) = worker.poll.poll(&mut ready, None)
            && err.kind() != std::io::ErrorKind::Interrupted
        {
            tracing::warn!(error = %err, "the listener stopped waiting for peers");
            return;
        }
    }
}

/// Upgrade one peer, then run the same frame loop the client side runs on
/// this thread.
fn serve(
    peer: u64,
    stream: mio::net::TcpStream,
    mut worker: Worker<SocketCommand>,
    arrivals: &Sender<Peer>,
) {
    let mut handshake = Handshake::new(&mut worker);
    let upgraded = upgrade(stream, &mut handshake);
    let held = handshake.finish();
    let connection = match upgraded {
        Ok(connection) => connection,
        // The listener let it go at its deadline.
        Err(err) if err.is::<Abandoned>() => return,
        Err(err) => {
            tracing::warn!(error = %format!("{err:#}"), "a peer failed to upgrade");
            return;
        }
    };
    let (event_tx, events) = channel();
    if arrivals.send(Peer::Upgraded { peer, events }).is_err() {
        return;
    }
    balaur_core::replay::report(&event_tx, SocketEvent::Open { socket: 0 });
    let link = crate::hub::Link {
        socket: 0,
        connection,
        deflate: None,
        held,
        events: event_tx.clone(),
        trace: balaur_core::traffic::Socket::untraced(),
    };
    if let Some(event) = crate::hub::adopt(link, worker) {
        balaur_core::replay::report(&event_tx, event);
    }
}

/// The server half of the upgrade, asleep between the peer's bytes.
fn upgrade(
    mut tcp: mio::net::TcpStream,
    handshake: &mut Handshake<'_>,
) -> Result<FrameSocket<MaybeTlsStream<mio::net::TcpStream>>> {
    tcp.set_nodelay(true)?;
    handshake.watch(&mut tcp)?;
    let (head, tail) = read_request(&mut tcp, handshake)?;
    let key = request_key(&head)?;
    // No extensions echoed back, so the client's own negotiation resolves to
    // no compression and both ends send plain frames.
    let response = format!(
        "HTTP/1.1 101 Switching Protocols\r\n\
         Upgrade: websocket\r\n\
         Connection: Upgrade\r\n\
         Sec-WebSocket-Accept: {}\r\n\r\n",
        derive_accept_key(key.as_bytes())
    );
    handshake.send_all(&mut tcp, response.as_bytes())?;
    handshake.unwatch(&mut tcp)?;
    Ok(FrameSocket::from_partially_read(
        MaybeTlsStream::Plain(tcp),
        tail,
    ))
}

/// The upgrade request up to its blank line, and whatever came after it — an
/// eager client's first frame, which must not be lost.
fn read_request(
    stream: &mut impl std::io::Read,
    handshake: &mut Handshake<'_>,
) -> Result<(Vec<u8>, Vec<u8>)> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        if let Some(end) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
            let tail = buffer.split_off(end + 4);
            return Ok((buffer, tail));
        }
        if buffer.len() > 64 * 1024 {
            bail!("the handshake request never ended");
        }
        let read = handshake.complete(|| stream.read(&mut chunk))?;
        if read == 0 {
            bail!("the peer closed the connection during the handshake");
        }
        buffer.extend_from_slice(&chunk[..read]);
    }
}

pub(crate) fn request_key(head: &[u8]) -> Result<String> {
    let mut headers = [httparse::EMPTY_HEADER; 64];
    let mut request = httparse::Request::new(&mut headers);
    request.parse(head).context("parsing the upgrade request")?;
    request
        .headers
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case("sec-websocket-key"))
        .map(|h| String::from_utf8_lossy(h.value).trim().to_string())
        .ok_or_else(|| anyhow::anyhow!("the request carried no Sec-WebSocket-Key"))
}
