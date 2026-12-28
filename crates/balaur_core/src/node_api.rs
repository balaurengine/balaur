//! The node API, declared once for every language.
//!
//! Each operation takes the node as its first argument, so a backend can
//! register these as free functions or bind them as methods on its own node
//! handle: see `NODE_OPS`. Adding a language costs the sugar, not the
//! twenty-odd operations.

// Every declaration shares one signature so they can sit in a table of
// function pointers; several of them have nothing to fail at.
#![allow(clippy::unnecessary_wraps)]

use anyhow::{Result, anyhow, bail};
use balaur_script::{Effect, Module, Value};
use glamx::{EulerRot, Quat, Vec3};
use hecs::Entity;

use crate::engine::Engine;
use crate::scene::{
    self, Appearance, Children, GlobalTransform, Name, NodeScript, Parent, Tags, Transform,
};
use crate::vocabulary::keys as k;

mod scripts;
mod spaces;
use scripts::{
    attach_script, authored, call, call_async, detach_script, emit, free, has_method, instance,
    overrides, queue_free, script_field, script_path, script_props, set_script,
};
use spaces::{
    global_rotation, global_transform_2d, global_transform_3d, set_global_rotation, to_global,
    to_local,
};

/// One node operation: what a script calls, what the reference says of it, and
/// what runs, as a plain function pointer so the list stays a `const`.
pub struct NodeOp {
    pub name: &'static str,
    /// The components it drives: a script calls it on the first,
    /// `node.transform.translate(..)`.
    pub acts_on: &'static [&'static str],
    /// What a script passes after the node, and what it gets back:
    /// `"(name: string) -> node"`.
    pub signature: &'static str,
    pub doc: &'static str,
    pub call: fn(&Engine, &[Value]) -> Result<Value>,
    pub contract: Contract,
}

/// What a node operation does besides answering, for the script checker.
#[derive(Clone, Copy, Debug)]
pub struct Contract {
    pub effect: Effect,
    /// It fails on a freed node as well as on nil.
    pub live_receiver: bool,
    /// The node it returns is live.
    pub live_result: bool,
}

const fn contract(effect: Effect, live_receiver: bool, live_result: bool) -> Contract {
    Contract {
        effect,
        live_receiver,
        live_result,
    }
}

const READS: Contract = contract(Effect::Reads, false, false);
const READS_LIVE: Contract = contract(Effect::Reads, true, false);
const DRAWS: Contract = contract(Effect::Draws, false, false);
const DRAWS_LIVE: Contract = contract(Effect::Draws, true, false);
// A component write's events arrive next frame, and `queue_free` frees at its end.
const CHANGES: Contract = contract(Effect::Changes, false, false);
const CHANGES_LIVE: Contract = contract(Effect::Changes, true, false);
const CHANGES_ADDED: Contract = contract(Effect::Changes, false, true);
const FREES: Contract = contract(Effect::Frees, false, false);
const CALLS: Contract = contract(Effect::Calls, false, false);

const fn op(
    name: &'static str,
    contract: Contract,
    acts_on: &'static [&'static str],
    signature: &'static str,
    doc: &'static str,
    call: fn(&Engine, &[Value]) -> Result<Value>,
) -> NodeOp {
    NodeOp {
        name,
        acts_on,
        signature,
        doc,
        call,
        contract,
    }
}

