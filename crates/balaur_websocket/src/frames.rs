//! The websocket protocol over raw frames: the dial and its handshake, and
//! what [`crate::hub`] does with each open link.
//!
//! tungstenite does the upgrade request and the frame codec; the protocol
//! loop lives here because `permessage-deflate` (RFC 7692) sets a reserved
//! bit that tungstenite's own `WebSocket` refuses to read. A dial runs on a
//! thread of its own, asleep in its `mio::Poll` until the socket is ready or
//! the engine queues a command, so a handshake past its deadline ends when
//! the engine says so. The open link moves to the hub's one thread.

use std::io::{Read, Write};
use std::net::ToSocketAddrs;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::time::Duration;

use balaur_core::wake::Worker;
use mio::{Events, Interest, Token};

use anyhow::{Context, Result, anyhow, bail};
use flate2::{Compress, Compression, Decompress, FlushCompress, FlushDecompress, Status};
use tungstenite::client::{IntoClientRequest, uri_mode};
use tungstenite::handshake::client::generate_request;
use tungstenite::handshake::derive_accept_key;
use tungstenite::http::header::{HeaderName, HeaderValue};
use tungstenite::protocol::frame::coding::{Control, Data, OpCode};
use tungstenite::protocol::frame::{Frame, FrameHeader, FrameSocket};
use tungstenite::stream::{MaybeTlsStream, Mode};

use balaur_core::traffic::{self, outcome};

use crate::vocabulary::words;
use crate::{SocketCommand, SocketEvent, SocketOptions};

pub(crate) type Socket = FrameSocket<MaybeTlsStream<mio::net::TcpStream>>;

/// The one source a connection's poll watches besides its queue.
const SOCKET: Token = Token(0);

/// How long a close waits for the peer's close frame before giving up on it
/// (RFC 6455 §7.1.1 leaves the wait to the endpoint).
pub(crate) const CLOSE_GRACE: Duration = Duration::from_secs(5);

/// A message past this many bytes is a protocol failure, not game traffic.
const MAX_MESSAGE: usize = 64 * 1024 * 1024;
/// The empty block a sync flush ends on; stripped when sending, restored
/// when receiving (RFC 7692 §7.2.1).
const DEFLATE_TAIL: [u8; 4] = [0x00, 0x00, 0xff, 0xff];

pub(crate) fn spawn_socket(
    socket: u64,
    url: String,
    options: SocketOptions,
    mut worker: Worker<SocketCommand>,
    events: &Sender<SocketEvent>,
    trace: traffic::Socket,
) {
    let events = events.clone();
    std::thread::spawn(move || {
        // DNS still blocks, which is why the handshake runs here and not in
        // the `websocket.connect` binding.
        let mut handshake = Handshake::new(&mut worker);
        let opened = open(&url, &options, &mut handshake, &trace);
        let held = handshake.finish();
        let (connection, deflate) = match opened {
            Ok(opened) => opened,
            // The engine passed the deadline and already reported it.
            Err(err) if err.is::<Abandoned>() => {
                trace.ended(outcome::CANCELLED, None);
                return;
            }
            Err(err) => {
                trace.ended(outcome::ERROR, Some(cause_of(&err)));
                balaur_core::replay::report(
                    &events,
                    SocketEvent::Failed {
                        socket,
                        reason: format!("{err:#}"),
                        status: err.downcast_ref::<Refused>().map(|refused| refused.status),
                        retry_after: err
                            .downcast_ref::<Refused>()
                            .and_then(|refused| refused.retry_after),
                        cause: cause_of(&err).into(),
                    },
                );
                return;
            }
        };
        balaur_core::replay::report(&events, SocketEvent::Open { socket });
        let link = crate::hub::Link {
            socket,
            connection,
            deflate,
            held,
            events: events.clone(),
            trace,
        };
        if let Some(event) = crate::hub::adopt(link, worker) {
            balaur_core::replay::report(&events, event);
        }
    });
}

/// A handshake the engine gave up on at its deadline, and already reported.
#[derive(Debug)]
pub(crate) struct Abandoned;

impl std::fmt::Display for Abandoned {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the engine gave up on the handshake")
    }
}

impl std::error::Error for Abandoned {}

/// A handshake's waits: asleep in the worker's poll until the socket moves or
/// the engine queues a command. The deadline is the main loop's, which queues
/// [`SocketCommand::Abandon`] once it passes.
pub(crate) struct Handshake<'a> {
    worker: &'a mut Worker<SocketCommand>,
    ready: Events,
    /// What the engine queued before the link opened, for the frame loop.
    held: Vec<SocketCommand>,
}

