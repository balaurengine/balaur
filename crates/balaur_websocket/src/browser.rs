//! The browser websocket backend: the `WebSocket` API through web-sys.
//!
//! A registry of live sockets, callbacks that push events, and a `pump` that
//! flushes queued sends once per tick. The callbacks are closures, so no raw
//! pointer outlives anything and there is no `unsafe` here at all.
//!
//! **Two options a browser will not honour.** `SocketOptions::headers` cannot
//! be set: the WebSocket constructor takes a url and subprotocols, and the
//! browser writes the upgrade request itself. `compression` is likewise not a
//! choice — the browser offers `permessage-deflate` on its own. Both are
//! accepted and ignored rather than refused, because a script written for
//! desktop should still run here; what it must not do is believe a header
//! was sent.
//!
//! **Cookies cannot be left out.** Unlike `balaur_http`'s Fetch, which sends
//! none, the browser puts the url's cookies on the upgrade request of a
//! same-site socket, and the constructor has no way to stop it. On a site
//! with logins a project's script can open a socket to that site as the
//! visitor; what stops it is the server, which authenticates a socket by a
//! token in its url or first message and never by its cookie.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError};

use balaur_core::traffic::{frame, outcome};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{BinaryType, CloseEvent, ErrorEvent, MessageEvent, WebSocket};

use crate::{SocketCommand, SocketEvent, SocketOptions};

/// One browser websocket the engine still holds.
struct LiveSocket {
    ws: WebSocket,
    commands: Receiver<SocketCommand>,
    /// Set by the terminal callbacks; the pump then drops the entry.
    finished: Rc<Cell<bool>>,
    /// When a socket still connecting fails, in `Date.now()` milliseconds.
    deadline: f64,
    socket: u64,
    events: Sender<SocketEvent>,
    seconds: f64,
    trace: balaur_core::traffic::Socket,
    /// The callbacks stay owned here: dropping one unregisters it, and a
    /// socket whose handlers vanished is a socket that goes quiet.
    _callbacks: Vec<Closure<dyn FnMut(JsValue)>>,
    _on_message: Closure<dyn FnMut(MessageEvent)>,
}

thread_local! {
    static LIVE: RefCell<Vec<LiveSocket>> = const { RefCell::new(Vec::new()) };
}

/// One signature across the three backends, so the caller does not know which
/// it is talking to.
#[allow(
    clippy::needless_pass_by_value,
    reason = "the shape the other backends share"
)]
pub(crate) fn spawn_socket(
    socket: u64,
    url: String,
    options: SocketOptions,
    commands: Receiver<SocketCommand>,
    events: &Sender<SocketEvent>,
    trace: balaur_core::traffic::Socket,
) {
    let ws = match WebSocket::new(&url) {
        Ok(ws) => ws,
        Err(error) => {
            let cause = other_cause();
            trace.ended(outcome::ERROR, Some(cause));
            let _ = events.send(failure(socket, describe(&error), cause));
            return;
        }
    };
    // Binary frames arrive as ArrayBuffer rather than Blob, so a message is
    // readable synchronously in the callback instead of behind another promise.
    ws.set_binary_type(BinaryType::Arraybuffer);

    let finished = Rc::new(Cell::new(false));

    let opened = {
        let events = events.clone();
        let trace = trace.clone();
        Closure::wrap(Box::new(move |_: JsValue| {
            trace.opened(0, 0);
            balaur_core::replay::report(&events, SocketEvent::Open { socket });
        }) as Box<dyn FnMut(JsValue)>)
    };
    ws.set_onopen(Some(opened.as_ref().unchecked_ref()));

    let on_message = {
        let events = events.clone();
        let trace = trace.clone();
        Closure::wrap(Box::new(move |event: MessageEvent| {
            let data = event.data();
            let arrived = if let Some(text) = data.as_string() {
                trace.frame(false, frame::TEXT, text.len() as u64, text.as_bytes());
                SocketEvent::Message { socket, text }
            } else if let Ok(buffer) = data.dyn_into::<js_sys::ArrayBuffer>() {
                let bytes = js_sys::Uint8Array::new(&buffer).to_vec();
                trace.frame(false, frame::BINARY, bytes.len() as u64, &bytes);
                SocketEvent::Binary { socket, bytes }
            } else {
                // A Blob, if the binary type did not take. Dropping it is
                // wrong, so say so rather than going silent.
                failure(
                    socket,
                    String::from("a frame arrived in a form this backend cannot read"),
                    balaur_core::handler::cause::OTHER,
                )
            };
            balaur_core::replay::report(&events, arrived);
        }) as Box<dyn FnMut(MessageEvent)>)
    };
    ws.set_onmessage(Some(on_message.as_ref().unchecked_ref()));

    let closed = {
        let events = events.clone();
        let finished = Rc::clone(&finished);
        let trace = trace.clone();
        Closure::wrap(Box::new(move |event: JsValue| {
            trace.ended(outcome::CLOSED, None);
            let close = event.dyn_ref::<CloseEvent>();
            let code = close.map_or(1006, CloseEvent::code);
            let reason = close
                .map(CloseEvent::reason)
                .filter(|r| !r.is_empty())
                .unwrap_or_else(|| String::from("closed"));
            finished.set(true);
            balaur_core::replay::report(
                &events,
                SocketEvent::Closed {
                    socket,
                    code,
                    reason,
                },
            );
        }) as Box<dyn FnMut(JsValue)>)
    };
    ws.set_onclose(Some(closed.as_ref().unchecked_ref()));

    let failed = {
        let events = events.clone();
        let finished = Rc::clone(&finished);
        let trace = trace.clone();
        Closure::wrap(Box::new(move |event: JsValue| {
            // The browser deliberately withholds why a socket failed, so this
            // is as specific as it can honestly be.
            let reason = event
                .dyn_ref::<ErrorEvent>()
                .map(ErrorEvent::message)
                .filter(|m| !m.is_empty())
                .unwrap_or_else(|| String::from("the connection failed"));
            finished.set(true);
            let cause = other_cause();
            trace.ended(outcome::ERROR, Some(cause));
            balaur_core::replay::report(&events, failure(socket, reason, cause));
        }) as Box<dyn FnMut(JsValue)>)
    };
    ws.set_onerror(Some(failed.as_ref().unchecked_ref()));

    LIVE.with(|live| {
        live.borrow_mut().push(LiveSocket {
            ws,
            commands,
            finished,
            deadline: js_sys::Date::now() + options.handshake_timeout * 1000.0,
            socket,
            events: events.clone(),
            seconds: options.handshake_timeout,
            trace,
            _callbacks: vec![opened, closed, failed],
            _on_message: on_message,
        });
    });
}

