//! `multiplayer.*` for scripts.

use balaur_core::Engine;
use balaur_core::rollback::{self, PlayerId};
use balaur_script::{Effect, Module, Value};

use crate::options::Options;
use crate::vocabulary::words;
use crate::vocabulary::{Status, install_constants};
use crate::wire::Control;
use crate::{MultiplayerState, Phase, lobby, slot_value};

pub(crate) fn install(m: &mut Module<Engine>) {
    m.module_doc(
        "Host, join and play a rollback match. Set this machine's input with `set_input` and read every slot's with `rollback.input(slot)`; events are the `multiplayer_event` event: `events::listen(node, \"multiplayer_event\")`, heard as `on_multiplayer_event`, a map with a `kind`.",
    );
    m.records(RECORDS);
    m.describe(DOCS);
    install_constants(m);
    install_lifecycle(m);
    install_play(m);
}

const RECORDS: &[balaur_script::RecordDoc] = &[
    (
        "HostOptions",
        "{ transport: string?, address: string?, players: int?, scene: string?, depth: int?, timeout_seconds: float?, name: string?, token: string? }",
        "What `host` opens a match with, over the project's `[multiplayer]` table.",
    ),
    (
        "JoinOptions",
        "{ cert_hash: string?, name: string?, token: string?, timeout_seconds: float? }",
        "What `join` dials with: a self-signed host's `cert_hash`, this player's `name` and `token`, and how long it waits.",
    ),
    (
        "Hosted",
        "{ url: string, cert_hash: string?, transport: string }",
        "What a joiner needs of a host: where it listens, its certificate's hash when self-signed, and the transport.",
    ),
    (
        "Player",
        "{ slot: int, name: string, bot: bool, local: bool, status: string }",
        "One slot of a match, and whether it is a bot, this machine's own, and present as of the tick being simulated.",
    ),
    (
        "Stats",
        "{ rtt_ms: float, loss: float, bytes_in: int, bytes_out: int }",
        "The link a slot is reached over: its round trip, the share of packets lost, and the bytes either way.",
    ),
];

const DOCS: &[balaur_script::FnDoc] = &[
    (
        "host",
        &[],
        "(options: HostOptions?) -> Hosted",
        "Listen and take slot 0; answers `{ url, cert_hash, transport }`, what a joiner needs. Options over `[multiplayer]`: `transport`, `address`, `players`, `scene`, `depth`, `timeout_seconds`, `name`, `token`.",
    ),
    (
        "join",
        &[],
        "(url: string, options: JoinOptions?)",
        "Dial a host at a `ws://` or `https://` url; `connected` or `failed` follows. Options: `cert_hash` for a self-signed host, `name`, `token`, `timeout_seconds`.",
    ),
    (
        "start",
        &[],
        "() -> bool",
        "On a host, start with whoever is in rather than waiting for `players`; false when there is no lobby to start.",
    ),
    (
        "add_bot",
        &[],
        "(name: string?) -> int?",
        "On a host, a slot its own script plays with `set_input_for`; answers the slot, or nil when the lobby is full.",
    ),
    (
        "leave",
        &[],
        "()",
        "Say goodbye and go idle; a host leaving ends the match for everyone.",
    ),
    (
        "set_input",
        &[],
        "(value: any)",
        "What this machine's player does on the next tick, until set again; ignored while a tick re-runs.",
    ),
    (
        "set_input_for",
        &[],
        "(slot: int, value: any)",
        "The same for a bot slot this machine plays.",
    ),
    (
        "players",
        &[],
        "() -> [Player]",
        "Every slot as `{ slot, name, bot, local, status }`, `status` as of the tick being simulated.",
    ),
    (
        "local_player",
        &[],
        "() -> int?",
        "This machine's own slot, or nil before it has one.",
    ),
    (
        "role",
        &[],
        "() -> string?",
        "`ROLE_HOST` or `ROLE_CLIENT`, or nil when idle.",
    ),
    (
        "state",
        &[],
        "() -> string",
        "`STATE_IDLE`, `STATE_CONNECTING`, `STATE_LOBBY` or `STATE_PLAYING`.",
    ),
    (
        "tick",
        &[],
        "() -> int",
        "The match tick being simulated; what a match branches on instead of `engine.tick`.",
    ),
    (
        "settled_tick",
        &[],
        "() -> int",
        "The tick before which nothing can be rolled back any more.",
    ),
    (
        "stats",
        &[],
        "(slot: int) -> Stats?",
        "`{ rtt_ms, loss, bytes_in, bytes_out }` for the link a slot is reached over; nil for this machine's own. An observer: never simulate from it.",
    ),
];

fn state(eng: &Engine) -> std::rc::Rc<std::cell::RefCell<MultiplayerState>> {
    eng.resource::<MultiplayerState>()
}

fn install_lifecycle(m: &mut Module<Engine>) {
    m.function("host", |eng: &Engine, opts: Option<Value>| {
        let options = Options::read(eng, opts.as_ref())?;
        lobby::host(&mut state(eng).borrow_mut(), eng, options)
    })
    .effect(Effect::External);
    m.function(
        "join",
        |eng: &Engine, (url, opts): (String, Option<Value>)| {
            let options = Options::read(eng, opts.as_ref())?;
            lobby::join(&mut state(eng).borrow_mut(), eng, &url, options)?;
            Ok(Value::Nil)
        },
    )
    .effect(Effect::External);
    m.function("start", |eng: &Engine, (): ()| {
        Ok(Value::Bool(lobby::start(&mut state(eng).borrow_mut())))
    })
    .effect(Effect::External);
    m.function("add_bot", |eng: &Engine, name: Option<String>| {
        let name = name.unwrap_or_else(|| String::from("Bot"));
        let slot = lobby::add_bot(&mut state(eng).borrow_mut(), &name);
        Ok(slot.map_or(Value::Nil, slot_value))
    })
    .effect(Effect::External);
    m.function("leave", |eng: &Engine, (): ()| {
        leave(&mut state(eng).borrow_mut());
        Ok(Value::Nil)
    })
    .effect(Effect::External);
}

