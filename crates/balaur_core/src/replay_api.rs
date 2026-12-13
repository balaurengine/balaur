//! The `replay` script module: record a run, play one back, and read
//! what happened in it.
//!
//! Declared once through the seam like `debugger_api`, so the editor's
//! session dock is plain script and a tool in another language drives the
//! same recorder.

// Every declaration shares one signature so they can sit in a table of
// function pointers; several of them have nothing to fail at.
#![allow(clippy::unnecessary_wraps)]

use anyhow::{Result, anyhow};
use balaur_script::{Effect, Module, Value};

use crate::engine::Engine;
use crate::engine_api::{EngineOp, OpCall, number, text};
use crate::replay::{self, PlayState, Recording, ReplayPlayer, Session};
use crate::vocabulary::keys;
use crate::vocabulary::words;

const FRAMES: &str = "frames";
const STOP: &str = "stop";

pub const REPLAY_OPS: &[EngineOp] = &[
    EngineOp {
        module: "replay",
        name: "record",
        effect: Effect::External,
        call: OpCall::Values(record),
    },
    EngineOp {
        module: "replay",
        name: "stop",
        effect: Effect::External,
        call: OpCall::Values(stop),
    },
    EngineOp {
        module: "replay",
        name: "recording",
        effect: Effect::Reads,
        call: OpCall::Values(recording),
    },
    EngineOp {
        module: "replay",
        name: "load",
        effect: Effect::External,
        call: OpCall::Values(load),
    },
    EngineOp {
        module: "replay",
        name: "unload",
        effect: Effect::External,
        call: OpCall::Values(unload),
    },
    EngineOp {
        module: "replay",
        name: "play",
        effect: Effect::External,
        call: OpCall::Values(play),
    },
    EngineOp {
        module: "replay",
        name: "pause",
        effect: Effect::External,
        call: OpCall::Values(pause),
    },
    EngineOp {
        module: "replay",
        name: "seek",
        effect: Effect::External,
        call: OpCall::Values(seek),
    },
    EngineOp {
        module: "replay",
        name: "state",
        effect: Effect::Reads,
        call: OpCall::Values(state),
    },
    EngineOp {
        module: "replay",
        name: "position",
        effect: Effect::Reads,
        call: OpCall::Values(position),
    },
    EngineOp {
        module: "replay",
        name: "header",
        effect: Effect::Reads,
        call: OpCall::Values(header),
    },
    EngineOp {
        module: "replay",
        name: "info",
        effect: Effect::External,
        call: OpCall::Values(info),
    },
    EngineOp {
        module: "replay",
        name: "events",
        effect: Effect::Reads,
        call: OpCall::Values(events),
    },
    EngineOp {
        module: "replay",
        name: "marks",
        effect: Effect::Reads,
        call: OpCall::Values(marks),
    },
    EngineOp {
        module: "replay",
        name: "divergence_tick",
        effect: Effect::Reads,
        call: OpCall::Values(diverged),
    },
    EngineOp {
        module: "replay",
        name: "recording_name",
        effect: Effect::Reads,
        call: OpCall::Values(recording_name),
    },
];

