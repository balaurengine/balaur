//! HTTP as a Balaur plugin: `http.*` for scripts.
//!
//! Requests run on background threads; completions cross back over a channel
//! and enter the simulation once per tick, at [`Stage::First`], in arrival
//! order — the same model as input.
//!
//! Scripts never poll. A request answers an id the script suspends on until
//! the pump wakes it: `let r = await task::wait(http::request(url));`. What
//! lands or leaves on the way is the `http_progress` event.
//!
//! Nothing here blocks the frame: `http.request` returns an id immediately,
//! and resumptions run at [`Stage::First`] of a later tick, in arrival order,
//! never from an I/O thread.

use anyhow::{Result, anyhow};
use balaur_core::handler::{bytes_of, headers_of, id_value, opt};
use balaur_core::replay::ExternalIo;
use balaur_core::{DetHashMap, Engine, Stage};
use balaur_script::{Effect, Module, Value};

const BODY: &str = "body";
const BODY_BYTES: &str = "body_bytes";
const JSON: &str = "json";
const PARSE_JSON: &str = "parse_json";
const CONTENT_TYPE: &str = "content-type";
const JSON_TYPE: &str = "application/json";
const CANCEL: &str = "cancel";
const HTTP: &str = "http";
const IN_FLIGHT: &str = "in_flight";
const KIND: &str = "kind";
const REQUEST: &str = "request";
const STATS: &str = "stats";
const TOTAL: &str = "total";

#[cfg(not(target_family = "wasm"))]
mod request;

/// The native backend: a pool of worker threads over one agent.
#[cfg(not(target_family = "wasm"))]
mod backend {
    pub(crate) use crate::request::Pool;

    /// Threads deliver on their own; nothing to flush per tick.
    pub(crate) fn pump() {}
}

/// The browser: the Fetch API through web-sys.
#[cfg(target_family = "wasm")]
mod browser;

#[cfg(target_family = "wasm")]
mod backend {
    pub(crate) use crate::browser::pump;

    /// The browser limits a page's connections itself, so every request is
    /// handed to fetch at once.
    pub(crate) struct Pool;

    impl Pool {
        pub(crate) const fn new() -> Self {
            Self
        }

        #[allow(
            clippy::unused_self,
            reason = "the native pool's signature, which queues"
        )]
        pub(crate) fn submit(
            &self,
            call: crate::HttpCall,
            events: std::sync::mpsc::Sender<crate::HttpEvent>,
            cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
            _parallel: usize,
            trace: balaur_core::traffic::Request,
        ) {
            crate::browser::spawn_request(call, events, cancel, trace);
        }
    }
}

/// One `http.request`, on its way to a worker thread.
pub struct HttpCall {
    pub id: u64,
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    /// What goes out after the headers.
    pub body: Option<Body>,
    /// Seconds for the whole request; `None` takes the project default.
    pub timeout: Option<f64>,
    /// Write a 2xx body here instead of handing it back, streamed as it
    /// arrives with a progress event per chunk. Absolute: the script API
    /// resolves it under the user directory.
    pub save_to: Option<std::path::PathBuf>,
}

/// A request's body: a script's `body` text, or its `body_bytes` as they are.
/// Text stays text where the transport tells the two apart: a browser's fetch
/// labels a string `text/plain` when the call names no content type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Body {
    Text(String),
    Bytes(Vec<u8>),
}

impl Body {
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        match self {
            Self::Text(text) => text.as_bytes(),
            Self::Bytes(bytes) => bytes,
        }
    }
}

/// Project-wide defaults, the `[http]` table of `project.toml`:
///
/// ```toml
/// [http]
/// timeout_seconds = 10.0   # when a request names none
/// max_parallel = 6         # requests running at once; the rest queue
/// ```
///
/// A call's own options override the timeout.
#[derive(Clone, Debug)]
pub struct HttpConfig {
    pub timeout: f64,
    /// Six: what a browser opens to one host.
    pub max_parallel: usize,
}

