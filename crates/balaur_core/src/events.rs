//! Named events between scripts, in the frame-scoped shape everything else
//! uses.
//!
//! `node.call` reaches a script that the caller already holds a node for,
//! which is the wrong shape for "a player died" — the thing that happened
//! does not know who cares. A subscriber records itself against a name, an
//! emitter names the event and a payload, and a core system delivers.
//!
//! **An emitter may be named on both ends.** `node.emit` says the event came
//! from that node, and `subscribe` takes the node whose events it wants; a
//! subscription with no emitter hears the name from anyone. Naming one is
//! what keeps a hundred emitters of `hit` from waking a hundred handlers
//! apiece: the emitter is part of the key, so delivery is a lookup rather
//! than a scan.
//!
//! **Delivery is a frame later, at one point in the frame.** The pump runs at
//! the top of `Stage::Update`, before the script tick, so everything emitted
//! during frame N reaches its subscribers at the start of frame N+1, in
//! emission order and then subscription order. Delivering inside the emitting
//! call would put a handler in the middle of another script's `update`, where
//! it could free the node being ticked.
//!
//! Nothing here is recorded for replay: an emit comes from a script, and a
//! replay re-runs the script, which emits again.

use balaur_script::{Effect, Module, NodeId, Value};
use smol_str::SmolStr;

use crate::collections::DetHashMap;
use crate::engine::Engine;
use crate::hecs::Entity;

mod declared;
mod heard;
mod observers;
pub use declared::{
    Announced, Declared, HANDLER_PREFIX, HEARING, MODULE, MODULE_EVENT_SUFFIX, Names, SAID,
    SENDING, Said, declare, declare_on_nodes, names, on_nodes, said,
};
use heard::{
    Delivery, own_rows, record, recording, row_senders, rows_deliver, rows_hearing, say_delivered,
};
pub use heard::{hearers, rows_hear};
pub use observers::{Observed, ObserverFn, ObserverId, Observers, bubble, observe, unobserve};

const EMIT: &str = "emit";
const LISTEN: &str = "listen";
const NEXT: &str = "next";
const STOP_LISTENING: &str = "stop_listening";
const HEARERS: &str = "hearers";

use crate::vocabulary::words::hearing as how;

/// A subscriber, and where it falls in subscription order.
///
/// The counter is handed out across every bucket rather than within one, so
/// merging the emitter's subscribers with the catch-all's restores the order
/// the subscriptions were actually made in. Handlers run in subscription
/// order is then one rule, not one rule and an exception for naming an
/// emitter.
struct Listener {
    entity: Entity,
    seq: u64,
    /// Handed to the handler after the payload and the source.
    data: Value,
}

/// One event waiting for the pump.
struct Queued {
    name: SmolStr,
    from: Option<Entity>,
    payload: Value,
    /// Sent by [`announce`], which already ran the emitter's rows and its own
    /// hook, so the pump skips both.
    announced: bool,
    /// Said for the emitter's own subscribers alone: the catch-all hears a
    /// whole one of its own (`changed` under a root).
    scoped: bool,
    /// The event whose handler sent this one: none for one sent outside a
    /// delivery.
    cause: Option<Cause>,
}

/// What an event was sent in the middle of delivering.
#[derive(Clone, Debug)]
struct Cause {
    name: SmolStr,
    from: Option<Entity>,
    /// The chain it belongs to: the first event in it sent outside a delivery.
    chain: u64,
}

