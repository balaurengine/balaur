//! Every open websocket in the process, served from one thread asleep in one
//! `mio::Poll`, a token per link.
//!
//! A dial or an upgrade still runs on a thread of its own, since DNS blocks.
//! Once the link is open it moves here ([`adopt`]): its queue's sends then
//! mark it dirty and wake this thread, which steps the links that are dirty
//! or whose socket is ready, and sleeps until the next one or the nearest
//! close deadline.

use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};

use balaur_core::time::Instant;
use balaur_core::wake::Worker;
use mio::{Events, Interest, Poll, Token, Waker};

use crate::frames::{
    ABNORMAL, Abandoned, CLOSE_GRACE, Deflate, Inbox, Reading, Socket, drain_commands, obey,
    pending_ok, read_all, tcp_of,
};
use crate::{SocketCommand, SocketEvent};

/// The token the hub's waker reports: a link was adopted or one is dirty.
const WOKEN: Token = Token(usize::MAX);

/// One open link, as the hub steps it.
pub(crate) struct Link {
    pub(crate) socket: u64,
    pub(crate) connection: Socket,
    pub(crate) deflate: Option<Deflate>,
    /// What the engine queued during the handshake, sent first.
    pub(crate) held: Vec<SocketCommand>,
    pub(crate) events: Sender<SocketEvent>,
    pub(crate) trace: balaur_core::traffic::Socket,
}

struct Served {
    link: Link,
    commands: Receiver<SocketCommand>,
    inbox: Inbox,
    closing: bool,
    closed_at: Option<Instant>,
}

struct Hub {
    arrivals: Mutex<Sender<(usize, Link, Receiver<SocketCommand>)>>,
    dirty: Arc<Mutex<Vec<usize>>>,
    waker: Arc<Waker>,
    next: std::sync::atomic::AtomicUsize,
}

static HUB: OnceLock<Option<Hub>> = OnceLock::new();

fn hub() -> Option<&'static Hub> {
    HUB.get_or_init(|| {
        let poll = Poll::new().ok()?;
        let waker = Arc::new(Waker::new(poll.registry(), WOKEN).ok()?);
        // Hands links already opened past `replay::suppressed` to the hub thread.
        let (arrivals, arrived) = channel();
        let dirty = Arc::new(Mutex::new(Vec::new()));
        let marks = dirty.clone();
        std::thread::Builder::new()
            .name("balaur-websocket".into())
            .spawn(move || serve(poll, &arrived, &marks))
            .ok()?;
        Some(Hub {
            arrivals: Mutex::new(arrivals),
            dirty,
            waker,
            next: std::sync::atomic::AtomicUsize::new(0),
        })
    })
    .as_ref()
}

/// Serve `link` from the hub until it ends, its queue moved off `worker`.
/// Answers the link's end event at once when there is no hub to serve it.
pub(crate) fn adopt(link: Link, worker: Worker<SocketCommand>) -> Option<SocketEvent> {
    let Some(hub) = hub() else {
        return Some(failed(link.socket, "no thread to serve the socket".into()));
    };
    let id = hub.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let (dirty, waker) = (hub.dirty.clone(), hub.waker.clone());
    let commands = worker.hand_off(Arc::new(move || {
        dirty
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(id);
        let _ = waker.wake();
    }));
    let socket = link.socket;
    let sent = hub
        .arrivals
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .send((id, link, commands));
    if sent.is_err() {
        return Some(failed(socket, "the socket thread is gone".into()));
    }
    let _ = hub.waker.wake();
    None
}

// Once open, a link that breaks was cut.
fn failed(socket: u64, reason: String) -> SocketEvent {
    SocketEvent::Failed {
        socket,
        reason,
        status: None,
        retry_after: None,
        cause: balaur_core::handler::cause::RESET.into(),
    }
}

