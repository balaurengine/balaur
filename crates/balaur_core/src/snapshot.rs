//! Save and restore the whole simulation, for rollback.
//!
//! Replay re-simulates a session from its inputs. Rollback also has to *go
//! back*: a late input for tick N means restoring the world as it was at N
//! and stepping forward again. That needs real state, not a hash and not an
//! input log.
//!
//! Sources register the way digest and replay sources do — core owns
//! transforms, components and the RNG; physics contributes its world; the
//! script host contributes each instance's fields.
//!
//! Nodes come and go, so the `nodes` source records the live set and puts it
//! back: it frees what was spawned after the snapshot and respawns what was
//! freed, with its name, parent, components and script. It is registered
//! first, so every later source finds the entity it is about to write to.
//!
//! Everything is keyed by [`StableId`](crate::components::StableId) rather
//! than by entity index, because a respawned node is a new entity. The
//! recorded index is kept beside it for a node with no id, which no spawn
//! makes: every node is given one when it is spawned.
//!
//! A restore that crosses a `scene.switch` frees what the switch built and
//! respawns what it freed, as it does any node freed or spawned since, and
//! puts back which scene stands under which node.
//!
//! A restore logs each node it frees, puts back, renames or moves, and each
//! whose own keys it rewrites, for a `changed` listener; it announces no tree
//! event.
//!
//! A subtree tagged `local` is this machine's alone, as it is to a digest: no
//! frame holds it and no restore frees, moves or writes it.

use anyhow::{Context, Result};
use hecs::Entity;
use serde::{Deserialize, Serialize};

use balaur_script::{NodeId, Value};

use crate::changes::Change;
use crate::engine::Engine;
use crate::scene::{Children, Name, NodeScript, Parent};
use crate::vocabulary::keys;
use crate::vocabulary::words;

/// State a subsystem owns, in a form that survives being put down and picked
/// back up.
pub type SaveFn = Box<dyn Fn(&Engine) -> serde_json::Value>;
/// The inverse of a [`SaveFn`].
pub type LoadFn = Box<dyn Fn(&Engine, &serde_json::Value)>;

/// Every subsystem that owns simulation state, in registration order.
#[derive(Default)]
pub struct SnapshotRegistry(pub Vec<(String, SaveFn, LoadFn)>);

/// One moment of the simulation, keyed by source name.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Checkpoint(pub serde_json::Map<String, serde_json::Value>);

impl Checkpoint {
    pub fn encode(&self) -> Result<Vec<u8>> {
        serde_json::to_vec(self).context("encoding a snapshot")
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        serde_json::from_slice(bytes).context("decoding a snapshot")
    }
}

/// Ask every registered source for its state.
pub fn capture(eng: &Engine) -> Checkpoint {
    let mut out = serde_json::Map::new();
    if let Some(sources) = eng.try_resource::<SnapshotRegistry>() {
        for (name, save, _) in &sources.borrow().0 {
            out.insert(name.clone(), save(eng));
        }
    }
    Checkpoint(out)
}

/// Put every registered source back the way it was.
///
/// A source missing from the snapshot is left alone: the build that took it
/// had no such source. The change
/// ticks are not in a snapshot: a reader that last ran before the restore
/// hears every component as changed. Nor are typed messages: every one kept
/// is dropped.
pub fn restore(eng: &Engine, snapshot: &Checkpoint) {
    if let Some(sources) = eng.try_resource::<SnapshotRegistry>() {
        for (name, _, load) in &sources.borrow().0 {
            if let Some(value) = snapshot.0.get(name) {
                load(eng, value);
            }
        }
    }
    eng.advance_change_tick();
    crate::components::ticks::restored(eng);
    crate::messages::restored(eng);
    // Past the restore, so a write after it is newer than what a reader that
    // ran at it covered.
    eng.advance_change_tick();
    // World poses are not in a snapshot, and the next `update` reads them
    // before a sync: left as they were, they are the abandoned tick's.
    crate::scene::propagate_transforms(&mut eng.world_mut(), eng.root());
}