/// Leave whatever this machine is in. A match whose session the driver
/// holds right now is left between ticks.
fn leave(state: &mut MultiplayerState) {
    if !matches!(state.phase, Phase::Playing) {
        lobby::leave(state);
        if state.role.is_some() {
            state.reset();
            state.tell(
                crate::EventKind::Closed,
                vec![(
                    words::lobby::REASON,
                    Value::Str(String::from(words::api::LEFT)),
                )],
            );
        }
        return;
    }
    let Some(mut net) = state.net.take() else {
        state.leave_asked = true;
        return;
    };
    net.broadcast_control(&Control::Bye.to_value());
    net.close_all();
    state.reset();
    state.tell(
        crate::EventKind::Closed,
        vec![(
            words::lobby::REASON,
            Value::Str(String::from(words::api::LEFT)),
        )],
    );
}

fn install_play(m: &mut Module<Engine>) {
    // Read back through `rollback.input(slot)`, on the tick it lands on.
    m.function("set_input", |eng: &Engine, value: Value| {
        if !rollback::is_resimulating(eng) {
            let state = state(eng);
            let mut state = state.borrow_mut();
            if let Some(local) = state.local {
                state.pending.insert(local, value);
            }
        }
        Ok(Value::Nil)
    })
    .effect(Effect::External);
    // Read back through `rollback.input(slot)` too.
    m.function(
        "set_input_for",
        |eng: &Engine, (slot, value): (i64, Value)| {
            if !rollback::is_resimulating(eng)
                && let Ok(slot) = PlayerId::try_from(slot)
            {
                state(eng).borrow_mut().pending.insert(slot, value);
            }
            Ok(Value::Nil)
        },
    )
    .effect(Effect::External);
    m.function(words::options::PLAYERS, |eng: &Engine, (): ()| {
        Ok(players(eng))
    })
    .effect(Effect::Reads);
    m.function("local_player", |eng: &Engine, (): ()| {
        Ok(state(eng).borrow().local.map_or(Value::Nil, slot_value))
    })
    .effect(Effect::Reads);
    m.function("role", |eng: &Engine, (): ()| {
        Ok(state(eng)
            .borrow()
            .role
            .map_or(Value::Nil, |role| Value::Str(role.name().into())))
    })
    .effect(Effect::Reads);
    m.function("state", |eng: &Engine, (): ()| {
        Ok(Value::Str(state(eng).borrow().state().name().into()))
    })
    .effect(Effect::Reads);
    m.function("tick", |eng: &Engine, (): ()| {
        Ok(tick_value(rollback::clock(eng).tick))
    })
    .effect(Effect::Reads);
    m.function("settled_tick", |eng: &Engine, (): ()| {
        let clock = rollback::clock(eng);
        Ok(tick_value(clock.settled.min(clock.tick)))
    })
    .effect(Effect::Reads);
    m.function("stats", |eng: &Engine, slot: i64| Ok(stats(eng, slot)))
        .effect(Effect::Reads);
}

fn tick_value(tick: u64) -> Value {
    Value::Int(i64::try_from(tick).unwrap_or(i64::MAX))
}

fn players(eng: &Engine) -> Value {
    let tick = rollback::clock(eng).tick;
    let state = state(eng);
    let state = state.borrow();
    let playing = matches!(state.phase, Phase::Playing);
    let list = state
        .roster
        .iter()
        .map(|member| {
            let gone = playing
                && state
                    .absent
                    .get(&member.slot)
                    .is_some_and(|from| tick >= *from);
            let status = if gone {
                Status::Absent
            } else {
                Status::Present
            };
            Value::Map(vec![
                (String::from(words::lobby::SLOT), slot_value(member.slot)),
                (
                    String::from(words::lobby::NAME),
                    // copy: a script value owns its text.
                    Value::Str(member.name.clone()),
                ),
                (String::from("bot"), Value::Bool(member.bot)),
                (
                    String::from("local"),
                    Value::Bool(state.local == Some(member.slot)),
                ),
                (String::from("status"), Value::Str(status.name().into())),
            ])
        })
        .collect();
    Value::List(list)
}

fn stats(eng: &Engine, slot: i64) -> Value {
    let Ok(slot) = PlayerId::try_from(slot) else {
        return Value::Nil;
    };
    let state = state(eng);
    let state = state.borrow();
    let Some(link) = state.stats.get(&slot) else {
        return Value::Nil;
    };
    #[allow(clippy::cast_possible_wrap, reason = "byte counts far under i64::MAX")]
    Value::Map(vec![
        (String::from("rtt_ms"), Value::Num(f64::from(link.rtt_ms))),
        (String::from("loss"), Value::Num(f64::from(link.loss))),
        (String::from("bytes_in"), Value::Int(link.bytes_in as i64)),
        (String::from("bytes_out"), Value::Int(link.bytes_out as i64)),
    ])
}