/// Every node operation, in one list.
#[rustfmt::skip]
pub const NODE_OPS: &[NodeOp] = &[
    op("is_valid", READS, &[], "() -> bool", "Whether the node is still in the world; false rather than an error when the value is not a node.", is_valid),
    op("name", READS, &[], "() -> string", "The node's own name, empty when it carries none.", name),
    op("set_name", CHANGES_LIVE, &[], "(name: string)", "Rename the node, doing nothing when it carries no name.", set_name),
    op("path", READS, &[], "() -> string", "The node's slash-separated path, built by climbing parents from the node up to the root.", path),
    op("global_position", READS_LIVE, &["transform"], "() -> vec3", "The node's position in world space: where it is now in a `fixed_update`, and where it was last drawn in an `update`, so a camera following it does not shake.", global_position),
    op("global_rotation", READS_LIVE, &["transform"], "() -> quat::Quat", "The node's rotation in world space, read as `global_position` is; `quat::to_euler` reads it as a `rotation_euler`.", global_rotation),
    op("set_global_rotation", CHANGES_LIVE, &["transform"], "(rotation: quat::Quat)", "Turn the node to a world rotation: it writes the `rotation_euler` that turns it so under its parent's rotation, read as `global_position` is.", set_global_rotation),
    op("global_transform_2d", READS_LIVE, &["transform"], "() -> Transform2d", "The node's world transform in the plane, its shear and scale in the axes, read as `global_position` is.", global_transform_2d),
    op("global_transform_3d", READS_LIVE, &["transform"], "() -> Transform3d", "The node's world transform, its rotation and scale in the axes, read as `global_position` is.", global_transform_3d),
    op("to_global", READS_LIVE, &["transform"], "(point: vec3) -> vec3", "A point in the node's own space, where its children sit, as a world point, read as `global_position` is.", to_global),
    op("to_local", READS_LIVE, &["transform"], "(point: vec3) -> vec3", "A world point in the node's own space, the `position` a child would take to sit there, read as `global_position` is. An axis a zero scale flattens is not finite.", to_local),
    op("global_scale", READS_LIVE, &["transform"], "() -> vec3", "The node's scale in world space, read as `global_position` is.", global_scale),
    op("set_global_position", CHANGES_LIVE, &["transform"], "(point: vec3)", "Put the node at a world point, Godot's `global_position = point`: it writes the `position` that lands there under its parent's pose, read as `global_position` is, so an `update` reads the point back once a frame has drawn it. An axis a zero scale above flattens, or a point that is not finite, keeps the node's own coordinate.", set_global_position),
    op("look_at", CHANGES_LIVE, &["transform"], "(point: vec3)", "Turn the node so its -z, the way a camera and a light face, points at a world point, with +y up. It faces from where its `position` puts it now, under its parent's pose, read as `global_position` is.", look_at),
    op("get_node", READS, &[], "(path: string) -> node", "The node at an `A/B/C` path relative to this one, `..` climbing to the parent, a leading `/` starting from the root, `%Name` the node this one's scene marks `unique = true` as `Name` and a bare `%` the root of the scene holding it; nil when nothing matches.", get_node),
    op("add_child", CHANGES_ADDED, &[], "(name: string) -> node", "Create a named child node under this one and return it.", add_child),
    op("parent", READS, &[], "() -> node", "The node's parent, nil at the root.", parent),
    op("children", READS, &[], "() -> [node]", "The node's direct children, an empty list when it has none.", children),
    op("set_parent", CHANGES_LIVE, &[], "(parent: node)", "Move the node under another, keeping where it is in the world; an error for a cycle or a dead parent.", set_parent),
    op("sibling_index", READS, &[], "() -> int", "Where the node sits among its parent's children, counting from zero; 0 at the root.", sibling_index),
    op("set_sibling_index", CHANGES, &[], "(index: int)", "Move the node to that place among its siblings, clamped to the end. Order is draw order in a `row` or a `column`, and tree order in the digest.", set_sibling_index),
    op("set_state", CHANGES, &["states"], "(state: string)", "Put the node in one of its `states`: the state's table is patched over the components it names, and `on_state_changed(from, to)` follows. A node already in that state is left alone.", go_to_state),
    op("remove_component", CHANGES_LIVE, &[], "(component: string)", "Take the named component off the node.", remove_component),
    op("get_component", READS, &[], "(component: string) -> any", "The named component's properties as a table, nil when the node does not carry it.", get_component),
    op("component_property", READS, &[], "(component: string, property: string) -> any", "One property of the named component, nil when the node does not carry it: what a caller reading a single value should ask for.", component_property),
    op("has_component", READS, &[], "(component: string) -> bool", "Whether the node carries the named component.", has_component),
    op("component_names", READS, &[], "() -> [string]", "The names of every component on the node.", component_names),
    op("stable_id", READS, &[], "() -> string", "The node's stable id: what a scene file declared, or what it was given when it was spawned. Survives rename and reparent, which a path does not.", stable_id),
    op("descendants", READS, &[], "() -> [node]", "Every node under this one, in tree order, the node itself excluded.", descendants),
    op("script_path", READS, &[], "() -> string", "The path of the script the node names, nil when it names none; named whether or not it runs.", script_path),
    op("overrides", READS, &[], "() -> any", "What the node changes of what the prefab that built it asks: a table by component of the properties it sets differently, and its script's under `script`. Empty for a node no prefab built.", overrides),
    op("script_props", READS, &[], "() -> any", "What the node sets over its script's exported defaults, as a table; empty when it sets nothing.", script_props),
    op("set_script", CHANGES, &[], "(path: string?, props: any)", "Name the node's script and what it sets, without running it: what a scene's `script` key says and `attach_script` also starts. Nil takes the script off.", set_script),
    op("instance", READS, &[], "() -> string?", "The prefab file the node instances, nil when it instances none.", instance),
    op("has_method", READS, &[], "(method: string) -> bool", "Whether the node's script declares this method, so a caller can tell \"no handler\" from \"a handler that answered nothing\".", has_method),
    op("script_field", CALLS, &[], "(name: string) -> any", "A member the node's script instance holds, read by another script: GDScript's `node.speed`. Nil for no script or no such member.", script_field),
    op("call", CALLS, &[], "(method: string, arg1: any, arg2: any, arg3: any, arg4: any) -> any", "Call a method on the node's script and return what it gives back; nil when there is no such script or method.", call),
    op("call_async", CALLS, &[], "(method: string, arg1: any, arg2: any, arg3: any, arg4: any) -> int", "Call a method that may suspend, and get a token `task.wait` resumes with its result once it returns: `task::wait(door.call_async(\"open\")).await`, a GDScript `await door.open()`.", call_async),
    op("emit", CHANGES, &[], "(name: string, payload: any)", "Emit an event from this node, delivered at the top of the next frame to whoever subscribed to `name` on this node, and to whoever subscribed to `name` from anyone. `call` is the twin that reaches one known script, now.", emit),
    op("attach_script", CALLS, &[], "(path: string, props: any)", "Attach the script at a path, with an optional table overriding what the script exports.", attach_script),
    op("detach_script", CALLS, &[], "()", "Drop the script instance on this node, so no further lifecycle call reaches it; the node and its components stay.", detach_script),
    op("queue_free", CHANGES, &[], "()", "Destroy the node and its subtree at the end of the frame.", queue_free),
    op("free", FREES, &[], "()", "Destroy the node and its subtree now, scripts detached first: what a tool editing a scene does, where no script of the subtree is running. A game frees with `queue_free`.", free),
    op("authored", READS, &[], "(component: string) -> any", "The component as a save writes it: every property it holds, an inline asset as its definition, a colour as `#rrggbb` where it is one, and no read-only property. Nil when the node does not carry it.", authored),
    op("visible", READS_LIVE, &[], "() -> bool", "Whether the node itself is set to draw; an ancestor may still hide it.", visible),
    op("set_visible", DRAWS_LIVE, &[], "(on: bool)", "Show or hide the node and everything under it, emitting `visibility_changed` with the new value when the flag moves. Physics is untouched: a hidden collider still collides.", set_visible),
    op("visible_in_tree", READS, &[], "() -> bool", "What the renderer sees, drawn or headless: false when the node or any ancestor is hidden, or when it sits in a menu that is shut, a dialog or a window that is closed, a fold that is folded, a tab's page not showing, or a viewport with no size.", visible_in_tree),
    op("tint", READS_LIVE, &[], "() -> color", "The node's own tint as r, g, b, a channel floats; an ancestor's multiplies into it on the way to the screen.", tint),
    op("set_tint", DRAWS_LIVE, &[], "(color: Color)", "Multiply a colour into everything the node and its subtree draw, alpha included, one meaning untinted. A renderable's own `color` is the node's alone; this is the one that inherits.", set_tint),
    op("effective_tint", READS, &[], "() -> color", "What the renderer multiplies by: this node's tint with every ancestor's folded in.", effective_tint),
    op("overlay", READS_LIVE, &[], "() -> color", "The node's own overlay colour as r, g, b, a channel floats; transparent black lays nothing over.", overlay),
    op("set_overlay", DRAWS_LIVE, &[], "(color: Color)", "Lay a colour over every pixel the node and its subtree draw, mixing its colour `a` of the way toward it and keeping its alpha, as a canvas fills `source-atop`: `Color(1.0, 0.78, 0.24, 0.6)` gilds a sprite's opaque pixels at 60 %. An ancestor's lays over the node's. Transparent black lays nothing.", set_overlay),
    op("effective_overlay", READS, &[], "() -> color", "What the renderer lays over: this node's overlay with every ancestor's laid over it, as one colour.", effective_overlay),
    op("material", READS_LIVE, &[], "() -> string", "The `material` asset the node names itself, empty when it takes its parent's.", material),
    op("z_index", READS_LIVE, &[], "() -> int", "The node's own draw layer, added to its parent's unless set absolute.", z_index),
    op("set_z_index", DRAWS_LIVE, &[], "(z: int, relative: bool?)", "Put the node and its subtree on a draw layer: higher draws later. It adds to the parent's layer unless `relative` is false, which makes it absolute.", set_z_index),
    op(crate::process::KEY, READS, &[], "() -> string", "When this node ticks, as a `node::PROCESS_*` constant. `PROCESS_INHERIT` is the default and takes the nearest ancestor's answer.", process),
    op("set_process", CHANGES, &[], "(mode: string)", "Set when the node and its subtree tick, as a `node::PROCESS_*` constant. `PROCESS_ALWAYS` runs through a pause, which is what a pause menu is; `PROCESS_DISABLED` never runs; `PROCESS_INHERIT` goes back to the parent's. Physics is one world and is held whole by a pause whatever this says.", set_process),
    op("reset_interpolation", DRAWS, &[], "()", "Throw away the poses the node was blending and start again from where it is, so a teleport does not streak across the level. `physics3d.teleport` and `physics2d.teleport` call it for you.", reset_interpolation),
    op("tags", READS, &[], "() -> [string]", "The names the node is filed under, sorted.", tags),
    op("has_tag", READS, &[], "(tag: string) -> bool", "Whether the node is filed under a name.", has_tag),
    op("add_tag", CHANGES_LIVE, &[], "(tag: string)", "File the node under a name; `scene.tagged` finds it from then on.", add_tag),
    op("remove_tag", CHANGES_LIVE, &[], "(tag: string)", "Take a name off the node; a name it never had is left alone.", remove_tag),
];