/// A bounded history of recent states, oldest dropped first.
///
/// What rollback keeps: the last N ticks, so a late input for any of them
/// can be answered by restoring and re-simulating.
pub struct CheckpointRing {
    frames: std::collections::VecDeque<(u64, Checkpoint)>,
    capacity: usize,
}

impl CheckpointRing {
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            frames: std::collections::VecDeque::with_capacity(capacity),
            capacity: capacity.max(1),
        }
    }

    /// Record the world at `tick`, replacing what was there.
    ///
    /// Replacing matters: a rollback re-runs ticks that are already in the
    /// ring, and appending them again would fill it with duplicates, so a
    /// ring of thirty-two would hold far fewer than thirty-two distinct
    /// ticks and drop the oldest long before it had to.
    pub fn push(&mut self, tick: u64, snapshot: Checkpoint) {
        if let Some(slot) = self.frames.iter_mut().find(|(at, _)| *at == tick) {
            slot.1 = snapshot;
            return;
        }
        if self.frames.len() == self.capacity {
            self.frames.pop_front();
        }
        self.frames.push_back((tick, snapshot));
    }

    /// The state at `tick`, if it is still in the window.
    #[must_use]
    pub fn get(&self, tick: u64) -> Option<&Checkpoint> {
        self.frames
            .iter()
            .find(|(at, _)| *at == tick)
            .map(|(_, snapshot)| snapshot)
    }

    /// The oldest tick still restorable — how far back rollback can reach.
    #[must_use]
    pub fn earliest(&self) -> Option<u64> {
        self.frames.front().map(|(tick, _)| *tick)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.frames.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }
}

/// What core itself owns: every node's local transform, and the RNG stream.
///
/// Deliberately not components. A component's `apply` may have side effects —
/// re-adding `body` rebuilds the rigid body and throws away its velocity — so
/// the subsystem that owns the state restores it, exactly as with digests.
pub fn build_core_sources(app: &mut crate::app::App) {
    // First: it decides which entities exist, and every source below writes
    // into them.
    app.add_snapshot_source(keys::NODES, save_nodes, load_nodes);
    app.add_snapshot_source("transforms", save_transforms, load_transforms);
    app.add_snapshot_source("appearance", save_appearance, load_appearance);
    app.add_snapshot_source(words::settings_api::TAGS, save_tags, load_tags);
    app.add_snapshot_source(crate::process::KEY, save_process, load_process);
    // The clock, so restoring a tick puts the tick number back too: a
    // rollback that re-ran tick 40 while the engine still counted 47 would
    // hand scripts a number the first run never saw.
    app.add_snapshot_source(
        "clock",
        |eng| serde_json::json!({ "tick": eng.tick(), "time": eng.time() }),
        |eng, value| {
            let tick = value.get(keys::TICK).and_then(serde_json::Value::as_u64);
            let time = value.get(keys::TIME).and_then(serde_json::Value::as_f64);
            if let (Some(tick), Some(time)) = (tick, time) {
                eng.set_clock(tick, time);
            }
        },
    );
    app.add_run_digest_source(words::replay_api::SCRIPTS, crate::digest::push_scripts);
    // Script instances, through the host's own save/load contract. Core never
    // learns the language; NodeId carries no serde, so it travels as bits.
    app.add_snapshot_source(
        words::replay_api::SCRIPTS,
        |eng| {
            let Some(host) = eng.script_host() else {
                return serde_json::Value::Null;
            };
            let world = eng.world();
            let shared: crate::DetHashSet<Entity> = crate::digest::shared_nodes(&world, eng.root())
                .into_iter()
                .collect();
            let states: Vec<ScriptFrame> = host
                .save_state(&|node| crate::entity_of(node).is_ok_and(|e| shared.contains(&e)))
                .into_iter()
                .map(|(node, value)| ScriptFrame {
                    id: crate::entity_of(node)
                        .ok()
                        .and_then(|e| crate::ids::of(&world, e)),
                    entity: node.0,
                    value: portable(&world, value),
                })
                .collect();
            serde_json::to_value(states).unwrap_or(serde_json::Value::Null)
        },
        |eng, value| {
            let Some(host) = eng.script_host() else {
                return;
            };
            let Ok(frames) = Vec::<ScriptFrame>::deserialize(value) else {
                return;
            };
            let world = eng.world();
            let root = eng.root();
            let index = id_index(eng, &world);
            let states: Vec<_> = frames
                .into_iter()
                .filter_map(|frame| {
                    let entity = resolve(&world, root, frame.id.as_deref(), frame.entity)?;
                    Some((crate::node_id_of(entity), resolved(&index, frame.value)))
                })
                .collect();
            drop(world);
            host.load_state(&states);
        },
    );
    app.add_snapshot_source(
        "rng",
        |eng| serde_json::json!(crate::rng::with_rng(eng, |rng| rng.state())),
        |eng, value| {
            if let Some(state) = value.as_u64() {
                crate::rng::with_rng(eng, |rng| *rng = crate::rng::Pcg32::from_state(state));
            }
        },
    );
}

