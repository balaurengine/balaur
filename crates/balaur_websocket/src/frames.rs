//! The websocket worker: one thread per connection, over raw frames.
//!
//! tungstenite does the upgrade request and the frame codec; the protocol
//! loop lives here because `permessage-deflate` (RFC 7692) sets a reserved
//! bit that tungstenite's own `WebSocket` refuses to read. The upgrade is a
//! blocking exchange; after it the socket turns non-blocking and the thread
//! sleeps in its `mio::Poll` until the socket is ready or the engine queues a
//! command, so a send leaves at once and an idle link costs no wakeups.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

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

use crate::vocabulary::words;
use crate::{SocketCommand, SocketEvent, SocketOptions};

type Socket = FrameSocket<MaybeTlsStream<mio::net::TcpStream>>;

/// The one source a connection's poll watches besides its queue.
const SOCKET: Token = Token(0);

/// How long a close waits for the peer's close frame before giving up on it
/// (RFC 6455 §7.1.1 leaves the wait to the endpoint).
const CLOSE_GRACE: Duration = Duration::from_secs(5);

/// A message past this many bytes is a protocol failure, not game traffic.
const MAX_MESSAGE: usize = 64 * 1024 * 1024;
/// The empty block a sync flush ends on; stripped when sending, restored
/// when receiving (RFC 7692 §7.2.1).
const DEFLATE_TAIL: [u8; 4] = [0x00, 0x00, 0xff, 0xff];

pub(crate) fn spawn_socket(
    socket: u64,
    url: String,
    options: SocketOptions,
    worker: Worker<SocketCommand>,
    events: &Sender<SocketEvent>,
) {
    let events = events.clone();
    std::thread::spawn(move || {
        // The handshake blocks — DNS, TCP, TLS — which is exactly why it
        // happens here and not in the `websocket.connect` binding.
        let (connection, deflate) = match open(&url, &options) {
            Ok(opened) => opened,
            Err(err) => {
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
        let event = run(socket, connection, deflate, worker, &events);
        balaur_core::replay::report(&events, event);
    });
}

/// When a handshake gives up: every blocking step of it waits at most the
/// time left.
struct Deadline {
    at: Instant,
    seconds: f64,
}

impl Deadline {
    #[allow(
        clippy::disallowed_methods,
        reason = "a handshake's deadline, on the worker's thread, not simulation"
    )]
    fn after(seconds: f64) -> Self {
        Self {
            at: Instant::now() + Duration::from_secs_f64(seconds),
            seconds,
        }
    }

    #[allow(
        clippy::disallowed_methods,
        reason = "a handshake's deadline, on the worker's thread, not simulation"
    )]
    fn left(&self) -> Result<Duration> {
        let left = self.at.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(self.missed());
        }
        Ok(left)
    }

    fn missed(&self) -> anyhow::Error {
        anyhow::Error::new(Late(self.seconds))
    }

    /// `err` said as the deadline passing, where a timed-out wait is what it is.
    fn named(&self, err: std::io::Error) -> anyhow::Error {
        match err.kind() {
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => self.missed(),
            _ => err.into(),
        }
    }

    /// The time left as the socket's wait: the handshake blocks on this
    /// thread, and a timeout is the one way a blocking read gives up.
    fn bound(&self, tcp: &TcpStream) -> Result<()> {
        let left = Some(self.left()?);
        tcp.set_read_timeout(left)?; // the handshake's deadline
        tcp.set_write_timeout(left)?; // the handshake's deadline
        Ok(())
    }
}

/// The first of `host`'s addresses that answers before `deadline`.
fn dial(host: &str, port: u16, deadline: &Deadline) -> Result<TcpStream> {
    let mut last = None;
    for addr in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&addr, deadline.left()?) {
            Ok(tcp) => return Ok(tcp),
            Err(err) => last = Some(deadline.named(err)),
        }
    }
    Err(last.unwrap_or_else(|| anyhow::Error::new(NoAddress(host.to_string()))))
}