/// Register every node operation into a binding group as a free function.
///
/// A backend that gives its node handle method syntax walks `NODE_OPS`
/// itself instead; this is the plain path.
pub fn install_node_api(m: &mut Module<Engine>) {
    m.module_doc(
        "What every node has: name, path, transform, children, components and script. Each function takes the node first; scripts call it as a method, `self.node.get_node(\"Arm\")`.",
    );
    for mode in crate::process::ProcessMode::ALL {
        m.constant(
            &format!("PROCESS_{}", mode.name().to_ascii_uppercase()),
            Value::Str(mode.name().into()),
        );
    }
    for op in NODE_OPS {
        m.describe(&[(op.name, op.acts_on, op.signature, op.doc)]);
        let registered = m.function_raw(op.name, Box::new(op.call));
        registered.effect(op.contract.effect);
        if op.contract.live_receiver {
            registered.live_receiver();
        }
        if op.contract.live_result {
            registered.live_result();
        }
    }
}

pub(crate) fn node(args: &[Value]) -> Result<Entity> {
    match args.first() {
        Some(Value::Node(id)) => crate::entity_of(balaur_script::NodeId(*id)),
        _ => Err(anyhow!("expected a node as the first argument")),
    }
}

fn text(args: &[Value], i: usize) -> Result<&str> {
    match args.get(i) {
        Some(Value::Str(s)) => Ok(s),
        other => Err(anyhow!("argument {i} should be a string, got {other:?}")),
    }
}

fn vec3(v: Vec3) -> Value {
    Value::Vec3([v.x, v.y, v.z])
}

fn flag(args: &[Value], i: usize) -> Result<bool> {
    match args.get(i) {
        Some(Value::Bool(b)) => Ok(*b),
        other => Err(anyhow!(
            "argument {i} should be true or false, got {other:?}"
        )),
    }
}

fn integer(args: &[Value], i: usize) -> Result<i32> {
    match args.get(i) {
        Some(Value::Int(n)) => Ok(*n as i32),
        Some(Value::Num(n)) => Ok(*n as i32),
        other => Err(anyhow!(
            "argument {i} should be a whole number, got {other:?}"
        )),
    }
}

fn with_appearance<R>(eng: &Engine, e: Entity, f: impl FnOnce(&mut Appearance) -> R) -> Result<R> {
    let world = eng.world();
    let mut appearance = world
        .get::<&mut Appearance>(e)
        .map_err(|_| anyhow!("node is dead"))?;
    Ok(f(&mut appearance))
}

fn visible(eng: &Engine, args: &[Value]) -> Result<Value> {
    with_appearance(eng, node(args)?, |a| Value::Bool(a.visible))
}

fn set_visible(eng: &Engine, args: &[Value]) -> Result<Value> {
    let on = flag(args, 1)?;
    let e = node(args)?;
    crate::changes::node_keys(eng, e);
    if !crate::scene::set_visible(eng, e, on) {
        bail!("node is dead");
    }
    Ok(Value::Nil)
}

/// What a node emits when its own `visible` flips, carrying the new value.
/// An ancestor hiding it does not: the flag this reports is the node's own.
pub const VISIBILITY_CHANGED_EVENT: &str = "visibility_changed";
/// What a parent announces when a node is added under it, carrying the child.
pub const CHILD_ADDED_EVENT: &str = "child_added";
/// What a parent announces as a child leaves it, freed or moved: a freed
/// child is still readable in the parent's own hook, gone by the next pump.
pub const CHILD_REMOVED_EVENT: &str = "child_removed";
/// What a node announces when its name changes, carrying the name it had.
pub const RENAMED_EVENT: &str = "renamed";
/// What a node announces when it moves under another parent, carrying the
/// parent it left.
pub const REPARENTED_EVENT: &str = "reparented";