/// The one key of a map standing for a node in a script's saved fields.
const NODE_REF: &str = "$node";

/// A script value with every node in it written by stable id, so it names
/// the same node after a respawn, or in another machine's world.
fn portable(world: &hecs::World, value: Value) -> Value {
    match value {
        Value::Node(bits) => crate::entity_of(NodeId(bits))
            .ok()
            .and_then(|entity| crate::ids::of(world, entity))
            .map_or(Value::Node(bits), |id| {
                Value::Map(vec![(String::from(NODE_REF), Value::Str(id))])
            }),
        Value::List(items) => Value::List(items.into_iter().map(|v| portable(world, v)).collect()),
        Value::Many(items) => Value::Many(items.into_iter().map(|v| portable(world, v)).collect()),
        Value::Map(pairs) => Value::Map(
            pairs
                .into_iter()
                .map(|(key, v)| (key, portable(world, v)))
                .collect(),
        ),
        other => other,
    }
}

/// [`portable`] undone: each written node found again, nil when it is gone.
fn resolved(index: &crate::DetHashMap<String, Entity>, value: Value) -> Value {
    match value {
        Value::Map(pairs) => {
            if let [(key, Value::Str(id))] = pairs.as_slice()
                && key == NODE_REF
            {
                return index.get(id.as_str()).map_or(Value::Nil, |entity| {
                    Value::Node(crate::node_id_of(*entity).0)
                });
            }
            Value::Map(
                pairs
                    .into_iter()
                    .map(|(key, v)| (key, resolved(index, v)))
                    .collect(),
            )
        }
        Value::List(items) => Value::List(items.into_iter().map(|v| resolved(index, v)).collect()),
        Value::Many(items) => Value::Many(items.into_iter().map(|v| resolved(index, v)).collect()),
        other => other,
    }
}

/// Every node by its key, local ones too: a shared script may hold this
/// machine's own view. Shared nodes win a duplicate, then tree order does.
fn id_index(eng: &Engine, world: &hecs::World) -> crate::DetHashMap<String, Entity> {
    let mut index = crate::DetHashMap::default();
    let shared = crate::digest::shared_nodes(world, eng.root());
    for entity in shared
        .into_iter()
        .chain(crate::scene::collect_subtree(world, eng.root()))
    {
        if let Some(id) = crate::ids::of(world, entity) {
            index.entry(id).or_insert(entity);
        }
    }
    index
}

/// Keyed by stable id where a node has one, because a respawned node is a
/// new entity. The index is the fallback for a node that carries no id.
#[derive(Serialize, Deserialize)]
struct TransformFrame {
    id: Option<String>,
    entity: u64,
    trs: [f32; 10],
    skew: f32,
}

fn save_transforms(eng: &Engine) -> serde_json::Value {
    let world = eng.world();
    let frames: Vec<TransformFrame> = crate::digest::shared_nodes(&world, eng.root())
        .into_iter()
        .filter_map(|entity| {
            let t = world.get::<&crate::scene::Transform>(entity).ok()?;
            Some(TransformFrame {
                id: crate::ids::of(&world, entity),
                entity: entity.to_bits().get(),
                trs: t.trs(),
                skew: t.skew,
            })
        })
        .collect();
    serde_json::to_value(frames).unwrap_or(serde_json::Value::Null)
}

