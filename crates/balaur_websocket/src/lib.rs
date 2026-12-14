//! Websockets as a Balaur plugin: `websocket.*` for scripts, and a
//! `balaur_net::transport::Transport` for sessions.
//!
//! Connections run on background threads; events cross back over a channel
//! and enter the simulation once per tick, at [`Stage::First`], in arrival
//! order — the same model as input.
//!
//! Scripts never poll. A connection names the node that handles its events,
//! and the pump dispatches them as method calls — the same signal shape a
//! widget's `on_click` or an animation key uses.
//!
//! Nothing here blocks the frame: `websocket.connect` returns an id
//! immediately, and handlers run at [`Stage::First`] of a later tick, in
//! arrival order, never from an I/O thread.

use anyhow::{Result, anyhow};
use balaur_core::handler::{Handler, handler_of, headers_of, id_value, opt};
use balaur_core::replay::ExternalIo;
use balaur_core::wake::Commands;
use balaur_core::{DetHashMap, DetHashSet, Engine, Stage};
use balaur_script::{Effect, Module, Value};

const CLOSE: &str = "close";
const CONNECT: &str = "connect";
const IN_FLIGHT: &str = "in_flight";
const KIND: &str = "kind";
const REASON: &str = "reason";
const SEND_BYTES: &str = "send_bytes";
const SEND_JSON: &str = "send_json";
const PARSE_JSON: &str = "parse_json";
const TEXT: &str = "text";
const JSON: &str = "json";
const SEND_TEXT: &str = "send_text";
const SOCKET: &str = "socket";
const STATE: &str = "state";
const STATS: &str = "stats";
const WEBSOCKET: &str = "websocket";

pub mod connection;
#[cfg(not(target_family = "wasm"))]
mod frames;
#[cfg(not(target_family = "wasm"))]
mod hub;
#[cfg(not(target_family = "wasm"))]
pub mod listener;
pub mod transport;

/// The native backend: a dial's thread until the link opens, then the hub's
/// one thread, asleep until a socket or a queue wakes it.
#[cfg(not(target_family = "wasm"))]
mod backend {
    use crate::SocketCommand;
    pub(crate) use crate::frames::spawn_socket;

    /// Threads deliver on their own; nothing to flush per tick.
    pub(crate) fn pump() {}

    /// A connection's queue: a send wakes its thread.
    pub(crate) fn queue() -> std::io::Result<(
        balaur_core::wake::Commands<SocketCommand>,
        balaur_core::wake::Worker<SocketCommand>,
    )> {
        balaur_core::wake::worker()
    }
}

/// The browser: the WebSocket API through web-sys.
#[cfg(target_family = "wasm")]
mod browser;
mod vocabulary;

/// What `fuzz/` reaches that no caller can: the code reading a peer's bytes.
#[cfg(all(fuzzing, not(target_family = "wasm")))]
pub mod fuzzing {
    use crate::frames::{Deflate, DeflateParams, close_status, deflate_params, verify};

    /// A `Sec-WebSocket-Extensions` answer, then each payload inflated in turn
    /// on one connection's window, the way a compressed stream arrives.
    pub fn inflate(extensions: &str, payloads: &[&[u8]]) {
        let params = deflate_params(extensions, true).ok().flatten();
        let mut deflate = Deflate::new(params.unwrap_or(DeflateParams {
            client_takeover: true,
            server_takeover: true,
        }));
        for payload in payloads {
            if deflate.inflate(payload).is_err() {
                return;
            }
        }
    }

    /// Any bytes as the handshake from either end, and as a close frame.
    pub fn handshake(head: &[u8]) {
        let _ = verify(head, "dGhlIHNhbXBsZSBub25jZQ==", true);
        let _ = crate::listener::request_key(head);
        let _ = close_status(head);
    }
}

#[cfg(target_family = "wasm")]
mod backend {
    use crate::SocketCommand;
    pub(crate) use crate::browser::{pump, spawn_socket};

    /// A connection's queue, which `pump` drains each tick.
    #[allow(
        clippy::unnecessary_wraps,
        reason = "the native backend's queue can fail; one signature for both"
    )]
    pub(crate) fn queue() -> std::io::Result<(
        balaur_core::wake::Commands<SocketCommand>,
        std::sync::mpsc::Receiver<SocketCommand>,
    )> {
        Ok(balaur_core::wake::queue())
    }
}