/// What every node announces, whatever its components, with its payload.
pub const NODE_EVENTS: &[(&str, &str)] = &[
    (VISIBILITY_CHANGED_EVENT, "its own `visible`, now"),
    (CHILD_ADDED_EVENT, "the child"),
    (
        CHILD_REMOVED_EVENT,
        "the child; freed, it is still readable in this node's own hook",
    ),
    (RENAMED_EVENT, "the name it had; `name()` says the new one"),
    (
        REPARENTED_EVENT,
        "the parent it left; `parent()` says the new one",
    ),
];

/// What the renderer sees: false when any ancestor is hidden, or when one
/// holds what it opens shut (`scene::Shut`).
fn visible_in_tree(eng: &Engine, args: &[Value]) -> Result<Value> {
    let e = node(args)?;
    let world = eng.world();
    if !scene::composed_appearance(&world, e).visible {
        return Ok(Value::Bool(false));
    }
    let Some(shut) = eng.try_resource::<scene::Shut>() else {
        return Ok(Value::Bool(true));
    };
    Ok(Value::Bool(!shut.borrow().hides(&world, e)))
}

fn process(eng: &Engine, args: &[Value]) -> Result<Value> {
    let e = node(args)?;
    let mode = crate::process::own(&eng.world(), e);
    Ok(Value::Str(mode.name().to_string()))
}

fn set_process(eng: &Engine, args: &[Value]) -> Result<Value> {
    let named = text(args, 1)?;
    let mode = crate::process::ProcessMode::parse(named)
        .ok_or_else(|| anyhow!("'{named}' is not a process mode"))?;
    let e = node(args)?;
    crate::changes::node_keys(eng, e);
    crate::process::set(&mut eng.world_mut(), e, mode);
    Ok(Value::Nil)
}

fn reset_interpolation(eng: &Engine, args: &[Value]) -> Result<Value> {
    let e = node(args)?;
    crate::interpolate::reset(eng, e);
    Ok(Value::Nil)
}

fn tint(eng: &Engine, args: &[Value]) -> Result<Value> {
    with_appearance(eng, node(args)?, |a| Value::Color(a.tint.into()))
}

/// `set_tint(node, color)`. It multiplies into every descendant's, which is
/// what a renderable's own `color` does not do.
fn set_tint(eng: &Engine, args: &[Value]) -> Result<Value> {
    let colour = match args.get(1) {
        Some(Value::Color(rgba)) => glamx::Vec4::from_array(*rgba),
        Some(other) => bail!("a tint is a Color, not a {}", other.type_name()),
        None => bail!("a tint is a Color, and none was given"),
    };
    let e = node(args)?;
    crate::changes::node_keys(eng, e);
    with_appearance(eng, e, |a| a.tint = colour)?;
    scene::appearance_written(eng, e);
    Ok(Value::Nil)
}

/// What the renderer sees: every ancestor's tint multiplied into this one's.
fn effective_tint(eng: &Engine, args: &[Value]) -> Result<Value> {
    let e = node(args)?;
    let world = eng.world();
    Ok(Value::Color(
        scene::composed_appearance(&world, e).tint.into(),
    ))
}

fn overlay(eng: &Engine, args: &[Value]) -> Result<Value> {
    with_appearance(eng, node(args)?, |a| Value::Color(a.overlay.into()))
}

fn set_overlay(eng: &Engine, args: &[Value]) -> Result<Value> {
    let colour = match args.get(1) {
        Some(Value::Color(rgba)) => glamx::Vec4::from_array(*rgba),
        Some(other) => bail!("an overlay is a Color, not a {}", other.type_name()),
        None => bail!("an overlay is a Color, and none was given"),
    };
    let e = node(args)?;
    crate::changes::node_keys(eng, e);
    with_appearance(eng, e, |a| a.overlay = colour)?;
    scene::appearance_written(eng, e);
    Ok(Value::Nil)
}

fn effective_overlay(eng: &Engine, args: &[Value]) -> Result<Value> {
    let e = node(args)?;
    let world = eng.world();
    Ok(Value::Color(
        scene::composed_appearance(&world, e).overlay.into(),
    ))
}

fn material(eng: &Engine, args: &[Value]) -> Result<Value> {
    with_appearance(eng, node(args)?, |a| {
        Value::Str(a.material.reference().to_string())
    })
}

fn z_index(eng: &Engine, args: &[Value]) -> Result<Value> {
    with_appearance(eng, node(args)?, |a| Value::Int(i64::from(a.z_index)))
}

/// `set_z_index(node, z)` adds to the parent's; `relative` false makes it
/// absolute.
fn set_z_index(eng: &Engine, args: &[Value]) -> Result<Value> {
    let z = integer(args, 1)?;
    let relative = !matches!(args.get(2), Some(Value::Bool(false)));
    let e = node(args)?;
    crate::changes::node_keys(eng, e);
    with_appearance(eng, e, |a| {
        a.z_index = z;
        a.z_as_relative = relative;
    })?;
    scene::appearance_written(eng, e);
    Ok(Value::Nil)
}

fn tags(eng: &Engine, args: &[Value]) -> Result<Value> {
    let e = node(args)?;
    let world = eng.world();
    let list = world
        .get::<&Tags>(e)
        .map(|t| t.0.iter().cloned().map(Value::text).collect())
        .unwrap_or_default();
    Ok(Value::List(list))
}

fn has_tag(eng: &Engine, args: &[Value]) -> Result<Value> {
    let e = node(args)?;
    let tag = text(args, 1)?;
    let world = eng.world();
    Ok(Value::Bool(world.get::<&Tags>(e).is_ok_and(|t| t.has(tag))))
}