/// Who hears what, what is waiting, and what the last pump handed over.
#[derive(Default)]
pub struct EventState {
    /// Subscribers by event name and the emitter they asked for, `None`
    /// being every emitter. Each bucket is in ascending `seq`, since a
    /// subscription only ever pushes.
    /// Keyed on an inline string: an event name is short, so a pump looks a
    /// bucket up without building a `String` to do it.
    listeners: DetHashMap<(SmolStr, Option<Entity>), Vec<Listener>>,
    /// The nodes carrying a row that hears another node's event, by the
    /// event's name: matched against the sender at the pump.
    rows: DetHashMap<SmolStr, Vec<Entity>>,
    /// Handed out in subscription order and never reused.
    next_seq: u64,
    /// Emitted since the last pump, in emission order.
    queued: Vec<Queued>,
    /// What the last pump delivered, with the emitter each came from, until
    /// the next one replaces it. This is what `delivered` reads, so asking
    /// and being called see the same frame.
    delivered: DetHashMap<SmolStr, Vec<(Option<Entity>, Value)>>,
    /// Tokens parked on the next delivery of a name, from one emitter or,
    /// `None`, from any: what a script's `await` on an event is.
    waiters: Vec<(SmolStr, Option<Entity>, u64)>,
    /// The log's running count at the last pump, for [`LOGGED`].
    logs_seen: u64,
    /// The asset cache's generation at the last pump, for [`ASSETS_RELOADED`].
    assets_seen: u64,
    /// Where a script was stopped at the last pump, for [`DEBUGGER_STOPPED`].
    stop_seen: Option<balaur_script::Pause>,
    /// Whether the last word about a stop was [`DEBUGGER_STOPPED`], so the
    /// script going on is said once, as [`DEBUGGER_RESUMED`].
    stop_told: bool,
    /// The replay player's state at the last pump, for [`REPLAY_STATE_CHANGED`].
    replay_seen: crate::replay::PlayState,
    /// Whose hearers changed, one for each [`watch_hearers`], for a plugin
    /// paying for an event only where it is heard.
    hearers: Vec<Hearers>,
    /// The event the pump is handing over now, which whatever its handlers
    /// send was caused by.
    delivering: Option<Cause>,
    /// Pumps run, which a [`DELIVERED`] entry is stamped with.
    pumps: u64,
    /// Whether anything listens for [`DELIVERED`], asked at each pump.
    recording: bool,
    /// What was handed over since [`DELIVERED`] was last said, while recording.
    deliveries: Vec<Delivery>,
    /// The last chain handed a number, see [`Cause::chain`].
    chains: u64,
    /// How many events each chain has queued since the last pump.
    widths: DetHashMap<u64, u32>,
    /// Whether a node was freed since the last [`sweep`], which has nothing
    /// to drop otherwise.
    freed: bool,
}

impl EventState {
    /// Queue `event` as the delivery under way caused it, unless its chain
    /// already queued `limit` since the last pump: then it is dropped, and the
    /// first drop of a pump is said.
    fn push(&mut self, mut event: Queued, limit: u32) {
        event.cause.clone_from(&self.delivering);
        if let Some(cause) = &event.cause
            && limit > 0
        {
            let width = self.widths.entry(cause.chain).or_default();
            *width += 1;
            if *width > limit {
                if *width == limit + 1 {
                    tracing::warn!(
                        "`{}` dropped: handlers of one chain, started by `{}`, sent more than \
                         {limit} events in a frame, so the chain grows each frame \
                         ([events] chain_limit)",
                        event.name,
                        cause.name
                    );
                }
                return;
            }
        }
        self.queued.push(event);
    }

    /// The chain each of `queued` belongs to: its cause's, or a new one.
    fn chains_of(&mut self, queued: &[Queued]) -> Vec<u64> {
        queued
            .iter()
            .map(|event| {
                event.cause.as_ref().map_or_else(
                    || {
                        self.chains += 1;
                        self.chains
                    },
                    |cause| cause.chain,
                )
            })
            .collect()
    }

    /// Mark what is delivered next, so the events its handlers send join its
    /// chain.
    fn deliver(&mut self, name: &SmolStr, from: Option<Entity>, chain: u64) {
        self.delivering = Some(Cause {
            name: name.clone(),
            from,
            chain,
        });
    }
}

/// How many events one chain may send in a frame, `[events] chain_limit`.
fn chain_limit(eng: &Engine) -> u32 {
    crate::settings::get(eng, CHAIN_LIMIT)
        .and_then(|v| v.as_integer())
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or_default()
}

const CHAIN_LIMIT: &str = "events/chain_limit";

/// What one [`watch_hearers`] has not yet been told.
#[derive(Default)]
struct Hearers {
    /// The events it watches; a listener for another is not its news.
    watched: Vec<&'static str>,
    /// Somebody began to listen for a watched event from anyone.
    everyone: bool,
    nodes: Vec<Entity>,
}

impl EventState {
    /// Who hears `name` from `from` changed: somebody began or stopped.
    fn listening(&mut self, name: &str, from: Option<Entity>) {
        for hearers in &mut self.hearers {
            if hearers.watched.contains(&name) {
                match from {
                    Some(node) => hearers.nodes.push(node),
                    None => hearers.everyone = true,
                }
            }
        }
    }
}

/// Names one [`watch_hearers`], to ask what it has since been told.
#[derive(Clone, Copy, Debug)]
pub struct HearerWatch(usize);