/// How one `websocket.connect` opens its connection.
#[derive(Clone, Debug)]
pub struct SocketOptions {
    /// Offer `permessage-deflate`; the server decides whether frames are
    /// compressed. Off, frames go as they are.
    pub compression: bool,
    /// Extra headers on the upgrade request — an `Authorization`, a cookie.
    pub headers: Vec<(String, String)>,
    /// Seconds the connect and the upgrade may take together before the
    /// connection fails with an `error`.
    pub handshake_timeout: f64,
}

impl Default for SocketOptions {
    fn default() -> Self {
        Self {
            compression: true,
            headers: Vec::new(),
            handshake_timeout: WebsocketConfig::default().handshake_timeout,
        }
    }
}

/// The seconds a handshake timeout may name.
const HANDSHAKE_SECONDS: std::ops::RangeInclusive<f64> = 0.1..=600.0;

/// Project-wide defaults, the `[websocket]` table of `project.toml`:
///
/// ```toml
/// [websocket]
/// compression = true   # offer permessage-deflate on every connection
/// handshake_timeout_seconds = 10.0
/// ```
///
/// A call's own options override these.
#[derive(Clone, Debug)]
pub struct WebsocketConfig {
    pub compression: bool,
    pub handshake_timeout: f64,
}

impl Default for WebsocketConfig {
    fn default() -> Self {
        Self {
            compression: true,
            handshake_timeout: 10.0,
        }
    }
}

impl WebsocketConfig {
    /// `[websocket]` as this run resolves it, or the defaults. Read through
    /// the settings registry, which a shipped pack also answers from.
    #[must_use]
    pub fn from_settings(eng: &Engine) -> Self {
        let fallback = Self::default();
        Self {
            compression: balaur_core::settings::get(eng, "websocket/compression")
                .as_ref()
                .and_then(toml::Value::as_bool)
                .unwrap_or(fallback.compression),
            handshake_timeout: balaur_core::settings::get(
                eng,
                "websocket/handshake_timeout_seconds",
            )
            .as_ref()
            .and_then(toml::Value::as_float)
            .unwrap_or(fallback.handshake_timeout),
        }
    }
}

/// What the engine thread asks a connection's worker thread to do.
pub(crate) enum SocketCommand {
    SendText(String),
    SendBytes(Vec<u8>),
    Close,
    /// The handshake passed its deadline and the engine reported so: stop
    /// without another word.
    #[cfg(not(target_family = "wasm"))]
    Abandon,
}

/// When the main loop gives up on a handshake. The worker never times its
/// own waits: the loop wakes at the deadline, and its check decides.
#[cfg(not(target_family = "wasm"))]
#[derive(Clone, Copy, Debug)]
pub(crate) struct Deadline {
    at: balaur_core::time::Instant,
    seconds: f64,
}

#[cfg(not(target_family = "wasm"))]
impl Deadline {
    /// `seconds` from now, with the loop woken then to look.
    #[allow(
        clippy::disallowed_methods,
        reason = "a handshake's deadline; what it decides reaches the simulation as a recorded arrival"
    )]
    pub(crate) fn after(seconds: f64) -> Self {
        let at = balaur_core::time::Instant::now() + std::time::Duration::from_secs_f64(seconds);
        balaur_core::wake::at(at);
        Self { at, seconds }
    }

    #[allow(
        clippy::disallowed_methods,
        reason = "a handshake's deadline; what it decides reaches the simulation as a recorded arrival"
    )]
    pub(crate) fn passed(&self) -> bool {
        balaur_core::time::Instant::now() >= self.at
    }

    pub(crate) fn missed(&self) -> String {
        format!("the handshake took longer than {} seconds", self.seconds)
    }
}

/// One connection event crossing from a worker thread back to the frame loop.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) enum SocketEvent {
    Open {
        socket: u64,
    },
    Message {
        socket: u64,
        text: String,
    },
    /// A binary frame. Its own variant rather than a payload enum inside
    /// `Message`, so the two never have to be told apart by inspection.
    Binary {
        socket: u64,
        bytes: Vec<u8>,
    },
    /// `code` is the close frame's status (RFC 6455 §7.4): 1000 for a
    /// normal close, 1005 when the frame named none, 1006 when there was no
    /// frame at all.
    Closed {
        socket: u64,
        code: u16,
        reason: String,
    },
    /// `status` is the HTTP answer that refused the upgrade, where the
    /// platform can see it, and `retry_after` the seconds its `Retry-After`
    /// named.
    Failed {
        socket: u64,
        reason: String,
        status: Option<u16>,
        retry_after: Option<u32>,
        /// One of [`balaur_core::handler::cause`].
        cause: String,
    },
}