impl<'a> Handshake<'a> {
    pub(crate) fn new(worker: &'a mut Worker<SocketCommand>) -> Self {
        Self {
            worker,
            ready: Events::with_capacity(4),
            held: Vec::new(),
        }
    }

    /// The commands queued while the handshake ran, in order.
    pub(crate) fn finish(self) -> Vec<SocketCommand> {
        self.held
    }

    /// Stop once the engine gave up or went away; keep anything else it queued.
    fn heard(&mut self) -> Result<()> {
        loop {
            match self.worker.commands.try_recv() {
                Ok(SocketCommand::Abandon) | Err(TryRecvError::Disconnected) => {
                    return Err(Abandoned.into());
                }
                Ok(command) => self.held.push(command),
                Err(TryRecvError::Empty) => return Ok(()),
            }
        }
    }

    /// `step`, tried again each time the socket or the queue wakes the
    /// thread, until it no longer would block.
    pub(crate) fn complete<T>(
        &mut self,
        mut step: impl FnMut() -> std::io::Result<T>,
    ) -> Result<T> {
        loop {
            match step() {
                Err(err)
                    if matches!(
                        err.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted
                    ) =>
                {
                    if let Err(err) = self.worker.poll.poll(&mut self.ready, None)
                        && err.kind() != std::io::ErrorKind::Interrupted
                    {
                        return Err(err.into());
                    }
                    self.heard()?;
                }
                result => return Ok(result?),
            }
        }
    }

    /// All of `bytes`, out through a socket that may take them in pieces.
    pub(crate) fn send_all(&mut self, stream: &mut impl Write, bytes: &[u8]) -> Result<()> {
        let mut sent = 0;
        while sent < bytes.len() {
            let wrote = self.complete(|| stream.write(&bytes[sent..]))?;
            if wrote == 0 {
                bail!("the connection closed during the handshake");
            }
            sent += wrote;
        }
        self.complete(|| stream.flush())
    }

    pub(crate) fn watch(&self, tcp: &mut mio::net::TcpStream) -> std::io::Result<()> {
        self.worker
            .poll
            .registry()
            .register(tcp, SOCKET, Interest::READABLE | Interest::WRITABLE)
    }

    /// Hand the socket back for the frame loop to register as its own.
    pub(crate) fn unwatch(&self, tcp: &mut mio::net::TcpStream) -> std::io::Result<()> {
        self.worker.poll.registry().deregister(tcp)
    }
}

/// The first of `host`'s addresses that accepts the connection.
fn dial(host: &str, port: u16, handshake: &mut Handshake<'_>) -> Result<mio::net::TcpStream> {
    let mut last = None;
    for addr in (host, port).to_socket_addrs()? {
        // The lookup blocked; the engine may have given up meanwhile.
        handshake.heard()?;
        let mut tcp = match mio::net::TcpStream::connect(addr) {
            Ok(tcp) => tcp,
            Err(err) => {
                last = Some(err.into());
                continue;
            }
        };
        handshake.watch(&mut tcp)?;
        match handshake.complete(|| connected(&tcp)) {
            Ok(()) => return Ok(tcp),
            Err(err) if err.is::<Abandoned>() => return Err(err),
            Err(err) => {
                handshake.unwatch(&mut tcp)?;
                last = Some(err);
            }
        }
    }
    Err(last.unwrap_or_else(|| anyhow::Error::new(NoAddress(host.to_string()))))
}

/// Whether a non-blocking connect finished; `WouldBlock` while it is under way.
fn connected(tcp: &mio::net::TcpStream) -> std::io::Result<()> {
    if let Some(err) = tcp.take_error()? {
        return Err(err);
    }
    match tcp.peer_addr() {
        Ok(_) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotConnected => {
            Err(std::io::ErrorKind::WouldBlock.into())
        }
        Err(err) => Err(err),
    }
}

