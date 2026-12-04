//! Godot-like scene tree layered on top of the ECS.
//!
//! A "node" is nothing more than an entity carrying the tree components
//! below. Plugins attach their own components to the same entity, so the
//! node abstraction costs nothing on the data plane.

use glamx::{Quat, Vec3, Vec4};
use hecs::{Entity, World};
use smol_str::SmolStr;

use crate::engine::Engine;

mod place;
mod rank;
mod unique;
use place::unplaced;
pub use place::{
    Placement, appearance_written, overlay_under, placed_since, propagate_transforms,
    propagate_transforms_at, sync_globals,
};
pub use rank::{TreeRank, tree_rank};
pub(crate) use unique::mark as mark_unique;
pub use unique::{Owner, Unique, UniqueNames};

pub struct Name(pub String);
/// The node a node is under: the scene tree's relationship.
pub struct Parent(pub Entity);
/// The nodes under a node, in order: the side [`Parent`] keeps in step.
pub struct Children(pub Vec<Entity>);

impl crate::relationships::Relationship for Parent {
    type Sources = Children;
    fn new(target: Entity) -> Self {
        Self(target)
    }
    fn target(&self) -> Entity {
        self.0
    }
}

impl crate::relationships::Sources for Children {
    fn list(&self) -> &[Entity] {
        &self.0
    }
    fn list_mut(&mut self) -> &mut Vec<Entity> {
        &mut self.0
    }
}

/// Bumped whenever the tree's shape changes: a node attached, detached, moved
/// among its siblings, or renamed.
///
/// Presentation reads it to skip rebuilding what it walked last frame.
/// Nothing in the simulation branches on it, so it is outside the digest —
/// and being process-wide, a second engine in the same test only makes the
/// number move more often, which costs a rebuild and never a wrong picture.
static SHAPE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// What the tree's shape is at now. A reader that sees the same number twice
/// saw no node added, freed, moved or renamed in between.
#[must_use]
pub fn shape_revision() -> u64 {
    SHAPE.load(std::sync::atomic::Ordering::Relaxed)
}