impl SocketEvent {
    const fn socket(&self) -> u64 {
        match self {
            Self::Open { socket }
            | Self::Message { socket, .. }
            | Self::Binary { socket, .. }
            | Self::Closed { socket, .. }
            | Self::Failed { socket, .. } => *socket,
        }
    }
}

/// Handle tables and the channel every worker thread reports into.
#[derive(Default)]
pub struct WebsocketState {
    /// The worker channel, this tick's arrivals, and the rule that a replay
    /// never reaches the network — all three live in here.
    io: ExternalIo<SocketEvent>,
    sockets: DetHashMap<u64, Commands<SocketCommand>>,
    handlers: DetHashMap<u64, Handler>,
    /// Sockets whose text frames are handed over parsed, as `json`.
    parse_json: DetHashSet<u64>,
    /// Where each connection is, from the events a replay reproduces rather
    /// than from the worker channels a replay never opens.
    status: DetHashMap<u64, &'static str>,
    /// Each socket `connect` asked for whose `open` or `error` has not been
    /// delivered.
    in_flight: DetHashSet<u64>,
    /// When each handshake a worker runs fails. A replay starts no worker and
    /// holds none: the failure it records arrives like any other event.
    #[cfg(not(target_family = "wasm"))]
    deadlines: DetHashMap<u64, Deadline>,
    /// What the held-off network ended, delivered at the next pump.
    offline_now: Vec<SocketEvent>,
    /// Sockets the held-off network ended whose worker may still report.
    dropped: DetHashSet<u64>,
    /// [`balaur_core::network::cuts`] as the last pump saw it.
    seen_cuts: u64,
}

/// What a socket the held-off network ended answers: `error` while it was
/// still dialing, else `closed` as a link with no close frame (1006).
fn held_off(socket: u64, dialing: bool) -> SocketEvent {
    if dialing {
        SocketEvent::Failed {
            socket,
            reason: balaur_core::network::held_off_reason(),
            status: None,
            retry_after: None,
            cause: balaur_core::handler::cause::OFFLINE.into(),
        }
    } else {
        SocketEvent::Closed {
            socket,
            code: 1006,
            reason: balaur_core::network::held_off_reason(),
        }
    }
}

impl WebsocketState {
    /// End every socket when the network has been held off since the last
    /// pump: each worker stops, and each script hears its socket go.
    fn drop_if_cut(&mut self, eng: &Engine) {
        let cuts = balaur_core::network::cuts(eng);
        if cuts == self.seen_cuts {
            return;
        }
        self.seen_cuts = cuts;
        let sockets: Vec<u64> = self.status.keys().copied().collect();
        for socket in sockets {
            if let Some(commands) = self.sockets.shift_remove(&socket) {
                #[cfg(not(target_family = "wasm"))]
                let _ = commands.send(SocketCommand::Abandon);
                #[cfg(target_family = "wasm")]
                let _ = commands.send(SocketCommand::Close);
            }
            #[cfg(not(target_family = "wasm"))]
            self.deadlines.shift_remove(&socket);
            let dialing = self.in_flight.contains(&socket);
            self.dropped.insert(socket);
            self.offline_now.push(held_off(socket, dialing));
        }
    }

    /// Open a connection under `id` (an [`Engine::next_token`] value); the
    /// handshake happens off-thread, and every event — `open` first, `closed`
    /// or `error` last — reaches `handler` on a later tick.
    pub fn connect(
        &mut self,
        eng: &Engine,
        id: u64,
        url: &str,
        options: SocketOptions,
        handler: Option<Handler>,
    ) {
        if let Some(handler) = handler {
            self.handlers.insert(id, handler);
        }
        self.status.insert(id, state::CONNECTING);
        self.in_flight.insert(id);
        if balaur_core::network::is_held_off(eng) {
            self.offline_now.push(held_off(id, true));
            return;
        }
        if balaur_core::replay::wants_events(eng) {
            balaur_core::replay::event(
                eng,
                balaur_core::replay::WEBSOCKET_CONNECT,
                format!("connect {url}"),
                Some(serde_json::json!({ "id": id, "url": url })),
            );
        }
        let mut queued = None;
        #[cfg(not(target_family = "wasm"))]
        let seconds = options.handshake_timeout;
        self.io.start(eng, |report| match backend::queue() {
            Ok((commands, worker)) => {
                let trace = balaur_core::traffic::of(eng).socket(url);
                backend::spawn_socket(id, url.to_string(), options, worker, report, trace);
                queued = Some(commands);
            }
            Err(err) => balaur_core::replay::report(
                report,
                SocketEvent::Failed {
                    socket: id,
                    reason: format!("no worker for the connection: {err}"),
                    status: None,
                    retry_after: None,
                    cause: balaur_core::handler::cause::OTHER.into(),
                },
            ),
        });
        if let Some(commands) = queued {
            self.sockets.insert(id, commands);
            #[cfg(not(target_family = "wasm"))]
            self.deadlines.insert(id, Deadline::after(seconds));
        }
    }

