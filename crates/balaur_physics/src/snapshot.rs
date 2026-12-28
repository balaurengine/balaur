//! The 3D world's snapshot frame, and the pieces the 2D frame and the
//! vehicle and ragdoll rows share: node keys, and the world as postcard.

use balaur_core::Engine;
use balaur_core::collections::DetHashMap;
use balaur_core::components::derived::{self, Component};
use balaur_core::hecs::Entity;
use balaur_plugin::Registry;
use serde::Deserialize as _;

use crate::rapier3d::pipeline::PhysicsWorld;
use crate::rapier3d::prelude::{ColliderHandle, RigidBodyHandle};
use crate::shared::events::Owner;
use crate::vocabulary::component as c;
use crate::vocabulary::words;
use crate::{PhysicsState3d, collider, events, joint, softbody, vehicle};

/// The rapier world plus the maps tying it to entities.
///
/// The whole world rather than a per-body summary: rapier's own
/// `serde-serialize` skips exactly the workspace fields a snapshot must not
/// carry (the pipeline, the CCD solver), and reconstructing islands and
/// contact state by hand would be a second physics engine.
#[derive(serde::Deserialize)]
struct PhysicsFrame3d {
    #[serde(with = "world_bytes")]
    world: PhysicsWorld,
    bodies: Vec<(NodeKey, RigidBodyHandle)>,
    colliders: Vec<(NodeKey, Vec<ColliderHandle>)>,
    body_authored: Vec<(NodeKey, crate::shared::body::Authored)>,
    body_params: Vec<(NodeKey, toml::Value)>,
    joints: Vec<(NodeKey, joint::JointRef3d)>,
    soft_bodies: Vec<(NodeKey, softbody::SoftRef3d)>,
    soft_params: Vec<(NodeKey, toml::Value)>,
    collider_params: Vec<(NodeKey, toml::Value)>,
    joint_params: Vec<(NodeKey, toml::Value)>,
    surfaces: Vec<(ColliderHandle, events::Surface)>,
    gone: Vec<(ColliderHandle, GoneRow)>,
    wheel_inputs: Vec<(NodeKey, vehicle::WheelInput3d)>,
    vehicles: Vec<(NodeKey, vehicle::VehicleFrame3d)>,
    follows: Vec<(NodeKey, crate::follow::FollowRef3d)>,
    beside: crate::shared::beside::Frame,
    shape_revision: u64,
    paused: bool,
    sleeping_allowed: bool,
    queries_ready: bool,
}

/// The save side borrows: a rollback ring holds many of these, and
/// `PhysicsWorld` is not `Clone` precisely because copying one is expensive.
#[derive(serde::Serialize)]
struct PhysicsFrameRef3d<'a> {
    #[serde(with = "world_bytes")]
    world: &'a PhysicsWorld,
    bodies: Vec<(NodeKey, RigidBodyHandle)>,
    colliders: Vec<(NodeKey, Vec<ColliderHandle>)>,
    body_authored: Vec<(NodeKey, crate::shared::body::Authored)>,
    body_params: Vec<(NodeKey, toml::Value)>,
    joints: Vec<(NodeKey, joint::JointRef3d)>,
    soft_bodies: Vec<(NodeKey, softbody::SoftRef3d)>,
    soft_params: Vec<(NodeKey, toml::Value)>,
    collider_params: Vec<(NodeKey, toml::Value)>,
    joint_params: Vec<(NodeKey, toml::Value)>,
    surfaces: Vec<(ColliderHandle, events::Surface)>,
    gone: Vec<(ColliderHandle, GoneRow)>,
    wheel_inputs: Vec<(NodeKey, vehicle::WheelInput3d)>,
    vehicles: Vec<(NodeKey, vehicle::VehicleFrame3d)>,
    follows: Vec<(NodeKey, crate::follow::FollowRef3d)>,
    beside: crate::shared::beside::Frame,
    shape_revision: u64,
    paused: bool,
    sleeping_allowed: bool,
    queries_ready: bool,
}