fn shape_changed() {
    SHAPE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// Bumped whenever a node's world visibility, tint or overlay changes, so a
/// layer that caches what it drew knows when the tree hid, showed or faded
/// something.
/// Outside the digest for the same reason [`SHAPE`] is.
static APPEARANCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// What the tree's appearance is at now. The same number twice means no node
/// was hidden, shown, re-tinted or overlaid in between.
#[must_use]
pub fn appearance_revision() -> u64 {
    APPEARANCE.load(std::sync::atomic::Ordering::Relaxed)
}

/// A parent's children by name, so a path segment is one lookup rather than
/// a scan of every sibling.
///
/// Kept by the functions in this module that add, remove, move or rename a
/// child; a parent without one (a world built by hand in a test) is scanned.
///
/// Keyed on an inline string: a name of 23 bytes or fewer sits in the entry
/// itself, so a probe compares bytes where it stands rather than following a
/// pointer into the heap once per segment of a path.
#[derive(Default)]
pub struct NameIndex(pub crate::collections::DetHashMap<SmolStr, NameSlot>);

/// One name among a parent's children: the earliest in tree order bearing
/// it, which is what [`find_node`] answers, and how many do, so losing one of
/// a unique name is a removal and nothing more.
#[derive(Clone, Copy)]
pub struct NameSlot {
    pub first: Entity,
    pub count: u32,
}

/// The script a node names and what it sets over the script's exported
/// defaults: its scene's `script` key, or the last `attach_script`.
///
/// Kept whether or not the script runs, so a scene built with
/// `{ scripts: false }` still says which script each node has and writes it
/// back. The running instance is the script
/// host's, keyed by entity.
pub struct NodeScript {
    pub path: String,
    /// Only what differs from the exports, so a changed default reaches every
    /// node that did not set it.
    pub props: Vec<(String, balaur_script::Value)>,
}

/// Name the node's script, replacing whatever it named; `None` takes it off.
pub fn name_script(
    eng: &Engine,
    entity: Entity,
    script: Option<(&str, &[(String, balaur_script::Value)])>,
) {
    let mut world = eng.world_mut();
    match script {
        Some((path, props)) => {
            let _ = world.insert_one(
                entity,
                NodeScript {
                    path: path.to_string(),
                    props: props.to_vec(),
                },
            );
        }
        None => {
            let _ = world.remove_one::<NodeScript>(entity);
        }
    }
}

/// The node's `position`, `rotation_euler`, `scale` and `skew` in its parent's space. A node without one sits at its parent.
#[derive(Clone, Copy, crate::components::derived::Component)]
#[component(name = "transform", tags = ["2d", "3d"])]
pub struct Transform {
    /// Where the node sits in its parent's space
    #[property(default = Vec3::ZERO)]
    pub position: Vec3,
    /// Local rotation as euler angles in radians, x then y then z
    #[property(name = "rotation_euler", default = Quat::IDENTITY, unit = "degrees")]
    pub rotation: Quat,
    /// Size relative to the parent's
    #[property(default = Vec3::ONE)]
    pub scale: Vec3,
    /// A 2D shear in radians: how far the y axis leans past square with the x axis; children lean with it
    #[property(unit = "degrees")]
    pub skew: f32,
}

impl Transform {
    pub const fn identity() -> Self {
        Self {
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
            skew: 0.0,
        }
    }

    /// Every component in TRS order, the shape a digest hashes and a
    /// snapshot stores.
    #[must_use]
    pub fn trs(&self) -> [f32; 10] {
        [
            self.position.x,
            self.position.y,
            self.position.z,
            self.rotation.x,
            self.rotation.y,
            self.rotation.z,
            self.rotation.w,
            self.scale.x,
            self.scale.y,
            self.scale.z,
        ]
    }
}

/// A `material` asset reference, interned so [`Appearance`] stays `Copy`.
///
/// Ids are handed out per process, in the order references are first seen,
/// so anything saved or hashed stores [`MaterialId::reference`] instead.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct MaterialId(u32);

/// Every reference interned so far; index 0 is the empty one.
static MATERIALS: std::sync::LazyLock<std::sync::RwLock<MaterialTable>> =
    std::sync::LazyLock::new(|| {
        std::sync::RwLock::new(MaterialTable {
            references: vec![std::sync::Arc::from("")],
            ids: std::collections::HashMap::new(),
        })
    });

struct MaterialTable {
    references: Vec<std::sync::Arc<str>>,
    ids: std::collections::HashMap<std::sync::Arc<str>, u32>,
}

impl MaterialId {
    /// No material: the node takes its parent's.
    pub const NONE: Self = Self(0);

    /// The id for `reference`, the same one every time; empty is [`Self::NONE`].
    #[must_use]
    pub fn intern(reference: &str) -> Self {
        if reference.is_empty() {
            return Self::NONE;
        }
        if let Some(&id) = MATERIALS
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .ids
            .get(reference)
        {
            return Self(id);
        }
        let mut table = MATERIALS
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(&id) = table.ids.get(reference) {
            return Self(id);
        }
        let id = u32::try_from(table.references.len()).expect("fewer than 2^32 materials");
        let shared: std::sync::Arc<str> = std::sync::Arc::from(reference);
        table.references.push(shared.clone());
        table.ids.insert(shared, id);
        Self(id)
    }

    /// The reference this id was interned from; empty for [`Self::NONE`].
    #[must_use]
    pub fn reference(self) -> std::sync::Arc<str> {
        MATERIALS
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .references[self.0 as usize]
            .clone()
    }

    #[must_use]
    pub const fn is_none(self) -> bool {
        self.0 == 0
    }
}

/// Whether a node draws, what it is tinted by, which layer it draws on, and
/// the material it and its subtree draw with.
///
/// Nothing in physics reads any field: a hidden collider still collides,
/// which is what a game hiding a sprite for a frame expects.
#[derive(Clone, Copy)]
pub struct Appearance {
    pub visible: bool,
    /// A colour multiplied into whatever the node draws, and into every
    /// descendant's, so one key fades a whole rig. A renderable's own `color`
    /// is the node's alone; this is the one that inherits.
    pub tint: Vec4,
    /// A colour laid over what the node and its descendants draw, `a` of the
    /// way, each pixel keeping its own alpha: canvas `source-atop` at that
    /// alpha. Transparent black lays nothing over.
    pub overlay: Vec4,
    pub z_index: i32,
    /// Add `z_index` to the parent's rather than replacing it, so moving a
    /// subtree between layers keeps the order inside it.
    pub z_as_relative: bool,
    /// The material this node and every descendant naming none draw with.
    /// [`MaterialId::NONE`] takes the parent's.
    pub material: MaterialId,
}

impl Appearance {
    pub const fn identity() -> Self {
        Self {
            visible: true,
            tint: Vec4::ONE,
            overlay: Vec4::ZERO,
            z_index: 0,
            z_as_relative: true,
            material: MaterialId::NONE,
        }
    }
}

impl Default for Appearance {
    fn default() -> Self {
        Self::identity()
    }
}

/// The names a node is filed under, for a query: `door`, `enemy`. Kept
/// sorted and unique, so two runs list them alike.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tags(pub Vec<String>);

impl Tags {
    pub fn add(&mut self, tag: &str) -> bool {
        match self.0.binary_search_by(|t| t.as_str().cmp(tag)) {
            Ok(_) => false,
            Err(at) => {
                self.0.insert(at, tag.to_string());
                true
            }
        }
    }

    pub fn remove(&mut self, tag: &str) -> bool {
        match self.0.binary_search_by(|t| t.as_str().cmp(tag)) {
            Ok(at) => {
                self.0.remove(at);
                true
            }
            Err(_) => false,
        }
    }

    #[must_use]
    pub fn has(&self, tag: &str) -> bool {
        self.0.binary_search_by(|t| t.as_str().cmp(tag)).is_ok()
    }
}

/// Every node carrying `tag`, in tree order.
#[must_use]
pub fn tagged(world: &World, root: Entity, tag: &str) -> Vec<Entity> {
    collect_subtree(world, root)
        .into_iter()
        .filter(|&e| world.get::<&Tags>(e).is_ok_and(|t| t.has(tag)))
        .collect()
}

/// World-space appearance, recomputed beside `GlobalTransform`.
#[derive(Clone, Copy)]
pub struct GlobalAppearance {
    pub visible: bool,
    /// Every `Appearance::tint` from the root down, multiplied channel by
    /// channel. What a renderer multiplies its own colour by.
    pub tint: Vec4,
    /// Every `Appearance::overlay` from the node up as one colour: the node's
    /// own laid first and each ancestor's over it. What a renderer mixes
    /// each pixel's colour toward, `a` of the way.
    pub overlay: Vec4,
    pub z_index: i32,
    /// The nearest material from this node up; what a renderer draws with.
    pub material: MaterialId,
}

impl GlobalAppearance {
    pub const fn identity() -> Self {
        Self {
            visible: true,
            tint: Vec4::ONE,
            overlay: Vec4::ZERO,
            z_index: 0,
            material: MaterialId::NONE,
        }
    }

    fn mul(self, local: Appearance) -> Self {
        Self {
            visible: self.visible && local.visible,
            tint: self.tint * local.tint,
            overlay: overlay_under(local.overlay, self.overlay),
            z_index: if local.z_as_relative {
                self.z_index.saturating_add(local.z_index)
            } else {
                local.z_index
            },
            material: if local.material.is_none() {
                self.material
            } else {
                local.material
            },
        }
    }
}

impl Default for GlobalAppearance {
    fn default() -> Self {
        Self::identity()
    }
}

/// World-space transform, brought up to date by the scene sync after the
/// update stages ([`sync_globals`]).
/// A child composes by adding rotations and multiplying scales per axis, the
/// usual engine rule, wherever that is exact; a 2D child under a shear or a
/// parent whose two scales differ composes as Godot's `Transform2D` does, by
/// the full matrix (`composes_by_matrix`).
#[derive(Clone, Copy)]
pub struct GlobalTransform {
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
    /// The world shear, in the same terms as [`Transform::skew`]: every 2D
    /// basis is exactly a rotation, a shear and a scale, so a skewed parent's
    /// children are placed exactly rather than approximately.
    pub skew: f32,
}

impl GlobalTransform {
    pub const fn identity() -> Self {
        Self {
            position: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
            skew: 0.0,
        }
    }

    /// The 2D affine matrix this pose places with: rotation, shear, scale
    /// and translation, in that order, the way Godot's `Transform2D` does.
    #[must_use]
    pub fn affine_2d(&self) -> glamx::Mat3 {
        let basis = linear_2d(
            z_angle(self.rotation),
            self.skew,
            self.scale.x,
            self.scale.y,
        );
        glamx::Mat3::from_cols(
            basis.x_axis.extend(0.0),
            basis.y_axis.extend(0.0),
            Vec3::new(self.position.x, self.position.y, 1.0),
        )
    }

    pub(crate) fn mul(&self, local: &Transform) -> Self {
        if !composes_by_matrix(self, local.rotation, local.skew) {
            return Self {
                position: self.position + self.rotation * (local.position * self.scale),
                rotation: self.rotation * local.rotation,
                scale: self.scale * local.scale,
                skew: 0.0,
            };
        }
        // A shear, a mirror or a squash above makes the basis a general 2D
        // matrix, so it is composed as one and taken back apart.
        let parent = linear_2d(
            z_angle(self.rotation),
            self.skew,
            self.scale.x,
            self.scale.y,
        );
        let own = linear_2d(
            z_angle(local.rotation),
            local.skew,
            local.scale.x,
            local.scale.y,
        );
        let at = self.position.truncate() + parent * local.position.truncate();
        let (angle, skew, sx, sy) = decompose_2d(parent * own);
        Self {
            position: Vec3::new(
                at.x,
                at.y,
                self.position.z + local.position.z * self.scale.z,
            ),
            rotation: Quat::from_rotation_z(angle),
            scale: Vec3::new(sx, sy, self.scale.z * local.scale.z),
            skew,
        }
    }
}

/// Whether a 2D child is placed under `parent` only by the full matrix: a
/// shear on either side, or a parent whose x and y scales differ (a mirror on
/// one axis, a squash). Under those, adding the angles and multiplying the
/// scales turns a child's axes away from where the parent's basis carries
/// them: a mirrored rig's bones bend the wrong way, a squashed one's do not
/// shear. Under a uniform scale the two rules agree, and a 3D rotation keeps
/// the per-axis one.
#[allow(
    clippy::float_cmp,
    reason = "any difference at all leaves the per-axis rule inexact"
)]
pub(crate) fn composes_by_matrix(parent: &GlobalTransform, rotation: Quat, skew: f32) -> bool {
    flat(parent.rotation)
        && flat(rotation)
        && (parent.skew != 0.0 || skew != 0.0 || parent.scale.x != parent.scale.y)
}

