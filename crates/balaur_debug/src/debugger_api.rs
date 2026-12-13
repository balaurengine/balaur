//! The `debugger` script module: breakpoints, the pause, and stepping.
//!
//! Declared once through the seam like `engine_api`, so an editor written in
//! either language drives the debugger of either.

// Every declaration shares one signature so they can sit in a table of
// function pointers; several of them have nothing to fail at.
#![allow(clippy::unnecessary_wraps)]

use std::rc::Rc;

use anyhow::{Result, anyhow};
use balaur_script::{Effect, Module, ScriptHost, StepMode, Value};

use balaur_core::engine::Engine;
use balaur_core::engine_api::{EngineOp, optional_node, text};

pub const DEBUGGER_OPS: &[EngineOp] = &[
    EngineOp {
        module: "debugger",
        name: "set_breakpoints",
        effect: Effect::External,
        call: balaur_core::engine_api::OpCall::Values(set_breakpoints),
    },
    EngineOp {
        module: "debugger",
        name: "breakpoints",
        effect: Effect::Reads,
        call: balaur_core::engine_api::OpCall::Values(breakpoints),
    },
    EngineOp {
        module: "debugger",
        name: "stop_location",
        effect: Effect::Reads,
        call: balaur_core::engine_api::OpCall::Values(paused),
    },
    EngineOp {
        module: "debugger",
        name: "resume",
        effect: Effect::Calls,
        call: balaur_core::engine_api::OpCall::Values(resume),
    },
    EngineOp {
        module: "debugger",
        name: "set_break_on_error",
        effect: Effect::External,
        call: balaur_core::engine_api::OpCall::Values(set_break_on_error),
    },
    EngineOp {
        module: "debugger",
        name: "break_on_error",
        effect: Effect::Reads,
        call: balaur_core::engine_api::OpCall::Values(break_on_error),
    },
    EngineOp {
        module: "debugger",
        name: "request_break",
        effect: Effect::External,
        call: balaur_core::engine_api::OpCall::Values(request_break),
    },
    EngineOp {
        module: "debugger",
        name: "set_scope",
        effect: Effect::Changes,
        call: balaur_core::engine_api::OpCall::Values(set_scope),
    },
    EngineOp {
        module: "debugger",
        name: "scope",
        effect: Effect::Reads,
        call: balaur_core::engine_api::OpCall::Values(scope),
    },
];

/// Declare the module's functions and the `STEP_*` constants `resume` takes.
pub fn install_debugger_api(m: &mut Module<Engine>) {
    m.module_doc(
        "Breakpoints, pausing a script and resuming it. The editor's Debugger dock and the Debug Adapter Protocol server drive the same machinery. The editor has this module; a game's runtime does not.",
    );
    m.records(&[
        (
            "Stop",
            "{ node: node, path: string, line: int, reason: string, message: string, frames: [Frame] }",
            "Where a script is stopped: its node, file and line, why, what an error said, and its call frames, innermost first.",
        ),
        (
            "Frame",
            "{ function: string, path: string, line: int, locals: any }",
            "One call frame of a stopped script. `locals` is whatever that function's own variables hold, keyed by name.",
        ),
    ]);
    m.describe(&[
        ("set_breakpoints", &[], "(path: string, lines: [int]) -> [int]", "Replace one file's breakpoints with the given lines, returning the lines they landed on."),
        ("breakpoints", &[], "(path: string) -> [int]", "The lines one file's breakpoints landed on."),
        ("stop_location", &[], "() -> Stop?", "Where a script is stopped, or nil while none is. A script hears a stop with `events::listen(this.node, \"debugger_stopped\")`, as `on_debugger_stopped(stop)`, and the script going on as `debugger_resumed`, rather than asking every frame."),
        ("resume", &[], "(mode: string?)", "Let the stopped script go on, in the given step mode (`CONTINUE`, `STEP_OVER`, `STEP_INTO`, `STEP_OUT`)."),
        ("set_break_on_error", &[], "(on: bool)", "Stop where a script throws instead of logging it and moving on; off by default."),
        ("break_on_error", &[], "() -> bool", "Whether a script that throws stops rather than being logged."),
        ("request_break", &[], "()", "Ask to stop at the next line any script runs; nothing is stopped yet when it returns."),
        ("set_scope", &[], "(node: node?)", "Limit the pause to one node's subtree, so an editor keeps running while the game stops; nil means the whole tree."),
        ("scope", &[], "() -> node?", "The node whose subtree a pause holds still, or nil when a pause stops the whole tree."),
    ]);
    for d in DEBUGGER_OPS {
        d.register(m);
    }
    m.constant("CONTINUE", Value::Str(StepMode::Continue.name().into()));
    m.constant("STEP_OVER", Value::Str(StepMode::Over.name().into()));
    m.constant("STEP_INTO", Value::Str(StepMode::Into.name().into()));
    m.constant("STEP_OUT", Value::Str(StepMode::Out.name().into()));
}