impl Default for HttpConfig {
    fn default() -> Self {
        Self {
            timeout: 10.0,
            max_parallel: 6,
        }
    }
}

/// The seconds a request may take, as a call or the project names them.
const TIMEOUT_SECONDS: std::ops::RangeInclusive<f64> = 0.1..=600.0;
/// How many requests may run at once.
const MAX_PARALLEL: std::ops::RangeInclusive<i64> = 1..=64;

impl HttpConfig {
    /// `[http]` as this run resolves it, or the defaults.
    ///
    /// Read through the settings registry rather than `project.toml` in the
    /// project files: a pack carries its manifest beside the assets, not among
    /// them, so a shipped game read that way took every default.
    #[must_use]
    pub fn from_settings(eng: &Engine) -> Self {
        let fallback = Self::default();
        Self {
            timeout: balaur_core::settings::get(eng, "http/timeout_seconds")
                .as_ref()
                .and_then(balaur_core::components::as_f64)
                .unwrap_or(fallback.timeout),
            max_parallel: balaur_core::settings::get(eng, "http/max_parallel")
                .as_ref()
                .and_then(balaur_plugin::toml::Value::as_integer)
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or(fallback.max_parallel),
        }
    }
}

/// A finished request crossing from a worker thread back to the frame loop.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) enum HttpEvent {
    Response {
        request: u64,
        status: u16,
        headers: Vec<(String, String)>,
        body: String,
        /// Where the body went when the call asked for a file.
        saved: Option<String>,
    },
    /// Part of a body written to its file; `total` when the server said.
    Progress {
        request: u64,
        received: u64,
        total: Option<u64>,
    },
    /// Part of a long request body gone out.
    Sent { request: u64, sent: u64, total: u64 },
    Error {
        request: u64,
        message: String,
        /// One of [`balaur_core::handler::cause`].
        cause: String,
    },
}

impl HttpEvent {
    pub(crate) const fn request(&self) -> u64 {
        match self {
            Self::Response { request, .. }
            | Self::Progress { request, .. }
            | Self::Sent { request, .. }
            | Self::Error { request, .. } => *request,
        }
    }
}

/// The request table and the channel every worker thread reports into.
#[derive(Default)]
pub struct HttpState {
    /// The worker channel, this tick's arrivals, and the rule that a replay
    /// never reaches the network — all three live in here.
    io: ExternalIo<HttpEvent>,
    /// Each request still in flight, with the flag that stops its worker.
    in_flight: DetHashMap<u64, Running>,
    /// Cancelled requests whose late reply is still to be dropped.
    cancelled: balaur_core::collections::DetHashSet<u64>,
    /// Cancelled since the last pump, whose waiters wake there.
    cancelled_now: Vec<u64>,
    /// Where each request in flight that asked for a file saves it.
    saving: DetHashMap<u64, std::path::PathBuf>,
    /// The files this tick's replies saved, by request, read as each reply
    /// was taken: what a recording keeps beside them.
    saved_now: Vec<(u64, Vec<u8>)>,
    /// The workers, started with the first request.
    pool: Option<backend::Pool>,
    /// Requests the held-off network ended, whose waiters wake at the next
    /// pump with an `offline` error.
    offline_now: Vec<u64>,
    /// [`balaur_core::network::cuts`] as the last pump saw it.
    seen_cuts: u64,
    /// Requests whose reply hands its body over parsed, as `json`.
    parse_json: balaur_core::collections::DetHashSet<u64>,
}

/// A request in flight: the flag that stops its worker, and its row in the
/// run's traffic ledger once it reached the network.
struct Running {
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    trace: Option<balaur_core::traffic::Request>,
}

impl Running {
    /// Stop the worker, and close the row as `outcome` with its `cause`.
    fn stop(self, outcome: &'static str, cause: Option<&str>) {
        self.cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(trace) = self.trace {
            trace.finished(None, (0, 0), outcome, cause);
        }
    }
}