/// Whether a rotation turns about z alone, as a 2D node's does.
pub(crate) fn flat(rotation: Quat) -> bool {
    rotation.x == 0.0 && rotation.y == 0.0
}

/// The angle a rotation about z turns by. Only asked of one that is.
pub(crate) fn z_angle(rotation: Quat) -> f32 {
    2.0 * libm::atan2f(rotation.z, rotation.w)
}

/// Rotation, then a shear turning the y axis `skew` further, then scale.
/// Every 2D linear map is exactly one of these.
pub(crate) fn linear_2d(angle: f32, skew: f32, sx: f32, sy: f32) -> glamx::Mat2 {
    let (x_sin, x_cos) = (libm::sinf(angle), libm::cosf(angle));
    let (y_sin, y_cos) = (libm::sinf(angle + skew), libm::cosf(angle + skew));
    glamx::Mat2::from_cols(
        glamx::Vec2::new(x_cos * sx, x_sin * sx),
        glamx::Vec2::new(-y_sin * sy, y_cos * sy),
    )
}

/// [`linear_2d`] taken apart: the rotation is the x axis's direction, and
/// the y axis read in that frame gives the shear and its scale, negative for
/// a mirror.
fn decompose_2d(m: glamx::Mat2) -> (f32, f32, f32, f32) {
    let angle = libm::atan2f(m.x_axis.y, m.x_axis.x);
    let sx = libm::hypotf(m.x_axis.x, m.x_axis.y);
    let (sin, cos) = (libm::sinf(-angle), libm::cosf(-angle));
    let across = cos * m.y_axis.x - sin * m.y_axis.y;
    let up = sin * m.y_axis.x + cos * m.y_axis.y;
    let sy = libm::hypotf(across, up).copysign(up);
    if sy == 0.0 {
        return (angle, 0.0, sx, 0.0);
    }
    (angle, libm::atan2f(-across / sy, up / sy), sx, sy)
}

