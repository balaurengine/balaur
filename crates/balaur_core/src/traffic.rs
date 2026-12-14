//! Every network call a run made: each HTTP request and websocket, when it
//! started and ended, and the bytes it moved. `--timings-json` writes it as
//! `net`; `http::stats()` and `websocket::stats()` hand scripts the rows.
//!
//! An observer, as [`crate::timings`] is: no row reaches the simulation. A
//! row is filed where its call starts, ends or moves a frame, on whichever
//! thread does that; nothing samples. Bytes are the connection's own, headers
//! and bodies, before TLS. A browser build counts bodies alone: fetch and the
//! `WebSocket` API tell no more.

#![allow(
    clippy::disallowed_methods,
    reason = "an observer, never a simulation input"
)]

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::{Value, json};

use crate::engine::Engine;
use crate::time::Instant;

/// The most rows of each kind a run keeps, so a long session's memory stays
/// bounded; past it the totals still count.
const MOST_ROWS: usize = 10_000;
/// How much of a text frame a row keeps: a Phoenix channel's topic and event.
const PREVIEW_CHARS: usize = 80;

/// What a request or a socket came to. A request still running when the
/// rows are read is `pending`; a socket still up is `open`.
pub mod outcome {
    pub const PENDING: &str = "pending";
    pub const OK: &str = "ok";
    pub const ERROR: &str = "error";
    pub const CANCELLED: &str = "cancelled";
    pub const OPEN: &str = "open";
    pub const CLOSED: &str = "closed";
}

/// A websocket frame's kind, as a row names it.
pub mod frame {
    pub const TEXT: &str = "text";
    pub const BINARY: &str = "binary";
    pub const PING: &str = "ping";
    pub const PONG: &str = "pong";
    pub const CLOSE: &str = "close";
}

/// What the byte counts cover on this build.
#[cfg(not(target_family = "wasm"))]
const BYTES_COUNTED: &str = "headers_and_bodies";
#[cfg(target_family = "wasm")]
const BYTES_COUNTED: &str = "bodies";

/// The run's network ledger, shared with the threads that file into it.
#[derive(Clone)]
pub struct Traffic(Arc<Mutex<Ledger>>);

struct Ledger {
    epoch: Instant,
    requests: Vec<RequestRow>,
    sockets: Vec<SocketRow>,
    /// Frames kept across every socket, held to [`MOST_ROWS`].
    frames_kept: usize,
    /// Rows past [`MOST_ROWS`], counted in the totals only.
    dropped: u64,
    requests_made: u64,
    sockets_opened: u64,
    sent: u64,
    received: u64,
}

struct RequestRow {
    method: String,
    host: String,
    path: String,
    start: f64,
    send: Option<f64>,
    end: Option<f64>,
    status: Option<u16>,
    sent: u64,
    received: u64,
    outcome: &'static str,
    cause: Option<String>,
}

struct SocketRow {
    host: String,
    path: String,
    start: f64,
    open: Option<f64>,
    end: Option<f64>,
    outcome: &'static str,
    cause: Option<String>,
    handshake_sent: u64,
    handshake_received: u64,
    frames_sent: u64,
    frames_received: u64,
    bytes_sent: u64,
    bytes_received: u64,
    frames: Vec<FrameRow>,
}

struct FrameRow {
    at: f64,
    sent: bool,
    kind: &'static str,
    bytes: u64,
    size: u64,
    text: Option<String>,
}

/// The run's [`Traffic`], made on first use. Its clock starts where the
/// process did when the tool that owns `main` said ([`crate::timings::mark_start`]).
#[must_use]
pub fn of(eng: &Engine) -> Traffic {
    if let Some(traffic) = eng.try_resource::<Traffic>() {
        // copy: a handle on the one ledger the I/O threads share.
        return traffic.borrow().clone();
    }
    let traffic = Traffic::new(crate::timings::started().unwrap_or_else(Instant::now));
    eng.insert_resource(traffic.clone());
    traffic
}

impl Traffic {
    /// An empty ledger whose milliseconds count from `epoch`.
    #[must_use]
    pub fn new(epoch: Instant) -> Self {
        Self(Arc::new(Mutex::new(Ledger {
            epoch,
            requests: Vec::new(),
            sockets: Vec::new(),
            frames_kept: 0,
            dropped: 0,
            requests_made: 0,
            sockets_opened: 0,
            sent: 0,
            received: 0,
        })))
    }