fn serve(
    mut poll: Poll,
    arrived: &Receiver<(usize, Link, Receiver<SocketCommand>)>,
    dirty: &Mutex<Vec<usize>>,
) {
    // By id, so links that end together end in the same order every run.
    let mut links: BTreeMap<usize, Served> = BTreeMap::new();
    let mut ready = Events::with_capacity(256);
    loop {
        let mut due: Vec<usize> = Vec::new();
        for (id, link, commands) in arrived.try_iter() {
            let mut served = Served {
                link,
                commands,
                inbox: Inbox::default(),
                closing: false,
                closed_at: None,
            };
            if let Some(end) = admit(&poll, id, &mut served) {
                end_link(&poll, served, end);
                continue;
            }
            links.insert(id, served);
            due.push(id);
        }
        due.extend(
            dirty
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .drain(..),
        );
        due.extend(
            ready
                .iter()
                .map(|event| event.token().0)
                .filter(|&id| id != WOKEN.0),
        );
        // A closing link is stepped every pass, so its grace runs out on time.
        due.extend(links.iter().filter(|(_, l)| l.closing).map(|(&id, _)| id));
        due.sort_unstable();
        due.dedup();
        for id in due {
            let Some(served) = links.get_mut(&id) else {
                continue;
            };
            if let Some(end) = step(served)
                && let Some(served) = links.remove(&id)
            {
                end_link(&poll, served, end);
            }
        }
        let wait = links
            .values()
            .filter_map(|l| l.closed_at)
            .map(|at| CLOSE_GRACE.saturating_sub(at.elapsed()))
            .min();
        if let Err(err) = poll.poll(&mut ready, wait)
            && err.kind() != std::io::ErrorKind::Interrupted
        {
            for (_, served) in std::mem::take(&mut links) {
                let end = Ended::With(failed(
                    served.link.socket,
                    format!("waiting on the socket: {err}"),
                ));
                end_link(&poll, served, end);
            }
            return;
        }
    }
}

/// Register a new link and send what it queued during the handshake; `Some`
/// when it ended there.
fn admit(poll: &Poll, id: usize, served: &mut Served) -> Option<Ended> {
    let socket = served.link.socket;
    let registered = tcp_of(served.link.connection.get_mut()).and_then(|tcp| {
        poll.registry()
            .register(tcp, Token(id), Interest::READABLE | Interest::WRITABLE)
    });
    if let Err(err) = registered {
        return Some(Ended::With(failed(
            socket,
            format!("the socket would not register: {err}"),
        )));
    }
    for command in std::mem::take(&mut served.link.held) {
        let link = &mut served.link;
        match obey(
            &mut link.connection,
            &mut link.deflate,
            &mut served.closing,
            command,
            &link.trace,
        ) {
            Ok(()) => {}
            Err(err) if err.is::<Abandoned>() => return Some(Ended::Abandoned),
            Err(err) => return Some(Ended::With(failed(socket, format!("{err:#}")))),
        }
    }
    None
}

/// One pass over a link: send what the engine queued, push out what a full
/// socket held back, and read until the socket has nothing. mio wakes a
/// source once per change, so a pass that stopped short would sleep through
/// data already there. `Some` when the link ended, and how.
#[allow(
    clippy::disallowed_methods,
    reason = "how long a close has waited for the peer; never a simulation input"
)]
fn step(served: &mut Served) -> Option<Ended> {
    let link = &mut served.link;
    let socket = link.socket;
    match drain_commands(
        &mut link.connection,
        &mut link.deflate,
        &mut served.closing,
        &served.commands,
        &link.trace,
    ) {
        Ok(()) => {}
        Err(err) if err.is::<Abandoned>() => return Some(Ended::Abandoned),
        Err(err) => return Some(Ended::With(failed(socket, format!("{err:#}")))),
    }
    if let Err(err) = pending_ok(link.connection.flush()) {
        return Some(Ended::With(failed(socket, err.to_string())));
    }
    let reading = Reading {
        socket,
        inbox: &mut served.inbox,
        deflate: &mut link.deflate,
        closing: served.closing,
        events: &link.events,
        trace: &link.trace,
    };
    if let Some(event) = read_all(&mut link.connection, reading) {
        return Some(Ended::With(event));
    }
    if served.closing {
        let since = *served.closed_at.get_or_insert_with(Instant::now);
        if since.elapsed() >= CLOSE_GRACE {
            return Some(Ended::With(SocketEvent::Closed {
                socket,
                code: ABNORMAL,
                reason: String::from("the peer never answered the close"),
            }));
        }
    }
    None
}

/// How a link ended: dropped by the engine, which hears nothing more, or
/// with an event to report.
enum Ended {
    Abandoned,
    With(SocketEvent),
}

fn end_link(poll: &Poll, mut served: Served, end: Ended) {
    use balaur_core::traffic::outcome;
    if let Ok(tcp) = tcp_of(served.link.connection.get_mut()) {
        let _ = poll.registry().deregister(tcp);
    }
    match &end {
        Ended::Abandoned => served.link.trace.ended(outcome::CANCELLED, None),
        Ended::With(SocketEvent::Failed { cause, .. }) => {
            served.link.trace.ended(outcome::ERROR, Some(cause));
        }
        Ended::With(_) => served.link.trace.ended(outcome::CLOSED, None),
    }
    if let Ended::With(event) = end {
        balaur_core::replay::report(&served.link.events, event);
    }
}
