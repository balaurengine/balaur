//! `engine.open_url` and `engine.reveal`: the two bindings that reach the OS
//! shell rather than the simulation.
//!
//! Kept out of `engine_api` because both reach the world outside the
//! simulation. `open_url` works on a desktop, in a tab and on a phone;
//! `reveal` needs a desktop, being the only shell with a file manager.

use anyhow::Result;
use balaur_script::{Effect, Value};

use balaur_core::Engine;

/// Neither reaches the world on a replay, a session replayed for a bug report
/// must not open the reporter's browser, nor on a monkey's run.
pub(crate) fn open_url(eng: &Engine, args: &[Value]) -> Result<Value> {
    if !balaur_core::replay::held_back(eng, "engine::open_url") {
        crate::desktop::open_url(balaur_core::engine_api::text(args, 0)?)?;
    }
    Ok(Value::Nil)
}

#[cfg(desktop)]
pub(crate) fn reveal(eng: &Engine, args: &[Value]) -> Result<Value> {
    if !balaur_core::replay::held_back(eng, "engine::reveal") {
        crate::desktop::reveal(std::path::Path::new(balaur_core::engine_api::text(
            args, 0,
        )?))?;
    }
    Ok(Value::Nil)
}

/// Neither a tab nor a phone has a file manager to show a file in.
#[cfg(not(desktop))]
pub(crate) fn reveal(_: &Engine, _: &[Value]) -> Result<Value> {
    Err(anyhow::anyhow!("engine.reveal needs a desktop"))
}

/// The `engine` calls that open a link or a folder in the desktop's own apps.
pub const OPS: &[balaur_core::engine_api::EngineOp] = &[
    balaur_core::engine_api::EngineOp {
        module: "engine",
        name: "open_url",
        effect: Effect::External,
        call: balaur_core::engine_api::OpCall::Values(open_url),
    },
    balaur_core::engine_api::EngineOp {
        module: "engine",
        name: "reveal",
        effect: Effect::External,
        call: balaur_core::engine_api::OpCall::Values(reveal),
    },
];