/// Connect, upgrade, and negotiate compression; the frames start after.
fn open(
    url: &str,
    options: &SocketOptions,
    handshake: &mut Handshake<'_>,
    trace: &traffic::Socket,
) -> Result<(Socket, Option<Deflate>)> {
    let mut request = url
        .into_client_request()
        .with_context(|| format!("websocket url '{url}'"))?;
    for (name, value) in &options.headers {
        request.headers_mut().insert(
            HeaderName::from_bytes(name.as_bytes()).with_context(|| format!("header `{name}`"))?,
            HeaderValue::from_str(value).with_context(|| format!("header `{name}`"))?,
        );
    }
    if options.compression {
        // No `client_max_window_bits`: the default backend has one window
        // size, so the server must not be invited to pick a smaller one.
        request.headers_mut().insert(
            "Sec-WebSocket-Extensions",
            HeaderValue::from_static(words::PERMESSAGE_DEFLATE),
        );
    }
    let host = request
        .uri()
        .host()
        .ok_or_else(|| anyhow!("no host in '{url}'"))?
        .to_string();
    let mode = uri_mode(request.uri())?;
    let port = request
        .uri()
        .port_u16()
        .unwrap_or(if matches!(mode, Mode::Tls) { 443 } else { 80 });
    let tcp = dial(&host, port, handshake).with_context(|| Dialing(format!("{host}:{port}")))?;
    tcp.set_nodelay(true)?;
    let mut stream = match mode {
        Mode::Tls => MaybeTlsStream::Rustls(tls(tcp, &host)?),
        Mode::Plain => MaybeTlsStream::Plain(tcp),
    };
    let (bytes, key) = generate_request(request)?;
    handshake.send_all(&mut stream, &bytes)?;
    let (head, tail) = read_head(&mut stream, handshake)?;
    let negotiated = verify(&head, &key, options.compression)?;
    handshake.unwatch(tcp_of(&mut stream)?)?;
    trace.opened(bytes.len() as u64, head.len() as u64);
    Ok((
        FrameSocket::from_partially_read(stream, tail),
        negotiated.map(Deflate::new),
    ))
}

fn tls(
    tcp: mio::net::TcpStream,
    host: &str,
) -> Result<rustls::StreamOwned<rustls::ClientConnection, mio::net::TcpStream>> {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    // The provider named: a build that links ring and aws-lc-rs both (ureq's)
    // has no process default, and `builder()` panics there.
    #[allow(
        deprecated,
        reason = "ring, as balaur_webtransport picks, needs no C toolchain; its lack of post-quantum groups is the deprecation"
    )]
    let provider = rustls::crypto::ring::default_provider();
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .context("TLS versions from the ring provider")?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name = rustls::pki_types::ServerName::try_from(host.to_string())
        .with_context(|| format!("'{host}' is not a valid server name"))?;
    let connection = rustls::ClientConnection::new(Arc::new(config), name)?;
    Ok(rustls::StreamOwned::new(connection, tcp))
}

/// The upgrade response up to its blank line, and whatever the server sent
/// after it — an eager server's first frame, which must not be lost.
fn read_head(
    stream: &mut MaybeTlsStream<mio::net::TcpStream>,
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
            bail!("the handshake response never ended");
        }
        let read = handshake.complete(|| stream.read(&mut chunk))?;
        if read == 0 {
            bail!("the server closed the connection during the handshake");
        }
        buffer.extend_from_slice(&chunk[..read]);
    }
}

/// An upgrade the server answered with something other than 101: a 401 is
/// how a server refuses a stale token, a 503 with `Retry-After` how one
/// starting says when to come back.
#[derive(Debug)]
struct Refused {
    status: u16,
    /// The seconds its `Retry-After` names; none where it names none, or a
    /// date.
    retry_after: Option<u32>,
}

/// A name that resolved to no address.
#[derive(Debug)]
struct NoAddress(String);

impl std::fmt::Display for NoAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} has no address", self.0)
    }
}

impl std::error::Error for NoAddress {}

/// What a failure happened during: reaching the server's address.
#[derive(Debug)]
struct Dialing(String);

impl std::fmt::Display for Dialing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "connecting to {}", self.0)
    }
}

/// Why a handshake failed, from the first error in its chain that says.
fn cause_of(err: &anyhow::Error) -> &'static str {
    use balaur_core::handler::{cause, cause_of_io};
    for e in err.chain() {
        if e.is::<NoAddress>() {
            return cause::DNS;
        }
        if e.is::<Refused>() {
            return cause::REFUSED;
        }
        if e.is::<rustls::Error>() {
            return cause::TLS;
        }
        if let Some(io) = e.downcast_ref::<std::io::Error>() {
            if io
                .get_ref()
                .is_some_and(<dyn std::error::Error + Send + Sync>::is::<rustls::Error>)
            {
                return cause::TLS;
            }
            return cause_of_io(io);
        }
        if let Some(tungstenite::Error::Io(io)) = e.downcast_ref::<tungstenite::Error>() {
            return cause_of_io(io);
        }
    }
    cause::OTHER
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the server answered {} instead of switching protocols",
            self.status
        )
    }
}