fn add_tag(eng: &Engine, args: &[Value]) -> Result<Value> {
    let e = node(args)?;
    let tag = text(args, 1)?.to_string();
    if tag.is_empty() {
        bail!("a tag needs a name");
    }
    crate::changes::node_keys(eng, e);
    let mut world = eng.world_mut();
    if let Ok(mut tags) = world.get::<&mut Tags>(e) {
        tags.add(&tag);
        return Ok(Value::Nil);
    }
    let mut tags = Tags::default();
    tags.add(&tag);
    world
        .insert_one(e, tags)
        .map_err(|_| anyhow!("node is dead"))?;
    Ok(Value::Nil)
}

fn remove_tag(eng: &Engine, args: &[Value]) -> Result<Value> {
    let e = node(args)?;
    let tag = text(args, 1)?;
    crate::changes::node_keys(eng, e);
    let world = eng.world();
    if let Ok(mut tags) = world.get::<&mut Tags>(e) {
        tags.remove(tag);
    }
    Ok(Value::Nil)
}

fn is_valid(eng: &Engine, args: &[Value]) -> Result<Value> {
    let Ok(e) = node(args) else {
        return Ok(Value::Bool(false));
    };
    Ok(Value::Bool(eng.world().contains(e)))
}

fn name(eng: &Engine, args: &[Value]) -> Result<Value> {
    let e = node(args)?;
    let world = eng.world();
    Ok(Value::Str(
        world
            .get::<&Name>(e)
            // copy: the name outlives the world's borrow.
            .map(|n| n.0.clone())
            .unwrap_or_default(),
    ))
}

fn set_name(eng: &Engine, args: &[Value]) -> Result<Value> {
    let e = node(args)?;
    let name = text(args, 1)?;
    // copy: the name outlives the world's borrow.
    let Ok(was) = eng.world().get::<&Name>(e).map(|n| n.0.clone()) else {
        bail!("node is dead");
    };
    scene::rename(&eng.world(), e, name);
    if was != name {
        crate::changes::renamed(eng, e, was);
    }
    Ok(Value::Nil)
}

fn path(eng: &Engine, args: &[Value]) -> Result<Value> {
    let e = node(args)?;
    Ok(Value::Str(scene::node_path(&eng.world(), e)))
}

/// `f` over the node's world pose, as [`scene::world_pose`] answers it.
fn global<R>(eng: &Engine, args: &[Value], f: impl FnOnce(&GlobalTransform) -> R) -> Result<R> {
    let e = node(args)?;
    let g = scene::world_pose(eng, e).ok_or_else(|| anyhow!("node is dead"))?;
    Ok(f(&g))
}

fn global_position(eng: &Engine, args: &[Value]) -> Result<Value> {
    global(eng, args, |g| vec3(g.position))
}

fn global_scale(eng: &Engine, args: &[Value]) -> Result<Value> {
    global(eng, args, |g| vec3(g.scale))
}

/// The rotation that faces -z along `ahead` with +y up. Straight up or down
/// has no +y to keep, so the top of the view takes z instead.
#[must_use]
pub fn facing(ahead: Vec3) -> Option<Quat> {
    let ahead = ahead.try_normalize()?;
    let right = ahead.cross(Vec3::Y).try_normalize().unwrap_or(Vec3::X);
    let up = right.cross(ahead);
    Some(Quat::from_mat3(&glamx::Mat3::from_cols(right, up, -ahead)).normalize())
}

/// The pose of the node's parent, and the node's own
/// local transform: what a world-space write is solved against.
fn placed_under(eng: &Engine, e: Entity) -> (GlobalTransform, Transform) {
    let parent = eng.world().get::<&Parent>(e).ok().map(|parent| parent.0);
    let above = parent
        .and_then(|parent| scene::world_pose(eng, parent))
        .unwrap_or(GlobalTransform::identity());
    let world = eng.world();
    let own = world.get::<&Transform>(e).map(|t| *t).unwrap_or_default();
    (above, own)
}

fn floats(v: Vec3) -> toml::Value {
    toml::Value::Array(
        v.to_array()
            .map(|a| toml::Value::Float(f64::from(a)))
            .to_vec(),
    )
}

/// The `position` a child turned by `rotation` takes to sit at `point` under
/// `above`: the inverse of where `GlobalTransform::mul` places one. An axis a
/// zero scale flattens has no answer and comes back non-finite; the others
/// are still solved, axis by axis.
fn local_position(above: &GlobalTransform, point: Vec3, rotation: Quat) -> Vec3 {
    let from = point - above.position;
    let angle = scene::z_angle(above.rotation);
    let basis = scene::linear_2d(angle, above.skew, above.scale.x, above.scale.y);
    if !scene::composes_by_matrix(above, rotation, 0.0) || basis.determinant() == 0.0 {
        return (above.rotation.inverse() * from) / above.scale;
    }
    let at = basis.inverse() * from.truncate();
    Vec3::new(at.x, at.y, from.z / above.scale.z)
}

fn set_global_position(eng: &Engine, args: &[Value]) -> Result<Value> {
    let e = node(args)?;
    let point = match args.get(1) {
        Some(Value::Vec3(v)) => Vec3::from_array(*v),
        other => bail!("set_global_position takes the point as a Vec3, got {other:?}"),
    };
    let (above, own) = placed_under(eng, e);
    let solved = local_position(&above, point, own.rotation);
    let local = Vec3::select(solved.is_finite_mask(), solved, own.position);
    crate::components::set_property(
        eng,
        e,
        crate::transform::COMPONENT,
        k::POSITION,
        &floats(local),
    )?;
    Ok(Value::Nil)
}

fn look_at(eng: &Engine, args: &[Value]) -> Result<Value> {
    let e = node(args)?;
    let point = match args.get(1) {
        Some(Value::Vec3(v)) => Vec3::from_array(*v),
        other => bail!("look_at takes the point as a Vec3, got {other:?}"),
    };
    let (above, own) = placed_under(eng, e);
    let eye = above.mul(&own).position;
    // A point the node stands on has no direction to face: it keeps its own.
    let Some(turned) = facing(point - eye) else {
        return Ok(Value::Nil);
    };
    let (z, y, x) = (above.rotation.inverse() * turned).to_euler(EulerRot::ZYX);
    crate::components::set_property(
        eng,
        e,
        crate::transform::COMPONENT,
        k::ROTATION_EULER,
        &floats(Vec3::new(x, y, z)),
    )?;
    Ok(Value::Nil)
}