    fn ledger(&self) -> MutexGuard<'_, Ledger> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// File a request as it is asked for.
    #[must_use]
    pub fn request(&self, method: &str, url: &str) -> Request {
        let mut ledger = self.ledger();
        ledger.requests_made += 1;
        let start = ledger.now();
        let Ledger {
            requests, dropped, ..
        } = &mut *ledger;
        let row = file_row(requests, dropped, || {
            let (host, path) = redacted(url);
            RequestRow {
                method: method.to_string(),
                host,
                path,
                start,
                send: None,
                end: None,
                status: None,
                sent: 0,
                received: 0,
                outcome: outcome::PENDING,
                cause: None,
            }
        });
        Request {
            traffic: self.clone(),
            row,
        }
    }

    /// File a websocket as it is asked for.
    #[must_use]
    pub fn socket(&self, url: &str) -> Socket {
        let mut ledger = self.ledger();
        ledger.sockets_opened += 1;
        let start = ledger.now();
        let Ledger {
            sockets, dropped, ..
        } = &mut *ledger;
        let row = file_row(sockets, dropped, || {
            let (host, path) = redacted(url);
            SocketRow {
                host,
                path,
                start,
                open: None,
                end: None,
                outcome: outcome::PENDING,
                cause: None,
                handshake_sent: 0,
                handshake_received: 0,
                frames_sent: 0,
                frames_received: 0,
                bytes_sent: 0,
                bytes_received: 0,
                frames: Vec::new(),
            }
        });
        Socket(Some((self.clone(), row)))
    }

    /// The requests, as `net.requests` holds them.
    #[must_use]
    pub fn requests_json(&self) -> Value {
        let ledger = self.ledger();
        Value::Array(ledger.requests.iter().map(RequestRow::json).collect())
    }

    /// The websockets with their frames, as `net.sockets` holds them.
    #[must_use]
    pub fn sockets_json(&self) -> Value {
        let ledger = self.ledger();
        Value::Array(ledger.sockets.iter().map(SocketRow::json).collect())
    }

    /// The whole ledger: every request, every socket with its frames, and the
    /// totals over them, times in milliseconds from the run's start.
    #[must_use]
    pub fn json(&self) -> Value {
        let ledger = self.ledger();
        let (chain, chain_ms) = longest_chain(&ledger.requests);
        let (frames_sent, frames_received) = ledger.sockets.iter().fold((0, 0), |(up, down), s| {
            (up + s.frames_sent, down + s.frames_received)
        });
        json!({
            "bytes_counted": BYTES_COUNTED,
            "requests": ledger.requests.iter().map(RequestRow::json).collect::<Vec<Value>>(),
            "sockets": ledger.sockets.iter().map(SocketRow::json).collect::<Vec<Value>>(),
            "totals": {
                "requests": ledger.requests_made,
                "sockets": ledger.sockets_opened,
                "frames_sent": frames_sent,
                "frames_received": frames_received,
                "bytes_sent": ledger.sent,
                "bytes_received": ledger.received,
                "most_in_flight": most_in_flight(&ledger.requests),
                "longest_chain": { "length": chain.len(), "ms": chain_ms, "requests": chain },
                "rows_dropped": ledger.dropped,
            },
        })
    }

    /// One line for `--timings`: the requests, the sockets and the bytes.
    #[must_use]
    pub fn summary(&self) -> String {
        let ledger = self.ledger();
        let (chain, _) = longest_chain(&ledger.requests);
        let frames: u64 = ledger
            .sockets
            .iter()
            .map(|s| s.frames_sent + s.frames_received)
            .sum();
        #[allow(clippy::cast_precision_loss, reason = "kilobytes for a person")]
        let kb = |bytes: u64| bytes as f64 / 1024.0;
        format!(
            "net     {} requests, most {} at once, longest chain {}; {} sockets, {} frames; {:.1} KB up, {:.1} KB down\n",
            ledger.requests_made,
            most_in_flight(&ledger.requests),
            chain.len(),
            ledger.sockets_opened,
            frames,
            kb(ledger.sent),
            kb(ledger.received),
        )
    }
}