    /// Fail each handshake past its deadline: its worker is told to stop, and
    /// the `error` goes down the workers' channel so a recording holds it.
    /// It arrives next tick, after any `open` the worker already sent.
    #[cfg(not(target_family = "wasm"))]
    fn give_up_late(&mut self, eng: &Engine) {
        let late: Vec<u64> = self
            .deadlines
            .iter()
            .filter(|(_, deadline)| deadline.passed())
            .map(|(socket, _)| *socket)
            .collect();
        for socket in late {
            let Some(deadline) = self.deadlines.shift_remove(&socket) else {
                continue;
            };
            if let Some(commands) = self.sockets.shift_remove(&socket) {
                let _ = commands.send(SocketCommand::Abandon);
            }
            self.io.start(eng, |report| {
                balaur_core::replay::report(
                    report,
                    SocketEvent::Failed {
                        socket,
                        reason: deadline.missed(),
                        status: None,
                        retry_after: None,
                        cause: balaur_core::handler::cause::CONNECT_TIMEOUT.into(),
                    },
                );
            });
        }
    }

    /// Queue a text frame. False when the connection is gone — a script
    /// racing a close should not take the frame down.
    pub fn send_text(&mut self, socket: u64, text: &str) -> bool {
        self.send_command(socket, SocketCommand::SendText(text.into()))
    }

    /// Queue a binary frame, on the same terms as [`Self::send_text`].
    pub fn send_bytes(&mut self, socket: u64, bytes: Vec<u8>) -> bool {
        self.send_command(socket, SocketCommand::SendBytes(bytes))
    }

    fn send_command(&mut self, socket: u64, command: SocketCommand) -> bool {
        self.sockets
            .get(&socket)
            .is_some_and(|commands| commands.send(command))
    }

    /// Ask the connection to close. The `closed` event still arrives through
    /// the snapshot once the handshake finishes.
    pub fn close(&mut self, socket: u64) -> bool {
        if let Some(status) = self.status.get_mut(&socket) {
            *status = state::CLOSING;
        }
        self.sockets
            .get(&socket)
            .is_some_and(|commands| commands.send(SocketCommand::Close))
    }

    /// Where the connection is: one of [`state`]'s words, `closed` for an id
    /// that names nothing.
    #[must_use]
    pub fn state(&self, socket: u64) -> &'static str {
        self.status.get(&socket).copied().unwrap_or(state::CLOSED)
    }

    /// How many sockets still have their first answer, `open` or `error`, to
    /// deliver.
    #[must_use]
    pub fn in_flight(&self) -> usize {
        self.in_flight.len()
    }
}

/// This tick's events, as the neutral values the handlers received: filled
/// at [`Stage::First`] only once Rust code that watches traffic, a test, has
/// inserted it.
#[derive(Default)]
pub struct WebsocketSnapshot {
    pub events: Vec<Value>,
}