/// Declare the module's functions and the `STATE_*` constants `state` answers
/// with.
pub fn install_replay_api(m: &mut Module<Engine>) {
    m.module_doc(
        "Records what a running game is fed and plays it back. A recording holds each tick's input, network arrivals and events; `balaur run --record` writes one.",
    );
    m.records(&[
        (
            "Header",
            "{ project: string, started: string, scripts: string, frames: int, first: int, last: int, reason: string? }",
            "A recording's summary: its project, start time, script fingerprint, size in frames and ticks, and how it ended.",
        ),
        (
            "Event",
            "{ tick: int, kind: string, label: string, data: any }",
            "One recorded event, with the tick it happened on.",
        ),
        (
            "Mark",
            "{ tick: int, values: [any] }",
            "A tick at which a replay source held a non-empty list, and what it held.",
        ),
        (
            "Divergence",
            "{ tick: int, recorded: string, replayed: string }",
            "The first tick whose replayed digest differs from the recorded one, both digests as hex.",
        ),
        (
            "RecordOptions",
            "{ project: string?, scripts: string?, digest: bool? }",
            "What a recording is stamped with: the `project` name and the `scripts` fingerprint, and `digest` for a digest every tick.",
        ),
    ]);
    m.describe(&[
        (words::datatypes::RECORD, &[], "(path: string, options: RecordOptions?) -> string?", "Start recording into a file; call it before the code it records runs. Answers the path, or nil when the file cannot be written, which is logged."),
        (STOP, &[], "(reason: string?) -> string?", "Close the recording, naming why it ended, and return the file it wrote."),
        ("recording", &[], "() -> string?", "The file being recorded into, or nil."),
        (words::functions::LOAD, &[], "(path: string) -> Header?", "Read a recording and put it in front of the engine, paused before its first tick. Nil when it cannot be read, which is logged."),
        (words::functions::UNLOAD, &[], "()", "Drop the loaded recording and let the game run live again."),
        ("play", &[], "()", "Run the loaded recording, one recorded tick per frame."),
        ("pause", &[], "()", "Stop between ticks, holding the simulation still while the frame loop keeps drawing."),
        ("seek", &[], "(tick: int)", "Run recorded ticks until playback reaches the given tick; forward only."),
        ("state", &[], "() -> string", "What playback is doing: `STATE_STOPPED`, `STATE_PLAYING`, `STATE_PAUSED` or `STATE_SEEKING`."),
        ("position", &[], "() -> int", "The tick playback has reached."),
        ("header", &[], "() -> Header?", "The loaded recording's project, start time, script fingerprint, its frame count and the ticks they span, and how it ended; nil with none loaded."),
        (words::functions::INFO, &[], "(path: string) -> Header?", "The same summary for a recording on disk, without loading it. Nil when it cannot be read."),
        ("events", &[], "(from: int, to: int) -> [Event]", "The events recorded between two ticks, each with its tick, kind, label and data."),
        ("marks", &[], "(source: string, key: string?) -> [Mark]", "The ticks at which one replay source held a non-empty list under a key, and what it held."),
        ("divergence_tick", &[], "() -> Divergence?", "The first tick whose replay did not reproduce the recorded digest, or nil."),
        ("recording_name", &[], "() -> string", "A file-safe name for a recording starting now, so a list of them sorts by when they ran."),
    ]);
    for d in REPLAY_OPS {
        d.register(m);
    }
    m.constant(
        "STATE_STOPPED",
        Value::Str(PlayState::Stopped.name().into()),
    );
    m.constant(
        "STATE_PLAYING",
        Value::Str(PlayState::Playing.name().into()),
    );
    m.constant("STATE_PAUSED", Value::Str(PlayState::Paused.name().into()));
    m.constant(
        "STATE_SEEKING",
        Value::Str(PlayState::Seeking.name().into()),
    );
}

fn option<'a>(args: &'a [Value], key: &str) -> Option<&'a Value> {
    match args.get(1) {
        Some(Value::Map(entries)) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
        _ => None,
    }
}

fn str_option(args: &[Value], key: &str) -> String {
    match option(args, key) {
        Some(Value::Str(s)) => s.clone(),
        _ => String::new(),
    }
}

fn path_of(eng: &Engine, args: &[Value], i: usize) -> Result<std::path::PathBuf> {
    crate::engine_api::resolve(eng, text(args, i)?)
}

/// `replay.record(path, { digest = false, scripts = "…" })`: start recording
/// the session that is about to run.
///
/// Call it before the code it records: the engine's counters are read here,
/// and a request made before that reads a different id than the replay will.
fn record(eng: &Engine, args: &[Value]) -> Result<Value> {
    let path = path_of(eng, args, 0)?;
    let project = match str_option(args, words::dependencies::PROJECT) {
        name if name.is_empty() => eng
            .try_resource::<crate::project::ProjectManifest>()
            // copy: the borrow ends here.
            .map(|m| m.borrow().name.clone())
            .unwrap_or_default(),
        name => name,
    };
    let per_tick = matches!(option(args, "digest"), Some(Value::Bool(true)));
    // A disk that refuses is a run with no recording, not a failed run.
    if let Err(why) = replay::start_recording(
        eng,
        &path,
        &project,
        &str_option(args, words::replay_api::SCRIPTS),
        per_tick,
    ) {
        tracing::warn!("not recording to {}: {why:#}", path.display());
        return Ok(Value::Nil);
    }
    Ok(Value::Str(path.to_string_lossy().into_owned()))
}

