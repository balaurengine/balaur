// `task::seconds`, `task::frames`, `task::wait` and `task::within`: what a
// script awaits on the engine. Each answers with a token the engine wakes at a fixed step, so
// a wait replays exactly.

use balaur_bs::runtime::CallArgs;
use balaur_bs::{HostEffect, HostSignature, Ty};
use balaur_core::Engine;

const FRAMES: &str = "frames";
const SECONDS: &str = "seconds";
const WAIT: &str = "wait";
const WITHIN: &str = "within";

const MODULE: &str = "task";

pub(crate) fn signatures() -> Vec<HostSignature> {
    let wait = |name: &str, param: Ty, ret: Ty| HostSignature {
        key: format!("{MODULE}::{name}"),
        params: vec![param],
        ret,
        is_async: true,
        editor: false,
        effect: HostEffect::External,
        ..HostSignature::default()
    };
    vec![
        wait(SECONDS, Ty::Float, Ty::Void),
        wait(FRAMES, Ty::Int, Ty::Void),
        // A token a binding handed out, resolving to what the engine woke it with.
        wait(WAIT, Ty::Int, Ty::Any),
        HostSignature {
            key: format!("{MODULE}::{WITHIN}"),
            params: vec![Ty::Float, Ty::Int],
            ret: Ty::Any,
            is_async: true,
            editor: false,
            effect: HostEffect::External,
            ..HostSignature::default()
        },
    ]
}

/// What each wait does, keyed `task::name`.
pub(crate) fn docs() -> impl Iterator<Item = (String, &'static str)> {
    [
        (SECONDS, "Park an async method for a span of simulation time, woken on fixed step `ceil(seconds * tick_hz)`, so 4/60 at 60 Hz is 4 steps; the wall clock never enters it."),
        (FRAMES, "Park an async method for a number of fixed steps; counted on the tick, so a replay waits exactly as long."),
        (WAIT, "Park an async method until the engine wakes the token a binding gave it, and answer what it woke with. An answer that came first is kept until a wait takes it, or the node that asked for it is freed."),
        (WITHIN, "`task::within(seconds, token)`: `task::wait` with a deadline. Answers what the token woke with, or `{ kind: \"timeout\" }` once `seconds` of simulation time pass first, counted as `task::seconds` counts; an answer after the deadline is let go of."),
    ]
    .into_iter()
    .map(|(name, doc)| (format!("{MODULE}::{name}"), doc))
}

/// What the module is for, as the reference opens it.
pub(crate) const MODULE_DOC: (&str, &str) = (
    MODULE,
    "Waiting inside an async method: `init` and event handlers may await; `update` is synchronous.",
);

/// Whether `key` is one of these.
pub(crate) fn is_wait(key: &str) -> bool {
    key.strip_prefix(MODULE)
        .is_some_and(|rest| rest.starts_with("::"))
}

/// The token `key(args)` waits on, when `key` is one of these.
pub(crate) fn token(eng: &Engine, key: &str, args: &dyn CallArgs) -> Option<u64> {
    let name = key.strip_prefix(MODULE)?.strip_prefix("::")?;
    Some(match (name, args.float(0), args.int(0)) {
        (SECONDS, Some(seconds), _) => balaur_core::timers::after_seconds(eng, seconds),
        (FRAMES, _, Some(frames)) => {
            balaur_core::timers::after_frames(eng, u32::try_from(frames).unwrap_or(0))
        }
        (WAIT, _, Some(token)) => token.cast_unsigned(),
        (WITHIN, Some(seconds), _) => {
            balaur_core::timers::within(eng, seconds, args.int(1)?.cast_unsigned())
        }
        _ => return None,
    })
}