/// Drain the worker threads' reports, then dispatch each to its handler — in arrival order throughout. Arrival
/// order is an input to the simulation, like a key press: not reproducible
/// across runs, but stable for everyone this tick.
///
/// Dispatch happens after the borrows are released, so a handler may itself
/// connect, send or close.
fn pump_websocket_system(eng: &Engine, _: f32) {
    // Backends with no delivery threads (the browser) flush their queues
    // here; the native one is a no-op.
    backend::pump();
    let mut dispatches: Vec<(Handler, Value)> = Vec::new();
    // The connection's id, woken once it opens or fails, for a script that
    // awaits `connect` rather than handling `open`.
    let mut settled: Vec<(u64, Value)> = Vec::new();
    {
        let state = eng.resource::<WebsocketState>();
        let watched = eng.try_resource::<WebsocketSnapshot>();
        let mut watched = watched.as_ref().map(|held| held.borrow_mut());
        if let Some(held) = watched.as_mut() {
            held.events.clear();
        }
        let mut state = state.borrow_mut();
        state.drop_if_cut(eng);
        let mut arrived = state.io.drain(balaur_core::replay::is_recording(eng));
        arrived.retain(|event| {
            let socket = event.socket();
            if !state.dropped.contains(&socket) {
                return true;
            }
            if matches!(
                event,
                SocketEvent::Closed { .. } | SocketEvent::Failed { .. }
            ) {
                state.dropped.shift_remove(&socket);
            }
            false
        });
        arrived.append(&mut state.offline_now);
        for event in arrived {
            // shift_remove: keeps the remaining entries in insertion order,
            // so iteration stays deterministic.
            let handler = match &event {
                SocketEvent::Closed { socket, .. } | SocketEvent::Failed { socket, .. } => {
                    #[cfg(not(target_family = "wasm"))]
                    state.deadlines.shift_remove(socket);
                    state.sockets.shift_remove(socket);
                    state.status.shift_remove(socket);
                    state.in_flight.shift_remove(socket);
                    state.handlers.shift_remove(socket)
                }
                SocketEvent::Open { socket } => {
                    #[cfg(not(target_family = "wasm"))]
                    state.deadlines.shift_remove(socket);
                    state.in_flight.shift_remove(socket);
                    // A socket closed while it dialed is still on its way out.
                    if let Some(status) = state
                        .status
                        .get_mut(socket)
                        .filter(|status| **status != self::state::CLOSING)
                    {
                        *status = self::state::OPEN;
                    }
                    state.handlers.get(socket).cloned()
                }
                SocketEvent::Message { socket, .. } | SocketEvent::Binary { socket, .. } => {
                    state.handlers.get(socket).cloned()
                }
            };
            let opened = match &event {
                SocketEvent::Open { socket } | SocketEvent::Failed { socket, .. } => Some(*socket),
                _ => None,
            };
            let parse = match &event {
                SocketEvent::Message { socket, .. } => state.parse_json.contains(socket),
                SocketEvent::Closed { socket, .. } | SocketEvent::Failed { socket, .. } => {
                    state.parse_json.shift_remove(socket);
                    false
                }
                _ => false,
            };
            let value = if parse {
                with_json(event_value(event))
            } else {
                event_value(event)
            };
            if let Some(held) = watched.as_mut() {
                // copy: a watcher keeps what each handler is handed.
                held.events.push(value.clone());
            }
            if let Some(socket) = opened {
                settled.push((socket, value.clone()));
            }
            if let Some(handler) = handler {
                dispatches.push((handler, value));
            }
        }
        #[cfg(not(target_family = "wasm"))]
        state.give_up_late(eng);
    }
    if let Some(host) = eng.script_host() {
        for (handler, value) in dispatches {
            host.call_on(handler.node, &handler.method, std::slice::from_ref(&value));
        }
        for (socket, value) in settled {
            host.wake(socket, value);
        }
    }
}

/// A frame a script sends, for a recording to hold a replay's against.
fn sent(eng: &Engine, socket: i64, frame: &[u8]) {
    if !balaur_core::replay::wants_events(eng) {
        return;
    }
    let body = balaur_core::replay::body_print(frame);
    balaur_core::replay::event(
        eng,
        balaur_core::replay::WEBSOCKET_SEND,
        format!("send {socket}"),
        Some(serde_json::json!({ "id": socket, crate::vocabulary::keys::BODY: body })),
    );
}

/// The `kind` each event map carries, and the `EVENT_*` constants of it.
pub mod kind {
    pub const OPEN: &str = "open";
    pub const MESSAGE: &str = "message";
    pub const BINARY: &str = "binary";
    pub const CLOSED: &str = "closed";
    pub const ERROR: &str = balaur_core::handler::ERROR;
    pub const ALL: &[&str] = &[OPEN, MESSAGE, BINARY, CLOSED, ERROR];
}

/// Where a connection is, as `websocket.state` answers.
pub mod state {
    pub const CONNECTING: &str = "connecting";
    pub const OPEN: &str = "open";
    pub const CLOSING: &str = "closing";
    pub const CLOSED: &str = "closed";
    pub const ALL: &[&str] = &[CONNECTING, OPEN, CLOSING, CLOSED];
}