/// `replay.stop("stop")`: close the recording, returning the file it wrote.
fn stop(eng: &Engine, args: &[Value]) -> Result<Value> {
    let reason = args.first().map_or(STOP, |v| match v {
        Value::Str(s) => s.as_str(),
        _ => STOP,
    });
    Ok(replay::stop_recording(eng, reason)
        .map_or(Value::Nil, |p| Value::Str(p.to_string_lossy().into_owned())))
}

/// The file being recorded into, or nil.
fn recording(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(eng
        .resource::<Recording>()
        .borrow()
        .0
        .as_ref()
        .map_or(Value::Nil, |r| {
            Value::Str(r.path().to_string_lossy().into_owned())
        }))
}

/// `replay.load(path)`: put a session in front of the engine, paused on its
/// first frame. The caller rebuilds the world first — the recording holds
/// what the game was fed, not what it started from.
fn load(eng: &Engine, args: &[Value]) -> Result<Value> {
    let path = path_of(eng, args, 0)?;
    let session = match Session::read(&path) {
        Ok(session) => session,
        Err(why) => {
            tracing::warn!("not loading {}: {why:#}", path.display());
            return Ok(Value::Nil);
        }
    };
    let summary = header_value(&session);
    replay::begin(eng, session);
    Ok(summary)
}

fn unload(eng: &Engine, _: &[Value]) -> Result<Value> {
    replay::end(eng);
    Ok(Value::Nil)
}

fn play(eng: &Engine, _: &[Value]) -> Result<Value> {
    let player = eng.resource::<ReplayPlayer>();
    let mut player = player.borrow_mut();
    if player.session.is_none() {
        return Err(anyhow!("no recording is loaded"));
    }
    if player.remaining() > 0 {
        player.state = PlayState::Playing;
    }
    Ok(Value::Nil)
}

fn pause(eng: &Engine, _: &[Value]) -> Result<Value> {
    let player = eng.resource::<ReplayPlayer>();
    let mut player = player.borrow_mut();
    if player.session.is_some() {
        player.state = PlayState::Paused;
    }
    Ok(Value::Nil)
}

/// `replay.seek(tick)`: run frames until playback reaches `tick`. Forward
/// only — going back means rebuilding the world and seeking again, which
/// only the caller knows how to do.
fn seek(eng: &Engine, args: &[Value]) -> Result<Value> {
    let tick = number(args, 0)?.max(0.0) as u64;
    eng.resource::<ReplayPlayer>().borrow_mut().seek(tick);
    Ok(Value::Nil)
}

fn state(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(Value::Str(
        eng.resource::<ReplayPlayer>().borrow().state.name().into(),
    ))
}

fn position(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(count(eng.resource::<ReplayPlayer>().borrow().position()))
}

/// How many frames the loaded session holds, and the ticks it spans.
fn header(eng: &Engine, _: &[Value]) -> Result<Value> {
    let player = eng.resource::<ReplayPlayer>();
    let player = player.borrow();
    Ok(player.session.as_ref().map_or(Value::Nil, header_value))
}

/// `replay.info(path)`: the same summary for a session on disk, without
/// loading it — what a list of sessions is drawn from.
fn info(eng: &Engine, args: &[Value]) -> Result<Value> {
    // A file half written by a run that crashed still lists.
    Ok(Session::read(&path_of(eng, args, 0)?).map_or(Value::Nil, |session| header_value(&session)))
}