impl HttpState {
    /// Start a request under `id` — an [`Engine::next_token`] value, so
    /// awaiting it can never collide with another subsystem's ids. The
    /// response (or error) wakes `id` on a later tick, and enters that tick's
    /// [`HttpSnapshot`] when one is inserted.
    pub fn request(&mut self, eng: &Engine, id: u64, mut call: HttpCall) {
        call.id = id;
        // The outbound side, which no source records: a reply is captured
        // with the id it answers, and nothing else says the request went out.
        if balaur_core::replay::wants_events(eng) {
            let body = call.body.as_ref().map(|body| match body {
                Body::Text(text) => balaur_core::replay::body_print(text.as_bytes()),
                Body::Bytes(bytes) => balaur_core::replay::body_print(bytes),
            });
            balaur_core::replay::event(
                eng,
                balaur_core::replay::HTTP_REQUEST,
                format!("{} {}", call.method, call.url),
                Some(
                    serde_json::json!({ "id": id, "method": call.method, "url": call.url, "body": body }),
                ),
            );
        }
        if balaur_core::network::is_held_off(eng) {
            self.offline_now.push(id);
            return;
        }
        let cancel = std::sync::Arc::<std::sync::atomic::AtomicBool>::default();
        if let Some(path) = &call.save_to {
            self.saving.insert(id, path.clone());
        }
        let parallel = HttpConfig::from_settings(eng).max_parallel;
        let pool = &mut self.pool;
        let mut trace = None;
        let stop = cancel.clone();
        self.io.start(eng, |report| {
            let filed = balaur_core::traffic::of(eng).request(&call.method, &call.url);
            trace = Some(filed.clone());
            pool.get_or_insert_with(backend::Pool::new).submit(
                call,
                report.clone(),
                stop,
                parallel,
                filed,
            );
        });
        self.in_flight.insert(id, Running { cancel, trace });
    }

    /// Stop waiting on a request: its reply is never delivered, a download
    /// stops writing, and whatever awaits it wakes with `cancelled` at the next
    /// pump.
    /// False when it had already finished.
    pub fn cancel(&mut self, request: u64) -> bool {
        let Some(running) = self.in_flight.shift_remove(&request) else {
            return false;
        };
        running.stop(balaur_core::traffic::outcome::CANCELLED, None);
        self.cancelled.insert(request);
        self.cancelled_now.push(request);
        true
    }

    /// The requests whose answer is still to be delivered: queued, running,
    /// or cancelled with its `cancelled` answer not yet woken.
    #[must_use]
    pub fn in_flight(&self) -> usize {
        self.in_flight.len() + self.cancelled_now.len() + self.offline_now.len()
    }
}

/// This tick's completions, as the neutral values the waiters received:
/// filled at [`Stage::First`] only once Rust code that watches traffic, a
/// test, has inserted it.
#[derive(Default)]
pub struct HttpSnapshot {
    pub responses: Vec<Value>,
}

/// The event a download's or a long body's progress arrives as, with the
/// `request` it belongs to: heard with `events::listen` as `on_http_progress`.
pub const PROGRESS_EVENT: &str = "http_progress";