impl std::error::Error for Refused {}

/// Check the upgrade and read back what the server agreed to.
pub(crate) fn verify(
    head: &[u8],
    key: &str,
    offered_deflate: bool,
) -> Result<Option<DeflateParams>> {
    let mut headers = [httparse::EMPTY_HEADER; 64];
    let mut response = httparse::Response::new(&mut headers);
    response
        .parse(head)
        .context("parsing the handshake response")?;
    let code = response.code.unwrap_or(0);
    if code != 101 {
        let retry_after = response
            .headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case("retry-after"))
            .and_then(|h| std::str::from_utf8(h.value).ok())
            .and_then(|value| value.trim().parse::<u32>().ok());
        return Err(Refused {
            status: code,
            retry_after,
        }
        .into());
    }
    let header = |name: &str| -> Vec<String> {
        response
            .headers
            .iter()
            .filter(|h| h.name.eq_ignore_ascii_case(name))
            .map(|h| String::from_utf8_lossy(h.value).into_owned())
            .collect()
    };
    let expected = derive_accept_key(key.as_bytes());
    if header("sec-websocket-accept").first().map(|v| v.trim()) != Some(expected.as_str()) {
        bail!("the server's Sec-WebSocket-Accept does not match");
    }
    deflate_params(
        &header("sec-websocket-extensions").join(","),
        offered_deflate,
    )
}

/// What `permessage-deflate` was accepted with, if it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DeflateParams {
    /// Whether this side keeps its compression window between messages.
    pub client_takeover: bool,
    pub server_takeover: bool,
}

/// Parse a `Sec-WebSocket-Extensions` response value (RFC 7692 §7.1).
pub(crate) fn deflate_params(value: &str, offered: bool) -> Result<Option<DeflateParams>> {
    let mut params = None;
    for extension in value.split(',').map(str::trim).filter(|e| !e.is_empty()) {
        let mut parts = extension.split(';').map(str::trim);
        let name = parts.next().unwrap_or_default();
        if name != words::PERMESSAGE_DEFLATE {
            bail!("the server accepted an extension that was not offered: {name}");
        }
        if !offered {
            bail!("the server accepted permessage-deflate, which was not offered");
        }
        let mut accepted = DeflateParams {
            client_takeover: true,
            server_takeover: true,
        };
        for param in parts {
            let (key, _value) = param.split_once('=').unwrap_or((param, ""));
            match key.trim() {
                words::SERVER_NO_CONTEXT_TAKEOVER => accepted.server_takeover = false,
                words::CLIENT_NO_CONTEXT_TAKEOVER => accepted.client_takeover = false,
                // Any window the server keeps fits inside ours.
                words::SERVER_MAX_WINDOW_BITS => {}
                other => bail!("permessage-deflate parameter `{other}` was not offered"),
            }
        }
        params = Some(accepted);
    }
    Ok(params)
}

/// One connection's compression state: a window in each direction, kept
/// across messages unless the negotiation said otherwise.
pub(crate) struct Deflate {
    compress: Compress,
    decompress: Decompress,
    params: DeflateParams,
}

impl Deflate {
    pub(crate) fn new(params: DeflateParams) -> Self {
        Self {
            compress: Compress::new(Compression::default(), false),
            decompress: Decompress::new(false),
            params,
        }
    }