impl Ledger {
    fn now(&self) -> f64 {
        self.epoch.elapsed().as_secs_f64() * 1000.0
    }
}

/// Push the row `make` builds while `rows` is under [`MOST_ROWS`], answering
/// its index; past it, count it in `dropped` and build nothing.
fn file_row<T>(rows: &mut Vec<T>, dropped: &mut u64, make: impl FnOnce() -> T) -> Option<usize> {
    if rows.len() >= MOST_ROWS {
        *dropped += 1;
        return None;
    }
    rows.push(make());
    Some(rows.len() - 1)
}

/// One request's row, held by whoever runs it.
#[derive(Clone)]
pub struct Request {
    traffic: Traffic,
    row: Option<usize>,
}

impl Request {
    /// A worker took the request: it goes out now.
    pub fn sending(&self) {
        let mut ledger = self.traffic.ledger();
        let now = ledger.now();
        if let Some(row) = self.row.and_then(|row| ledger.requests.get_mut(row)) {
            row.send = Some(now);
        }
    }

    /// The request ended: `status` where a reply came, the bytes each way,
    /// and the [`outcome`] with its `cause` when it failed. A request already
    /// cancelled keeps its end and outcome and takes the bytes alone.
    pub fn finished(
        &self,
        status: Option<u16>,
        (sent, received): (u64, u64),
        outcome: &'static str,
        cause: Option<&str>,
    ) {
        let mut ledger = self.traffic.ledger();
        ledger.sent += sent;
        ledger.received += received;
        let now = ledger.now();
        let Some(row) = self.row.and_then(|row| ledger.requests.get_mut(row)) else {
            return;
        };
        row.sent += sent;
        row.received += received;
        if row.outcome != outcome::PENDING {
            return;
        }
        row.end = Some(now);
        row.status = status;
        row.outcome = outcome;
        row.cause = cause.map(str::to_string);
    }
}

/// One websocket's row, held by the thread that runs it. A link nobody asked
/// for, one a listener accepted, holds [`Socket::untraced`] and files nothing.
#[derive(Clone)]
pub struct Socket(Option<(Traffic, Option<usize>)>);

impl Socket {
    #[must_use]
    pub const fn untraced() -> Self {
        Self(None)
    }

    fn with(&self, file: impl FnOnce(&mut Ledger, Option<usize>)) {
        if let Some((traffic, row)) = &self.0 {
            file(&mut traffic.ledger(), *row);
        }
    }

    /// The upgrade finished: the bytes its request and its answer took.
    pub fn opened(&self, sent: u64, received: u64) {
        self.with(|ledger, row| {
            ledger.sent += sent;
            ledger.received += received;
            let now = ledger.now();
            if let Some(row) = row.and_then(|row| ledger.sockets.get_mut(row)) {
                row.open = Some(now);
                row.outcome = outcome::OPEN;
                row.handshake_sent = sent;
                row.handshake_received = received;
            }
        });
    }

    /// A frame went out or came in: its [`frame`] kind, its bytes on the
    /// wire, and a data frame's message as the script sent or reads it.
    pub fn frame(&self, sent: bool, kind: &'static str, wire: u64, message: &[u8]) {
        self.with(|ledger, row| {
            if sent {
                ledger.sent += wire;
            } else {
                ledger.received += wire;
            }
            let keep = ledger.frames_kept < MOST_ROWS;
            let now = ledger.now();
            let Some(row) = row.and_then(|row| ledger.sockets.get_mut(row)) else {
                return;
            };
            if sent {
                row.frames_sent += 1;
                row.bytes_sent += wire;
            } else {
                row.frames_received += 1;
                row.bytes_received += wire;
            }
            if keep {
                row.frames.push(FrameRow {
                    at: now,
                    sent,
                    kind,
                    bytes: wire,
                    size: message.len() as u64,
                    text: (kind == frame::TEXT).then(|| preview(message)),
                });
                ledger.frames_kept += 1;
            } else {
                ledger.dropped += 1;
            }
        });
    }

