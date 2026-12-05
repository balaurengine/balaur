//! Which engine build is running and what its game was exported for, as
//! `engine::build` answers it. The packaging scripts bake the build id and
//! the commit in (`scripts/build_id.sh`); an engine built from source has
//! neither. The export stamps its target into the pack's manifest.

use balaur_script::Value;

use crate::engine::Engine;
use crate::vocabulary::keys;

const VERSION: &str = "version";
const COMMIT: &str = "commit";
const TARGET: &str = "target";
const SCRIPTS: &str = "scripts";

/// What runs the project's scripts, as the script host last made their
/// instance: `native`, `wasmtime`, `wasmi` or `browser`.
pub struct ScriptEngine(pub &'static str);

/// Where an export writes the target it built for: `[build] target`. Written
/// into the pack's manifest, never by hand.
pub const BUILT_TARGET: &str = "build/target";

/// The engine's crate version, as `balaur --version` prints it first.
pub const ENGINE_VERSION: &str = env!("CARGO_PKG_VERSION");

/// `v0.1.0` for a tagged release, `nightly-<sha>` for a nightly.
pub const BUILD_ID: Option<&str> = option_env!("BALAUR_BUILD");

/// The full hash of the commit the engine was packaged from.
pub const COMMIT_HASH: Option<&str> = option_env!("BALAUR_COMMIT");

/// The target the running game was exported for, from its manifest's
/// `[build] target`; `None` for a run from the sources.
#[must_use]
pub fn export_target(eng: &Engine) -> Option<String> {
    let values = eng.try_resource::<crate::settings::SettingsValues>()?;
    let values = values.borrow();
    values
        .0
        .get(keys::BUILD)?
        .get(TARGET)?
        .as_str()
        .map(str::to_string)
}

/// `engine::build`'s record.
#[must_use]
pub fn table(eng: &Engine) -> Value {
    let maybe = |s: Option<&str>| s.filter(|s| !s.is_empty()).map_or(Value::Nil, Value::text);
    Value::Map(vec![
        (VERSION.to_string(), Value::text(ENGINE_VERSION)),
        (keys::BUILD.to_string(), maybe(BUILD_ID)),
        (COMMIT.to_string(), maybe(COMMIT_HASH)),
        (TARGET.to_string(), maybe(export_target(eng).as_deref())),
        (
            SCRIPTS.to_string(),
            maybe(eng.try_resource::<ScriptEngine>().map(|run| run.borrow().0)),
        ),
    ])
}