/// The components every node has, whatever else it carries, plus whatever the
/// caller adds after them.
///
/// One tuple rather than a spawn and then an insert: adding a component
/// afterwards moves the entity to another archetype, and that move was the
/// single hottest function of a script adding children. A local `Transform` is
/// one of the extras rather than one of these, because a node may have none;
/// its `GlobalTransform` is here either way, so a bare node still has a world
/// position and every reader of one is untouched.
macro_rules! node_bundle {
    ($name:expr $(, $extra:expr)* $(,)?) => {
        (
            Name($name.to_string()),
            GlobalTransform::identity(),
            Appearance::identity(),
            GlobalAppearance::identity(),
            Children(Vec::new()),
            NameIndex::default(),
            $($extra,)*
        )
    };
}

/// The stable id of the engine's root, the one node no file and no spawn names.
pub const ROOT_ID: &str = "root";

/// The root, which carries the id counter every node under it is minted from.
pub(crate) fn spawn_root(world: &mut World) -> Entity {
    world.spawn(node_bundle!(
        "Root",
        Transform::identity(),
        crate::components::Attached::with_transform(),
        crate::components::StableId(String::from(ROOT_ID)),
        crate::ids::IdAllocator::default(),
        Placement::default()
    ))
}

/// Spawn a new node under `parent`, with the next stable id.
pub fn spawn_node(world: &mut World, name: &str, parent: Entity) -> Entity {
    let id = crate::ids::mint_under(world, parent);
    spawn_node_with_id(world, name, parent, id)
}