fn host(eng: &Engine) -> Result<Rc<dyn ScriptHost<Engine>>> {
    eng.script_host()
        .ok_or_else(|| anyhow!("no script backend is running"))
}

fn lines(v: &Value) -> Vec<usize> {
    let mut out: Vec<usize> = match v {
        Value::List(items) => items
            .iter()
            .filter_map(|item| match item {
                Value::Int(i) => usize::try_from(*i).ok(),
                Value::Num(n) if *n >= 1.0 => Some(*n as usize),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    out.sort_unstable();
    out.dedup();
    out
}

/// `debugger.set_breakpoints(path, { 12, 30 })`: replace a file's
/// breakpoints; returns the lines they landed on.
fn set_breakpoints(eng: &Engine, args: &[Value]) -> Result<Value> {
    let landed =
        host(eng)?.set_breakpoints(text(args, 0)?, &args.get(1).map(lines).unwrap_or_default())?;
    Ok(Value::List(
        landed
            .into_iter()
            .map(|l| Value::Int(i64::try_from(l).unwrap_or(i64::MAX)))
            .collect(),
    ))
}

fn breakpoints(eng: &Engine, args: &[Value]) -> Result<Value> {
    Ok(Value::List(
        host(eng)?
            .breakpoints(text(args, 0)?)
            .into_iter()
            .map(|l| Value::Int(i64::try_from(l).unwrap_or(i64::MAX)))
            .collect(),
    ))
}

/// Where a script is stopped, or nil: `{ node, path, line, reason, frames }`,
/// each frame `{ function, path, line, locals }`, innermost first.
fn paused(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(host(eng)?.paused().map_or(Value::Nil, |p| p.to_value()))
}

/// `debugger.resume(debugger.STEP_OVER)`; no argument continues.
fn resume(eng: &Engine, args: &[Value]) -> Result<Value> {
    let mode = match args.first() {
        None | Some(Value::Nil) => StepMode::Continue,
        Some(Value::Str(name)) => StepMode::parse(name)
            .ok_or_else(|| anyhow!("{name} is not a step mode; use debugger.STEP_*"))?,
        Some(other) => return Err(anyhow!("resume takes a step mode, got {other:?}")),
    };
    host(eng)?.resume(mode);
    balaur_core::events::resumed(eng);
    Ok(Value::Nil)
}

/// `debugger.set_break_on_error(true)`: stop where a script throws, instead
/// of logging it and moving on. Off by default, because it puts every
/// synchronous call through the stepping executor.
fn set_break_on_error(eng: &Engine, args: &[Value]) -> Result<Value> {
    host(eng)?.set_break_on_error(matches!(args.first(), Some(Value::Bool(true))));
    Ok(Value::Nil)
}

fn break_on_error(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(Value::Bool(host(eng)?.break_on_error()))
}

/// `debugger.request_break()`: stop at the next line a script runs. Nothing
/// is paused when this returns: `paused` answers once the stop arrives.
fn request_break(eng: &Engine, _: &[Value]) -> Result<Value> {
    host(eng)?.request_break();
    Ok(Value::Nil)
}

/// The subtree a pause holds still, so an editor can keep its own scripts
/// running while the game it hosts is stopped. Nil means the whole tree.
fn set_scope(eng: &Engine, args: &[Value]) -> Result<Value> {
    eng.set_debug_scope(optional_node(args, 0)?);
    Ok(Value::Nil)
}

fn scope(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(eng
        .debug_scope()
        .map_or(Value::Nil, |e| Value::Node(balaur_core::node_id_of(e).0)))
}
