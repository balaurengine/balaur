//! A prefab instanced into a scene: its nodes built under the instance's
//! root, the instance's own keys applied, and its overrides laid over them.

use super::problems::{Level, checking, keep, property_of};
#[allow(
    clippy::wildcard_imports,
    reason = "a part of the module above, split for length"
)]
use super::*;
use crate::vocabulary::keys;
use crate::vocabulary::words;

/// Build the prefab `node` names into `entity`, which is its root.
pub(super) fn instance(
    eng: &Engine,
    node: &SceneNode,
    id: &str,
    entity: Entity,
    build: &mut Build,
) -> Result<()> {
    build.merge_into = Some(entity);
    let prefab = node.instance.as_deref().unwrap_or_default();
    let outcome = build_instance(eng, node, id, entity, build)
        .with_context(|| format!("instance '{prefab}' on node '{}'", node.name));
    build.merge_into = None;
    outcome
}

/// A node's own keys: what every node has, its tags, its components and its
/// script. A script already pending on the node, a merged prefab root's, is
/// replaced by the node's own.
pub(super) fn apply_own_keys(
    eng: &Engine,
    (index, node): (usize, &SceneNode),
    entity: Entity,
    handlers: &SceneKeys<'_>,
    build: &mut Build,
) -> Result<()> {
    {
        let world = eng.world();
        // spawn_node inserts an Appearance on every node it creates.
        let mut appearance = world.get::<&mut Appearance>(entity).unwrap();
        if let Some(on) = node.visible {
            appearance.visible = on;
        }
        if let Some(colour) = node.tint.as_ref().and_then(crate::components::rgba) {
            appearance.tint = glamx::Vec4::from(colour);
        }
        if let Some(colour) = node.overlay.as_ref().and_then(crate::components::rgba) {
            appearance.overlay = glamx::Vec4::from(colour);
        }
        if let Some(z) = node.z_index {
            appearance.z_index = z;
        }
        if let Some(on) = node.z_as_relative {
            appearance.z_as_relative = on;
        }
    }
    crate::scene::appearance_written(eng, entity);
    apply_process(eng, entity, node.process.as_deref(), &node.name)?;
    if !node.tags.is_empty() {
        let held = eng.world().get::<&mut Tags>(entity).map(|mut tags| {
            for tag in &node.tags {
                tags.add(tag);
            }
        });
        if held.is_err() {
            let mut tags = Tags::default();
            for tag in &node.tags {
                tags.add(tag);
            }
            eng.world_mut().insert_one(entity, tags)?;
        }
    }
    for (key, handler, value) in handlers.of(&node.extra) {
        if let Err(why) = handler(eng, entity, value) {
            // A component it refuses leaves the node without it, and says why
            // on the node, rather than failing the whole scene over one value.
            if crate::components::is_registered(eng, key) {
                let property = property_of(eng, key, value, &why);
                let path: Vec<&str> = std::iter::once(key).chain(property.as_deref()).collect();
                let said = format!("node '{}': {why:#}", node.name);
                if !keep(eng, build, index, &path, Level::Error, &said) {
                    tracing::error!(node = %node.name, component = %key, "{why:#}");
                }
                continue;
            }
            return Err(why.context(format!("scene key '{key}' on node '{}'", node.name)));
        }
    }
    // Kept to be written back: a plugin this build lacks still owns the key.
    let mut unhandled = toml::Table::new();
    for (key, value) in &node.extra {
        if !handlers.has(key) {
            let said = format!("scene key '{key}' on node '{}'", node.name);
            report_unhandled(eng, build, index, &[key.as_str()], &said);
            unhandled.insert(key.clone(), value.clone());
        }
    }
    if !unhandled.is_empty() {
        eng.world_mut()
            .insert_one(entity, crate::scene_toml::Unhandled(unhandled))?;
    }
    if let Some(script) = &node.script {
        if script.source().is_empty() {
            bail!("node '{}' has a script key with no source", node.name);
        }
        let props = props_of(&script.props)
            .with_context(|| format!("script properties on node '{}'", node.name))?;
        // A checker holds the scripts, so it hears here what attaching refuses.
        if checking(eng)
            && let Some(why) = plugin_attached(eng, script.source())
        {
            keep(eng, build, index, &[keys::SCRIPT], Level::Error, &why);
        }
        build.pending.retain(|(e, _, _)| *e != entity);
        build
            .pending
            .push((entity, script.source().to_string(), props.into()));
    }
    Ok(())
}