/// A rapier world inside a snapshot frame, as base64 postcard.
///
/// JSON cannot carry one: a voxel grid's map is keyed by vectors, and a
/// one-way collider's `user_data` runs past 64 bits.
pub(crate) mod world_bytes {
    use base64::Engine as _;
    use serde::Deserialize as _;

    pub(crate) fn serialize<T: serde::Serialize, S: serde::Serializer>(
        world: &T,
        out: S,
    ) -> Result<S::Ok, S::Error> {
        let bytes =
            postcard::to_allocvec(world).map_err(<S::Error as serde::ser::Error>::custom)?;
        out.serialize_str(&base64::engine::general_purpose::STANDARD_NO_PAD.encode(bytes))
    }

    pub(crate) fn deserialize<'de, T: serde::de::DeserializeOwned, D: serde::Deserializer<'de>>(
        input: D,
    ) -> Result<T, D::Error> {
        let text = String::deserialize(input)?;
        let bytes = base64::engine::general_purpose::STANDARD_NO_PAD
            .decode(text)
            .map_err(<D::Error as serde::de::Error>::custom)?;
        postcard::from_bytes(&bytes).map_err(<D::Error as serde::de::Error>::custom)
    }
}

/// A frame as the snapshot framework holds it, saying why when one cannot be
/// written rather than handing back a `Null` a restore silently skips.
pub(crate) fn frame_value(frame: impl serde::Serialize, world: &str) -> serde_json::Value {
    serde_json::to_value(frame).unwrap_or_else(|e| {
        tracing::error!(error = %e, "saving the {world} physics world");
        serde_json::Value::Null
    })
}

/// How a snapshot names a node: its [`balaur_core::ids`] id, and its entity
/// bits for a tree built by hand. Entity bits alone would not survive a
/// respawn, which mints a new entity for the same node.
pub(crate) type NodeKey = (String, u64);

pub(crate) fn key_of(world: &balaur_core::hecs::World, entity: Entity) -> NodeKey {
    (
        balaur_core::ids::of(world, entity).unwrap_or_default(),
        entity.to_bits().get(),
    )
}

/// The map a snapshot row belongs to, as keys a respawn cannot invalidate.
pub(crate) fn keyed<V: Clone>(
    world: &balaur_core::hecs::World,
    map: &DetHashMap<Entity, V>,
) -> Vec<(NodeKey, V)> {
    map.iter()
        // copy: a rollback frame keeps its own.
        .map(|(entity, value)| (key_of(world, *entity), value.clone()))
        .collect()
}

/// The node a key names now, which is a different entity after a respawn.
pub(crate) fn resolve_key(eng: &Engine, key: &NodeKey) -> Option<Entity> {
    let root = eng.root();
    let world = eng.world();
    if !key.0.is_empty()
        && let Some(entity) = balaur_core::ids::find(&world, root, &key.0)
    {
        return Some(entity);
    }
    let entity = Entity::from_bits(key.1)?;
    world.contains(entity).then_some(entity)
}

/// A component's params as a frame keeps them: each table without the keys
/// still at their schema default, which [`filled`] writes back on restore.
/// `components` names the one the params are of, then those beside it whose
/// rows its build wrote in.
pub(crate) fn authored(
    eng: &Engine,
    world: &balaur_core::hecs::World,
    map: &DetHashMap<Entity, toml::Value>,
    components: &[&str],
) -> Vec<(NodeKey, toml::Value)> {
    let defaults = defaults_of(eng, components);
    map.iter()
        .map(|(entity, params)| (key_of(world, *entity), trimmed(params, &defaults)))
        .collect()
}

/// What each node's `C` asks for, as a frame keeps it: [`authored`] rows,
/// in node order.
pub(crate) fn asked_rows<C: Component>(
    eng: &Engine,
    world: &balaur_core::hecs::World,
) -> Vec<(NodeKey, toml::Value)> {
    // order: the rows are sorted by node key below.
    let held: DetHashMap<Entity, toml::Value> = world
        .query::<(Entity, &C)>()
        .iter()
        .map(|(entity, asked)| (entity, derived::to_table(asked)))
        .collect();
    let mut rows = authored(eng, world, &held, &[C::NAME]);
    rows.sort_by(|first, second| first.0.cmp(&second.0));
    rows
}