fn load_transforms(eng: &Engine, value: &serde_json::Value) {
    let frames: Vec<TransformFrame> = match Vec::<TransformFrame>::deserialize(value) {
        Ok(frames) => frames,
        Err(e) => {
            tracing::error!(error = %e, "restoring transforms");
            return;
        }
    };
    let world = eng.world();
    let root = eng.root();
    let mut restored = Vec::new();
    for frame in frames {
        let Some(entity) = resolve(&world, root, frame.id.as_deref(), frame.entity) else {
            continue;
        };
        let Ok(mut t) = world.get::<&mut crate::scene::Transform>(entity) else {
            continue;
        };
        let v = frame.trs;
        t.position = glamx::Vec3::new(v[0], v[1], v[2]);
        t.rotation = glamx::Quat::from_xyzw(v[3], v[4], v[5], v[6]);
        t.scale = glamx::Vec3::new(v[7], v[8], v[9]);
        t.skew = frame.skew;
        restored.push(entity);
    }
    drop(world);
    // The pair of poses a node was being drawn between is render-side state
    // the restored tick knows nothing about; keeping it would streak a
    // rolled-back node from where it was predicted to where it really is.
    for entity in restored {
        crate::interpolate::reset(eng, entity);
    }
}

/// Keyed the way `TransformFrame` is. Written by `set_process`, so a
/// re-simulated tick has to put it back the way it found it.
#[derive(Serialize, Deserialize)]
struct ProcessFrame {
    id: Option<String>,
    entity: u64,
    mode: String,
}

fn save_process(eng: &Engine) -> serde_json::Value {
    let world = eng.world();
    let frames: Vec<ProcessFrame> = crate::digest::shared_nodes(&world, eng.root())
        .into_iter()
        .filter_map(|entity| {
            let mode = crate::process::own(&world, entity);
            (mode != crate::process::ProcessMode::Inherit).then(|| ProcessFrame {
                id: crate::ids::of(&world, entity),
                entity: entity.to_bits().get(),
                mode: mode.name().to_string(),
            })
        })
        .collect();
    serde_json::to_value(frames).unwrap_or(serde_json::Value::Null)
}

fn load_process(eng: &Engine, value: &serde_json::Value) {
    let frames: Vec<ProcessFrame> = match Vec::<ProcessFrame>::deserialize(value) {
        Ok(frames) => frames,
        Err(e) => {
            tracing::error!(error = %e, "restoring process modes");
            return;
        }
    };
    let mut world = eng.world_mut();
    let root = eng.root();
    let listed: Vec<(hecs::Entity, crate::process::ProcessMode)> = frames
        .iter()
        .filter_map(|frame| {
            let entity = resolve(&world, root, frame.id.as_deref(), frame.entity)?;
            Some((entity, crate::process::ProcessMode::parse(&frame.mode)?))
        })
        .collect();
    // A mode the snapshot does not list is one the node did not carry, so a
    // mode set during the tick being re-run has to come back off.
    let stale: Vec<hecs::Entity> = crate::digest::shared_nodes(&world, eng.root())
        .into_iter()
        .filter(|e| !listed.iter().any(|(listed, _)| listed == e))
        .collect();
    let mut changed = Vec::new();
    let wanted = stale
        .into_iter()
        .map(|entity| (entity, crate::process::ProcessMode::Inherit))
        .chain(listed);
    for (entity, mode) in wanted {
        if crate::process::own(&world, entity) != mode {
            changed.push(entity);
        }
        crate::process::set(&mut world, entity, mode);
    }
    drop(world);
    for node in changed {
        crate::changes::push(eng, || Change::Keys { node });
    }
}

