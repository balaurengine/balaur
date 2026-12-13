//! Registering the engine's script API into a backend, a module at a time.

use anyhow::{Result, anyhow};

use super::ApiPart;
use crate::engine::Engine;
use crate::vocabulary::words;

/// The `engine` calls only the editor's scripts reach: a tool's, never a game's.
const EDITOR_OPS: [&str; 4] = [
    words::functions::SET_CONTENT_ROOT,
    words::functions::RELOAD_SCRIPTS,
    words::functions::WATCH,
    words::functions::USER_DATA_DIRECTORY_OF,
];

/// Register every part of the engine's script API into the host, in order.
///
/// Called once when an app gains a script backend. A backend that gives its
/// node handle method syntax still walks `node_api::NODE_OPS` for the
/// sugar; this is what makes the operations reachable at all.
///
/// Takes `&Engine` rather than a `Module`: unlike every other
/// `install_*`, it creates the modules on the host itself instead of filling
/// one it was handed, because the operations it registers span several
/// modules.
pub fn install_engine_api(eng: &Engine, api: &[ApiPart]) -> Result<()> {
    let host = eng
        .script_host()
        .ok_or_else(|| anyhow!("no script backend is running"))?;
    let mut current: Option<(&str, balaur_script::Module<Engine>)> = None;
    for part in api {
        match part {
            ApiPart::Ops(ops) => {
                for d in *ops {
                    if d.module == words::modules::ENGINE && EDITOR_OPS.contains(&d.name) {
                        let mut m = host.module(d.module)?.editor_only();
                        m.function_raw(d.name, Box::new(d.call)).effect(d.effect);
                        continue;
                    }
                    let m = match &mut current {
                        Some((name, m)) if *name == d.module => m,
                        _ => {
                            let mut fresh = host.module(d.module)?;
                            document(d.module, &mut fresh);
                            current = Some((d.module, fresh));
                            &mut current.as_mut().expect("just assigned").1
                        }
                    };
                    let registered = m.function_raw(d.name, Box::new(d.call));
                    registered.effect(d.effect);
                    if d.name == words::functions::ROOT {
                        registered.live_result();
                    }
                }
            }
            ApiPart::Module(name, install) => {
                current = None;
                let mut m = host.module(name)?;
                install(&mut m);
            }
        }
    }
    Ok(())
}

/// The reference text for one module, added as that module is created.
///
/// One table spans nine modules, so this cannot sit beside a single
/// `install_*` the way every other subsystem's documentation does.
fn document(module: &str, m: &mut balaur_script::Module<Engine>) {
    match module {
        words::modules::ENGINE => crate::engine_docs::document_engine(m),
        words::modules::TIME => crate::engine_docs::document_time(m),
        words::modules::SCENE => crate::engine_docs::document_scene(m),
        words::modules::SKELETON => crate::engine_docs::document_skeleton(m),
        words::modules::ASSETS => crate::engine_docs::document_assets(m),
        words::modules::LOG => crate::engine_docs::document_log(m),
        words::modules::STRINGS => crate::engine_docs::document_strings(m),
        words::modules::REGEX => crate::engine_docs::document_regex(m),
        words::modules::RANDOM => crate::engine_docs::document_random(m),
        words::modules::FS => crate::engine_docs::document_fs(m),
        words::modules::TOML => crate::engine_docs::document_toml(m),
        words::modules::JSON => crate::engine_docs::document_json(m),
        words::modules::HASH => crate::engine_docs::document_hash(m),
        _ => {}
    }
}