/// A node named `name` under `parent` on `entity`, which [`hecs::World::reserve_entity`]
/// handed out earlier: what a deferred spawn makes.
pub(crate) fn spawn_node_into(world: &mut World, entity: Entity, name: &str, parent: Entity) {
    let id = crate::ids::mint_under(world, parent);
    if world
        .insert(
            entity,
            node_bundle!(
                name,
                Parent(parent),
                Transform::identity(),
                crate::components::Attached::with_transform(),
                crate::components::StableId(id)
            ),
        )
        .is_err()
    {
        tracing::warn!(?entity, name, "a deferred node's entity is gone");
        return;
    }
    attach(world, parent, name, entity);
}

/// A node with the id a scene file gave it, and no local `Transform`: one that
/// only groups or only draws.
///
/// What a scene file naming no `[nodes.transform]` gets: the component is
/// absent rather than at its defaults, the same way an absent `[nodes.sprite]`
/// means no sprite. Spawning it bare rather than removing one afterwards is
/// what keeps the archetype move out of loading a scene.
pub fn spawn_node_bare_with_id(
    world: &mut World,
    name: &str,
    parent: Entity,
    id: String,
) -> Entity {
    // `Attached` from the start, as the node's first component would put it
    // on: inserted after a widget it would move all of that again.
    let entity = world.spawn(node_bundle!(
        name,
        Parent(parent),
        crate::components::Attached::default(),
        crate::components::StableId(id)
    ));
    attach(world, parent, name, entity);
    entity
}

/// A node with an id it already has: a scene file's, or a snapshot's. Nothing
/// is minted, so the counter moves only for nodes that are new.
pub fn spawn_node_with_id(world: &mut World, name: &str, parent: Entity, id: String) -> Entity {
    let entity = world.spawn(node_bundle!(
        name,
        Parent(parent),
        Transform::identity(),
        crate::components::Attached::with_transform(),
        crate::components::StableId(id)
    ));
    attach(world, parent, name, entity);
    entity
}

/// Spawn a node as `parent`'s child number `index`, clamped to the end.
///
/// Where a snapshot puts a freed node back: the digest walks the tree in
/// order, so a node restored as the last sibling reads as a divergence made
/// of nothing but ordering.
pub fn spawn_node_at(
    world: &mut World,
    name: &str,
    parent: Entity,
    index: usize,
    id: String,
) -> Entity {
    let entity = spawn_node_with_id(world, name, parent, id);
    move_child_to(world, parent, entity, index);
    entity
}