/// Keyed the way `TransformFrame` is.
#[derive(Serialize, Deserialize)]
struct AppearanceFrame {
    id: Option<String>,
    entity: u64,
    visible: bool,
    tint: [f32; 4],
    /// Transparent black, laying nothing over, is left out.
    #[serde(default, skip_serializing_if = "is_clear")]
    overlay: [f32; 4],
    z_index: i32,
    z_as_relative: bool,
    /// The reference, since ids are per process. Empty is none, and left out.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    material: String,
}

fn is_clear(overlay: &[f32; 4]) -> bool {
    overlay.iter().all(|&c| c == 0.0)
}

fn save_appearance(eng: &Engine) -> serde_json::Value {
    let world = eng.world();
    let frames: Vec<AppearanceFrame> = crate::digest::shared_nodes(&world, eng.root())
        .into_iter()
        .filter_map(|entity| {
            let a = world.get::<&crate::scene::Appearance>(entity).ok()?;
            Some(AppearanceFrame {
                id: crate::ids::of(&world, entity),
                entity: entity.to_bits().get(),
                visible: a.visible,
                tint: a.tint.into(),
                overlay: a.overlay.into(),
                z_index: a.z_index,
                z_as_relative: a.z_as_relative,
                material: a.material.reference().to_string(),
            })
        })
        .collect();
    serde_json::to_value(frames).unwrap_or(serde_json::Value::Null)
}

fn load_appearance(eng: &Engine, value: &serde_json::Value) {
    let frames: Vec<AppearanceFrame> = match Vec::<AppearanceFrame>::deserialize(value) {
        Ok(frames) => frames,
        Err(e) => {
            tracing::error!(error = %e, "restoring appearance");
            return;
        }
    };
    let world = eng.world();
    let root = eng.root();
    let mut changed = Vec::new();
    for frame in frames {
        let Some(entity) = resolve(&world, root, frame.id.as_deref(), frame.entity) else {
            continue;
        };
        let Ok(mut a) = world.get::<&mut crate::scene::Appearance>(entity) else {
            continue;
        };
        let was = *a;
        a.visible = frame.visible;
        a.tint = frame.tint.into();
        a.overlay = frame.overlay.into();
        a.z_index = frame.z_index;
        a.z_as_relative = frame.z_as_relative;
        a.material = crate::scene::MaterialId::intern(&frame.material);
        if *a != was {
            changed.push(entity);
        }
    }
    drop(world);
    for node in changed {
        crate::changes::push(eng, || Change::Keys { node });
    }
}

#[derive(Serialize, Deserialize)]
struct TagsFrame {
    id: Option<String>,
    entity: u64,
    tags: Vec<String>,
}

fn save_tags(eng: &Engine) -> serde_json::Value {
    let world = eng.world();
    let frames: Vec<TagsFrame> = crate::digest::shared_nodes(&world, eng.root())
        .into_iter()
        .filter_map(|entity| {
            let tags = world.get::<&crate::scene::Tags>(entity).ok()?;
            Some(TagsFrame {
                id: crate::ids::of(&world, entity),
                entity: entity.to_bits().get(),
                // copy: the snapshot keeps its own.
                tags: tags.0.clone(),
            })
        })
        .collect();
    serde_json::to_value(frames).unwrap_or(serde_json::Value::Null)
}

fn load_tags(eng: &Engine, value: &serde_json::Value) {
    let Ok(frames) = Vec::<TagsFrame>::deserialize(value) else {
        return;
    };
    let root = eng.root();
    // Every node's tags are replaced: a tag added after the snapshot goes.
    let all: Vec<Entity> = crate::digest::shared_nodes(&eng.world(), eng.root());
    let mut world = eng.world_mut();
    let mut was: crate::DetHashMap<Entity, Vec<String>> = crate::DetHashMap::default();
    for entity in all {
        if let Ok(tags) = world.remove_one::<crate::scene::Tags>(entity) {
            was.insert(entity, tags.0);
        }
    }
    let mut changed = Vec::new();
    for frame in frames {
        let Some(entity) = resolve(&world, root, frame.id.as_deref(), frame.entity) else {
            continue;
        };
        if was.shift_remove(&entity).as_ref() != Some(&frame.tags) {
            changed.push(entity);
        }
        let _ = world.insert_one(entity, crate::scene::Tags(frame.tags));
    }
    drop(world);
    // What is left in `was` lost every tag it had.
    changed.extend(was.into_keys());
    for node in changed {
        crate::changes::push(eng, || Change::Keys { node });
    }
}