/// A message with its text parsed, under `json` in place of `text`: nil for a
/// frame that is not JSON.
fn with_json(message: Value) -> Value {
    let Value::Map(pairs) = message else {
        return message;
    };
    Value::Map(
        pairs
            .into_iter()
            .map(|(key, value)| match value {
                Value::Str(text) if key == TEXT => (
                    JSON.into(),
                    serde_json::from_str(&text)
                        .ok()
                        .and_then(|parsed| balaur_core::file_api::from_json(&parsed).ok())
                        .unwrap_or(Value::Nil),
                ),
                other => (key, other),
            })
            .collect(),
    )
}

fn event_value(event: SocketEvent) -> Value {
    let pairs = match event {
        SocketEvent::Open { socket } => vec![
            (SOCKET.into(), id_value(socket)),
            (KIND.into(), Value::Str(kind::OPEN.into())),
        ],
        SocketEvent::Message { socket, text } => vec![
            (SOCKET.into(), id_value(socket)),
            (KIND.into(), Value::Str(kind::MESSAGE.into())),
            (TEXT.into(), Value::Str(text)),
        ],
        SocketEvent::Binary { socket, bytes } => vec![
            (SOCKET.into(), id_value(socket)),
            (KIND.into(), Value::Str(kind::BINARY.into())),
            ("bytes".into(), Value::Bytes(bytes)),
        ],
        SocketEvent::Closed {
            socket,
            code,
            reason,
        } => vec![
            (SOCKET.into(), id_value(socket)),
            (KIND.into(), Value::Str(kind::CLOSED.into())),
            ("code".into(), Value::Int(i64::from(code))),
            (REASON.into(), Value::Str(reason)),
        ],
        SocketEvent::Failed {
            socket,
            reason,
            status,
            retry_after,
            cause,
        } => {
            let mut pairs = vec![
                (SOCKET.into(), id_value(socket)),
                (KIND.into(), Value::Str(kind::ERROR.into())),
                (REASON.into(), Value::Str(reason)),
                (balaur_core::handler::CAUSE.into(), Value::Str(cause)),
            ];
            if let Some(status) = status {
                pairs.push(("status".into(), Value::Int(i64::from(status))));
            }
            if let Some(seconds) = retry_after {
                pairs.push(("retry_after".into(), Value::Int(i64::from(seconds))));
            }
            pairs
        }
    };
    Value::Map(pairs)
}

#[derive(Default)]
pub struct WebSocketPlugin;

impl balaur_plugin::Plugin for WebSocketPlugin {
    fn name(&self) -> &'static str {
        WEBSOCKET
    }

    fn declare(&mut self, reg: &mut balaur_plugin::Registry<'_>) -> Result<()> {
        reg.insert_resource(WebsocketState::default());
        reg.add_system(Stage::First, pump_websocket_system);
        reg.add_replay_source(WEBSOCKET, capture, restore);
        balaur_core::settings::define_group(
            reg.engine(),
            WEBSOCKET,
            balaur_core::settings::Scope::Project,
            &balaur_core::ComponentDef::parse_schema(
                "settings.websocket",
                &format!(
                    r#"
compression = {{ type = "bool", default = true, help = "Offer permessage-deflate on every connection; the server decides whether frames are compressed." }}
handshake_timeout_seconds = {{ type = "float", default = {timeout:?}, min = {low:?}, max = {high:?}, help = "Seconds a connection's connect and upgrade may take before it fails with an error, when the call names none." }}
"#,
                    timeout = WebsocketConfig::default().handshake_timeout,
                    low = HANDSHAKE_SECONDS.start(),
                    high = HANDSHAKE_SECONDS.end(),
                ),
            ),
        );
        let mut m = reg.script_module(WEBSOCKET)?;
        install_websocket_api(&mut m);
        Ok(())
    }
}

/// This tick's arrivals, raw. The pump has already stashed them.
fn capture(eng: &Engine) -> serde_json::Value {
    eng.resource::<WebsocketState>().borrow().io.capture()
}

/// Push recorded arrivals back down the same channel the worker threads use,
/// so the pump dispatches them exactly as it did when they were real.
fn restore(eng: &Engine, value: &serde_json::Value) {
    eng.resource::<WebsocketState>().borrow().io.restore(value);
}

