//! Scene-unique names: a node its scene file marks `unique = true`, found
//! from any node of that scene as `%Name` wherever it stands, as Godot's are.
//! A bare `%` is the root of the scene holding the node, which no name marks.
//!
//! The scope is the scene file that wrote the node. Every node a file builds
//! carries [`Owner`], that build's root; the root carries [`UniqueNames`],
//! the index of its file's unique nodes. A prefab's root is both: owned by
//! the file that placed it, and the root of its own.

use hecs::{Entity, World};
use smol_str::SmolStr;

use super::{Name, is_within};

/// The root of the scene file that wrote this node.
pub struct Owner(pub Entity);

/// A node its scene file marks `unique = true`.
pub struct Unique;

/// The unique nodes of the scene file this node is the root of, by name.
#[derive(Default)]
pub struct UniqueNames(crate::collections::DetHashMap<SmolStr, Entity>);

/// The root whose names `%` reads from `from`: its own when it roots a scene,
/// else the one of the file that wrote it.
fn scope_of(world: &World, from: Entity) -> Option<Entity> {
    if world.get::<&UniqueNames>(from).is_ok() {
        return Some(from);
    }
    world.get::<&Owner>(from).ok().map(|owner| owner.0)
}

/// The node a bare `%` names from `from`: the root of the scene that holds
/// it, which for a placed scene's root is the scene that placed it, while
/// `from` is still under it. The tree's top holds itself.
pub(super) fn holder_of(world: &World, from: Entity) -> Option<Entity> {
    let owner = world.get::<&Owner>(from).ok().map(|owner| owner.0);
    match owner {
        Some(root) => is_within(world, from, root).then_some(root),
        None => world.get::<&UniqueNames>(from).is_ok().then_some(from),
    }
}

/// The node `%name` names from `from`, still under the scene that wrote it.
pub(super) fn unique_named(world: &World, from: Entity, name: &str) -> Option<Entity> {
    let scope = scope_of(world, from)?;
    let found = *world.get::<&UniqueNames>(scope).ok()?.0.get(name)?;
    holds(world, scope, found, name).then_some(found)
}

/// Whether `node` still answers `%name` in `scope`: alive, named so, and
/// not moved out from under it.
fn holds(world: &World, scope: Entity, node: Entity, name: &str) -> bool {
    world.get::<&Name>(node).is_ok_and(|held| held.0 == name) && is_within(world, node, scope)
}

/// Mark `node`, owned by `scope`, unique as `name`; the node already holding
/// it when another does.
///
/// # Errors
/// The other node unique as `name` in `scope`.
pub(crate) fn mark(
    world: &mut World,
    scope: Entity,
    node: Entity,
    name: &str,
) -> Result<(), Entity> {
    let held = world
        .get::<&UniqueNames>(scope)
        .ok()
        .and_then(|names| names.0.get(name).copied())
        .filter(|&other| other != node && holds(world, scope, other, name));
    if let Some(other) = held {
        return Err(other);
    }
    let _ = world.insert_one(node, Unique);
    if let Ok(mut names) = world.get::<&mut UniqueNames>(scope) {
        names.0.insert(SmolStr::new(name), node);
    }
    Ok(())
}

/// Keep `node`'s scene index right as it is renamed from `old` to `new`. A
/// name another node of the scene holds stays that one's.
pub(super) fn renamed(world: &World, node: Entity, old: &str, new: &str) {
    if world.get::<&Unique>(node).is_err() {
        return;
    }
    let Some(scope) = world.get::<&Owner>(node).ok().map(|owner| owner.0) else {
        return;
    };
    let taken = world
        .get::<&UniqueNames>(scope)
        .ok()
        .and_then(|names| names.0.get(new).copied())
        .is_some_and(|other| other != node && holds(world, scope, other, new));
    let Ok(mut names) = world.get::<&mut UniqueNames>(scope) else {
        return;
    };
    if names.0.get(old) == Some(&node) {
        names.0.swap_remove(old);
    }
    if taken {
        tracing::warn!(
            name = new,
            "a unique node took a name its scene's other unique node holds; `%{new}` stays that one"
        );
        return;
    }
    names.0.insert(SmolStr::new(new), node);
}

/// Take freed nodes out of their scenes' indexes.
pub(super) fn freed(world: &World, nodes: &[Entity]) {
    for &node in nodes {
        if world.get::<&Unique>(node).is_err() {
            continue;
        }
        let (Ok(owner), Ok(name)) = (world.get::<&Owner>(node), world.get::<&Name>(node)) else {
            continue;
        };
        if let Ok(mut names) = world.get::<&mut UniqueNames>(owner.0)
            && names.0.get(name.0.as_str()) == Some(&node)
        {
            names.0.swap_remove(name.0.as_str());
        }
    }
}