/// Drain the worker threads' reports, then wake what awaits each — in arrival order throughout. Arrival order is
/// an input to the simulation, like a key press: not reproducible across runs,
/// but stable for everyone this tick.
///
/// The wakes happen after the borrows are released, so what wakes may itself
/// make another request.
fn pump_http_system(eng: &Engine, _: f32) {
    // Backends with no delivery threads (the browser) flush their queues
    // here; the native one is a no-op.
    backend::pump();
    let mut finished: Vec<(u64, Value)> = Vec::new();
    let mut progress: Vec<Value> = Vec::new();
    {
        let state = eng.resource::<HttpState>();
        let watched = eng.try_resource::<HttpSnapshot>();
        let mut watched = watched.as_ref().map(|held| held.borrow_mut());
        if let Some(held) = watched.as_mut() {
            held.responses.clear();
        }
        let mut watch = |value: &Value| {
            if let Some(held) = watched.as_mut() {
                // copy: a watcher keeps what each waiter is handed.
                held.responses.push(value.clone());
            }
        };
        let mut state = state.borrow_mut();
        state.saved_now.clear();
        let cuts = balaur_core::network::cuts(eng);
        if cuts != state.seen_cuts {
            state.seen_cuts = cuts;
            for (request, running) in std::mem::take(&mut state.in_flight) {
                running.stop(
                    balaur_core::traffic::outcome::ERROR,
                    Some(balaur_core::handler::cause::OFFLINE),
                );
                state.cancelled.insert(request);
                state.saving.shift_remove(&request);
                state.offline_now.push(request);
            }
        }
        for request in std::mem::take(&mut state.offline_now) {
            let value = event_value(HttpEvent::Error {
                request,
                message: balaur_core::network::held_off_reason(),
                cause: balaur_core::handler::cause::OFFLINE.into(),
            });
            watch(&value);
            finished.push((request, value));
        }
        for request in std::mem::take(&mut state.cancelled_now) {
            let value = Value::Map(vec![
                (KIND.into(), Value::Str(kind::CANCELLED.into())),
                (REQUEST.into(), id_value(request)),
            ]);
            watch(&value);
            finished.push((request, value));
        }
        for event in state.io.drain(balaur_core::replay::is_recording(eng)) {
            let request = event.request();
            // A cancelled request's reply still arrives; nobody is told.
            if state.cancelled.contains(&request) {
                if !matches!(event, HttpEvent::Progress { .. } | HttpEvent::Sent { .. }) {
                    state.cancelled.shift_remove(&request);
                }
                continue;
            }
            // A chunk landing or leaving wakes nothing: the call is still going.
            if matches!(event, HttpEvent::Progress { .. } | HttpEvent::Sent { .. }) {
                let value = event_value(event);
                watch(&value);
                progress.push(value);
                continue;
            }
            // shift_remove: keeps the remaining entries in insertion order,
            // so iteration stays deterministic.
            state.in_flight.shift_remove(&request);
            let saving = state.saving.shift_remove(&request);
            if let HttpEvent::Response { saved: Some(_), .. } = &event
                && let Some(path) = saving.filter(|_| !balaur_core::replay::is_playing(eng))
                && let Ok(bytes) = balaur_core::files::backend(eng).read(&path)
            {
                state.saved_now.push((request, bytes));
            }
            let mut value = event_value(event);
            if state.parse_json.shift_remove(&request) {
                value = with_json(value);
            }
            watch(&value);
            finished.push((request, value));
        }
    }
    for value in progress {
        balaur_core::events::emit(eng, PROGRESS_EVENT, value);
    }
    balaur_core::handler::wake_all(eng, finished);
}

/// The `kind` each event map carries, and the `EVENT_*` constants of it.
pub mod kind {
    pub const RESPONSE: &str = "response";
    pub const PROGRESS: &str = "progress";
    pub const UPLOAD: &str = "upload";
    pub const CANCELLED: &str = "cancelled";
    pub const ERROR: &str = balaur_core::handler::ERROR;
    pub const ALL: &[&str] = &[RESPONSE, PROGRESS, UPLOAD, CANCELLED, ERROR];
}

/// A reply with its body parsed, under `json` in place of `body`: nil for a
/// body that is not JSON.
fn with_json(reply: Value) -> Value {
    let Value::Map(pairs) = reply else {
        return reply;
    };
    Value::Map(
        pairs
            .into_iter()
            .map(|(key, value)| match value {
                Value::Str(body) if key == BODY => (
                    JSON.into(),
                    serde_json::from_str(&body)
                        .ok()
                        .and_then(|parsed| balaur_core::file_api::from_json(&parsed).ok())
                        .unwrap_or(Value::Nil),
                ),
                other => (key, other),
            })
            .collect(),
    )
}

