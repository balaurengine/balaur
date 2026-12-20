//! The `packs` script module: ask for a named export pack, and read how far
//! it is.

use anyhow::Result;
use balaur_script::{Effect, Module, Value};

use crate::engine::Engine;
use crate::engine_api::{EngineOp, OpCall, text};
use crate::handler::{id_value, install_event_kinds};
use crate::vocabulary::words;

const LOADED: &str = super::LOADED;
const PROGRESS: &str = "progress";
const RECEIVED: &str = "received";
const TOTAL: &str = "total";

const OPS: &[EngineOp] = &[
    EngineOp {
        module: words::PACKS,
        name: words::functions::LOAD,
        effect: Effect::External,
        call: OpCall::Values(load),
    },
    EngineOp {
        module: words::PACKS,
        name: LOADED,
        effect: Effect::Reads,
        call: OpCall::Values(loaded),
    },
    EngineOp {
        module: words::PACKS,
        name: PROGRESS,
        effect: Effect::Reads,
        call: OpCall::Values(progress),
    },
];

pub(crate) fn install_packs_api(m: &mut Module<Engine>) {
    m.module_doc(
        "The export packs a project names under `[export.packs]`: the assets that come beside the game rather than inside its default pack. A run from the sources, and a target that leaves a pack out, has none to wait for: there it is loaded.",
    );
    m.records(&[(
        "Progress",
        "{ received: int, total: int? }",
        "How many of a pack's bytes are in, and how many there are once the server has said.",
    )]);
    install_event_kinds(m, &[LOADED, crate::handler::ERROR]);
    m.describe(&[
        (words::functions::LOAD, &[], "(name: string) -> int", "Ask for a pack whose `load` is `\"request\"`, or wait for one on its way: `let r = await task::wait(packs::load(\"words\"));`. `r[\"kind\"]` is `EVENT_LOADED` once its files can be read, on the next step for a pack already there, or `EVENT_ERROR` with the `error`; asking again tries again. A name the project does not declare is an error. A replay adds the pack on the tick the recording did."),
        (LOADED, &[], "(name: string) -> bool", "Whether a pack's files can be read."),
        (PROGRESS, &[], "(name: string) -> Progress", "How far a pack on its way is."),
    ]);
    for op in OPS {
        op.register(m);
    }
}

fn load(eng: &Engine, args: &[Value]) -> Result<Value> {
    super::load(eng, text(args, 0)?).map(id_value)
}

fn loaded(eng: &Engine, args: &[Value]) -> Result<Value> {
    super::loaded(eng, text(args, 0)?).map(Value::Bool)
}

fn progress(eng: &Engine, args: &[Value]) -> Result<Value> {
    let (received, total) = super::progress(eng, text(args, 0)?)?;
    Ok(Value::Map(vec![
        (RECEIVED.into(), id_value(received)),
        (TOTAL.into(), total.map_or(Value::Nil, id_value)),
    ]))
}