    /// One message's payload, compressed as a raw deflate stream with its
    /// sync-flush tail removed.
    pub(crate) fn deflate(&mut self, input: &[u8]) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(input.len() / 2 + 64);
        let mut consumed = 0;
        loop {
            if out.len() == out.capacity() {
                out.reserve(out.len().max(256));
            }
            let before = self.compress.total_in();
            self.compress
                .compress_vec(&input[consumed..], &mut out, FlushCompress::Sync)?;
            consumed += usize::try_from(self.compress.total_in() - before)?;
            // A sync flush is complete once it stops filling the buffer.
            if consumed == input.len() && out.len() < out.capacity() {
                break;
            }
        }
        if out.ends_with(&DEFLATE_TAIL) {
            out.truncate(out.len() - DEFLATE_TAIL.len());
        }
        if !self.params.client_takeover {
            self.compress.reset();
        }
        Ok(out)
    }

    /// One received payload, inflated; the stripped tail goes back on first.
    pub(crate) fn inflate(&mut self, payload: &[u8]) -> Result<Vec<u8>> {
        let mut input = Vec::with_capacity(payload.len() + DEFLATE_TAIL.len());
        input.extend_from_slice(payload);
        input.extend_from_slice(&DEFLATE_TAIL);
        let mut out = Vec::with_capacity(input.len() * 2 + 64);
        let mut consumed = 0;
        loop {
            if out.len() == out.capacity() {
                if out.len() >= MAX_MESSAGE {
                    bail!("a compressed message inflated past {MAX_MESSAGE} bytes");
                }
                out.reserve(out.len().max(256));
            }
            let before = self.decompress.total_in();
            let status = self.decompress.decompress_vec(
                &input[consumed..],
                &mut out,
                FlushDecompress::Sync,
            )?;
            consumed += usize::try_from(self.decompress.total_in() - before)?;
            // A sender may end a message with a final block (RFC 7692
            // §7.2.3.4): what follows it is not read, and no window outlives it.
            if status == Status::StreamEnd {
                self.decompress.reset(false);
                return Ok(out);
            }
            if consumed == input.len() && out.len() < out.capacity() {
                break;
            }
        }
        if !self.params.server_takeover {
            self.decompress.reset(false);
        }
        Ok(out)
    }
}

/// A message being assembled from its frames.
#[derive(Default)]
pub(crate) struct Inbox {
    open: bool,
    text: bool,
    compressed: bool,
    bytes: Vec<u8>,
    /// The frames of the message so far, headers included, as they came.
    wire: u64,
}

/// One complete message: whether it was text, whether it came compressed,
/// and its bytes as they arrived.
struct Incoming {
    text: bool,
    compressed: bool,
    bytes: Vec<u8>,
    wire: u64,
}

impl Inbox {
    fn push(
        &mut self,
        kind: Data,
        header: &FrameHeader,
        payload: &[u8],
        wire: u64,
    ) -> Result<Option<Incoming>> {
        match kind {
            Data::Continue => {
                if !self.open {
                    bail!("a continuation frame arrived with no message open");
                }
                if header.rsv1 {
                    bail!("a continuation frame carried the compression bit");
                }
            }
            Data::Text | Data::Binary => {
                if self.open {
                    bail!("a new message started before the previous one ended");
                }
                self.open = true;
                self.text = kind == Data::Text;
                self.compressed = header.rsv1;
                self.bytes.clear();
                self.wire = 0;
            }
            Data::Reserved(code) => bail!("reserved data opcode {code}"),
        }
        if header.rsv2 || header.rsv3 {
            bail!("a frame set reserved bits no extension defines");
        }
        if self.bytes.len() + payload.len() > MAX_MESSAGE {
            bail!("a message ran past {MAX_MESSAGE} bytes");
        }
        self.bytes.extend_from_slice(payload);
        self.wire += wire;
        if !header.is_final {
            return Ok(None);
        }
        self.open = false;
        Ok(Some(Incoming {
            text: self.text,
            compressed: self.compressed,
            bytes: std::mem::take(&mut self.bytes),
            wire: self.wire,
        }))
    }
}

/// The TCP socket under the TLS session, if there is one.
pub(crate) fn tcp_of(
    stream: &mut MaybeTlsStream<mio::net::TcpStream>,
) -> std::io::Result<&mut mio::net::TcpStream> {
    match stream {
        MaybeTlsStream::Plain(tcp) => Ok(tcp),
        MaybeTlsStream::Rustls(tls) => Ok(&mut tls.sock),
        _ => Err(std::io::Error::other(
            "a stream kind this worker does not run",
        )),
    }
}

/// What handling a frame needs besides the socket.
pub(crate) struct Reading<'a> {
    pub(crate) socket: u64,
    pub(crate) inbox: &'a mut Inbox,
    pub(crate) deflate: &'a mut Option<Deflate>,
    pub(crate) closing: bool,
    pub(crate) events: &'a Sender<SocketEvent>,
    pub(crate) trace: &'a traffic::Socket,
}