fn get_node(eng: &Engine, args: &[Value]) -> Result<Value> {
    let e = node(args)?;
    let world = eng.world();
    Ok(scene::find_node(&world, e, text(args, 1)?)
        .map_or(Value::Nil, |found| Value::Node(crate::node_id_of(found).0)))
}

fn add_child(eng: &Engine, args: &[Value]) -> Result<Value> {
    let e = node(args)?;
    let name = text(args, 1)?;
    let child = scene::spawn_node(&mut eng.world_mut(), name, e);
    // A game that adds a node is a game whose world changed, which is what a
    // session timeline is for. Scene loading does not come through here.
    if crate::replay::wants_events(eng) {
        crate::replay::event(
            eng,
            "node.add_child",
            format!("added {name}"),
            Some(serde_json::json!({ "name": name })),
        );
    }
    crate::changes::added(eng, e, child);
    Ok(Value::Node(crate::node_id_of(child).0))
}

fn parent(eng: &Engine, args: &[Value]) -> Result<Value> {
    let e = node(args)?;
    let world = eng.world();
    Ok(world
        .get::<&Parent>(e)
        .ok()
        .map_or(Value::Nil, |p| Value::Node(crate::node_id_of(p.0).0)))
}

/// `node:set_parent(other)`: move the node under another, keeping where it
/// is in the world.
fn set_parent(eng: &Engine, args: &[Value]) -> Result<Value> {
    let e = node(args)?;
    let parent = match args.get(1) {
        Some(Value::Node(id)) => crate::entity_of(balaur_script::NodeId(*id))?,
        other => return Err(anyhow!("argument 1 should be a node, got {other:?}")),
    };
    let stood = crate::changes::Stood::of(&eng.world(), e);
    let placed = crate::components::has(eng, e, crate::transform::COMPONENT);
    scene::reparent(&mut eng.world_mut(), e, parent)?;
    // Keeping the world pose gave a node that had none a transform to hold
    // it in, which the registry has to hear of.
    if !placed && let Some(held) = crate::components::get(eng, e, crate::transform::COMPONENT) {
        crate::components::add(eng, e, crate::transform::COMPONENT, Some(&held))?;
    }
    if stood.as_ref().map(|stood| stood.parent) != Some(parent) {
        crate::changes::moved(eng, e, stood.as_ref(), parent);
    }
    Ok(Value::Nil)
}

/// `node:sibling_index()`: where it sits among its parent's children.
fn sibling_index(eng: &Engine, args: &[Value]) -> Result<Value> {
    let e = node(args)?;
    let world = eng.world();
    let Ok(parent) = world.get::<&Parent>(e) else {
        return Ok(Value::Int(0));
    };
    let at = world
        .get::<&Children>(parent.0)
        .ok()
        .and_then(|kids| kids.0.iter().position(|&c| c == e));
    Ok(Value::Int(
        at.and_then(|at| i64::try_from(at).ok()).unwrap_or(0),
    ))
}

/// `node:set_sibling_index(i)`: move it among its siblings. Order is what a
/// container lays out in and what the digest walks, so this is a scene edit
/// rather than a view setting.
fn set_sibling_index(eng: &Engine, args: &[Value]) -> Result<Value> {
    let e = node(args)?;
    let index = match args.get(1) {
        Some(Value::Int(i)) => usize::try_from(*i).unwrap_or(0),
        Some(Value::Num(n)) => *n as usize,
        other => return Err(anyhow!("argument 1 should be an index, got {other:?}")),
    };
    let Some(stood) = crate::changes::Stood::of(&eng.world(), e) else {
        return Ok(Value::Nil);
    };
    scene::move_child_to(&eng.world_mut(), stood.parent, e, index);
    if crate::changes::Stood::of(&eng.world(), e).is_some_and(|now| now.place != stood.place) {
        crate::changes::reordered(eng, e, &stood);
    }
    Ok(Value::Nil)
}

fn children(eng: &Engine, args: &[Value]) -> Result<Value> {
    let e = node(args)?;
    let world = eng.world();
    let out = world.get::<&Children>(e).map_or_else(
        |_| Vec::new(),
        |c| {
            c.0.iter()
                .map(|&child| Value::Node(crate::node_id_of(child).0))
                .collect()
        },
    );
    Ok(Value::List(out))
}

/// `(node, component, values)`: the component whole, from the values over its
/// schema defaults, added where the node lacks it. One already holding all of
/// it is left alone. What `scene.set_components` does for each write.
///
/// # Errors
/// A node that is gone, or a component or value the node cannot take.
pub fn set_component(eng: &Engine, args: &[Value]) -> Result<Value> {
    set_component_of(eng, node(args)?, text(args, 1)?, args.get(2))?;
    Ok(Value::Nil)
}

/// [`set_component`] with its arguments read.
///
/// # Errors
/// What [`set_component`] errors on.
pub fn set_component_of(eng: &Engine, e: Entity, name: &str, values: Option<&Value>) -> Result<()> {
    let params = match values {
        None | Some(Value::Nil) => None,
        Some(v) => Some(to_toml_in(eng, v)?),
    };
    crate::components::set_whole(eng, e, name, params.as_ref())
}

/// Write one property of the component at `index`, for a backend that has
/// already resolved both the component and the key.
///
/// The conversion to TOML is core's, so a backend needs no opinion about the
/// scene format to drive one property over time.
///
/// # Errors
/// When the node is gone, the value is not one a component can hold, or the
/// component's `apply` refuses it.
pub fn set_property_at(
    eng: &Engine,
    entity: Entity,
    index: usize,
    key: &str,
    value: &Value,
) -> Result<()> {
    crate::components::set_property_at(eng, entity, index, key, &to_toml_in(eng, value)?)
}