fn tcp_of(stream: &MaybeTlsStream<TcpStream>) -> Option<&TcpStream> {
    match stream {
        MaybeTlsStream::Plain(tcp) => Some(tcp),
        MaybeTlsStream::Rustls(tls) => Some(tls.get_ref()),
        _ => None,
    }
}

/// Connect, upgrade, and negotiate compression; the frames start after.
fn open(url: &str, options: &SocketOptions) -> Result<(Socket, Option<Deflate>)> {
    let deadline = Deadline::after(options.handshake_timeout);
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
    let tcp = dial(&host, port, &deadline).with_context(|| Dialing(format!("{host}:{port}")))?;
    tcp.set_nodelay(true)?;
    deadline.bound(&tcp)?;
    let mut stream = match mode {
        Mode::Tls => MaybeTlsStream::Rustls(tls(tcp, &host)?),
        Mode::Plain => MaybeTlsStream::Plain(tcp),
    };
    let (bytes, key) = generate_request(request)?;
    stream
        .write_all(&bytes)
        .map_err(|err| deadline.named(err))?;
    let (head, tail) = read_head(&mut stream, &deadline)?;
    let negotiated = verify(&head, &key, options.compression)?;
    Ok((
        FrameSocket::from_partially_read(nonblocking(stream)?, tail),
        negotiated.map(Deflate::new),
    ))
}

/// The upgraded stream, handed to the poll: non-blocking from here on. The
/// TLS session moves over whole, with whatever it had already decrypted.
pub(crate) fn nonblocking(
    stream: MaybeTlsStream<TcpStream>,
) -> std::io::Result<MaybeTlsStream<mio::net::TcpStream>> {
    let socket = |tcp: TcpStream| -> std::io::Result<mio::net::TcpStream> {
        tcp.set_nonblocking(true)?;
        Ok(mio::net::TcpStream::from_std(tcp))
    };
    match stream {
        MaybeTlsStream::Plain(tcp) => Ok(MaybeTlsStream::Plain(socket(tcp)?)),
        MaybeTlsStream::Rustls(tls) => {
            let rustls::StreamOwned { conn, sock } = tls;
            Ok(MaybeTlsStream::Rustls(rustls::StreamOwned::new(
                conn,
                socket(sock)?,
            )))
        }
        _ => Err(std::io::Error::other(
            "a stream kind this worker does not run",
        )),
    }
}

fn tls(
    tcp: TcpStream,
    host: &str,
) -> Result<rustls::StreamOwned<rustls::ClientConnection, TcpStream>> {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let config = rustls::ClientConfig::builder()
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
    stream: &mut MaybeTlsStream<TcpStream>,
    deadline: &Deadline,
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
        if let Some(tcp) = tcp_of(stream) {
            deadline.bound(tcp)?;
        }
        let read = stream.read(&mut chunk).map_err(|err| deadline.named(err))?;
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

/// The handshake's deadline passed.
#[derive(Debug)]
struct Late(f64);

impl std::fmt::Display for Late {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the handshake took longer than {} seconds", self.0)
    }
}