/// Keep track of which nodes' hearers of `names` may have changed, until
/// [`take_changed_hearers`] is asked. For an event that costs a plugin
/// something to raise.
pub fn watch_hearers(eng: &Engine, names: &[&'static str]) -> HearerWatch {
    let state = eng.resource::<EventState>();
    let mut state = state.borrow_mut();
    state.hearers.push(Hearers {
        watched: names.to_vec(),
        ..Hearers::default()
    });
    HearerWatch(state.hearers.len() - 1)
}

/// `node` may hear differently now: a script came onto it, or a row, or what a
/// watcher charges for was built on it.
pub fn hearers_may_have_changed(eng: &Engine, node: Entity) {
    if let Some(state) = eng.try_resource::<EventState>() {
        for hearers in &mut state.borrow_mut().hearers {
            hearers.nodes.push(node);
        }
    }
}

/// The nodes whose hearers may have changed since `watch` last asked, one
/// each, in node order; `true` where that may be every node.
pub fn take_changed_hearers(eng: &Engine, watch: HearerWatch) -> (bool, Vec<Entity>) {
    let Some(state) = eng.try_resource::<EventState>() else {
        return (false, Vec::new());
    };
    let mut state = state.borrow_mut();
    let Some(hearers) = state.hearers.get_mut(watch.0) else {
        return (false, Vec::new());
    };
    let everyone = std::mem::take(&mut hearers.everyone);
    let mut nodes = std::mem::take(&mut hearers.nodes);
    nodes.sort_unstable_by_key(|node| node.to_bits());
    nodes.dedup();
    (everyone, nodes)
}

/// Whether anything hears `name` said from `node`: its script's hook, one of
/// its rows, an observer, a listener or a waiter on it or on anyone.
#[must_use]
pub fn is_heard(eng: &Engine, node: Entity, name: &str) -> bool {
    if is_heard_on(eng, node, name)
        || observers::watched(eng, None, name)
        || rows_hearing(eng, name).0
    {
        return true;
    }
    let Some(state) = eng.try_resource::<EventState>() else {
        return false;
    };
    let state = state.borrow();
    state
        .listeners
        .get(&(SmolStr::new(name), None))
        .is_some_and(|held| !held.is_empty())
        || state
            .waiters
            .iter()
            .any(|(heard, from, _)| heard == name && from.is_none())
}

/// Whether anything asks to hear `name` from `node` itself: its script's hook,
/// one of its rows, an observer, or a listener or a waiter naming it. Not one
/// hearing the name from anyone, which says nothing about this node.
#[must_use]
pub fn is_heard_on(eng: &Engine, node: Entity, name: &str) -> bool {
    // Most nodes carry neither, and finding a script's instance is a walk.
    {
        let world = eng.world();
        let scripted = world.get::<&crate::scene::NodeScript>(node).is_ok();
        if scripted
            && eng.script_host().is_some_and(|host| {
                host.has_method(crate::node_id_of(node), &crate::hooks::hook_of(name))
            })
        {
            return true;
        }
        if world
            .get::<&crate::bindings::Bindings>(node)
            .is_ok_and(|rows| rows.rows.iter().any(|one| row_answers(&one.event, name)))
        {
            return true;
        }
    }
    if observers::watched(eng, Some(node), name) || rows_hearing(eng, name).1.contains(&node) {
        return true;
    }
    let Some(state) = eng.try_resource::<EventState>() else {
        return false;
    };
    let state = state.borrow();
    state
        .listeners
        .get(&(SmolStr::new(name), Some(node)))
        .is_some_and(|held| !held.is_empty())
        || state
            .waiters
            .iter()
            .any(|(heard, from, _)| heard == name && *from == Some(node))
}

/// What the log says from no node when lines arrived since the last pump,
/// with its running count: what an editor's log view listens for instead of
/// reading the buffer each frame. Queued only while someone listens.
pub const LOGGED: &str = "logged";

/// What a run says from no node when a script call failed, with
/// `{ message }`: the error as the log has it. Queued only while someone
/// listens from anyone; a failure in its own handler is not said again.
pub const SCRIPT_ERROR: &str = "script_error";

/// What the asset cache says from no node when a file it holds was reloaded
/// or declared stale since the last pump, with its generation: what an
/// editor's file views listen for. Queued only while someone listens.
pub const ASSETS_RELOADED: &str = "assets_reloaded";

/// What a run says from no node when a burst of file writes under a
/// directory `engine::watch` follows has ended: a list of the paths, spelled
/// from that directory as it was named, a file written by this run included.
/// Empty when the watcher lost count, so anything may have changed. Said too
/// when files a browser tab had not loaded arrive, as their absolute paths.
pub const FILES_CHANGED: &str = "files_changed";

/// What the debugger says from no node when a script stopped, or stopped
/// somewhere else, since the last pump, with where it is stopped: what an
/// editor's debugger view listens for instead of asking. A stop after a
/// `resume` is new even where it is the same line again.
pub const DEBUGGER_STOPPED: &str = "debugger_stopped";

/// What the debugger says from no node, with nil, when the script it last
/// said was stopped went on.
pub const DEBUGGER_RESUMED: &str = "debugger_resumed";

/// What the replay player says from no node when its state moved since the
/// last pump, with the state it is in: a recording loaded, played, paused,
/// sought, run out or unloaded. What a session view listens for instead of
/// reading `replay::state` each frame. Only a replaying run says it.
pub const REPLAY_STATE_CHANGED: &str = "replay_state_changed";

/// What the scene says from no node when a write changed it since the last
/// pump: a list of `{node, kind, ..}` maps, one for each node and component
/// however often it was written (`crate::changes`). `kind` is `component`
/// (with `component` and `properties`, nil for the whole component),
/// `attached` and `removed` (with `component`), `added`, `freed` and `moved` (with
/// `parent`), or `renamed` (with `was`). Kept only while someone listens,
/// from the frame after the first listener. Heard from a node, it is said
/// from that node with the entries under it alone: a tool editing one scene
/// hears that scene, not its own widgets.
pub const CHANGED: &str = "changed";

/// What the event system says from no node, while someone listens, with each
/// hearer the last pump handed an event: a list of `{ event, from, to, how,
/// pump, cause, cause_from }` maps. `how` is `hook`, `row`, `listen` or
/// `await` (`to` nil), and `cause` is the event whose handler sent this one,
/// nil for none. Heard from a node, it lists what that node and the nodes
/// under it sent. It never lists itself.
pub const DELIVERED: &str = "events_delivered";

/// A token `task.wait` parks on until `name` is next delivered, from `from`
/// or from anyone, and wakes with that event's payload.
pub fn next(eng: &Engine, name: &str, from: Option<Entity>) -> u64 {
    let token = eng.next_token();
    let state = eng.resource::<EventState>();
    let mut state = state.borrow_mut();
    state.listening(name, from);
    state.waiters.push((name.into(), from, token));
    token
}

/// Hear `name` on this node, through its script's `on_<name>` method.
///
/// `from` is the node whose events to hear, or `None` for every emitter.
/// Subscribing twice is once: a handler called twice for one event would be
/// a bug nobody writing the second call intended. Subscribing to the same
/// name once with an emitter and once without is two subscriptions, and
/// deliberately so — the second is the catch-all.
pub fn subscribe(eng: &Engine, entity: Entity, name: &str, from: Option<Entity>, data: Value) {
    let state = eng.resource::<EventState>();
    let mut state = state.borrow_mut();
    state.listening(name, from);
    let seq = state.next_seq;
    let listeners = state.listeners.entry((name.into(), from)).or_default();
    if let Some(listener) = listeners.iter_mut().find(|l| l.entity == entity) {
        listener.data = data;
        return;
    }
    listeners.push(Listener { entity, seq, data });
    state.next_seq += 1;
}

/// Stop hearing `name` from `from`, which must be the emitter subscribed with.
pub fn unsubscribe(eng: &Engine, entity: Entity, name: &str, from: Option<Entity>) {
    let state = eng.resource::<EventState>();
    let mut state = state.borrow_mut();
    if let Some(listeners) = state.listeners.get_mut(&(name.into(), from)) {
        listeners.retain(|l| l.entity != entity);
    }
    state.listening(name, from);
}

/// The nodes someone listens to `name` from, for an engine that says `name`
/// only where it is heard: a widget's `resized` is worth nothing unheard.
pub fn listened_on(eng: &Engine, name: &str) -> Vec<Entity> {
    let mut on: Vec<Entity> = eng
        .try_resource::<EventState>()
        .map_or_else(Vec::new, |state| {
            state
                .borrow()
                .listeners
                .keys()
                .filter(|(heard, _)| heard == name)
                .filter_map(|(_, from)| *from)
                .collect()
        });
    for sender in rows_hearing(eng, name).1 {
        if !on.contains(&sender) {
            on.push(sender);
        }
    }
    on
}

/// Whether anyone listens to `name` from anyone.
pub fn heard(eng: &Engine, name: &str) -> bool {
    eng.try_resource::<EventState>().is_some_and(|state| {
        state
            .borrow()
            .listeners
            .contains_key(&(SmolStr::new(name), None))
    }) || rows_hearing(eng, name).0
}

/// Queue an event from no particular node, for the next pump.
pub fn emit(eng: &Engine, name: &str, payload: Value) {
    queue(eng, name, None, payload);
}

/// Queue an event from `from`, for the next pump.
///
/// Reaches whoever subscribed to `name` on this node, and whoever subscribed
/// to `name` from anyone.
pub fn emit_from(eng: &Engine, from: Entity, name: &str, payload: Value) {
    queue(eng, name, Some(from), payload);
}

fn queue(eng: &Engine, name: &str, from: Option<Entity>, payload: Value) {
    let limit = chain_limit(eng);
    let state = eng.resource::<EventState>();
    state.borrow_mut().push(
        Queued {
            name: name.into(),
            from,
            payload,
            announced: false,
            scoped: false,
            cause: None,
        },
        limit,
    );
    // Delivered at the next pump, which a loop sleeping under
    // `low_processor` would otherwise not run until some input came.
    crate::wake::wake();
}

/// An engine event on a node, heard every way at once: its Rust observers
/// ([`observe`]), the node's rows and its own `on_<name>(payload, source)`
/// now, its subscribers and awaiters at the next pump. `source` is the node.
///
/// A name in [`crate::hooks::BINDABLE`] runs the rows spelled with that name;
/// any other runs the `emitted:<name>` rows. Observers run first, then rows,
/// then the hook, as they do for a pointer event, so each sees the world the
/// one before left.
pub fn announce(eng: &Engine, entity: Entity, name: &str, mut payload: Value) {
    observers::run(eng, entity, name, &payload);
    let cause = recording(eng)
        .then(|| eng.resource::<EventState>().borrow().delivering.clone())
        .flatten();
    // Most nodes carry no rows, and spelling the row's event costs an allocation.
    if eng
        .world()
        .get::<&crate::bindings::Bindings>(entity)
        .is_ok()
        && crate::bindings::fire(
            eng,
            entity,
            &row_event(name),
            std::slice::from_ref(&payload),
        )
    {
        record(
            eng,
            (name, Some(entity)),
            Some(entity),
            how::ROW,
            cause.as_ref(),
        );
    }
    if let Some(host) = eng.script_host() {
        let node = crate::node_id_of(entity);
        let hook = crate::hooks::hook_of(name);
        // Asked first: most announcing nodes have no hook to build a call for.
        if host.has_method(node, &hook) {
            record(
                eng,
                (name, Some(entity)),
                Some(entity),
                how::HOOK,
                cause.as_ref(),
            );
            // Lent to the hook and taken back: the queue below still carries it.
            let mut args = [
                std::mem::replace(&mut payload, Value::Nil),
                Value::Node(node.0),
            ];
            host.call_on(node, &hook, &args);
            payload = std::mem::replace(&mut args[0], Value::Nil);
        }
    }
    // A bare engine, with no event system installed, has nobody to queue for.
    let Some(state) = eng.try_resource::<EventState>() else {
        return;
    };
    let limit = chain_limit(eng);
    state.borrow_mut().push(
        Queued {
            name: name.into(),
            from: Some(entity),
            payload,
            announced: true,
            scoped: false,
            cause: None,
        },
        limit,
    );
    crate::wake::wake();
}

/// Whether a row spelled `event` answers `name`: [`row_event`] with no spelling built.
fn row_answers(event: &str, name: &str) -> bool {
    if crate::hooks::BINDABLE.contains(&name) {
        event == name
    } else {
        event.strip_prefix(crate::hooks::EMITTED) == Some(name)
    }
}

/// The binding event a row answers `name` with.
fn row_event(name: &str) -> String {
    if crate::hooks::BINDABLE.contains(&name) {
        name.to_string()
    } else {
        format!("{}{name}", crate::hooks::EMITTED)
    }
}

/// What the last pump delivered under `name`, whoever emitted it, in
/// emission order.
#[must_use]
pub fn delivered(eng: &Engine, name: &str) -> Vec<Value> {
    let state = eng.resource::<EventState>();
    let state = state.borrow();
    state.delivered.get(name).map_or_else(Vec::new, |found| {
        found
            .iter()
            // copy: the caller keeps the payloads past the next pump.
            .map(|(_, payload)| payload.clone())
            .collect()
    })
}

/// What the last pump delivered under `name` from `from`, in emission order.
#[must_use]
pub fn delivered_from(eng: &Engine, from: Entity, name: &str) -> Vec<Value> {
    let state = eng.resource::<EventState>();
    let state = state.borrow();
    state.delivered.get(name).map_or_else(Vec::new, |found| {
        found
            .iter()
            .filter(|(emitter, _)| *emitter == Some(from))
            // copy: the caller keeps the payloads past the next pump.
            .map(|(_, payload)| payload.clone())
            .collect()
    })
}

/// Deliver everything queued, then hold it for `delivered` until the next pump.
///
/// Registered before the script tick, so a handler runs at a point in the
/// frame where nothing is mid-iteration.
/// Forget the stop the last pump saw, as a `resume` lets it go: the next one
/// is heard even where a loop stops on the same line with the same locals.
pub fn resumed(eng: &Engine) {
    if let Some(state) = eng.try_resource::<EventState>() {
        state.borrow_mut().stop_seen = None;
    }
}

/// Queue `name` from no node with what `payload` makes, where anyone listens
/// for it from anyone: a change the engine only notices, which nobody need
/// pay for unheard.
fn say_if_heard(
    eng: &Engine,
    state: &mut EventState,
    name: &'static str,
    payload: impl FnOnce() -> Value,
) {
    if state
        .listeners
        .contains_key(&(SmolStr::new_static(name), None))
        || row_senders(eng, state.rows.get(name), name).0
    {
        state.queued.push(Queued {
            name: name.into(),
            from: None,
            payload: payload(),
            announced: false,
            scoped: false,
            cause: None,
        });
    }
}

fn count(n: u64) -> Value {
    Value::Int(i64::try_from(n).unwrap_or(i64::MAX))
}

/// What moved that nobody emitted: lines logged, a file reloaded, a script
/// stopped or let go, playback moved, the scene written. Each is said once,
/// at the pump after it moved.
fn notice(eng: &Engine, state: &mut EventState, stop: Option<balaur_script::Pause>) {
    let logs = crate::logbuf::total();
    if logs != state.logs_seen {
        state.logs_seen = logs;
        say_if_heard(eng, state, LOGGED, || count(logs));
    }
    let assets = crate::assets::generation(eng);
    if assets != state.assets_seen {
        state.assets_seen = assets;
        say_if_heard(eng, state, ASSETS_RELOADED, || count(assets));
    }
    if stop != state.stop_seen {
        if let Some(at) = &stop {
            say_if_heard(eng, state, DEBUGGER_STOPPED, || at.to_value());
            state.stop_told = true;
        }
        state.stop_seen = stop;
    }
    if state.stop_seen.is_none() && state.stop_told {
        say_if_heard(eng, state, DEBUGGER_RESUMED, || Value::Nil);
        state.stop_told = false;
    }
    let playback = eng
        .try_resource::<crate::replay::ReplayPlayer>()
        .map_or_else(Default::default, |player| player.borrow().state);
    if playback != state.replay_seen {
        state.replay_seen = playback;
        say_if_heard(eng, state, REPLAY_STATE_CHANGED, || {
            Value::Str(playback.name().into())
        });
    }
    // Once for each scope it is heard from: all of it, or a root's.
    let mut scopes: Vec<Option<Entity>> = state
        .listeners
        .iter()
        .filter(|((name, _), heard)| name == CHANGED && !heard.is_empty())
        .map(|((_, from), _)| *from)
        .collect();
    let (anyone, senders) = row_senders(eng, state.rows.get(CHANGED), CHANGED);
    for scope in senders.into_iter().map(Some).chain(anyone.then_some(None)) {
        if !scopes.contains(&scope) {
            scopes.push(scope);
        }
    }
    say_delivered(eng, state);
    for (scope, changed) in crate::changes::take(eng, &scopes) {
        state.queued.push(Queued {
            name: CHANGED.into(),
            from: scope,
            payload: changed,
            announced: false,
            scoped: scope.is_some(),
            cause: None,
        });
    }
}

// Who hears `name` from `from`: the emitter's own subscribers and, unless the
// event was said for them alone, the catch-all's, merged on the sequence they
// subscribed at. Both buckets ascend already, so this is a walk, not a sort.
fn hearing(
    eng: &Engine,
    name: &SmolStr,
    from: Option<Entity>,
    announced: bool,
    scoped: bool,
) -> Vec<(Entity, Value)> {
    let state = eng.resource::<EventState>();
    let state = state.borrow();
    let mut targeted = from
        .and_then(|from| state.listeners.get(&(name.clone(), Some(from))))
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .peekable();
    let mut any = state
        .listeners
        .get(&(name.clone(), None))
        .filter(|_| !scoped)
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .peekable();
    let mut merged = Vec::with_capacity(targeted.len() + any.len());
    loop {
        let next = match (targeted.peek(), any.peek()) {
            (Some(t), Some(a)) if t.seq <= a.seq => targeted.next(),
            (Some(_), None) => targeted.next(),
            (None, None) => break,
            _ => any.next(),
        };
        // An announced event already called the emitter's own hook.
        if let Some(listener) = next
            && !(announced && Some(listener.entity) == from)
        {
            merged.push((listener.entity, listener.data.clone()));
        }
    }
    merged
}

pub(crate) fn pump_system(eng: &Engine, _dt: f32) {
    // Asked before the state is borrowed: the host keeps its own.
    let stop = eng.script_host().and_then(|host| host.paused());
    let (queued, chains) = {
        let state = eng.resource::<EventState>();
        let mut state = state.borrow_mut();
        state.delivered.clear();
        notice(eng, &mut state, stop);
        state.widths.clear();
        let queued = std::mem::take(&mut state.queued);
        let chains = state.chains_of(&queued);
        (queued, chains)
    };
    wake_orphans(eng);
    if queued.is_empty() {
        return;
    }
    own_rows(eng, &queued, &chains);
    // Recorded with no script host too, so `delivered` answers a tool the same.
    let host = eng.script_host();
    sweep(eng);
    for (
        Queued {
            name,
            from,
            mut payload,
            announced,
            scoped,
            cause,
        },
        chain,
    ) in queued.into_iter().zip(chains)
    {
        eng.resource::<EventState>()
            .borrow_mut()
            .deliver(&name, from, chain);
        rows_deliver(eng, (&name, from), scoped, &payload, cause.as_ref());
        let listeners = hearing(eng, &name, from, announced, scoped);
        if let Some(host) = &host
            && !listeners.is_empty()
        {
            let method = crate::hooks::hook_of(&name);
            // The payload, who said it (nil for an event from no node), then
            // the listener's data.
            let source = from.map_or(Value::Nil, |from| Value::Node(crate::node_id_of(from).0));
            // Lent to every listener and taken back for the tasks woken below.
            let mut args = [
                std::mem::replace(&mut payload, Value::Nil),
                source,
                Value::Nil,
            ];
            for (entity, data) in listeners {
                args[2] = data;
                record(
                    eng,
                    (&name, from),
                    Some(entity),
                    how::LISTEN,
                    cause.as_ref(),
                );
                host.call_on(crate::node_id_of(entity), &method, &args);
            }
            payload = std::mem::replace(&mut args[0], Value::Nil);
        }
        // Every task parked on this event resumes with it, once.
        let woken: Vec<u64> = if host.is_none() {
            Vec::new()
        } else {
            let state = eng.resource::<EventState>();
            let mut state = state.borrow_mut();
            let mut woken = Vec::new();
            state.waiters.retain(|(waited, emitter, token)| {
                let hit = *waited == name
                    && match emitter {
                        None => !scoped,
                        Some(e) => Some(*e) == from,
                    };
                if hit {
                    woken.push(*token);
                }
                !hit
            });
            // A waiter gone is a hearer fewer on the node it named.
            if !woken.is_empty() {
                state.listening(&name, from);
            }
            woken
        };
        for _ in &woken {
            record(eng, (&name, from), None, how::AWAIT, cause.as_ref());
        }
        if let Some(host) = &host {
            for token in woken {
                // copy: the event is kept as delivered after its waiters wake.
                host.wake(token, payload.clone());
            }
        }
        let state = eng.resource::<EventState>();
        let mut state = state.borrow_mut();
        state.delivering = None;
        state
            .delivered
            .entry(name)
            .or_default()
            .push((from, payload));
    }
}

/// Wake with nil every wait on an event of a node that is gone: nothing will
/// ever say it.
fn wake_orphans(eng: &Engine) {
    let gone: Vec<u64> = {
        let state = eng.resource::<EventState>();
        let mut state = state.borrow_mut();
        if state.waiters.is_empty() {
            return;
        }
        let world = eng.world();
        let mut gone = Vec::new();
        state.waiters.retain(|(_, emitter, token)| {
            let orphan = emitter.is_some_and(|e| !world.contains(e));
            if orphan {
                gone.push(*token);
            }
            !orphan
        });
        gone
    };
    if let Some(host) = eng.script_host() {
        for token in gone {
            host.wake(token, Value::Nil);
        }
    }
}

/// Drop subscribers that have been freed, and buckets whose emitter has.
///
/// A freed emitter's bucket is inert rather than wrong — an entity id carries
/// a generation, so a recycled slot never matches the dead one — but nothing
/// would ever empty it, and a game that spawns and subscribes all session
/// would grow one bucket per emitter it outlived. It walks the maps only after
/// a node was freed ([`freed`]), on frames that are delivering anyway.
fn sweep(eng: &Engine) {
    let state = eng.resource::<EventState>();
    if !std::mem::take(&mut state.borrow_mut().freed) {
        return;
    }
    observers::sweep(eng);
    let mut state = state.borrow_mut();
    let world = eng.world();
    state.rows.retain(|_, holders| {
        holders.retain(|holder| world.contains(*holder));
        !holders.is_empty()
    });
    state.listeners.retain(|(_, from), listeners| {
        if from.is_some_and(|from| !world.contains(from)) {
            return false;
        }
        listeners.retain(|l| world.contains(l.entity));
        !listeners.is_empty()
    });
}

/// Nodes were freed: the next [`sweep`] has buckets to drop.
pub(crate) fn freed(eng: &Engine, _: &[Entity]) {
    if let Some(state) = eng.try_resource::<EventState>() {
        state.borrow_mut().freed = true;
    }
}

/// Declare `events.*`. Called from `engine_api::install_engine_api`, which is
/// where every other core module is declared.
pub fn install_events_api(m: &mut Module<Engine>) {
    m.module_doc(
        "Named events between scripts. A node hears its own events, and after `listen` another node's, as its `on_<name>(payload, source)` method; `node.emit` and `events.emit` send one.",
    );
    m.records(&[
        (
            "ListenOptions",
            "{ on_event: string? }",
            "How a socket calls its node: the method `on_event` names, else `on_<module>_event`.",
        ),
        (
            "Hearer",
            "{ event: string, by: node?, how: string, anyone: bool }",
            "One hearer of a node's event: the node that hears, nil for an `await`; `how` it hears, `hook`, `row`, `listen` or `await`; and whether it hears every sender.",
        ),
    ]);
    m.describe(&[
        (
            LISTEN,
            &[],
            "(node: node, name: string, from: node?, data: any)",
            "Hear an event on this node, as its script's `on_<name>(payload, source, data)`, `source` being the node that said it, or nil for one said from no node, and `data` what this call passed. Pass the node whose events to hear, or leave it out for every emitter. Listening twice is once, with the later `data`.",
        ),
        (
            HEARERS,
            &[],
            "(node: node) -> [Hearer]",
            "Who hears what the node sends, for a tool. Each event a hearer hears from every node is listed on every node.",
        ),
        (
            STOP_LISTENING,
            &[],
            "(node: node, name: string, from: node?)",
            "Stop hearing an event on this node, `from` being the emitter it listened with. Not an error when it never listened.",
        ),
        (
            EMIT,
            &[],
            "(name: string, payload: any?)",
            "Queue an event from no particular node, delivered at the top of the next frame's update to whoever listens for the name from anyone.",
        ),
        (
            NEXT,
            &[],
            "(name: string, from: node?) -> int",
            "A token for `task.wait` that wakes, with the payload, the next time the name is delivered from that node or, left out, from anyone: `let payload = task::wait(events::next(\"finished\", door)).await;`, a GDScript `await door.finished`. It wakes with nil once that node is freed.",
        ),
    ]);
    m.function(
        LISTEN,
        |eng: &Engine, (node, name, from, data): (NodeId, &str, Option<NodeId>, Value)| {
            let from = from.map(crate::entity_of).transpose()?;
            subscribe(eng, crate::entity_of(node)?, name, from, data);
            Ok(())
        },
    )
    .effect(Effect::Changes);
    m.function(HEARERS, |eng: &Engine, (node,): (NodeId,)| {
        Ok(Value::List(hearers(eng, crate::entity_of(node)?)))
    })
    .effect(Effect::Reads);
    m.function(
        STOP_LISTENING,
        |eng: &Engine, (node, name, from): (NodeId, &str, Option<NodeId>)| {
            let from = from.map(crate::entity_of).transpose()?;
            unsubscribe(eng, crate::entity_of(node)?, name, from);
            Ok(())
        },
    )
    .effect(Effect::Changes);
    m.function(
        EMIT,
        |eng: &Engine, (name, payload): (&str, Option<Value>)| {
            emit(eng, name, payload.unwrap_or(Value::Nil));
            Ok(())
        },
    )
    .effect(Effect::Changes);
    m.function(
        NEXT,
        |eng: &Engine, (name, from): (&str, Option<NodeId>)| {
            let from = from.map(crate::entity_of).transpose()?;
            Ok(i64::try_from(next(eng, name, from)).unwrap_or(i64::MAX))
        },
    )
    .effect(Effect::Changes);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn freeing_an_emitter_drops_its_listeners_at_the_next_sweep() {
        let eng = Engine::default();
        eng.insert_resource(EventState::default());
        crate::scene::on_freed(&eng, freed);
        let (emitter, hearer) = {
            let mut world = eng.world_mut();
            (world.spawn(()), world.spawn(()))
        };
        subscribe(&eng, hearer, "hit", Some(emitter), Value::Nil);
        sweep(&eng);
        assert_eq!(listened_on(&eng, "hit"), vec![emitter], "nothing was freed");
        crate::scene::free_node(&eng, emitter);
        sweep(&eng);
        assert!(listened_on(&eng, "hit").is_empty());
    }
}