fn event_value(event: HttpEvent) -> Value {
    let pairs = match event {
        HttpEvent::Response {
            request,
            status,
            headers,
            body,
            saved,
        } => {
            let mut pairs = vec![
                (KIND.into(), Value::Str(kind::RESPONSE.into())),
                (REQUEST.into(), id_value(request)),
                ("status".into(), Value::Int(i64::from(status))),
                (
                    "headers".into(),
                    Value::Map(
                        headers
                            .into_iter()
                            .map(|(k, v)| (k, Value::Str(v)))
                            .collect(),
                    ),
                ),
                (BODY.into(), Value::Str(body)),
            ];
            if let Some(path) = saved {
                pairs.push(("path".into(), Value::Str(path)));
            }
            pairs
        }
        HttpEvent::Progress {
            request,
            received,
            total,
        } => vec![
            (KIND.into(), Value::Str(kind::PROGRESS.into())),
            (REQUEST.into(), id_value(request)),
            (
                "received".into(),
                Value::Int(i64::try_from(received).unwrap_or(i64::MAX)),
            ),
            (
                TOTAL.into(),
                total.map_or(Value::Nil, |n| {
                    Value::Int(i64::try_from(n).unwrap_or(i64::MAX))
                }),
            ),
        ],
        HttpEvent::Sent {
            request,
            sent,
            total,
        } => vec![
            (KIND.into(), Value::Str(kind::UPLOAD.into())),
            (REQUEST.into(), id_value(request)),
            (
                "sent".into(),
                Value::Int(i64::try_from(sent).unwrap_or(i64::MAX)),
            ),
            (
                TOTAL.into(),
                Value::Int(i64::try_from(total).unwrap_or(i64::MAX)),
            ),
        ],
        HttpEvent::Error {
            request,
            message,
            cause,
        } => vec![
            (KIND.into(), Value::Str(kind::ERROR.into())),
            (REQUEST.into(), id_value(request)),
            ("error".into(), Value::Str(message)),
            (balaur_core::handler::CAUSE.into(), Value::Str(cause)),
        ],
    };
    Value::Map(pairs)
}

#[derive(Default)]
pub struct HttpPlugin;

impl balaur_plugin::Plugin for HttpPlugin {
    fn name(&self) -> &'static str {
        HTTP
    }

    fn declare(&mut self, reg: &mut balaur_plugin::Registry<'_>) -> Result<()> {
        reg.insert_resource(HttpState::default());
        balaur_core::events::declare(
            reg.engine(),
            &[(
                PROGRESS_EVENT,
                "the progress, with the `request` it belongs to",
                "A download or a long body moved on.",
            )],
        );
        reg.add_system(Stage::First, pump_http_system);
        reg.add_replay_source(HTTP, capture, restore);
        balaur_core::settings::define_group(
            reg.engine(),
            HTTP,
            balaur_core::settings::Scope::Project,
            &balaur_core::ComponentDef::parse_schema(
                "settings.http",
                &format!(
                    r#"
timeout_seconds = {{ type = "float", default = {timeout:?}, min = {low:?}, max = {high:?}, help = "Seconds for a whole request, when the call names none." }}
max_parallel = {{ type = "int", default = {parallel}, min = {fewest}, max = {most}, help = "Requests running at once; the rest wait their turn." }}
"#,
                    timeout = HttpConfig::default().timeout,
                    low = TIMEOUT_SECONDS.start(),
                    high = TIMEOUT_SECONDS.end(),
                    parallel = HttpConfig::default().max_parallel,
                    fewest = MAX_PARALLEL.start(),
                    most = MAX_PARALLEL.end(),
                ),
            ),
        );
        let mut m = reg.script_module(HTTP)?;
        install_http_api(&mut m);
        Ok(())
    }
}

/// The key a recorded arrival keeps the file a `save_to` wrote under, beside
/// the arrival itself, as hex.
const SAVED_BYTES: &str = "saved_bytes";