/// The entity a frame refers to: by stable id where it has one, and by the
/// recorded index otherwise.
fn resolve(world: &hecs::World, root: Entity, id: Option<&str>, entity: u64) -> Option<Entity> {
    match id {
        Some(id) => find_shared(world, root, id),
        None => hecs::Entity::from_bits(entity),
    }
}

/// One script instance's state, keyed the way transforms are.
#[derive(Serialize, Deserialize)]
struct ScriptFrame {
    id: Option<String>,
    entity: u64,
    value: balaur_script::Value,
}

/// One node as the snapshot remembers it: enough to build it again.
///
/// Components travel as the TOML they were declared with, not as whatever a
/// subsystem derived from them, so a respawn goes back in through the same
/// door a scene file uses.
#[derive(Serialize, Deserialize)]
struct NodeFrame {
    /// Its stable id.
    id: String,
    name: String,
    /// The parent's stable id; absent when the parent is the root.
    parent: Option<String>,
    /// Where among the parent's children it sat. The digest walks the tree in
    /// order, so a node put back at the end is a divergence of its own.
    index: usize,
    script: Option<String>,
    /// What the node's `script` key set over the script's exports, so a
    /// respawn's `init` reads the tuned values.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    props: Vec<(String, balaur_script::Value)>,
    components: Vec<(String, String)>,
}

/// The live node set, and the id counter that must mint the same ids again.
#[derive(Default, Serialize, Deserialize)]
struct NodesFrame {
    next_id: u64,
    nodes: Vec<NodeFrame>,
    /// Each scene standing where a switch, or the run's start, built it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    scenes: Vec<SceneFrame>,
}

/// A scene a switch built: the stable id of the node it went under, none for
/// the tree's root, its file, and its root's id.
#[derive(Serialize, Deserialize)]
struct SceneFrame {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    under: Option<String>,
    path: String,
    root: String,
}

fn save_scenes(eng: &Engine) -> Vec<SceneFrame> {
    let tree = eng.root();
    let world = eng.world();
    crate::scene_switch::all(eng)
        .into_iter()
        .filter_map(|built| {
            let under = if built.under == tree {
                None
            } else {
                Some(crate::ids::of(&world, built.under)?)
            };
            Some(SceneFrame {
                under,
                path: built.path,
                root: crate::ids::of(&world, built.root)?,
            })
        })
        .collect()
}

fn load_scenes(eng: &Engine, frames: &[SceneFrame]) {
    let tree = eng.root();
    let built = {
        let world = eng.world();
        frames
            .iter()
            .filter_map(|frame| {
                let under = match &frame.under {
                    Some(id) => find_shared(&world, tree, id)?,
                    None => tree,
                };
                Some(crate::scene_switch::Built {
                    under,
                    // copy: the frame stays with the snapshot.
                    path: frame.path.clone(),
                    root: find_shared(&world, tree, &frame.root)?,
                })
            })
            .collect()
    };
    crate::scene_switch::set_all(eng, built);
}