/// Move `entity` to `index` among `parent`'s children, clamped to the end.
///
/// What makes a snapshot restore reproduce the tree order the digest walks
/// rather than only the set.
pub fn move_child_to(world: &World, parent: Entity, entity: Entity, index: usize) {
    shape_changed();
    if world.get::<&Parent>(entity).map(|p| p.0) != Ok(parent)
        || !crate::relationships::place::<Parent>(world, entity, index)
    {
        return;
    }
    // Among siblings sharing its name, the earliest may now be another; a
    // unique name stays on its one holder wherever it moves.
    if let Ok(name) = world.get::<&Name>(entity)
        && world.get::<&NameIndex>(parent).is_ok_and(|index| {
            index
                .0
                .get(name.0.as_str())
                .is_some_and(|slot| slot.count > 1)
        })
    {
        reindex(world, parent, &name.0);
    }
}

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
fn unindex(world: &World, parent: Entity, name: &str, child: Entity) {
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
fn reindex(world: &World, parent: Entity, name: &str) {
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
/// the top of the tree, and `%Name` is the node its scene marks unique as
/// `Name`, as a Godot NodePath does.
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
            current = unique::unique_named(world, current, name)?;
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
    match path.find('/') {
        Some(first) => path[first..].to_owned(),
        None => "/".to_owned(),
    }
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

/// A node's world appearance composed from local ones, current this instant
/// rather than as of the last scene sync.
#[must_use]
pub fn composed_appearance(world: &World, entity: Entity) -> GlobalAppearance {
    let mut chain = vec![entity];
    let mut current = entity;
    while let Ok(parent) = world.get::<&Parent>(current) {
        current = parent.0;
        chain.push(current);
    }
    let mut appearance = GlobalAppearance::identity();
    for e in chain.into_iter().rev() {
        if let Ok(local) = world.get::<&Appearance>(e) {
            appearance = appearance.mul(*local);
        }
    }
    appearance
}

/// A node's world transform composed from local ones, current this instant
/// rather than as of the last scene sync.
#[must_use]
pub fn composed_global(world: &World, entity: Entity) -> GlobalTransform {
    let mut chain = vec![entity];
    let mut current = entity;
    while let Ok(parent) = world.get::<&Parent>(current) {
        current = parent.0;
        chain.push(current);
    }
    let mut global = GlobalTransform::identity();
    for e in chain.into_iter().rev() {
        if let Ok(local) = world.get::<&Transform>(e) {
            global = global.mul(&local);
        }
    }
    global
}

/// Move `entity` under `new_parent`, keeping where it is in the world: the
/// local transform is rewritten so nothing on screen moves. Refused when
/// the new parent is the node itself or one of its descendants.
///
/// # Errors
/// If either node is dead, or the move would make a cycle.
pub fn reparent(world: &mut World, entity: Entity, new_parent: Entity) -> anyhow::Result<()> {
    if entity == new_parent || collect_subtree(world, entity).contains(&new_parent) {
        anyhow::bail!("a node cannot be moved under itself");
    }
    if !world.contains(new_parent) {
        anyhow::bail!("the new parent is dead");
    }
    let child_global = composed_global(world, entity);
    let parent_global = composed_global(world, new_parent);
    let safe = |s: f32| if s.abs() > f32::EPSILON { s } else { 1.0 };
    let inverse_rotation = parent_global.rotation.inverse();
    let offset = inverse_rotation * (child_global.position - parent_global.position);
    let local = Transform {
        position: Vec3::new(
            offset.x / safe(parent_global.scale.x),
            offset.y / safe(parent_global.scale.y),
            offset.z / safe(parent_global.scale.z),
        ),
        rotation: inverse_rotation * child_global.rotation,
        scale: Vec3::new(
            child_global.scale.x / safe(parent_global.scale.x),
            child_global.scale.y / safe(parent_global.scale.y),
            child_global.scale.z / safe(parent_global.scale.z),
        ),
        skew: 0.0,
    };
    // A shear, a mirror or a squash is only undone exactly through the
    // matrices, and a flattened parent not at all.
    let local = if composes_by_matrix(&parent_global, child_global.rotation, child_global.skew)
        && parent_global.affine_2d().determinant() != 0.0
    {
        sheared_local(&parent_global, &child_global, local.position.z)
    } else {
        local
    };
    if let Ok(old_parent) = world.get::<&Parent>(entity).map(|p| p.0) {
        detach(world, old_parent, entity);
    }
    let name = world
        .get::<&Name>(entity)
        .map(|n| n.0.clone())
        .unwrap_or_default();
    world
        .insert(entity, (Parent(new_parent), local))
        .map_err(|_| anyhow::anyhow!("node is dead"))?;
    attach(world, new_parent, &name, entity);
    Ok(())
}

/// The local transform that puts a node at `child` under `parent`, when a
/// shear is in either and the plain division would drop it.
fn sheared_local(parent: &GlobalTransform, child: &GlobalTransform, z: f32) -> Transform {
    let local = parent.affine_2d().inverse() * child.affine_2d();
    let basis = glamx::Mat2::from_cols(local.x_axis.truncate(), local.y_axis.truncate());
    let (angle, skew, sx, sy) = decompose_2d(basis);
    let scale_z = if parent.scale.z.abs() > f32::EPSILON {
        child.scale.z / parent.scale.z
    } else {
        1.0
    };
    Transform {
        position: Vec3::new(local.z_axis.x, local.z_axis.y, z),
        rotation: Quat::from_rotation_z(angle),
        scale: Vec3::new(sx, sy, scale_z),
        skew,
    }
}

/// Collect a subtree in despawn order (children before parents is not
/// required by hecs, but callers also use this to tear down script
/// instances and plugin state).
pub fn collect_subtree(world: &World, entity: Entity) -> Vec<Entity> {
    let mut out = Vec::new();
    collect_subtree_into(world, entity, &mut out);
    out
}

/// [`collect_subtree`] appending to `out`, for a caller with many to gather;
/// a leaf costs no allocation.
pub fn collect_subtree_into(world: &World, entity: Entity, out: &mut Vec<Entity>) {
    crate::relationships::linked::<Parent>(world, entity, out);
}

/// Whether `entity` is `root` or somewhere below it.
pub fn is_within(world: &World, entity: Entity, root: Entity) -> bool {
    let mut current = entity;
    loop {
        if current == root {
            return true;
        }
        match world.get::<&Parent>(current).ok().map(|p| p.0) {
            Some(parent) => current = parent,
            None => return false,
        }
    }
}

/// Show or hide a node, announcing `visibility_changed` when its own flag
/// flips. Every run-time writer of the flag goes through here; false when the
/// node is gone.
pub fn set_visible(eng: &Engine, entity: Entity, on: bool) -> bool {
    let was = {
        let world = eng.world();
        let Ok(mut appearance) = world.get::<&mut Appearance>(entity) else {
            return false;
        };
        std::mem::replace(&mut appearance.visible, on)
    };
    if was != on {
        appearance_written(eng, entity);
        crate::events::announce(
            eng,
            entity,
            crate::node_api::VISIBILITY_CHANGED_EVENT,
            balaur_script::Value::Bool(on),
        );
    }
    true
}

/// Free a node the way a running engine must: detach every script instance
/// under it, run every component's `remove` hook, then despawn.
///
/// [`free_subtree`] is the raw half and leaves plugin state behind — physics
/// keys its bodies, colliders and joints by entity and learns of a
/// destruction from nowhere else, so a stale handle answers raycasts and then
/// panics. Every path that destroys a node at run time goes through here.
pub fn free_node(eng: &Engine, entity: Entity) {
    let subtree = collect_subtree(&eng.world(), entity);
    if let Some(host) = eng.script_host() {
        for &e in &subtree {
            host.detach(crate::node_id_of(e));
        }
    }
    for &e in &subtree {
        crate::components::remove_present(eng, e);
    }
    tell_freed(eng, &subtree);
    unique::freed(&eng.world(), &subtree);
    free_subtree(&mut eng.world_mut(), entity);
}

/// What hears nodes being freed, in the order it asked.
#[derive(Default)]
struct FreedHearers(Vec<fn(&Engine, &[Entity])>);

/// Have `hear` told of every node a free takes, the whole subtree in the
/// order the free visits it, after each component's way off and before the
/// node is despawned: what a subsystem keeping state by node drops it from.
pub fn on_freed(eng: &Engine, hear: fn(&Engine, &[Entity])) {
    if eng.try_resource::<FreedHearers>().is_none() {
        eng.insert_resource(FreedHearers::default());
    }
    eng.resource::<FreedHearers>().borrow_mut().0.push(hear);
}

fn tell_freed(eng: &Engine, nodes: &[Entity]) {
    let Some(hearers) = eng.try_resource::<FreedHearers>() else {
        return;
    };
    let hearers = hearers.borrow().0.clone();
    for hear in hearers {
        hear(eng, nodes);
    }
}

/// [`free_node`] for many nodes at once, which is what a frame's queued frees
/// are.
///
/// One pass over each parent's children rather than one per freed node:
/// fifty thousand siblings freed one at a time is fifty thousand scans of
/// a fifty-thousand-entry list, and a frame that frees a whole container of
/// them is ordinary.
pub fn free_nodes(eng: &Engine, entities: &[Entity]) {
    // Said here rather than left to `detach`: this unlinks the children by
    // rewriting each parent's list itself, so `detach` never runs.
    shape_changed();
    let mut subtree = Vec::with_capacity(entities.len());
    {
        let world = eng.world();
        for &entity in entities {
            collect_subtree_into(&world, entity, &mut subtree);
        }
    }
    // A node queued beside its own ancestor is in both subtrees, and a second
    // remove pass finds its `Attached` already gone.
    let mut once = crate::collections::DetHashSet::default();
    subtree.retain(|e| once.insert(*e));
    if let Some(host) = eng.script_host() {
        let nodes: Vec<_> = subtree.iter().map(|&e| crate::node_id_of(e)).collect();
        host.detach_all(&nodes);
    }
    for &e in &subtree {
        crate::components::remove_present(eng, e);
    }
    tell_freed(eng, &subtree);
    unique::freed(&eng.world(), &subtree);
    let mut world = eng.world_mut();
    let doomed: crate::collections::DetHashSet<Entity> = entities.iter().copied().collect();
    let mut parents: Vec<Entity> = entities
        .iter()
        .filter_map(|&e| world.get::<&Parent>(e).ok().map(|p| p.0))
        .collect();
    parents.sort_unstable_by_key(|e| e.to_bits());
    parents.dedup();
    for parent in parents {
        let gone = crate::relationships::unlink_all::<Parent>(&world, parent, &doomed);
        let emptied = world
            .get::<&Children>(parent)
            .is_ok_and(|children| children.0.is_empty());
        // A parent losing every child drops its index whole rather than
        // one name at a time.
        if emptied {
            if let Ok(mut index) = world.get::<&mut NameIndex>(parent) {
                index.0.clear();
            }
            continue;
        }
        for child in gone {
            if let Ok(name) = world.get::<&Name>(child) {
                unindex(&world, parent, &name.0, child);
            }
        }
    }
    for e in subtree {
        let _ = world.despawn(e);
    }
}

/// How many children `parent` holds.
#[must_use]
pub fn child_count(world: &World, parent: Entity) -> usize {
    world.get::<&Children>(parent).map_or(0, |c| c.0.len())
}

/// Announce `child_added` from `parent` for each child past its first
/// `before`, which is where a spawn appends.
pub fn announce_added_since(eng: &Engine, parent: Entity, before: usize) {
    let added: Vec<Entity> = eng.world().get::<&Children>(parent).map_or_else(
        |_| Vec::new(),
        |c| c.0.iter().skip(before).copied().collect(),
    );
    for child in added {
        crate::changes::added(eng, parent, child);
    }
}

/// Announce `child_removed` from the parent of each node about to be freed,
/// while the node can still be read. A parent going in the same batch is
/// told nothing.
pub fn announce_leaving(eng: &Engine, entities: &[Entity]) {
    let doomed: crate::collections::DetHashSet<Entity> = entities.iter().copied().collect();
    let mut told = Vec::new();
    {
        let world = eng.world();
        let mut survives = crate::collections::DetHashMap::<Entity, bool>::default();
        let mut once = crate::collections::DetHashSet::default();
        for &entity in entities {
            let Ok(parent) = world.get::<&Parent>(entity).map(|p| p.0) else {
                continue;
            };
            let kept = *survives.entry(parent).or_insert_with(|| {
                let mut at = Some(parent);
                while let Some(node) = at {
                    if doomed.contains(&node) {
                        return false;
                    }
                    at = world.get::<&Parent>(node).ok().map(|p| p.0);
                }
                true
            });
            if kept && once.insert(entity) {
                told.push((parent, entity));
            }
        }
    }
    for (parent, child) in told {
        crate::changes::freed(eng, parent, child);
    }
    crate::changes::announced_leaving(eng);
}

/// Despawn a node and its whole subtree, unlinking it from its parent.
pub fn free_subtree(world: &mut World, entity: Entity) {
    if let Ok(parent) = world.get::<&Parent>(entity).map(|p| p.0) {
        detach(world, parent, entity);
    }
    for e in collect_subtree(world, entity) {
        let _ = world.despawn(e);
    }
}