/// Writes over what the component currently holds, so the properties the
/// table does not name survive.
///
/// The difference from `set_component` is the whole reason both exist:
/// describing a component whole is what a scene file means, and changing one
/// property is what a script driving it over time means.
///
/// A value the component refuses answers `false` rather than ending the
/// script's call, which nothing could catch: an inspector writing what a reader
/// typed expects them. A name nothing has is a typo, and ends the call.
///
/// # Errors
/// A node that is gone, or a component or property nothing has.
pub fn patch_component(eng: &Engine, args: &[Value]) -> Result<Value> {
    let given = args
        .get(2)
        .ok_or_else(|| anyhow!("a patch needs the properties to change"))?;
    patch_component_of(eng, node(args)?, text(args, 1)?, given).map(Value::Bool)
}

/// [`patch_component`] with its arguments read: whether the component took
/// the values.
///
/// # Errors
/// What [`patch_component`] errors on.
pub fn patch_component_of(eng: &Engine, e: Entity, name: &str, given: &Value) -> Result<bool> {
    let Some(why) = try_patch_component_of(eng, e, name, given)? else {
        return Ok(true);
    };
    let node = scene::node_path(&eng.world(), e);
    tracing::warn!(node, "write refused: {why:#}");
    Ok(false)
}

/// [`patch_component_of`] for a value a reader is still typing: what the
/// component refused it for, which is the caller's to show and not logged.
///
/// # Errors
/// What [`patch_component`] errors on.
pub fn try_patch_component_of(
    eng: &Engine,
    e: Entity,
    name: &str,
    given: &Value,
) -> Result<Option<anyhow::Error>> {
    // One key whose place is known is written there, with no table made.
    // Several are one write, so a component checks them together.
    let placed = match given {
        Value::Map(pairs) => match pairs.as_slice() {
            [(key, value)] => {
                crate::components::place_of(eng, name, key).map(|place| (place, value))
            }
            _ => None,
        },
        _ => None,
    };
    let written = match placed {
        Some((place, value)) => write_placed(eng, e, &place, value),
        None => patched(eng, e, name, &to_toml_in(eng, given)?),
    };
    let Err(why) = written else {
        return Ok(None);
    };
    if names_nothing(eng, e, name, &to_toml_in(eng, given)?) {
        return Err(why);
    }
    Ok(Some(why))
}

/// A script's value written at a place: a value is built only for a kind
/// [`Given`] does not hold, and nothing is written where the place holds it.
fn write_placed(
    eng: &Engine,
    e: Entity,
    place: &crate::components::PropertyPlace,
    value: &Value,
) -> Result<()> {
    use crate::components::derived::Given;
    let numbers = |held: &[f32]| {
        let mut out = [0.0; 4];
        let count = held.len().min(4);
        out[..count].copy_from_slice(&held[..count]);
        Given::Numbers(out, count)
    };
    let given = match value {
        Value::Num(number) => Given::Float(*number),
        Value::Int(number) => Given::Int(*number),
        Value::Bool(flag) => Given::Bool(*flag),
        Value::Str(text) => Given::Text(text),
        Value::Vec2(held) => numbers(held),
        Value::Vec3(held) => numbers(held),
        Value::Color(held) => numbers(held),
        other => {
            let built = to_toml_in(eng, other)?;
            if holds(eng, e, place, Given::Value(&built)) {
                return Ok(());
            }
            return crate::components::set_property_placed(eng, e, place, Given::Value(&built));
        }
    };
    if holds(eng, e, place, given) {
        return Ok(());
    }
    crate::components::set_property_placed(eng, e, place, given)
}

/// Whether the property at `place` already holds what a write hands over.
fn holds(
    eng: &Engine,
    e: Entity,
    place: &crate::components::PropertyPlace,
    written: crate::components::derived::Given<'_>,
) -> bool {
    let mut same = false;
    crate::components::given_placed(eng, e, place, &mut |held| same = held.same_as(written)) && same
}

/// Whether a write that failed named a node that is gone, or a component or
/// property nothing has, rather than a value the component would not take.
/// Asked only of a failure, so a write that lands checks its names once.
fn names_nothing(eng: &Engine, e: Entity, name: &str, params: &toml::Value) -> bool {
    !eng.world().contains(e)
        || !crate::components::is_registered(eng, name)
        || crate::components::refuse_unknown_keys(eng, name, Some(params)).is_err()
}

fn patched(eng: &Engine, e: Entity, name: &str, params: &toml::Value) -> Result<()> {
    // One property is what a script driving a value over time writes, and
    // `set_property` is the path that does not read the table back for it.
    if let Some(table) = params.as_table()
        && table.len() == 1
        && let Some((key, value)) = table.iter().next()
    {
        return crate::components::set_property(eng, e, name, key, value);
    }
    crate::components::patch(eng, e, name, params)
}

/// `node.states.set_state(state)` — put the node in one of its `states`.
fn go_to_state(eng: &Engine, args: &[Value]) -> Result<Value> {
    crate::states::go(eng, node(args)?, text(args, 1)?)?;
    Ok(Value::Nil)
}

/// `node.state()` — the state it is in, `""` for the pose the scene gave it.
fn remove_component(eng: &Engine, args: &[Value]) -> Result<Value> {
    let e = node(args)?;
    crate::components::remove(eng, e, text(args, 1)?)?;
    Ok(Value::Nil)
}

fn get_component(eng: &Engine, args: &[Value]) -> Result<Value> {
    let e = node(args)?;
    Ok(crate::components::get(eng, e, text(args, 1)?).map_or(Value::Nil, from_toml_owned))
}

// One property: a control reading what it now holds asked for the whole
// table, and building that was a twelfth of the editor's frame.
fn component_property(eng: &Engine, args: &[Value]) -> Result<Value> {
    let e = node(args)?;
    crate::components::property(eng, e, text(args, 1)?, text(args, 2)?)
        .as_ref()
        .map_or(Ok(Value::Nil), from_toml)
}

fn has_component(eng: &Engine, args: &[Value]) -> Result<Value> {
    let e = node(args)?;
    Ok(Value::Bool(crate::components::has(eng, e, text(args, 1)?)))
}