/// Flush queued sends and drop finished connections; called once per tick.
/// Send latency is therefore one frame at most, as on every other backend.
pub(crate) fn pump() {
    LIVE.with(|live| {
        live.borrow_mut().retain_mut(|entry| {
            if entry.finished.get() {
                return false;
            }
            if entry.ws.ready_state() == WebSocket::CONNECTING
                && js_sys::Date::now() >= entry.deadline
            {
                give_up(entry);
                return false;
            }
            loop {
                match entry.commands.try_recv() {
                    Ok(SocketCommand::SendText(text)) => {
                        let wire = text.len() as u64;
                        entry.trace.frame(true, frame::TEXT, wire, text.as_bytes());
                        let _ = entry.ws.send_with_str(&text);
                    }
                    Ok(SocketCommand::SendBytes(bytes)) => {
                        let wire = bytes.len() as u64;
                        entry.trace.frame(true, frame::BINARY, wire, &bytes);
                        let _ = entry.ws.send_with_u8_array(&bytes);
                    }
                    Ok(SocketCommand::Close) | Err(TryRecvError::Disconnected) => {
                        let _ = entry.ws.close_with_code_and_reason(1000, "bye");
                        // Kept until the close event marks it finished.
                        return true;
                    }
                    Err(TryRecvError::Empty) => return true,
                }
            }
        });
    });
}

/// A handshake past its deadline: the socket is closed with its callbacks
/// off, so the timeout is the one `error` it reports.
fn give_up(entry: &LiveSocket) {
    entry.ws.set_onopen(None);
    entry.ws.set_onerror(None);
    entry.ws.set_onclose(None);
    entry.ws.set_onmessage(None);
    let _ = entry.ws.close();
    entry.trace.ended(
        outcome::ERROR,
        Some(balaur_core::handler::cause::CONNECT_TIMEOUT),
    );
    balaur_core::replay::report(
        &entry.events,
        SocketEvent::Failed {
            socket: entry.socket,
            reason: format!("the handshake took longer than {} seconds", entry.seconds),
            status: None,
            retry_after: None,
            cause: balaur_core::handler::cause::CONNECT_TIMEOUT.into(),
        },
    );
}

/// Why a socket failed as far as the browser says: it withholds the reason,
/// so only a page it holds offline tells itself apart.
/// A failure the browser gives no HTTP status for: it shows none to a page.
fn failure(socket: u64, reason: String, cause: &str) -> SocketEvent {
    SocketEvent::Failed {
        socket,
        reason,
        status: None,
        retry_after: None,
        cause: cause.into(),
    }
}

fn other_cause() -> &'static str {
    use balaur_core::handler::cause;
    if web_sys::window().is_some_and(|window| !window.navigator().on_line()) {
        cause::OFFLINE
    } else {
        cause::OTHER
    }
}

/// A thrown JS value is not always an `Error`; say something either way.
fn describe(error: &JsValue) -> String {
    error
        .dyn_ref::<js_sys::Error>()
        .map(|e| String::from(e.message()))
        .or_else(|| error.as_string())
        .unwrap_or_else(|| String::from("the socket could not be opened"))
}