fn save_nodes(eng: &Engine) -> serde_json::Value {
    let root = eng.root();
    let entities = crate::digest::shared_nodes(&eng.world(), eng.root());
    let mut nodes = Vec::new();
    for entity in entities {
        if entity == root {
            continue;
        }
        // The component hooks read the world themselves, so this borrow ends
        // before they are called.
        let Some((id, name, parent, index, script, props)) = ({
            let world = eng.world();
            crate::ids::of(&world, entity).map(|id| {
                let name = world
                    .get::<&Name>(entity)
                    // copy: the snapshot keeps its own.
                    .map_or_else(|_| String::new(), |n| n.0.clone());
                let above = world.get::<&Parent>(entity).ok().map(|p| p.0);
                let index = above
                    .and_then(|p| world.get::<&Children>(p).ok())
                    .and_then(|c| c.0.iter().position(|&child| child == entity))
                    .unwrap_or(0);
                let parent = above
                    .filter(|&p| p != root)
                    .and_then(|p| crate::ids::of(&world, p));
                let (script, props) =
                    world
                        .get::<&NodeScript>(entity)
                        .map_or((None, Vec::new()), |s| {
                            // copy: the snapshot keeps its own.
                            (Some(s.path.clone()), s.props.to_vec())
                        });
                (id, name, parent, index, script, props)
            })
        }) else {
            continue;
        };
        let components = crate::components::present_on(eng, entity)
            .into_iter()
            .filter_map(|name| {
                let value = crate::components::get(eng, entity, &name)?;
                Some((name, toml::to_string(&value).ok()?))
            })
            .collect();
        nodes.push(NodeFrame {
            id,
            name,
            parent,
            index,
            script,
            props,
            components,
        });
    }
    let next_id = crate::ids::next(eng);
    serde_json::to_value(NodesFrame {
        next_id,
        nodes,
        scenes: save_scenes(eng),
    })
    .unwrap_or(serde_json::Value::Null)
}

fn load_nodes(eng: &Engine, value: &serde_json::Value) {
    let frame: NodesFrame = match NodesFrame::deserialize(value) {
        Ok(frame) => frame,
        Err(e) => {
            tracing::error!(error = %e, "restoring the node set");
            return;
        }
    };
    let root = eng.root();
    let wanted: crate::DetHashSet<&str> = frame.nodes.iter().map(|n| n.id.as_str()).collect();
    free_spawned_since(eng, root, &wanted);
    let respawned: Vec<(Entity, &NodeFrame)> = respawn_order(&frame.nodes)
        .into_iter()
        .filter_map(|node| Some((respawn(eng, root, node)?, node)))
        .collect();
    reattach(eng, &respawned);
    crate::ids::set_next(eng, frame.next_id);
    load_scenes(eng, &frame.scenes);
}

/// Frame order for a respawn: parents first, then siblings by index.
///
/// `collect_subtree` pops a stack, so it hands the last child back first, and
/// an insert at a recorded index only lands right once the earlier siblings
/// are there. Three siblings freed in one tick came back reversed.
fn respawn_order(nodes: &[NodeFrame]) -> Vec<&NodeFrame> {
    let at: crate::DetHashMap<&str, usize> = nodes
        .iter()
        .enumerate()
        .map(|(i, node)| (node.id.as_str(), i))
        .collect();
    let mut depth = vec![0usize; nodes.len()];
    for (i, slot) in depth.iter_mut().enumerate() {
        let mut cursor = i;
        while let Some(parent) = nodes[cursor].parent.as_deref() {
            let Some(&above) = at.get(parent) else { break };
            *slot += 1;
            cursor = above;
            // A decoded frame is the one place a parent chain can cycle.
            if *slot > nodes.len() {
                break;
            }
        }
    }
    let mut order: Vec<usize> = (0..nodes.len()).collect();
    order.sort_by_key(|&i| (depth[i], nodes[i].index));
    order.into_iter().map(|i| &nodes[i]).collect()
}

/// Free every node the snapshot does not name. A node with no id is left
/// alone: nothing recorded it, so nothing can say it is new.
fn free_spawned_since(eng: &Engine, root: Entity, wanted: &crate::DetHashSet<&str>) {
    let extra: Vec<Entity> = {
        let world = eng.world();
        crate::digest::shared_nodes(&world, eng.root())
            .into_iter()
            .filter(|&e| e != root)
            .filter(|&e| crate::ids::of(&world, e).is_some_and(|id| !wanted.contains(id.as_str())))
            .collect()
    };
    for entity in extra {
        // Its parent may have taken it already.
        if !eng.world().contains(entity) {
            continue;
        }
        let parent = eng.world().get::<&Parent>(entity).map(|p| p.0);
        if let Ok(parent) = parent {
            crate::changes::push(eng, || Change::Freed {
                node: entity,
                parent,
            });
        }
        crate::scene::free_node(eng, entity);
    }
}