/// Every frame the socket holds now; `Some` when the connection ended.
pub(crate) fn read_all(connection: &mut Socket, reading: Reading<'_>) -> Option<SocketEvent> {
    let Reading {
        socket,
        inbox,
        deflate,
        closing,
        events,
        trace,
    } = reading;
    let failed = |reason: String, cause: &str| {
        Some(SocketEvent::Failed {
            socket,
            reason,
            status: None,
            retry_after: None,
            cause: cause.into(),
        })
    };
    loop {
        match connection.read(Some(MAX_MESSAGE)) {
            Ok(Some(frame)) => {
                let reading = Reading {
                    socket,
                    inbox,
                    deflate,
                    closing,
                    events,
                    trace,
                };
                match handle(connection, &frame, reading) {
                    Ok(None) => {}
                    Ok(Some(event)) => return Some(event),
                    Err(err) => {
                        return failed(format!("{err:#}"), balaur_core::handler::cause::OTHER);
                    }
                }
            }
            // End of stream: a peer that hung up after (or without) a close
            // frame.
            Ok(None) => {
                return Some(SocketEvent::Closed {
                    socket,
                    code: ABNORMAL,
                    reason: String::new(),
                });
            }
            Err(tungstenite::Error::Io(err)) if err.kind() == std::io::ErrorKind::Interrupted => {}
            Err(tungstenite::Error::Io(err)) if err.kind() == std::io::ErrorKind::WouldBlock => {
                return None;
            }
            Err(tungstenite::Error::Io(err)) => {
                return failed(err.to_string(), balaur_core::handler::cause_of_io(&err));
            }
            Err(err) => return failed(err.to_string(), balaur_core::handler::cause::OTHER),
        }
    }
}

/// One frame from the peer, answered or assembled; `Some` when the
/// connection is over.
fn handle(
    connection: &mut Socket,
    frame: &Frame,
    reading: Reading<'_>,
) -> Result<Option<SocketEvent>> {
    let Reading {
        socket,
        inbox,
        deflate,
        closing,
        events,
        trace,
    } = reading;
    let header = frame.header().clone();
    let payload = unmasked(frame, &header);
    let wire = frame.len() as u64;
    if let Some(kind) = control_kind(header.opcode) {
        trace.frame(false, kind, wire, &payload);
    }
    match header.opcode {
        OpCode::Control(Control::Ping) => {
            send(connection, Frame::pong(payload.into_owned()), trace, None)?;
        }
        OpCode::Control(Control::Pong) => {}
        OpCode::Control(Control::Close) => {
            let (code, reason) = close_status(&payload);
            if !closing {
                let _ = send(connection, Frame::close(None), trace, None);
            }
            return Ok(Some(SocketEvent::Closed {
                socket,
                code,
                reason,
            }));
        }
        OpCode::Control(Control::Reserved(code)) => bail!("reserved control opcode {code}"),
        OpCode::Data(kind) => {
            if let Some(message) = inbox.push(kind, &header, &payload, wire)? {
                deliver(socket, message, deflate, events, trace)?;
            }
        }
    }
    Ok(None)
}

/// A frame's payload with its mask taken back off.
///
/// Every client-to-server frame is masked (RFC 6455 §5.3) and tungstenite's
/// `FrameSocket` parses the key but leaves the payload alone, so the server
/// side has to undo it. A server-to-client frame carries no mask, so the
/// client side borrows and copies nothing.
fn unmasked<'a>(frame: &'a Frame, header: &FrameHeader) -> std::borrow::Cow<'a, [u8]> {
    let Some(mask) = header.mask else {
        return std::borrow::Cow::Borrowed(frame.payload());
    };
    let mut bytes = frame.payload().to_vec();
    for (at, byte) in bytes.iter_mut().enumerate() {
        *byte ^= mask[at % 4];
    }
    std::borrow::Cow::Owned(bytes)
}

/// A finished message to the engine thread, inflated if it came compressed.
fn deliver(
    socket: u64,
    message: Incoming,
    deflate: &mut Option<Deflate>,
    events: &Sender<SocketEvent>,
    trace: &traffic::Socket,
) -> Result<()> {
    let bytes = if message.compressed {
        match deflate {
            Some(deflate) => deflate.inflate(&message.bytes)?,
            None => bail!("a compressed frame arrived on a connection without compression"),
        }
    } else {
        message.bytes
    };
    let kind = if message.text {
        traffic::frame::TEXT
    } else {
        traffic::frame::BINARY
    };
    trace.frame(false, kind, message.wire, &bytes);
    let event = if message.text {
        let text = String::from_utf8(bytes).context("a text frame was not UTF-8")?;
        SocketEvent::Message { socket, text }
    } else {
        SocketEvent::Binary { socket, bytes }
    };
    balaur_core::replay::report(events, event);
    Ok(())
}

