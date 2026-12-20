//! The `scene` calls that build a document or read one back.

use anyhow::{Result, anyhow, bail};
use balaur_script::Value;
use hecs::Entity;

use super::{optional_node, text};
use crate::engine::Engine;
use crate::scene;
use crate::vocabulary::{keys, words};

pub(super) fn instantiate(eng: &Engine, args: &[Value]) -> Result<Value> {
    let Some(table @ Value::Map(_)) = args.first() else {
        bail!(
            "instantiate builds a table; text goes to `instantiate_text`, a file to `instantiate_file`"
        );
    };
    let base = optional_node(args, 1)?.unwrap_or_else(|| eng.root());
    let (attach, root) = instantiate_options(args)?;
    let table = crate::node_api::to_toml_in(eng, table)?;
    built(eng, base, |base| {
        crate::project::instantiate_parsed(eng, table, "", base, attach, root.as_deref())
    })
}

/// `scene.instantiate_text(text, parent, opts)`: a scene document's text.
pub(super) fn instantiate_text(eng: &Engine, args: &[Value]) -> Result<Value> {
    let base = optional_node(args, 1)?.unwrap_or_else(|| eng.root());
    let (attach, root) = instantiate_options(args)?;
    let source = text(args, 0)?;
    built(eng, base, |base| match &root {
        Some(root) => crate::project::instantiate_scene_from_root(eng, source, base, attach, root),
        None => crate::project::instantiate_scene(eng, source, base, attach),
    })
}

/// `scene.instantiate_file(path, parent, opts)`: a scene file, read as a
/// prefab is.
pub(super) fn instantiate_file(eng: &Engine, args: &[Value]) -> Result<Value> {
    let base = optional_node(args, 1)?.unwrap_or_else(|| eng.root());
    let (attach, root) = instantiate_options(args)?;
    if root.is_some() {
        bail!("a scene file's paths are named from where it lies, so it takes no `root`");
    }
    let path = text(args, 0)?;
    built(eng, base, |base| {
        crate::project::instantiate_scene_file(eng, path, base, attach)
    })
}

fn built(eng: &Engine, base: Entity, build: impl FnOnce(Entity) -> Result<()>) -> Result<Value> {
    let before = scene::child_count(&eng.world(), base);
    build(base)?;
    scene::announce_added_since(eng, base, before);
    Ok(Value::Nil)
}

/// `scene.set_components(writes)`: each `{ node, component, values }` set
/// whole, in the list's order.
pub(super) fn set_components(eng: &Engine, args: &[Value]) -> Result<Value> {
    for write in component_writes(args)? {
        let (e, name, values) = write?;
        crate::node_api::set_component_of(eng, e, name, values)?;
    }
    Ok(Value::Nil)
}

/// `scene.patch_components(writes)`: each write's named values, in the
/// list's order; false when a component refused one.
pub(super) fn patch_components(eng: &Engine, args: &[Value]) -> Result<Value> {
    patch_each(args, |e, name, values| {
        crate::node_api::patch_component_of(eng, e, name, values)
    })
}

/// `scene.try_patch_components(writes)`: as `patch_components`, with a
/// refusal left on the node's warnings and not logged.
pub(super) fn try_patch_components(eng: &Engine, args: &[Value]) -> Result<Value> {
    patch_each(args, |e, name, values| {
        let refused = crate::node_api::try_patch_component_of(eng, e, name, values)?;
        Ok(refused.is_none())
    })
}

fn patch_each(
    args: &[Value],
    patch: impl Fn(hecs::Entity, &str, &Value) -> Result<bool>,
) -> Result<Value> {
    let mut took = true;
    for write in component_writes(args)? {
        let (e, name, values) = write?;
        let values = values.ok_or_else(|| anyhow!("a patch needs the properties to change"))?;
        took &= patch(e, name, values)?;
    }
    Ok(Value::Bool(took))
}

type ComponentWrite<'a> = (hecs::Entity, &'a str, Option<&'a Value>);

/// Each write of the list a script passed, read where it lies.
fn component_writes(args: &[Value]) -> Result<impl Iterator<Item = Result<ComponentWrite<'_>>>> {
    let Some(Value::List(writes)) = args.first() else {
        anyhow::bail!("component writes are a list of `scene::ComponentWrite`");
    };
    Ok(writes.iter().map(|write| {
        let Value::Map(fields) = write else {
            anyhow::bail!("a component write is a `scene::ComponentWrite`");
        };
        let field = |key: &str| fields.iter().find(|(name, _)| name == key).map(|(_, v)| v);
        let Some(Value::Node(node)) = field(keys::NODE) else {
            anyhow::bail!("a component write names its node");
        };
        let Some(Value::Str(name)) = field(keys::COMPONENT) else {
            anyhow::bail!("a component write names its component");
        };
        let e = crate::entity_of(balaur_script::NodeId(*node))?;
        Ok((e, name.as_str(), field(keys::VALUES)))
    }))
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
    let (root, owner) = to_toml_args(args)?;
    let document = crate::scene_toml::to_toml(eng, root, owner.as_deref())?;
    Ok(Value::Str(toml::to_string(&document)?))
}

fn to_toml_args(args: &[Value]) -> Result<(Entity, Option<std::path::PathBuf>)> {
    let root =
        optional_node(args, 0)?.ok_or_else(|| anyhow!("to_toml needs the scene's root node"))?;
    let owner = match option(args, 1, words::functions::ROOT) {
        Some(Value::Str(owner)) => Some(std::path::PathBuf::from(owner.as_str())),
        _ => None,
    };
    Ok((root, owner))
}

/// `scene.to_table(root, opts)`: what `to_toml` writes, as a table.
pub(super) fn to_table(eng: &Engine, args: &[Value]) -> Result<Value> {
    let (root, owner) = to_toml_args(args)?;
    let document = crate::scene_toml::to_toml(eng, root, owner.as_deref())?;
    Ok(crate::node_api::from_toml_owned(toml::Value::Table(
        document,
    )))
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