    /// The link is over, with its [`outcome`] and a failure's `cause`.
    pub fn ended(&self, outcome: &'static str, cause: Option<&str>) {
        self.with(|ledger, row| {
            let now = ledger.now();
            if let Some(row) = row.and_then(|row| ledger.sockets.get_mut(row))
                && row.end.is_none()
            {
                row.end = Some(now);
                row.outcome = outcome;
                row.cause = cause.map(str::to_string);
            }
        });
    }
}

impl RequestRow {
    fn json(&self) -> Value {
        json!({
            "method": self.method,
            "host": self.host,
            "path": self.path,
            "status": self.status,
            "start_ms": self.start,
            "send_ms": self.send,
            "end_ms": self.end,
            "ms": self.end.map(|end| end - self.start),
            "bytes_sent": self.sent,
            "bytes_received": self.received,
            "outcome": self.outcome,
            "cause": self.cause,
        })
    }
}

impl SocketRow {
    fn json(&self) -> Value {
        json!({
            "host": self.host,
            "path": self.path,
            "start_ms": self.start,
            "open_ms": self.open,
            "end_ms": self.end,
            "outcome": self.outcome,
            "cause": self.cause,
            "handshake_bytes_sent": self.handshake_sent,
            "handshake_bytes_received": self.handshake_received,
            "frames_sent": self.frames_sent,
            "frames_received": self.frames_received,
            "bytes_sent": self.bytes_sent,
            "bytes_received": self.bytes_received,
            "frames": self.frames.iter().map(|f| json!({
                "ms": f.at,
                "direction": if f.sent { "sent" } else { "received" },
                "kind": f.kind,
                "bytes": f.bytes,
                "size": f.size,
                "text": f.text,
            })).collect::<Vec<Value>>(),
        })
    }
}

/// The first characters of a text frame, cut on a character boundary.
/// Only the bytes that can hold them are decoded: a frame may be megabytes.
fn preview(message: &[u8]) -> String {
    let head = &message[..message.len().min(PREVIEW_CHARS * 4)];
    String::from_utf8_lossy(head)
        .chars()
        .take(PREVIEW_CHARS)
        .collect()
}

/// A url's host and path with nothing secret left: no user or password, and
/// a query's names without their values.
#[must_use]
pub fn redacted(url: &str) -> (String, String) {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let rest = rest.split_once('#').map_or(rest, |(before, _)| before);
    let split = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(split);
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let (path, query) = tail.split_once('?').unwrap_or((tail, ""));
    let path = if path.is_empty() { "/" } else { path };
    let names: Vec<&str> = query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| pair.split_once('=').map_or(pair, |(name, _)| name))
        .collect();
    let path = if names.is_empty() {
        path.to_string()
    } else {
        format!("{path}?{}", names.join("&"))
    };
    (host.to_string(), path)
}

/// The most requests between their ask and their end at once.
fn most_in_flight(requests: &[RequestRow]) -> usize {
    let mut edges: Vec<(f64, i32)> = Vec::with_capacity(requests.len() * 2);
    for row in requests {
        edges.push((row.start, 1));
        edges.push((row.end.unwrap_or(f64::INFINITY), -1));
    }
    // An end before a start at the same instant: back to back is not at once.
    edges.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let (mut now, mut most) = (0i32, 0i32);
    for (_, step) in edges {
        now += step;
        most = most.max(now);
    }
    usize::try_from(most).unwrap_or(0)
}