/// Report a key nothing handles: a typo or a component that is gone, unless
/// this host lacks a module that may own it. The scene loads either way.
fn report_unhandled(eng: &Engine, build: &Build, index: usize, path: &[&str], key: &str) {
    let said = format!("{key} has no registered handler");
    if eng.try_resource::<LacksKeyOwner>().is_some() {
        if !keep(eng, build, index, path, Level::Warning, &said) {
            tracing::warn!("{said}");
        }
    } else {
        refuse(eng, build, index, path, &said);
    }
}

/// Say what the build refused and went on without: to the checker building
/// the scene, or to the log of a run.
fn refuse(eng: &Engine, build: &Build, index: usize, path: &[&str], said: &str) {
    if !keep(eng, build, index, path, Level::Error, said) {
        tracing::error!("{said}");
    }
}

/// Build a prefab under the node that names it, with every id inside it
/// prefixed by this node's own.
fn build_instance(
    eng: &Engine,
    node: &SceneNode,
    id: &str,
    entity: Entity,
    build: &mut Build,
) -> Result<()> {
    let prefab = node.instance.as_deref().unwrap_or_default();
    if build.open.iter().any(|open| open == prefab) {
        let mut chain = build.open.clone();
        chain.push(prefab.to_string());
        bail!("a prefab cannot contain itself: {}", chain.join(" -> "));
    }
    let (source, doc) = scene_doc(eng, prefab)?;
    let inner = format!("{}{}/", build.prefix, id);
    let outer = std::mem::replace(&mut build.prefix, inner);
    build.open.push(prefab.to_string());
    let outcome = build_doc(eng, &doc, &source, entity, build);
    build.open.pop();
    build.prefix = outer;
    outcome
}

/// Apply this node's `overrides` to the instance it just built, answering
/// the ones whose path names nothing inside it.
///
/// A path that no longer names anything is an error and is kept: the prefab
/// may have moved a node, so the edit applies to nothing until the path is
/// fixed, and dropping it would lose work the file still holds. Everything
/// else is dispatched exactly as a node's own keys are, so an override reaches
/// components and the transform both.
pub(super) fn apply_overrides(
    eng: &Engine,
    (index, node): (usize, &SceneNode),
    entity: Entity,
    handlers: &SceneKeys<'_>,
    build: &mut Build,
) -> toml::Table {
    let mut unmatched = toml::Table::new();
    for (path, table) in &node.overrides {
        let over = [keys::OVERRIDES, path.as_str()];
        let Some(target) = scene::find_node(&eng.world(), entity, path) else {
            let said = format!(
                "override '{path}' on node '{}' names nothing inside the instance",
                node.name
            );
            refuse(eng, build, index, &over, &said);
            unmatched.insert(path.clone(), table.clone());
            continue;
        };
        let Some(table) = table.as_table() else {
            let said = format!(
                "override '{path}' on node '{}' is not a table of scene keys",
                node.name
            );
            refuse(eng, build, index, &over, &said);
            continue;
        };
        apply_node_keys(eng, target, table);
        if let Some(script) = table.get(keys::SCRIPT)
            && let Err(err) = override_script(build, target, script)
        {
            let said = format!("override '{path}.script' on node '{}': {err:#}", node.name);
            refuse(eng, build, index, &[over[0], over[1], keys::SCRIPT], &said);
        }
        for (key, handler, value) in handlers.of(table) {
            // An override *patches* one property of a component the prefab
            // already described. The scene key handler would rebuild it from
            // the schema defaults, resetting every property it does not name.
            let applied = if crate::components::is_registered(eng, key) {
                crate::components::patch(eng, target, key, value)
            } else {
                handler(eng, target, value)
            };
            if let Err(err) = applied {
                let property = property_of(eng, key, value, &err);
                let at: Vec<&str> = over
                    .into_iter()
                    .chain([key])
                    .chain(property.as_deref())
                    .collect();
                let said = format!("override '{path}.{key}' on node '{}': {err:#}", node.name);
                refuse(eng, build, index, &at, &said);
            }
        }
        for key in table.keys() {
            if key != words::SCRIPT && !NODE_KEYS.contains(&key.as_str()) && !handlers.has(key) {
                let said = format!("override '{path}.{key}' on node '{}'", node.name);
                report_unhandled(eng, build, index, &[over[0], over[1], key.as_str()], &said);
            }
        }
    }
    unmatched
}