fn component_names(eng: &Engine, args: &[Value]) -> Result<Value> {
    let e = node(args)?;
    Ok(Value::List(
        crate::components::present_on(eng, e)
            .into_iter()
            .map(Value::text)
            .collect(),
    ))
}

/// The identity that survives a rename and a reparent, where a path does not.
///
/// Empty rather than nil for a node carrying none: a caller comparing ids
/// should not have to tell two kinds of absence apart.
fn stable_id(eng: &Engine, args: &[Value]) -> Result<Value> {
    let e = node(args)?;
    Ok(Value::Str(
        crate::ids::of(&eng.world(), e).unwrap_or_default(),
    ))
}

/// Every node below this one, in tree order.
///
/// `collect_subtree` is the other walk in the tree and pops its stack, so it
/// visits siblings last-first; a script reading a subtree wants the order the
/// scene declares.
fn descendants(eng: &Engine, args: &[Value]) -> Result<Value> {
    let e = node(args)?;
    let world = eng.world();
    let mut out = Vec::new();
    let mut stack = vec![e];
    while let Some(at) = stack.pop() {
        if at != e {
            out.push(Value::Node(crate::node_id_of(at).0));
        }
        if let Ok(children) = world.get::<&Children>(at) {
            // Pushed in reverse so the stack pops them in declaration order.
            for child in children.0.iter().rev() {
                stack.push(*child);
            }
        }
    }
    Ok(Value::List(out))
}

/// One property a script declared, against the component schema vocabulary,
/// and back with every nested `default` filled in.
///
/// Here rather than in `components` because the spec arrives as a script
/// value, and this is the module that converts one: a backend asking whether
/// an `exports()` entry is well formed needs no TOML of its own.
///
/// # Errors
/// The reason, for a caller that prefixes the script and the property.
pub fn checked_property_spec(spec: &Value) -> std::result::Result<Value, String> {
    let mut table = to_toml(spec).map_err(|e| e.to_string())?;
    crate::components::validate_property(&table)?;
    crate::components::complete_property(&mut table);
    Ok(from_toml_owned(table))
}

/// Component parameters travel as TOML, so a script table and a scene file
/// describe a component the same way.
///
/// A node has no TOML form here; [`to_toml_in`] writes one as its path.
pub fn to_toml(v: &Value) -> Result<toml::Value> {
    converted(v, &|_| Err(anyhow!("a node is not component data")))
}

/// [`to_toml`], with a node written as its path from the top of the tree
/// (`/Ui/Bar`): how a scene file names one, so a script hands a `node`
/// property the node itself and the path survives the node's own moves.
pub fn to_toml_in(eng: &Engine, v: &Value) -> Result<toml::Value> {
    converted(v, &|id| {
        let entity = crate::entity_of(balaur_script::NodeId(id))?;
        Ok(toml::Value::String(scene::rooted_path(
            &eng.world(),
            entity,
        )))
    })
}

fn converted(v: &Value, node: &dyn Fn(u64) -> Result<toml::Value>) -> Result<toml::Value> {
    Ok(match v {
        Value::Nil => toml::Value::String(String::new()),
        Value::Bool(b) => toml::Value::Boolean(*b),
        Value::Int(i) => toml::Value::Integer(*i),
        Value::Num(n) => toml::Value::Float(*n),
        Value::Str(s) => toml::Value::String(s.clone()),
        Value::Node(id) => node(*id)?,
        Value::Many(_) => return Err(anyhow!("several values are not component data")),
        // TOML has no byte string, and a component that wanted one would be
        // asking for an asset reference instead.
        Value::Bytes(_) => return Err(anyhow!("bytes are not component data")),
        Value::Vec2(a) => number_list(a),
        Value::Vec3(a) => number_list(a),
        Value::Color(a) => number_list(a),
        Value::Transform2d(a) => number_list(a),
        Value::Transform3d(a) => number_list(a),
        Value::List(items) => toml::Value::Array(
            items
                .iter()
                .map(|item| converted(item, node))
                .collect::<Result<_>>()?,
        ),
        Value::Map(pairs) => toml::Value::Table(
            pairs
                .iter()
                // copy: a table owns its keys.
                .map(|(k, val)| Ok((k.clone(), converted(val, node)?)))
                .collect::<Result<_>>()?,
        ),
    })
}

fn number_list(a: &[f32]) -> toml::Value {
    toml::Value::Array(
        a.iter()
            .map(|n| toml::Value::Float(f64::from(*n)))
            .collect(),
    )
}

/// [`from_toml`] of a tree nobody reads again: its strings move rather than copy.
#[must_use]
pub fn from_toml_owned(v: toml::Value) -> Value {
    match v {
        toml::Value::String(s) => Value::Str(s),
        toml::Value::Integer(i) => Value::Int(i),
        toml::Value::Float(f) => Value::Num(f),
        toml::Value::Boolean(b) => Value::Bool(b),
        toml::Value::Datetime(d) => Value::Str(d.to_string()),
        toml::Value::Array(items) => Value::List(items.into_iter().map(from_toml_owned).collect()),
        toml::Value::Table(table) => Value::Map(
            table
                .into_iter()
                .map(|(k, val)| (k, from_toml_owned(val)))
                .collect(),
        ),
    }
}

pub fn from_toml(v: &toml::Value) -> Result<Value> {
    Ok(match v {
        toml::Value::String(s) => Value::Str(s.clone()),
        toml::Value::Integer(i) => Value::Int(*i),
        toml::Value::Float(f) => Value::Num(*f),
        toml::Value::Boolean(b) => Value::Bool(*b),
        toml::Value::Datetime(d) => Value::Str(d.to_string()),
        toml::Value::Array(items) => {
            Value::List(items.iter().map(from_toml).collect::<Result<_>>()?)
        }
        toml::Value::Table(table) => Value::Map(
            table
                .iter()
                .map(|(k, val)| Ok((k.as_str().into(), from_toml(val)?)))
                .collect::<Result<_>>()?,
        ),
    })
}