/// Each node's `C` as a restored frame's `rows` hold it, and none on a node
/// they leave out: what a node reports is what its restored body, collider,
/// joint or soft body was built from.
pub(crate) fn restore_asked<C: Component>(eng: &Engine, rows: &DetHashMap<Entity, toml::Value>) {
    // order: each node loses its own.
    let stale: Vec<Entity> = eng
        .world()
        .query::<(Entity, &C)>()
        .iter()
        .map(|(entity, _)| entity)
        .filter(|entity| !rows.contains_key(entity))
        .collect();
    for entity in stale {
        let _ = eng.remove_one::<C>(entity);
    }
    for (entity, params) in rows {
        match derived::from_table::<C>(params) {
            Ok(asked) => {
                let _ = eng.insert_one(*entity, asked);
            }
            Err(why) => tracing::error!(component = C::NAME, "restoring a component: {why:#}"),
        }
    }
}

/// The rows a frame kept, with every key it left out at its default again.
pub(crate) fn filled(
    eng: &Engine,
    rows: Vec<(NodeKey, toml::Value)>,
    components: &[&str],
) -> Vec<(NodeKey, toml::Value)> {
    let defaults = defaults_of(eng, components);
    rows.into_iter()
        .map(|(key, mut params)| {
            if let Some(table) = params.as_table_mut() {
                for (name, value) in &defaults {
                    // copy: each row takes its own default.
                    table.entry(name.clone()).or_insert_with(|| value.clone());
                }
            }
            (key, params)
        })
        .collect()
}

/// Every property the components declare, at its default, as an `add` would
/// fill it in. A row two of them share has one default: a beside component's
/// rows kept the defaults they had on the main one.
fn defaults_of(eng: &Engine, components: &[&str]) -> toml::map::Map<String, toml::Value> {
    let registry = eng.resource::<balaur_core::components::ComponentRegistry>();
    let registry = registry.borrow();
    let mut out = toml::map::Map::new();
    for component in components {
        let defaults = registry
            .def(component)
            .and_then(|def| balaur_core::components::merge_defaults(&def.schema, None).ok());
        if let Some(toml::Value::Table(rows)) = defaults {
            for (name, value) in rows {
                out.entry(name).or_insert(value);
            }
        }
    }
    out
}

/// `params` without its defaults. A table missing a key the schema defaults
/// is kept whole, so the restore's fill cannot add what it never held.
fn trimmed(params: &toml::Value, defaults: &toml::map::Map<String, toml::Value>) -> toml::Value {
    let Some(table) = params.as_table() else {
        return params.clone();
    };
    if defaults.keys().any(|name| !table.contains_key(name)) {
        return params.clone();
    }
    toml::Value::Table(
        table
            .iter()
            .filter(|(name, value)| !defaults.get(*name).is_some_and(|d| same(d, value)))
            // copy: a rollback frame keeps its own.
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect(),
    )
}

/// Equal to the bit: `-0.0` is not the default `0.0`, so it stays in the frame.
fn same(a: &toml::Value, b: &toml::Value) -> bool {
    match (a, b) {
        (toml::Value::Float(x), toml::Value::Float(y)) => x.to_bits() == y.to_bits(),
        (toml::Value::Array(x), toml::Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same(x, y))
        }
        (toml::Value::Table(x), toml::Value::Table(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(name, value)| y.get(name).is_some_and(|other| same(value, other)))
        }
        _ => a == b,
    }
}

pub(crate) fn resolved<V>(eng: &Engine, rows: Vec<(NodeKey, V)>) -> DetHashMap<Entity, V> {
    rows.into_iter()
        .filter_map(|(key, value)| Some((resolve_key(eng, &key)?, value)))
        .collect()
}

/// A removed collider's owner as a frame keeps it: its node, then its body's.
pub(crate) type GoneRow = (NodeKey, Option<NodeKey>);

