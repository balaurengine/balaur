//! Paths through the tree: a node's name, kept in its parent's [`NameIndex`]
//! as it is renamed, attached and detached, and a path's walk by those names.

use hecs::{Entity, World};
use smol_str::SmolStr;

use super::place::unplaced;
use super::{Children, Name, NameIndex, NameSlot, Parent, shape_changed, unique};

/// Rename a node, keeping its parent's [`NameIndex`] right.
pub fn rename(world: &World, entity: Entity, name: &str) {
    shape_changed();
    let old = {
        let Ok(mut current) = world.get::<&mut Name>(entity) else {
            return;
        };
        if current.0 == name {
            return;
        }
        std::mem::replace(&mut current.0, name.to_string())
    };
    let Ok(parent) = world.get::<&Parent>(entity).map(|p| p.0) else {
        return;
    };
    unindex(world, parent, &old, entity);
    index_in_place(world, parent, name, entity);
    unique::renamed(world, entity, &old, name);
}

/// Append `child`, named `name`, to `parent`'s children and index it.
pub(crate) fn attach(world: &World, parent: Entity, name: &str, child: Entity) {
    shape_changed();
    crate::relationships::link::<Parent>(world, child, parent, None);
    unplaced(world, parent, child);
    if let Ok(mut index) = world.get::<&mut NameIndex>(parent) {
        if let Some(slot) = index.0.get_mut(name) {
            slot.count += 1;
        } else {
            index.0.insert(
                SmolStr::new(name),
                NameSlot {
                    first: child,
                    count: 1,
                },
            );
        }
    }
}

/// Take `child` out of `parent`'s children and its name out of the index.
pub(crate) fn detach(world: &World, parent: Entity, child: Entity) {
    shape_changed();
    if crate::relationships::target_of::<Parent>(world, child) == Some(parent) {
        crate::relationships::unlink::<Parent>(world, child);
    }
    if let Ok(name) = world.get::<&Name>(child) {
        unindex(world, parent, &name.0, child);
    }
}

/// Count `child` as a holder of `name` under `parent` wherever it sits in
/// the order, unlike [`attach`], whose child is always last.
fn index_in_place(world: &World, parent: Entity, name: &str, child: Entity) {
    let shared = {
        let Ok(mut index) = world.get::<&mut NameIndex>(parent) else {
            return;
        };
        if let Some(slot) = index.0.get_mut(name) {
            slot.count += 1;
            true
        } else {
            index.0.insert(
                SmolStr::new(name),
                NameSlot {
                    first: child,
                    count: 1,
                },
            );
            false
        }
    };
    if shared {
        reindex(world, parent, name);
    }
}

/// Drop one holder of `name` from `parent`'s index; when it was the earliest
/// of several, the next in order takes its place. The child must already be
/// out of the parent's list.
pub(super) fn unindex(world: &World, parent: Entity, name: &str, child: Entity) {
    let lost_first = {
        let Ok(mut index) = world.get::<&mut NameIndex>(parent) else {
            return;
        };
        let Some(slot) = index.0.get_mut(name) else {
            return;
        };
        slot.count -= 1;
        if slot.count == 0 {
            index.0.swap_remove(name);
            return;
        }
        slot.first == child
    };
    if lost_first {
        reindex(world, parent, name);
    }
}

/// Point `name`'s slot under `parent` at the earliest child bearing it.
pub(super) fn reindex(world: &World, parent: Entity, name: &str) {
    let Ok(mut index) = world.get::<&mut NameIndex>(parent) else {
        return;
    };
    let Some(slot) = index.0.get_mut(name) else {
        return;
    };
    if let Some(first) = child_named(world, parent, name) {
        slot.first = first;
    }
}

/// The earliest of `parent`'s children named `name`, by scanning them.
fn child_named(world: &World, parent: Entity, name: &str) -> Option<Entity> {
    let children = world.get::<&Children>(parent).ok()?;
    children
        .0
        .iter()
        .copied()
        .find(|&c| world.get::<&Name>(c).is_ok_and(|n| n.0 == name))
}

/// Resolve a `A/B/C` path relative to `from` by matching child names; `.`
/// is the node itself, `..` climbs to the parent, a leading `/` starts from
/// the top of the tree, `%Name` is the node its scene marks unique as
/// `Name`, as a Godot NodePath does, and a bare `%` is the root of the scene
/// that holds the node: for a placed scene's root, the scene that placed it.
pub fn find_node(world: &World, from: Entity, path: &str) -> Option<Entity> {
    let mut current = from;
    if path.starts_with('/') {
        while let Ok(parent) = world.get::<&Parent>(current).map(|p| p.0) {
            current = parent;
        }
    }
    for segment in path.split('/').filter(|s| !s.is_empty() && *s != ".") {
        if segment == ".." {
            current = world.get::<&Parent>(current).ok()?.0;
            continue;
        }
        if let Some(name) = segment.strip_prefix('%') {
            current = if name.is_empty() {
                unique::holder_of(world, current)?
            } else {
                unique::unique_named(world, current, name)?
            };
            continue;
        }
        current = named_child(world, current, segment)?;
    }
    Some(current)
}

fn named_child(world: &World, parent: Entity, name: &str) -> Option<Entity> {
    match world.get::<&NameIndex>(parent) {
        Ok(index) => {
            let found = index.0.get(name)?.first;
            debug_assert!(
                world.get::<&Name>(found).is_ok_and(|n| n.0 == name)
                    && world.get::<&Parent>(found).is_ok_and(|p| p.0 == parent),
                "the name index of {parent:?} is stale for {name:?}"
            );
            Some(found)
        }
        Err(_) => child_named(world, parent, name),
    }
}

/// A node's path from the top of the tree in the form [`find_node`] reads
/// from anywhere: `/` and the names below the root (`/Ui/Bar`), `/` for the
/// root itself.
pub fn rooted_path(world: &World, entity: Entity) -> String {
    let path = node_path(world, entity);
    path.find('/')
        .map_or_else(|| "/".to_owned(), |first| path[first..].to_owned())
}

/// Absolute path of a node from the root, for debugging and editor display.
pub fn node_path(world: &World, entity: Entity) -> String {
    let mut segments = Vec::new();
    let mut current = entity;
    loop {
        match world.get::<&Name>(current) {
            Ok(name) => segments.push(name.0.clone()),
            Err(_) => break,
        }
        match world.get::<&Parent>(current) {
            Ok(parent) => current = parent.0,
            Err(_) => break,
        }
    }
    segments.reverse();
    segments.join("/")
}