/// A node's `props` overrides, as the host takes them. Order is the table's,
/// which `toml` keeps sorted, so two runs write the same instance.
fn props_of(props: &toml::Table) -> Result<Vec<(String, Value)>> {
    props
        .iter()
        // copy: the host keeps the names past the scene.
        .map(|(k, v)| Ok((k.clone(), crate::node_api::from_toml(v)?)))
        .collect()
}

/// Retune a prefab node's script from the instance that named it: the
/// override's `props` are merged over the ones the prefab set, and its
/// `source` replaces the file.
///
/// This edits the pending attachment rather than the node, because a script
/// is attached once the whole tree exists — which has not happened yet. An
/// override on a node the prefab gave no script to is one nothing can act on,
/// so it says so.
fn override_script(build: &mut Build, target: Entity, value: &toml::Value) -> Result<()> {
    let over = value
        .as_table()
        .context("reading the script key: it is a table of `source` and `props`")?;
    let source = match over.get(keys::SOURCE) {
        None => "",
        Some(source) => source
            .as_str()
            .context("reading the script key: `source` is a path")?,
    };
    let props = match over.get(keys::PROPS) {
        None => Vec::new(),
        Some(props) => props_of(
            props
                .as_table()
                .context("reading the script key: `props` is a table")?,
        )?,
    };
    let Some(pending) = build.pending.iter_mut().find(|(e, _, _)| *e == target) else {
        bail!("the node it names has no script to retune");
    };
    if !source.is_empty() {
        pending.1 = source.to_string();
    }
    // copy: the prefab's props are merged under the override's, once an override.
    let mut merged = pending.2.to_vec();
    for (name, value) in props {
        match merged.iter_mut().find(|(n, _)| *n == name) {
            Some(slot) => slot.1 = value,
            None => merged.push((name, value)),
        }
    }
    pending.2 = merged.into();
    Ok(())
}

/// No prefix for the first copy of a scene file, which keeps the file's ids,
/// and a fresh one for a copy whose root id a live node already has: a
/// snapshot and a binding row find a node by its id, so two copies sharing
/// the file's would take each other's state and clicks.
pub(super) fn copy_prefix(eng: &Engine, doc: &SceneDoc, base: Entity) -> String {
    let ids = doc
        .ids
        .get_or_init(|| repair_ids(&doc.nodes, !checking(eng)));
    let Some(root_id) = doc
        .nodes
        .iter()
        .position(|node| node.parent.is_empty())
        .and_then(|at| ids.get(at))
    else {
        return String::new();
    };
    // The game an editor plays stands apart from the editor's own nodes, as
    // it would in a process of its own.
    let content = content_scope(eng);
    let taken = {
        let world = eng.world();
        let scope = content.filter(|&scope| scene::is_within(&world, base, scope));
        scene::collect_subtree(&world, scope.unwrap_or_else(|| eng.root()))
            .into_iter()
            .any(|node| {
                world
                    .get::<&crate::components::StableId>(node)
                    .is_ok_and(|id| id.0 == *root_id)
                    && (scope.is_some()
                        || content.is_none_or(|game| !scene::is_within(&world, node, game)))
            })
    };
    if taken {
        format!("{}/", crate::ids::mint(eng))
    } else {
        String::new()
    }
}