pub(crate) fn gone_rows<H: Copy>(
    world: &balaur_core::hecs::World,
    gone: &DetHashMap<H, Owner>,
) -> Vec<(H, GoneRow)> {
    gone.iter()
        .map(|(handle, owner)| {
            let body = owner.body.map(|body| key_of(world, body));
            (*handle, (key_of(world, owner.node), body))
        })
        .collect()
}

/// The owners `rows` name. One freed since keeps the entity it had, which is
/// what the other side of its contact is told.
pub(crate) fn gone_owners<H: std::hash::Hash + Eq>(
    eng: &Engine,
    rows: Vec<(H, GoneRow)>,
) -> DetHashMap<H, Owner> {
    let named = |key: &NodeKey| resolve_key(eng, key).or_else(|| Entity::from_bits(key.1));
    rows.into_iter()
        .filter_map(|(handle, (node, body))| {
            let body = body.as_ref().and_then(named);
            Some((
                handle,
                Owner {
                    node: named(&node)?,
                    body,
                },
            ))
        })
        .collect()
}

fn save_physics(eng: &Engine) -> serde_json::Value {
    let state = eng.resource::<PhysicsState3d>();
    let state = state.borrow();
    // Every field by name, so a new one is saved or said to be left out.
    let PhysicsState3d {
        world: simulated,
        bodies,
        colliders,
        body_authored,
        gone,
        joints,
        soft_bodies,
        soft_params,
        collider_params,
        joint_params,
        surfaces,
        paused,
        wheel_inputs,
        vehicles,
        follows,
        queries_ready,
        shape_revision,
        sleeping_allowed,
        // Worked out again from the restored world.
        asleep: _,
        awake: _,
        // The project's files as last read, which no frame moves.
        materials_read: _,
    } = &*state;
    let world = eng.world();
    let frame = PhysicsFrameRef3d {
        world: simulated,
        bodies: keyed(&world, bodies),
        colliders: keyed(&world, colliders),
        body_authored: keyed(&world, body_authored),
        body_params: asked_rows::<crate::body::Body3d>(eng, &world),
        joints: keyed(&world, joints),
        soft_bodies: keyed(&world, soft_bodies),
        soft_params: authored(
            eng,
            &world,
            &soft_params
                .iter()
                .map(|(entity, asked)| (*entity, asked.to_table()))
                .collect(),
            softbody::PARAMS,
        ),
        collider_params: authored(
            eng,
            &world,
            &collider_params
                .iter()
                .map(|(entity, asked)| (*entity, asked.to_table()))
                .collect(),
            collider::PARAMS,
        ),
        joint_params: authored(
            eng,
            &world,
            &joint_params
                .iter()
                .map(|(entity, ask)| (*entity, ask.to_table()))
                .collect(),
            joint::PARAMS,
        ),
        surfaces: surfaces.iter().map(|(h, s)| (*h, *s)).collect(),
        wheel_inputs: keyed(&world, wheel_inputs),
        vehicles: vehicle::frame_rows(&world, vehicles),
        follows: keyed(&world, follows),
        gone: gone_rows(&world, gone),
        beside: crate::shared::beside::save(eng, &world, CARRIED),
        shape_revision: *shape_revision,
        paused: *paused,
        sleeping_allowed: *sleeping_allowed,
        queries_ready: *queries_ready,
    };
    frame_value(frame, "3D")
}