/// The longest run of finished requests each asked for only once the one
/// before it ended, by index, and the milliseconds from its first ask to its
/// last end: the round trips a screen waits through one after another.
fn longest_chain(requests: &[RequestRow]) -> (Vec<usize>, f64) {
    let ended: Vec<(usize, f64, f64)> = requests
        .iter()
        .enumerate()
        .filter_map(|(i, row)| row.end.map(|end| (i, row.start, end)))
        .collect();
    let mut by_start: Vec<usize> = (0..ended.len()).collect();
    by_start.sort_by(|&a, &b| ended[a].1.total_cmp(&ended[b].1));
    let mut by_end = by_start.clone();
    by_end.sort_by(|&a, &b| ended[a].2.total_cmp(&ended[b].2));
    // Per request: the chain's length ending at it and the link before it.
    let mut length = vec![0usize; ended.len()];
    let mut before: Vec<Option<usize>> = vec![None; ended.len()];
    let mut best: Option<usize> = None;
    let mut passed = 0;
    for &at in &by_start {
        while let Some(&done) = by_end.get(passed)
            && ended[done].2 <= ended[at].1
        {
            if length[done] > best.map_or(0, |b| length[b]) {
                best = Some(done);
            }
            passed += 1;
        }
        length[at] = best.map_or(0, |b| length[b]) + 1;
        before[at] = best;
    }
    let Some(mut last) = (0..ended.len()).max_by_key(|&i| (length[i], std::cmp::Reverse(i))) else {
        return (Vec::new(), 0.0);
    };
    let end = ended[last].2;
    let mut chain = vec![last];
    while let Some(prior) = before[last] {
        chain.push(prior);
        last = prior;
    }
    chain.reverse();
    let start = ended[chain[0]].1;
    (chain.into_iter().map(|i| ended[i].0).collect(), end - start)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(start: f64, end: Option<f64>) -> RequestRow {
        RequestRow {
            method: "GET".into(),
            host: String::new(),
            path: String::new(),
            start,
            send: None,
            end,
            status: None,
            sent: 0,
            received: 0,
            outcome: outcome::OK,
            cause: None,
        }
    }

    #[test]
    fn a_url_keeps_its_host_path_and_query_names_only() {
        assert_eq!(
            redacted("https://user:secret@api.example.com:443/v1/kv?key=a&token=xyz#top"),
            ("api.example.com:443".into(), "/v1/kv?key&token".into())
        );
        assert_eq!(
            redacted("ws://localhost:4000?vsn=2.0.0"),
            ("localhost:4000".into(), "/?vsn".into())
        );
    }

    #[test]
    fn requests_one_after_another_make_a_chain_and_parallel_ones_do_not() {
        let rows = [
            row(0.0, Some(10.0)),
            row(1.0, Some(12.0)),
            row(10.0, Some(20.0)),
            row(2.0, Some(11.0)),
            row(20.0, Some(30.0)),
        ];
        let (chain, ms) = longest_chain(&rows);
        assert_eq!(chain, [0, 2, 4]);
        assert!((ms - 30.0).abs() < f64::EPSILON);
        assert_eq!(most_in_flight(&rows), 3);
    }

    #[test]
    fn a_request_still_running_counts_in_flight_but_not_in_a_chain() {
        let rows = [row(0.0, None), row(1.0, Some(2.0)), row(3.0, Some(4.0))];
        assert_eq!(most_in_flight(&rows), 2);
        assert_eq!(longest_chain(&rows).0, [1, 2]);
    }

    #[test]
    fn a_text_frame_keeps_its_first_eighty_characters() {
        let traffic = Traffic::new(Instant::now());
        let socket = traffic.socket("ws://host/socket/websocket?token=t");
        socket.opened(200, 129);
        let long = "x".repeat(200);
        socket.frame(true, frame::TEXT, 210, long.as_bytes());
        socket.frame(false, frame::BINARY, 6, &[1, 2, 3, 4]);
        let sockets = traffic.sockets_json();
        let frames = &sockets[0]["frames"];
        assert_eq!(
            frames[0]["text"].as_str().map(str::len),
            Some(PREVIEW_CHARS)
        );
        assert_eq!(frames[1]["text"], Value::Null);
        assert_eq!(sockets[0]["bytes_sent"], 210);
        assert_eq!(sockets[0]["path"], "/socket/websocket?token");
        let totals = &traffic.json()["totals"];
        assert_eq!(totals["bytes_sent"], 410);
        assert_eq!(totals["bytes_received"], 135);
    }

    #[test]
    fn a_cancelled_request_keeps_its_outcome_when_the_worker_finishes() {
        let traffic = Traffic::new(Instant::now());
        let request = traffic.request("GET", "http://host/slow");
        request.finished(None, (0, 0), outcome::CANCELLED, None);
        request.finished(Some(200), (90, 300), outcome::OK, None);
        let rows = traffic.requests_json();
        assert_eq!(rows[0]["outcome"], outcome::CANCELLED);
        assert_eq!(rows[0]["status"], Value::Null);
        assert_eq!(rows[0]["bytes_received"], 300);
    }
}