/// This tick's arrivals, raw. The pump has already stashed them. A body a
/// `save_to` wrote to a file is kept too, as the reply was taken: a replay
/// sends nothing, and what the run then read from that file is an input as
/// the reply is.
fn capture(eng: &Engine) -> serde_json::Value {
    let state = eng.resource::<HttpState>();
    let state = state.borrow();
    let mut captured = state.io.capture();
    for arrival in captured.as_array_mut().into_iter().flatten() {
        let request = request_of(arrival);
        let kept = state.saved_now.iter().find(|(id, _)| Some(*id) == request);
        if let (Some((_, bytes)), Some(fields)) = (kept, arrival.as_object_mut()) {
            fields.insert(SAVED_BYTES.into(), serde_json::Value::String(hex(bytes)));
        }
    }
    captured
}

/// Push recorded arrivals back down the same channel the worker threads use,
/// so the pump dispatches them exactly as it did when they were real. A file
/// a `save_to` wrote is written again first, where this run's request asked
/// for it, never where the recording says.
fn restore(eng: &Engine, value: &serde_json::Value) {
    let state = eng.resource::<HttpState>();
    let saves = value.as_array().is_some_and(|arrivals| {
        arrivals
            .iter()
            .any(|arrival| arrival.get(SAVED_BYTES).is_some())
    });
    if !saves {
        state.borrow().io.restore(value);
        return;
    }
    let mut arrivals = value.clone();
    for arrival in arrivals.as_array_mut().into_iter().flatten() {
        let kept = arrival
            .as_object_mut()
            .and_then(|fields| fields.remove(SAVED_BYTES));
        // copy: the path outlives the state's borrow, which the write must not hold.
        let path = request_of(arrival).and_then(|id| state.borrow().saving.get(&id).cloned());
        let bytes = kept
            .as_ref()
            .and_then(serde_json::Value::as_str)
            .and_then(unhex);
        let (Some(path), Some(bytes)) = (path, bytes) else {
            continue;
        };
        if let Err(why) = balaur_core::files::backend(eng).write(&path, &bytes) {
            tracing::error!(
                "replaying the file {} a request saved: {why:#}",
                path.display()
            );
        }
        if let Some(saved) = arrival
            .get_mut(RESPONSE_TAG)
            .and_then(|reply| reply.get_mut("saved"))
        {
            *saved = serde_json::Value::String(path.display().to_string());
        }
    }
    state.borrow().io.restore(&arrivals);
}

/// How a recorded reply is tagged in the recording.
const RESPONSE_TAG: &str = "Response";

/// The request a recorded reply answers.
fn request_of(arrival: &serde_json::Value) -> Option<u64> {
    arrival.get(RESPONSE_TAG)?.get(REQUEST)?.as_u64()
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
        .collect()
}

fn call_of(url: &str, opts: Option<&Value>) -> Result<HttpCall> {
    let method = match opt(opts, "method") {
        Some(Value::Str(m)) => m.to_uppercase(),
        Some(other) => return Err(anyhow!("method should be a string, got {other:?}")),
        None => "GET".into(),
    };
    let body = match (opt(opts, BODY), opt(opts, BODY_BYTES), opt(opts, JSON)) {
        (Some(Value::Str(text)), None, None) => Some(Body::Text(text.clone())),
        (Some(other), None, None) => {
            return Err(anyhow!("body should be a string, got {other:?}"));
        }
        (None, Some(bytes), None) => Some(Body::Bytes(
            bytes_of(bytes).map_err(|err| anyhow!("`body_bytes`: {err}"))?,
        )),
        (None, None, Some(value)) => Some(Body::Text(serde_json::to_string(
            &balaur_core::file_api::to_json(value).map_err(|err| anyhow!("`json`: {err}"))?,
        )?)),
        (None, None, None) => None,
        _ => {
            return Err(anyhow!(
                "`body`, `body_bytes` and `json` are each a request's body; give one"
            ));
        }
    };
    let mut headers = headers_of(opts)?;
    if opt(opts, JSON).is_some()
        && !headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case(CONTENT_TYPE))
    {
        headers.push((CONTENT_TYPE.into(), JSON_TYPE.into()));
    }
    let timeout = match opt(opts, "timeout_seconds") {
        Some(Value::Num(n)) => Some(*n),
        #[allow(clippy::cast_precision_loss, reason = "a timeout in seconds")]
        Some(Value::Int(n)) => Some(*n as f64),
        Some(other) => {
            return Err(anyhow!(
                "timeout_seconds should be a number of seconds, got {other:?}"
            ));
        }
        None => None,
    };
    if let Some(seconds) = timeout.filter(|seconds| !TIMEOUT_SECONDS.contains(seconds)) {
        return Err(anyhow!(
            "timeout_seconds should be between {} and {}, got {seconds}",
            TIMEOUT_SECONDS.start(),
            TIMEOUT_SECONDS.end()
        ));
    }
    Ok(HttpCall {
        id: 0,
        method,
        url: url.to_string(),
        headers,
        body,
        timeout,
        save_to: None,
    })
}