fn load_physics(eng: &Engine, value: &serde_json::Value) {
    let frame: PhysicsFrame3d = match PhysicsFrame3d::deserialize(value) {
        Ok(frame) => frame,
        Err(e) => {
            tracing::error!(error = %e, "restoring the physics world");
            return;
        }
    };
    let bodies = resolved(eng, frame.bodies);
    let colliders = resolved(eng, frame.colliders);
    let body_authored = resolved(eng, frame.body_authored);
    let body_params = resolved(eng, filled(eng, frame.body_params, &[c::BODY_3D]));
    let joints = resolved(eng, frame.joints);
    let soft_bodies = resolved(eng, frame.soft_bodies);
    let soft_params = resolved(eng, filled(eng, frame.soft_params, softbody::PARAMS));
    let collider_params = resolved(eng, filled(eng, frame.collider_params, collider::PARAMS));
    let joint_params = resolved(eng, filled(eng, frame.joint_params, joint::PARAMS));
    let wheel_inputs = resolved(eng, frame.wheel_inputs);
    let vehicles = vehicle::resolved_rows(eng, frame.vehicles);
    let follows = resolved(eng, frame.follows);
    let gone = gone_owners(eng, frame.gone);
    restore_asked::<crate::body::Body3d>(eng, &body_params);
    restore_asked::<crate::collider::Collider3d>(eng, &collider_params);
    restore_asked::<joint::Joint3d>(eng, &joint_params);
    restore_asked::<softbody::Softbody3d>(eng, &soft_params);
    crate::shared::beside::restore(eng, CARRIED, frame.beside);
    let state = eng.resource::<PhysicsState3d>();
    let mut state = state.borrow_mut();
    state.world = frame.world;
    state.shape_revision = frame.shape_revision;
    state.paused = frame.paused;
    state.sleeping_allowed = frame.sleeping_allowed;
    state.queries_ready = frame.queries_ready;
    state.gone = gone;
    state.bodies = bodies;
    state.colliders = colliders;
    state.body_authored = body_authored;
    state.joints = joints;
    state.soft_bodies = soft_bodies;
    state.soft_params = soft_params
        .iter()
        .filter_map(
            |(entity, params)| match softbody::SoftAsked3d::from_table(params) {
                Ok(asked) => Some((*entity, asked)),
                Err(why) => {
                    tracing::error!("restoring a softbody3d: {why:#}");
                    None
                }
            },
        )
        .collect();
    state.collider_params = collider_params
        .iter()
        .filter_map(
            |(entity, params)| match collider::Asked3d::from_table(params) {
                Ok(asked) => Some((*entity, asked)),
                Err(why) => {
                    tracing::error!("restoring a collider3d: {why:#}");
                    None
                }
            },
        )
        .collect();
    state.joint_params = joint_params
        .iter()
        .filter_map(
            |(entity, params)| match joint::JointAsk3d::from_table(params) {
                Ok(ask) => Some((*entity, ask)),
                Err(why) => {
                    tracing::error!("restoring a joint: {why:#}");
                    None
                }
            },
        )
        .collect();
    state.surfaces = frame.surfaces.into_iter().collect();
    state.wheel_inputs = wheel_inputs;
    state.vehicles = vehicles;
    state.follows = follows;
    super::restamp_collider_owners(&mut state);
}

/// Every component beside a 3D physics one, as a frame carries it.
const CARRIED: &[crate::shared::beside::Carried] = &[
    crate::shared::beside::carried::<collider::MeshCollider3d>(),
    crate::shared::beside::carried::<collider::ConvexDecomposition3d>(),
    crate::shared::beside::carried::<softbody::SoftGrid3d>(),
    crate::shared::beside::carried::<softbody::SoftSphere3d>(),
    crate::shared::beside::carried::<softbody::SoftClothTube3d>(),
    crate::shared::beside::carried::<softbody::SoftRope3d>(),
    crate::shared::beside::carried::<softbody::SoftVolumetric3d>(),
    crate::shared::beside::carried::<softbody::SoftCustom3d>(),
    crate::shared::beside::carried::<softbody::SoftCollision3d>(),
    crate::shared::beside::carried::<softbody::SoftSkin3d>(),
    crate::shared::beside::carried::<joint::RopeJoint3d>(),
    crate::shared::beside::carried::<joint::SpringJoint3d>(),
    crate::shared::beside::carried::<joint::GenericJoint3d>(),
    crate::shared::beside::carried::<joint::Articulation3d>(),
    crate::shared::beside::carried::<joint::BreakableJoint3d>(),
];

pub(crate) fn build_physics_snapshot(reg: &mut Registry<'_>) {
    reg.add_snapshot_source(words::general::PHYSICS, save_physics, load_physics);
}
