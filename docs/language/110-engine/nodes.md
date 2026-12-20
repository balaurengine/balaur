---
title: Nodes and components
description: "The Node type in Balaur Script: finding nodes, reading and writing component properties, calling component operations, and reaching another script."
image: /img/social/scripting.png
sidebar_position: 3
---

# Nodes and components

`Node` is a handle to a node of the scene. Its operations are methods, and each of its components is
a field.

## Finding nodes

```bs
pub fn look(node: Node) {
    let world = scene::root().get_node("World");
    let enemy = node.get_node("../Enemy");
    let parent = node.parent();
    for child in node.children() {
        log::info(child.name());
    }
    if enemy.is_valid() {
        log::info(enemy.path());
    }
}
```

A lookup that finds nothing answers no node rather than failing, and `is_valid()` tells them apart. So
does a node that has been freed, which makes the check worth keeping in a field you hold across frames.

Registered component names are available as constants. Use
`node.has_component(component::SPRITE)` to check for a sprite.

A node its scene file marks `unique = true` is found from any node of that scene as `%Name`, wherever
it stands in the tree:

```toml
[[nodes]]
name = "Rows"
parent = "Screen/Panel/Body"
unique = true
```

`node.get_node("%Rows")` finds it, as does a binding's `target` or a script property's path, and a path
goes on from it: `%Rows/First`.

The name belongs to the file that wrote the node. A part placed in a screen
keeps its own, so each row of a list answers its own `%Label`, and the screen's names never reach into a
part. A part's root reads its own file's names. A scene made at run time with `scene::instantiate` keeps
its file's names too. Two unique nodes of one name in a file refuse to load, and so does a root marked
unique.

A bare `%` is the root of the scene holding the node, which no name marks: `node.get_node("%")` from a
screen's button is the screen. A part's root is held by the scene that placed it.

A plain path breaks without a word when a scene is rearranged. The `plain-node-path` rule of
`[check] script_lints` warns on each path a script or a scene spells with a plain name or `..`.

## Properties

A component's properties read and write as fields, checked against its schema at compile time. A misspelled
property does not compile.

`(node?.sprite?.offset).or(Vec2::ZERO)` reads an optional component property.
The first `?.` checks whether the node is live. The second checks for the
component. The receiver runs once. Either missing value skips the read and
leaves the fallback to the caller.

```bs
pub fn lift(node: Node) {
    let p = node.transform.position;
    node.transform.position = vec3(p.x, p.y + 1.0, p.z);
    node.transform.rotation_euler = vec3(0.0, math::to_radians(90.0), 0.0);
}
```

Rotations are in radians, and the inspector shows degrees.

## Operations

A component's operations are methods on its field. The [component reference](/docs/reference/components)
lists them.

```bs
pub fn kick(node: Node) {
    node.body2d.apply_impulse(vec2(0.0, 12.0));
    if node.body2d.linear_velocity().x > 5.0 {
        node.body2d.set_linear_velocity(vec2(5.0, 0.0));
    }
}
```

## Whole components

Where a component's name is computed, or several keys change at once, pass an `any` map.

```bs
pub fn make_solid(node: Node) {
    let body = scene::ComponentWrite { node: node, component: "body3d", values: { "kind": physics3d::BODY_DYNAMIC } };
    scene::set_components([body]);
    body.values = { "mass": 2.0, "gravity_scale": 0.5 };
    if !scene::patch_components([body]) {
        log::warn("the body refused its mass");
    }
}
```

`scene::set_components` gives each node its component whole, and `scene::patch_components` changes
only the keys each write names. Both take a list, applied in order, and leave a value that is already
held alone. `patch_components` answers `false`, and logs why, where a component refuses a value.
`scene::try_patch_components` is the same write for a value someone is still typing: a refusal is not
logged, and `scene::warnings(node)` has the reason to show beside the field.

## Other scripts

There are three ways to reach another script.

| Way | Written | For |
| --- | --- | --- |
| Typed | `let tree: scene_tree::SceneTree? = node.script;` | a script whose class you know |
| By name | `node.call("method", arg)` | any node, checked at run time |
| By [event](events.md) | `self.node.emit("hit", payload)` | whoever is listening |

The typed form answers nil when the node runs another class. On a match, a call on it is a direct call,
with its types checked.

`balaur check` warns with `untyped-call` on a call by name whose node runs a script it can tell, since
the typed form reaches that one. A call on the script's own node stays: it runs as a call of its own,
so an error in it ends that call alone.

```bs
// scripts/scene_tree.bs
pub class SceneTree {
    node: Node,
    pub size: int,
}
```

```bs
// scripts/inspector.bs
use scene_tree;

pub class Inspector {
    node: Node,
}

impl Inspector {
    pub fn init() {
        let tree: scene_tree::SceneTree? = self.node.get_node("../Tree").script;
        if tree != nil {
            log::info("{tree.unwrap().size}");
        }
    }
}
```

A parameter typed as a script's class does the same for a node the engine hands in: the source of an
event, or the node a `bindings` row sits on. A `scene_tree::SceneTree?` parameter is nil for a node running
another class, and a plain `scene_tree::SceneTree` fails that call with an error naming the class.

```bs
// scripts/outline.bs
use scene_tree;

pub class Outline {
    node: Node,
    pub rows: int,
}

impl Outline {
    pub fn on_resized(_size: any, tree: scene_tree::SceneTree?) {
        if tree != nil {
            self.rows = tree.unwrap().size;
        }
    }
}
```