/// Where `save_to` lands: a relative path kept under the user directory, so
/// a download can never be aimed outside it.
fn save_path_of(eng: &Engine, opts: Option<&Value>) -> Result<Option<std::path::PathBuf>> {
    let path = match opt(opts, "save_to") {
        None => return Ok(None),
        Some(Value::Str(path)) => std::path::Path::new(path),
        Some(other) => return Err(anyhow!("`save_to` should be a path, got {other:?}")),
    };
    let clean = balaur_core::files::lexical(path);
    if balaur_core::files::rooted(path)
        || clean.as_os_str().is_empty()
        || clean
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return Err(anyhow!(
            "`save_to` is a path under the user directory, got {}",
            path.display()
        ));
    }
    Ok(Some(
        balaur_core::engine_api::user_data_dir_of(eng).join(clean),
    ))
}

/// `http.*`. Declared against the neutral seam, so it works on any backend.
fn install_http_api(m: &mut Module<Engine>) {
    m.module_doc(
        "HTTP requests off the frame: `method`, `headers`, `body` or `body_bytes`, `timeout_seconds` and `save_to` options. `task::wait` on the id answers a map whose `kind` is `response`, with `status`, `headers` and `body`, or `json` in place of `body` where the request asked `parse_json`, nil for a body that is not JSON; or `error`, with its text and a `cause` (a `CAUSE_*` constant: `offline`, `dns`, `refused`, `connect_timeout`, `timeout`, `tls`, `reset` or `other`); a `save_to` download reports as the `http_progress` event with `kind` `progress`, and a body over 256 KB going out with `kind` `upload`, natively; a browser's fetch does not report one. Each kind is an `EVENT_*` constant.",
    );
    balaur_core::handler::install_event_kinds(m, kind::ALL);
    balaur_core::handler::install_causes(m);
    m.records(&[
        (
            "Header",
            "{ name: string, value: string }",
            "One HTTP header. A name may repeat.",
        ),
        (
            "RequestOptions",
            "{ method: string?, headers: [Header]?, body: string?, body_bytes: bytes?, json: any, parse_json: bool?, timeout_seconds: float?, save_to: string? }",
            "One request: its `method` and `headers`, its body as text in `body`, as bytes in `body_bytes` or as a value in `json`, which the engine writes as JSON and labels `application/json` (one of the three), whether the reply hands its body over parsed, how long it may take, and the file under the user directory a download is written to.",
        ),
        (
            "RequestStats",
            "{ method: string, host: string, path: string, status: int?, start_ms: float, send_ms: float?, end_ms: float?, ms: float?, bytes_sent: int, bytes_received: int, outcome: string, cause: string? }",
            "One request the run sent: its `path` with the query's names and no values, when it was asked for, went out and ended in milliseconds from the run's start, its bytes each way, headers and bodies before TLS, and its `outcome`: `pending`, `ok`, `error` with a `cause`, or `cancelled`.",
        ),
    ]);
    m.describe(&[
        (REQUEST, &[], "(url: string, opts: RequestOptions?) -> int", "Start an HTTP request and return the id `task::wait` answers its reply on. With `save_to` the body is written under the user directory and the reply says where in `path`."),
        (CANCEL, &[], "(request: int) -> bool", "Stop waiting on a request: its reply is dropped, a download stops writing, and any await hears `kind` `cancelled` next frame. False when it had already finished."),
        (IN_FLIGHT, &[], "() -> int", "How many requests started here have an answer, `cancelled` included, still to be delivered; 0 means every one has woken its waiter, so a test's end waits with `while http::in_flight() > 0 { await task::frames(1); }`."),
        (STATS, &[], "() -> [RequestStats]", "Every request the run sent, in the order asked: the rows `--timings-json` writes as `net.requests`. Wall time, so never a simulation input."),
    ]);
    m.function(IN_FLIGHT, |eng: &Engine, ()| {
        let count = eng.resource::<HttpState>().borrow().in_flight();
        Ok(Value::Int(i64::try_from(count).unwrap_or(i64::MAX)))
    })
    .effect(Effect::Reads);
    m.function(STATS, |eng: &Engine, ()| {
        balaur_core::file_api::from_json(&balaur_core::traffic::of(eng).requests_json())
    })
    .effect(Effect::Reads);
    m.function(CANCEL, |eng: &Engine, request: i64| {
        let state = eng.resource::<HttpState>();
        let cancelled = u64::try_from(request).is_ok_and(|id| state.borrow_mut().cancel(id));
        Ok(Value::Bool(cancelled))
    })
    .effect(Effect::External);
    // An HTTP error status is a response, not an error. The returned id is a
    // token to suspend on.
    m.function(
        REQUEST,
        |eng: &Engine, (url, opts): (&str, Option<Value>)| {
            let mut call = call_of(url, opts.as_ref())?;
            call.save_to = save_path_of(eng, opts.as_ref())?;
            if call.timeout.is_none() {
                call.timeout = Some(HttpConfig::from_settings(eng).timeout);
            }
            let id = eng.next_token();
            let state = eng.resource::<HttpState>();
            let mut state = state.borrow_mut();
            if matches!(opt(opts.as_ref(), PARSE_JSON), Some(Value::Bool(true))) {
                state.parse_json.insert(id);
            }
            state.request(eng, id, call);
            Ok(id_value(id))
        },
    )
    .effect(Effect::External);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timed(seconds: Value) -> Value {
        Value::Map(vec![("timeout_seconds".into(), seconds)])
    }

    #[test]
    fn a_timeout_outside_the_project_range_is_refused() {
        for seconds in [0.0, -1.0, 601.0, f64::INFINITY, f64::NAN] {
            let refused = call_of("http://localhost", Some(&timed(Value::Num(seconds))));
            assert!(
                refused.is_err_and(|err| err.to_string().contains("between 0.1 and 600")),
                "{seconds} seconds was taken"
            );
        }
    }

    #[test]
    fn a_timeout_that_is_not_a_number_is_refused() {
        let refused = call_of("http://localhost", Some(&timed(Value::Str("soon".into()))));
        assert!(refused.is_err_and(|err| err.to_string().contains("number of seconds")));
    }

    #[test]
    fn a_body_and_body_bytes_together_are_refused() {
        let both = Value::Map(vec![
            (BODY.into(), Value::Str("text".into())),
            (BODY_BYTES.into(), Value::List(vec![Value::Int(1)])),
        ]);
        let refused = call_of("http://localhost", Some(&both));
        assert!(refused.is_err_and(|err| err.to_string().contains("give one")));
    }

    #[test]
    fn body_bytes_become_the_call_body_byte_for_byte() {
        let bytes = Value::Map(vec![(BODY_BYTES.into(), Value::Bytes(vec![0, 255, 128]))]);
        let call = call_of("http://localhost", Some(&bytes)).unwrap();
        assert_eq!(call.body, Some(Body::Bytes(vec![0, 255, 128])));
    }

    #[test]
    fn a_whole_number_of_seconds_is_a_timeout() {
        let call = call_of("http://localhost", Some(&timed(Value::Int(5)))).unwrap();
        assert_eq!(call.timeout, Some(5.0));
    }
}