/// The reason in a close frame: a two-byte code, then optional UTF-8.
/// The close codes RFC 6455 §7.4 names for a close this end saw or sent.
const NORMAL: u16 = 1000;
const NO_STATUS: u16 = 1005;
pub(crate) const ABNORMAL: u16 = 1006;

/// A close frame's status and reason; a frame naming no status is 1005.
pub(crate) fn close_status(payload: &[u8]) -> (u16, String) {
    let Some(&[high, low]) = payload.get(..2) else {
        return (NO_STATUS, String::new());
    };
    let reason = String::from_utf8_lossy(&payload[2..]).into_owned();
    (u16::from_be_bytes([high, low]), reason)
}

pub(crate) fn drain_commands(
    connection: &mut Socket,
    deflate: &mut Option<Deflate>,
    closing: &mut bool,
    commands: &Receiver<SocketCommand>,
    trace: &traffic::Socket,
) -> Result<()> {
    loop {
        match commands.try_recv() {
            Ok(command) => obey(connection, deflate, closing, command, trace)?,
            // The engine dropping its sender means shutdown; the close
            // handshake still runs so the server sees a clean goodbye.
            Err(TryRecvError::Disconnected) => {
                request_close(connection, closing, trace);
                return Ok(());
            }
            Err(TryRecvError::Empty) => return Ok(()),
        }
    }
}

/// One command from the engine, carried out on the connection.
pub(crate) fn obey(
    connection: &mut Socket,
    deflate: &mut Option<Deflate>,
    closing: &mut bool,
    command: SocketCommand,
    trace: &traffic::Socket,
) -> Result<()> {
    match command {
        SocketCommand::SendText(text) => {
            send_message(connection, deflate, text.into_bytes(), Data::Text, trace)
        }
        SocketCommand::SendBytes(bytes) => {
            send_message(connection, deflate, bytes, Data::Binary, trace)
        }
        // Closing twice (a script's close racing shutdown) is a no-op, not a
        // failure worth reporting.
        SocketCommand::Close => {
            request_close(connection, closing, trace);
            Ok(())
        }
        // The deadline passed as the link opened; the engine has already
        // reported this connection's end.
        SocketCommand::Abandon => Err(Abandoned.into()),
    }
}

fn request_close(connection: &mut Socket, closing: &mut bool, trace: &traffic::Socket) {
    if !*closing {
        *closing = true;
        let normal = tungstenite::protocol::CloseFrame {
            code: tungstenite::protocol::frame::coding::CloseCode::from(NORMAL),
            reason: "bye".into(),
        };
        let _ = send(connection, Frame::close(Some(normal)), trace, None);
    }
}

/// One message, compressed when the connection negotiated it.
fn send_message(
    connection: &mut Socket,
    deflate: &mut Option<Deflate>,
    bytes: Vec<u8>,
    kind: Data,
    trace: &traffic::Socket,
) -> Result<()> {
    let (payload, original) = match deflate {
        Some(deflate) => (deflate.deflate(&bytes)?, Some(bytes)),
        None => (bytes, None),
    };
    let mut frame = Frame::message(payload, OpCode::Data(kind), true);
    frame.header_mut().rsv1 = original.is_some();
    send(connection, frame, trace, original.as_deref())?;
    Ok(())
}

/// Every client frame is masked (RFC 6455 §5.3); the codec applies it. A
/// full socket keeps the frame queued in the codec, and the next pass after
/// the socket turns writable sends it.
#[allow(
    clippy::disallowed_methods,
    reason = "the mask must be unpredictable per RFC 6455; it never reaches simulation"
)]
fn send(
    connection: &mut Socket,
    mut frame: Frame,
    trace: &traffic::Socket,
    message: Option<&[u8]>,
) -> tungstenite::Result<()> {
    frame.header_mut().mask = Some(rand::random());
    let kind = match frame.header().opcode {
        OpCode::Data(Data::Binary) => Some(traffic::frame::BINARY),
        OpCode::Data(_) => Some(traffic::frame::TEXT),
        control @ OpCode::Control(_) => control_kind(control),
    };
    if let Some(kind) = kind {
        // The message before compression, or the payload as it goes.
        let message = message.unwrap_or_else(|| frame.payload());
        trace.frame(true, kind, frame.len() as u64, message);
    }
    pending_ok(connection.send(frame))
}