/// `replay.events(from, to)`: the recorded events in a tick range, each
/// `{ tick, kind, label, data }`.
fn events(eng: &Engine, args: &[Value]) -> Result<Value> {
    let player = eng.resource::<ReplayPlayer>();
    let player = player.borrow();
    let Some(session) = &player.session else {
        return Ok(Value::List(Vec::new()));
    };
    let from = number(args, 0)?.max(0.0) as u64;
    let to = number(args, 1)?.max(0.0) as u64;
    Ok(Value::List(
        session
            .events_between(from, to)
            .into_iter()
            .map(|(tick, event)| {
                Ok(Value::Map(vec![
                    (keys::TICK.into(), count(tick)),
                    // copy: the script gets its own text.
                    (keys::KIND.into(), Value::Str(event.kind.clone())),
                    // copy: the script gets its own text.
                    ("label".into(), Value::Str(event.label.clone())),
                    (
                        keys::DATA.into(),
                        event
                            .data
                            .as_ref()
                            .map_or(Ok(Value::Nil), crate::engine_api::from_json)?,
                    ),
                ]))
            })
            .collect::<Result<Vec<_>>>()?,
    ))
}

/// `replay.marks("input", "just_pressed")`: the ticks at which one replay
/// source held a non-empty list under `key`, and what it held.
///
/// The timeline's input and arrival lanes, without core learning the shape of
/// any plugin's snapshot: the caller names the source and the field, because
/// the caller is the one that knows them.
fn marks(eng: &Engine, args: &[Value]) -> Result<Value> {
    let player = eng.resource::<ReplayPlayer>();
    let player = player.borrow();
    let Some(session) = &player.session else {
        return Ok(Value::List(Vec::new()));
    };
    let source = text(args, 0)?;
    let key = args.get(1).map_or("", |v| match v {
        Value::Str(s) => s.as_str(),
        _ => "",
    });
    Ok(Value::List(
        session
            .marks(source, key)
            .into_iter()
            .map(|(tick, values)| {
                Ok(Value::Map(vec![
                    (keys::TICK.into(), count(tick)),
                    (
                        "values".into(),
                        Value::List(
                            values
                                .iter()
                                .map(crate::engine_api::from_json)
                                .collect::<Result<Vec<_>>>()?,
                        ),
                    ),
                ]))
            })
            .collect::<Result<Vec<_>>>()?,
    ))
}

/// The first tick whose replay did not reproduce the recorded digest, or nil.
/// A session recorded without per-tick digests has nothing to compare and
/// always answers nil.
fn diverged(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(eng
        .resource::<ReplayPlayer>()
        .borrow()
        .diverged
        .map_or(Value::Nil, |d| {
            Value::Map(vec![
                (keys::TICK.into(), count(d.tick)),
                (
                    "recorded".into(),
                    Value::text(format!("{:016x}", d.recorded)),
                ),
                (
                    "replayed".into(),
                    Value::text(format!("{:016x}", d.replayed)),
                ),
            ])
        }))
}

/// A file name for a session starting now: the header's timestamp with the
/// characters a Windows path refuses taken out, so it still sorts by time.
fn recording_name(_: &Engine, _: &[Value]) -> Result<Value> {
    Ok(Value::Str(
        replay::timestamp().replace(':', "-").replace(' ', "_"),
    ))
}

fn header_value(session: &Session) -> Value {
    let h = &session.header;
    let mut out = vec![
        ("project".into(), Value::Str(h.project.clone())),
        ("started".into(), Value::Str(h.started.clone())),
        (
            words::replay_api::SCRIPTS.into(),
            Value::Str(h.scripts.clone()),
        ),
        (FRAMES.into(), count(session.frames.len() as u64)),
        (keys::FIRST.into(), count(session.first_tick())),
        (keys::LAST.into(), count(session.last_tick())),
    ];
    out.push((
        "reason".into(),
        session
            .trailer
            .as_ref()
            .map_or(Value::Nil, |t| Value::Str(t.reason.clone())),
    ));
    Value::Map(out)
}

/// A tick or a count, as the script number type. Ticks outrun `i64` only
/// after a few billion years of play.
fn count(n: u64) -> Value {
    Value::Int(i64::try_from(n).unwrap_or(i64::MAX))
}