impl std::error::Error for Late {}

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
    let dialing = err.downcast_ref::<Dialing>().is_some();
    for e in err.chain() {
        if e.is::<Late>() {
            return if dialing {
                cause::CONNECT_TIMEOUT
            } else {
                cause::TIMEOUT
            };
        }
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
struct Inbox {
    open: bool,
    text: bool,
    compressed: bool,
    bytes: Vec<u8>,
}

/// One complete message: whether it was text, whether it came compressed,
/// and its bytes as they arrived.
struct Incoming {
    text: bool,
    compressed: bool,
    bytes: Vec<u8>,
}

impl Inbox {
    fn push(
        &mut self,
        kind: Data,
        header: &FrameHeader,
        payload: &[u8],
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
        if !header.is_final {
            return Ok(None);
        }
        self.open = false;
        Ok(Some(Incoming {
            text: self.text,
            compressed: self.compressed,
            bytes: std::mem::take(&mut self.bytes),
        }))
    }
}

/// Serve one open connection until it ends, returning the closing event.
///
/// Each pass sends what the engine queued, pushes out anything a full socket
/// held back, and reads until the socket has nothing, then sleeps. mio wakes
/// a source once per change, so a pass that stopped short would sleep
/// through data already there.
#[allow(
    clippy::disallowed_methods,
    reason = "how long a close has waited for the peer; never a simulation input"
)]
pub(crate) fn run(
    socket: u64,
    mut connection: Socket,
    mut deflate: Option<Deflate>,
    mut worker: Worker<SocketCommand>,
    events: &Sender<SocketEvent>,
) -> SocketEvent {
    // Once open, a link that breaks was cut.
    let failed = |reason: String| SocketEvent::Failed {
        socket,
        reason,
        status: None,
        retry_after: None,
        cause: balaur_core::handler::cause::RESET.into(),
    };
    if let Err(err) = register(&worker, connection.get_mut()) {
        return failed(format!("the socket would not register: {err}"));
    }
    let mut ready = Events::with_capacity(8);
    let mut inbox = Inbox::default();
    let mut closing = false;
    let mut closed_at = None;
    loop {
        if let Err(err) = drain_commands(
            &mut connection,
            &mut deflate,
            &mut closing,
            &worker.commands,
        ) {
            return failed(format!("{err:#}"));
        }
        if let Err(err) = pending_ok(connection.flush()) {
            return failed(err.to_string());
        }
        let reading = Reading {
            socket,
            inbox: &mut inbox,
            deflate: &mut deflate,
            closing,
            events,
        };
        if let Some(event) = read_all(&mut connection, reading) {
            return event;
        }
        let wait = if closing {
            let since = *closed_at.get_or_insert_with(std::time::Instant::now);
            match CLOSE_GRACE.checked_sub(since.elapsed()) {
                Some(left) => Some(left),
                None => {
                    return SocketEvent::Closed {
                        socket,
                        code: ABNORMAL,
                        reason: String::from("the peer never answered the close"),
                    };
                }
            }
        } else {
            None
        };
        if let Err(err) = worker.poll.poll(&mut ready, wait)
            && err.kind() != std::io::ErrorKind::Interrupted
        {
            return failed(format!("waiting on the socket: {err}"));
        }
    }
}

/// Watch the TCP socket under the TLS session, if there is one.
fn register(
    worker: &Worker<SocketCommand>,
    stream: &mut MaybeTlsStream<mio::net::TcpStream>,
) -> std::io::Result<()> {
    let tcp = match stream {
        MaybeTlsStream::Plain(tcp) => tcp,
        MaybeTlsStream::Rustls(tls) => &mut tls.sock,
        _ => {
            return Err(std::io::Error::other(
                "a stream kind this worker does not run",
            ));
        }
    };
    worker
        .poll
        .registry()
        .register(tcp, SOCKET, Interest::READABLE | Interest::WRITABLE)
}

/// What handling a frame needs besides the socket.
struct Reading<'a> {
    socket: u64,
    inbox: &'a mut Inbox,
    deflate: &'a mut Option<Deflate>,
    closing: bool,
    events: &'a Sender<SocketEvent>,
}