/// Put a node that survived back where the snapshot had it.
///
/// `set_parent` and a rename are simulation state a script can write, so a
/// node still being alive is not the same as it being unchanged: the digest
/// walks the tree in order, and a node left under its new parent is a desync.
fn restore_placement(eng: &Engine, entity: Entity, parent: Entity, node: &NodeFrame) {
    let mut world = eng.world_mut();
    let was = world
        .get::<&Name>(entity)
        .ok()
        // copy: the old name outlives the world's borrow, for the change it records.
        .map(|name| name.0.clone())
        .filter(|was| *was != node.name);
    crate::scene::rename(&world, entity, &node.name);
    let moved = world.get::<&Parent>(entity).ok().map(|p| p.0) != Some(parent);
    if moved {
        if let Err(e) = crate::scene::reparent(&mut world, entity, parent) {
            tracing::error!(error = %e, node = %node.id, "moving a node back under its parent");
            return;
        }
        // `reparent` appends; the recorded index is where it actually sat.
        crate::scene::move_child_to(&world, parent, entity, node.index);
    }
    drop(world);
    if let Some(was) = was {
        crate::changes::push(eng, || Change::Renamed { node: entity, was });
    }
    if moved {
        crate::changes::push(eng, || Change::Moved {
            node: entity,
            parent,
        });
    }
}

/// Put one node back, if it is not already there: the node made again, its
/// script named but not yet run.
fn respawn(eng: &Engine, root: Entity, node: &NodeFrame) -> Option<Entity> {
    let (existing, parent) = {
        let world = eng.world();
        let existing = find_shared(&world, root, &node.id);
        let parent = match &node.parent {
            None => root,
            Some(parent) => {
                let Some(entity) = find_shared(&world, root, parent) else {
                    tracing::error!(node = %node.id, parent = %parent, "respawning under a parent that is gone");
                    return None;
                };
                entity
            }
        };
        (existing, parent)
    };
    if let Some(entity) = existing {
        restore_placement(eng, entity, parent, node);
        return None;
    }
    let entity = {
        let mut world = eng.world_mut();
        crate::scene::spawn_node_at(&mut world, &node.name, parent, node.index, node.id.clone())
    };
    crate::changes::push(eng, || Change::Added {
        node: entity,
        parent,
    });
    for (name, text) in &node.components {
        let Ok(params) = toml::from_str::<toml::Value>(text) else {
            continue;
        };
        if let Err(e) = crate::components::add(eng, entity, name, Some(&params)) {
            tracing::error!(error = %e, component = %name, node = %node.id, "restoring a component");
        }
    }
    if let Some(path) = &node.script
        && eng.script_host().is_some()
    {
        // copy: the node gets its own, the snapshot is kept for the next restore.
        crate::scene::name_script(eng, entity, Some((path, node.props.as_slice().into())));
    }
    Some(entity)
}

/// Run the scripts of the nodes a restore put back once every one of them is
/// back, each `init` held as a scene holds them: a `Node` path names a node
/// respawned after its own.
fn reattach(eng: &Engine, respawned: &[(Entity, &NodeFrame)]) {
    let Some(host) = eng.script_host() else {
        return;
    };
    host.hold_inits();
    for (entity, node) in respawned {
        let Some(path) = &node.script else {
            continue;
        };
        if let Err(e) = host.attach_with_props(crate::node_id_of(*entity), path, &node.props) {
            tracing::error!(error = %e, node = %node.id, "reattaching a script");
        }
        crate::interpolate::follow_script(eng, *entity, host.as_ref());
    }
    host.release_inits();
}

/// The node carrying `id` under `root`, a local subtree passed by: an id the
/// host minted may be one a joiner's local node carries too.
fn find_shared(world: &hecs::World, root: Entity, id: &str) -> Option<Entity> {
    crate::digest::shared_nodes(world, root)
        .into_iter()
        .find(|&e| crate::ids::of(world, e).is_some_and(|found| found == id))
}