/// A control frame's kind as a traffic row names it.
const fn control_kind(opcode: OpCode) -> Option<&'static str> {
    match opcode {
        OpCode::Control(Control::Ping) => Some(traffic::frame::PING),
        OpCode::Control(Control::Pong) => Some(traffic::frame::PONG),
        OpCode::Control(Control::Close) => Some(traffic::frame::CLOSE),
        _ => None,
    }
}

/// A write the socket could not take yet is queued, not failed.
pub(crate) fn pending_ok(result: tungstenite::Result<()>) -> tungstenite::Result<()> {
    match result {
        Err(tungstenite::Error::Io(err)) if err.kind() == std::io::ErrorKind::WouldBlock => Ok(()),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_round_trips_through_one_side_and_back() {
        let params = DeflateParams {
            client_takeover: true,
            server_takeover: true,
        };
        let mut a = Deflate::new(params);
        let mut b = Deflate::new(params);
        let text = "hello ".repeat(200);
        let packed = a.deflate(text.as_bytes()).unwrap();
        assert!(packed.len() < text.len() / 4, "{} bytes", packed.len());
        assert!(!packed.ends_with(&DEFLATE_TAIL));
        // The other side inflates with its own window; a second message
        // rides the first one's context.
        assert_eq!(b.inflate(&packed).unwrap(), text.as_bytes());
        let again = a.deflate(text.as_bytes()).unwrap();
        assert!(again.len() < packed.len());
        assert_eq!(b.inflate(&again).unwrap(), text.as_bytes());
    }

    #[test]
    fn no_context_takeover_resets_the_window_each_message() {
        let params = DeflateParams {
            client_takeover: false,
            server_takeover: false,
        };
        let mut a = Deflate::new(params);
        let mut b = Deflate::new(params);
        let text = "abc ".repeat(100);
        let first = a.deflate(text.as_bytes()).unwrap();
        let second = a.deflate(text.as_bytes()).unwrap();
        assert_eq!(
            first, second,
            "a fresh window compresses the same bytes the same way"
        );
        assert_eq!(b.inflate(&first).unwrap(), text.as_bytes());
        assert_eq!(b.inflate(&second).unwrap(), text.as_bytes());
    }

    /// A raw deflate stream ended by a final block, as some senders write one.
    fn finished(text: &[u8]) -> Vec<u8> {
        let mut compress = Compress::new(Compression::default(), false);
        let mut out = Vec::with_capacity(text.len() + 64);
        compress
            .compress_vec(text, &mut out, FlushCompress::Finish)
            .unwrap();
        out
    }

    #[test]
    fn a_message_ending_in_a_final_block_inflates_and_the_next_starts_afresh() {
        let mut b = Deflate::new(DeflateParams {
            client_takeover: true,
            server_takeover: true,
        });
        assert_eq!(b.inflate(&finished(b"Hello")).unwrap(), b"Hello");
        assert_eq!(b.inflate(&finished(b"World")).unwrap(), b"World");
    }

    #[test]
    fn the_rfcs_final_block_example_reads_as_hello() {
        let mut b = Deflate::new(DeflateParams {
            client_takeover: true,
            server_takeover: true,
        });
        let payload = [0xf3, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00, 0x00];
        assert_eq!(b.inflate(&payload).unwrap(), b"Hello");
        assert_eq!(b.inflate(&finished(b"World")).unwrap(), b"World");
    }

    // ureq's aws-lc-rs is linked beside ring here (a dev-dependency), as a
    // whole engine links it: no process-wide provider can be picked.
    #[test]
    fn a_tls_client_starts_beside_two_crypto_providers() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let tcp = mio::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        assert!(tls(tcp, "example.com").is_ok());
    }

    #[test]
    fn the_extension_header_is_read_as_the_rfc_says() {
        assert_eq!(deflate_params("", true).unwrap(), None);
        let plain = deflate_params("permessage-deflate", true).unwrap().unwrap();
        assert!(plain.client_takeover && plain.server_takeover);
        let strict = deflate_params(
            "permessage-deflate; server_no_context_takeover; client_no_context_takeover; server_max_window_bits=10",
            true,
        )
        .unwrap()
        .unwrap();
        assert!(!strict.client_takeover && !strict.server_takeover);
        assert!(deflate_params("permessage-deflate", false).is_err());
        assert!(deflate_params("permessage-deflate; client_max_window_bits=8", true).is_err());
        assert!(deflate_params("x-webkit-deflate-frame", true).is_err());
    }
}