/// Every frame the socket holds now; `Some` when the connection ended.
fn read_all(connection: &mut Socket, reading: Reading<'_>) -> Option<SocketEvent> {
    let Reading {
        socket,
        inbox,
        deflate,
        closing,
        events,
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
                match handle(socket, connection, &frame, inbox, deflate, closing, events) {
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
    socket: u64,
    connection: &mut Socket,
    frame: &Frame,
    inbox: &mut Inbox,
    deflate: &mut Option<Deflate>,
    closing: bool,
    events: &Sender<SocketEvent>,
) -> Result<Option<SocketEvent>> {
    let header = frame.header().clone();
    let payload = unmasked(frame, &header);
    match header.opcode {
        OpCode::Control(Control::Ping) => send(connection, Frame::pong(payload.into_owned()))?,
        OpCode::Control(Control::Pong) => {}
        OpCode::Control(Control::Close) => {
            let (code, reason) = close_status(&payload);
            if !closing {
                let _ = send(connection, Frame::close(None));
            }
            return Ok(Some(SocketEvent::Closed {
                socket,
                code,
                reason,
            }));
        }
        OpCode::Control(Control::Reserved(code)) => bail!("reserved control opcode {code}"),
        OpCode::Data(kind) => {
            if let Some(message) = inbox.push(kind, &header, &payload)? {
                deliver(socket, message, deflate, events)?;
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
) -> Result<()> {
    let bytes = if message.compressed {
        match deflate {
            Some(deflate) => deflate.inflate(&message.bytes)?,
            None => bail!("a compressed frame arrived on a connection without compression"),
        }
    } else {
        message.bytes
    };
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
const ABNORMAL: u16 = 1006;

/// A close frame's status and reason; a frame naming no status is 1005.
pub(crate) fn close_status(payload: &[u8]) -> (u16, String) {
    let Some(&[high, low]) = payload.get(..2) else {
        return (NO_STATUS, String::new());
    };
    let reason = String::from_utf8_lossy(&payload[2..]).into_owned();
    (u16::from_be_bytes([high, low]), reason)
}

fn drain_commands(
    connection: &mut Socket,
    deflate: &mut Option<Deflate>,
    closing: &mut bool,
    commands: &Receiver<SocketCommand>,
) -> Result<()> {
    loop {
        match commands.try_recv() {
            Ok(SocketCommand::SendText(text)) => {
                send_message(connection, deflate, text.into_bytes(), Data::Text)?;
            }
            Ok(SocketCommand::SendBytes(bytes)) => {
                send_message(connection, deflate, bytes, Data::Binary)?;
            }
            // Closing twice (a script's close racing shutdown) is a no-op,
            // not a failure worth reporting.
            Ok(SocketCommand::Close) => request_close(connection, closing),
            // The engine dropping its sender means shutdown; the close
            // handshake still runs so the server sees a clean goodbye.
            Err(TryRecvError::Disconnected) => {
                request_close(connection, closing);
                return Ok(());
            }
            Err(TryRecvError::Empty) => return Ok(()),
        }
    }
}

fn request_close(connection: &mut Socket, closing: &mut bool) {
    if !*closing {
        *closing = true;
        let normal = tungstenite::protocol::CloseFrame {
            code: tungstenite::protocol::frame::coding::CloseCode::from(NORMAL),
            reason: "bye".into(),
        };
        let _ = send(connection, Frame::close(Some(normal)));
    }
}

/// One message, compressed when the connection negotiated it.
fn send_message(
    connection: &mut Socket,
    deflate: &mut Option<Deflate>,
    bytes: Vec<u8>,
    kind: Data,
) -> Result<()> {
    let (payload, compressed) = match deflate {
        Some(deflate) => (deflate.deflate(&bytes)?, true),
        None => (bytes, false),
    };
    let mut frame = Frame::message(payload, OpCode::Data(kind), true);
    frame.header_mut().rsv1 = compressed;
    send(connection, frame)?;
    Ok(())
}

/// Every client frame is masked (RFC 6455 §5.3); the codec applies it. A
/// full socket keeps the frame queued in the codec, and the next pass after
/// the socket turns writable sends it.
#[allow(
    clippy::disallowed_methods,
    reason = "the mask must be unpredictable per RFC 6455; it never reaches simulation"
)]
fn send(connection: &mut Socket, mut frame: Frame) -> tungstenite::Result<()> {
    frame.header_mut().mask = Some(rand::random());
    pending_ok(connection.send(frame))
}

/// A write the socket could not take yet is queued, not failed.
fn pending_ok(result: tungstenite::Result<()>) -> tungstenite::Result<()> {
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
