//! The `scene` calls that build a document or read one back.

use anyhow::{Result, anyhow};
use balaur_script::Value;

use super::{optional_node, text};
use crate::engine::Engine;
use crate::scene;
use crate::vocabulary::words;

pub(super) fn instantiate(eng: &Engine, args: &[Value]) -> Result<Value> {
    let base = optional_node(args, 1)?.unwrap_or_else(|| eng.root());
    let (attach, root) = instantiate_options(args)?;
    let before = scene::child_count(&eng.world(), base);
    match (args.first(), root) {
        // A document a script built: read as the tree it is, never written
        // out as text to be parsed back.
        (Some(table @ Value::Map(_)), root) => crate::project::instantiate_parsed(
            eng,
            crate::node_api::to_toml_in(eng, table)?,
            "",
            base,
            attach,
            root.as_deref(),
        )?,
        (_, Some(root)) => {
            crate::project::instantiate_scene_from_root(eng, text(args, 0)?, base, attach, &root)?;
        }
        (_, None) => crate::project::instantiate_scene(eng, text(args, 0)?, base, attach)?,
    }
    scene::announce_added_since(eng, base, before);
    Ok(Value::Nil)
}

/// `instantiate`'s options: whether its scripts run, and the project its
/// paths are named from when that is not this one.
pub(crate) fn instantiate_options(args: &[Value]) -> Result<(bool, Option<std::path::PathBuf>)> {
    let scripts = option(args, 2, words::replay_api::SCRIPTS);
    let attach = !matches!(scripts, Some(Value::Bool(false)));
    let root = match option(args, 2, words::functions::ROOT) {
        Some(Value::Str(root)) => Some(std::path::PathBuf::from(root.as_str())),
        _ => None,
    };
    Ok((attach, root))
}

/// One entry of the options table at `i`, nil when there is no table.
fn option<'a>(args: &'a [Value], i: usize, key: &str) -> Option<&'a Value> {
    match args.get(i) {
        Some(Value::Map(pairs)) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
        _ => None,
    }
}

/// `scene.to_toml(root, opts)`: the scene under a node as a scene file's text.
pub(super) fn to_toml(eng: &Engine, args: &[Value]) -> Result<Value> {
    let root =
        optional_node(args, 0)?.ok_or_else(|| anyhow!("to_toml needs the scene's root node"))?;
    let owner = match option(args, 1, words::functions::ROOT) {
        Some(Value::Str(owner)) => Some(std::path::PathBuf::from(owner.as_str())),
        _ => None,
    };
    let document = crate::scene_toml::to_toml(eng, root, owner.as_deref())?;
    Ok(Value::Str(toml::to_string(&document)?))
}

/// `scene.keep_changes(root)`: keep every change under a node, nil stops.
pub(super) fn keep_changes(eng: &Engine, args: &[Value]) -> Result<Value> {
    crate::changes::keep_changes(eng, optional_node(args, 0)?);
    Ok(Value::Nil)
}

/// `scene.take_changes()`: the changes kept since the last take.
pub(super) fn take_changes(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(Value::List(crate::changes::take_changes(eng)))
}

/// `scene.attach_scripts(root)`: run every script the nodes under it name.
pub(super) fn attach_scripts(eng: &Engine, args: &[Value]) -> Result<Value> {
    let root = optional_node(args, 0)?.ok_or_else(|| anyhow!("attach_scripts needs a node"))?;
    crate::project::attach_scripts(eng, root)?;
    Ok(Value::Nil)
}