/// A connection's options: `compression`, `headers` and
/// `handshake_timeout_seconds`, over the project's `[websocket]` defaults.
fn socket_options_of(opts: Option<&Value>, config: &WebsocketConfig) -> Result<SocketOptions> {
    let compression = match opt(opts, "compression") {
        Some(Value::Bool(on)) => *on,
        Some(other) => {
            return Err(anyhow!(
                "compression should be true or false, got {other:?}"
            ));
        }
        None => config.compression,
    };
    let handshake_timeout = match opt(opts, "handshake_timeout_seconds") {
        Some(Value::Num(n)) => *n,
        #[allow(clippy::cast_precision_loss, reason = "a timeout in seconds")]
        Some(Value::Int(n)) => *n as f64,
        Some(other) => {
            return Err(anyhow!(
                "handshake_timeout_seconds should be a number of seconds, got {other:?}"
            ));
        }
        None => config.handshake_timeout,
    };
    if !HANDSHAKE_SECONDS.contains(&handshake_timeout) {
        return Err(anyhow!(
            "handshake_timeout_seconds should be between {} and {}, got {handshake_timeout}",
            HANDSHAKE_SECONDS.start(),
            HANDSHAKE_SECONDS.end()
        ));
    }
    Ok(SocketOptions {
        compression,
        headers: headers_of(opts)?,
        handshake_timeout,
    })
}

/// `websocket.*`. Text and binary frames both cross as themselves: a text
/// frame arrives as `Value::Str`, a binary one as `Value::Bytes`.
/// `websocket::stats`: the sockets as the run's traffic ledger holds them.
fn install_stats(m: &mut Module<Engine>) {
    m.records(&[
        (
            "FrameStats",
            "{ ms: float, direction: string, kind: string, bytes: int, size: int, text: string? }",
            "One frame: when it went `sent` or `received`, its `kind` (`text`, `binary`, `ping`, `pong` or `close`), its `bytes` on the wire, its message's `size` uncompressed, and a text frame's first 80 characters.",
        ),
        (
            "SocketStats",
            "{ host: string, path: string, start_ms: float, open_ms: float?, end_ms: float?, outcome: string, cause: string?, handshake_bytes_sent: int, handshake_bytes_received: int, frames_sent: int, frames_received: int, bytes_sent: int, bytes_received: int, frames: [FrameStats] }",
            "One socket the run opened: when it was asked for, opened and ended in milliseconds from the run's start, its `outcome` (`pending`, `open`, `closed`, `error` with a `cause`, or `cancelled`), its bytes each way before TLS, and its frames.",
        ),
    ]);
    m.describe(&[
        (STATS, &[], "() -> [SocketStats]", "Every socket the run opened, in order: the rows `--timings-json` writes as `net.sockets`. Wall time, so never a simulation input."),
    ]);
    m.function(STATS, |eng: &Engine, ()| {
        balaur_core::file_api::from_json(&balaur_core::traffic::of(eng).sockets_json())
    })
    .effect(Effect::Reads);
}

fn install_websocket_api(m: &mut Module<Engine>) {
    m.module_doc(
        "A long-lived socket for text or binary frames. Events reach the node's `on_websocket_event` (or `on_event`) as a map with `socket` and `kind`: `open`, `message`, `binary`, `closed` or `error`, each an `EVENT_*` constant. An `error` carries its `reason`, its `cause` (a `CAUSE_*` constant: `offline`, `dns`, `refused`, `connect_timeout`, `timeout`, `tls`, `reset` or `other`), and the HTTP `status` when a server refused the upgrade, with `retry_after`, the seconds its `Retry-After` named (a 503 from a server starting).",
    );
    balaur_core::handler::install_event_kinds(m, kind::ALL);
    balaur_core::handler::install_causes(m);
    install_stats(m);
    m.records(&[
        (
            "Header",
            "{ name: string, value: string }",
            "One header of the upgrade request. A name may repeat.",
        ),
        (
            "ConnectOptions",
            "{ on_event: string?, compression: bool?, headers: [Header]?, handshake_timeout_seconds: float?, parse_json: bool? }",
            "How `connect` opens a socket: the method that hears its events, whether frames are compressed, the upgrade request's `headers`, the seconds the connect and upgrade may take before an `error` (`[websocket] handshake_timeout_seconds` when left out), and whether each `message` hands its text over parsed, as `json` in place of `text`, nil for a frame that is not JSON.",
        ),
    ]);
    m.describe(&[
        (CONNECT, &[], "(node: node?, url: string, opts: ConnectOptions?) -> int", "Open a connection and return the id `send_text`, `send_bytes` and `close` take, which `task.wait` resumes on with the `open` or `error` event; options are `on_event`, `compression`, `headers`, `handshake_timeout_seconds` and `parse_json`. With no node, only a `task.wait` hears it."),
        (SEND_TEXT, &[], "(socket: int, text: string) -> bool", "Queue a text frame on the connection; false when it is already gone."),
        (SEND_BYTES, &[], "(socket: int, data: bytes) -> bool", "Queue a binary frame on the connection; false when it is already gone."),
        (SEND_JSON, &[], "(socket: int, value: any) -> bool", "Queue a value as a text frame of JSON; false when the connection is already gone. A value with no JSON form is an error."),
        (CLOSE, &[], "(socket: int) -> bool", "Ask the connection to close, which still delivers a `closed` event with its `code`; false when it was already gone."),
        (STATE, &[], "(socket: int) -> string", "Where the connection is: `connecting`, `open`, `closing` or `closed`, each a `STATE_*` constant."),
        (IN_FLIGHT, &[], "() -> int", "How many sockets `connect` asked for still have their `open` or `error` to deliver; 0 means every one has woken its waiter, so a test's end waits with `while websocket::in_flight() > 0 { await task::frames(1); }`."),
    ]);
    for word in state::ALL {
        m.constant(
            &format!("STATE_{}", word.to_uppercase()),
            Value::Str((*word).to_string()),
        );
    }
    m.function(
        CONNECT,
        |eng: &Engine, (node, url, opts): (Value, &str, Option<Value>)| {
            let handler = handler_of(&node, opts.as_ref(), "on_event", "on_websocket_event")?;
            let options = socket_options_of(opts.as_ref(), &WebsocketConfig::from_settings(eng))?;
            let id = eng.next_token();
            let state = eng.resource::<WebsocketState>();
            let mut state = state.borrow_mut();
            if matches!(opt(opts.as_ref(), PARSE_JSON), Some(Value::Bool(true))) {
                state.parse_json.insert(id);
            }
            state.connect(eng, id, url, options, handler);
            Ok(id_value(id))
        },
    )
    .effect(Effect::External);
    m.function(SEND_TEXT, |eng: &Engine, (socket, text): (i64, &str)| {
        sent(eng, socket, text.as_bytes());
        let state = eng.resource::<WebsocketState>();
        let sent = u64::try_from(socket).is_ok_and(|id| state.borrow_mut().send_text(id, text));
        Ok(sent)
    })
    .effect(Effect::External);
    m.function(SEND_BYTES, |eng: &Engine, (socket, data): (i64, Value)| {
        let data = balaur_core::handler::bytes_of(&data)?;
        sent(eng, socket, &data);
        let state = eng.resource::<WebsocketState>();
        let sent = u64::try_from(socket).is_ok_and(|id| state.borrow_mut().send_bytes(id, data));
        Ok(sent)
    })
    .effect(Effect::External);
    m.function(SEND_JSON, |eng: &Engine, (socket, value): (i64, Value)| {
        let text = serde_json::to_string(&balaur_core::file_api::to_json(&value)?)?;
        sent(eng, socket, text.as_bytes());
        let state = eng.resource::<WebsocketState>();
        let sent = u64::try_from(socket).is_ok_and(|id| state.borrow_mut().send_text(id, &text));
        Ok(sent)
    })
    .effect(Effect::External);
    m.function(CLOSE, |eng: &Engine, socket: i64| {
        let state = eng.resource::<WebsocketState>();
        let closed = u64::try_from(socket).is_ok_and(|id| state.borrow_mut().close(id));
        Ok(Value::Bool(closed))
    })
    .effect(Effect::External);
    m.function(IN_FLIGHT, |eng: &Engine, ()| {
        let count = eng.resource::<WebsocketState>().borrow().in_flight();
        Ok(Value::Int(i64::try_from(count).unwrap_or(i64::MAX)))
    })
    .effect(Effect::Reads);
    m.function(STATE, |eng: &Engine, socket: i64| {
        let state = eng.resource::<WebsocketState>();
        let word = u64::try_from(socket).map_or(state::CLOSED, |id| state.borrow().state(id));
        Ok(Value::Str(word.to_string()))
    })
    .effect(Effect::Reads);
}
