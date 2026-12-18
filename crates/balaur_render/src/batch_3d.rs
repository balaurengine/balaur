//! Meshes that draw alike, drawn in one call.
//!
//! The 3D twin of [`crate::batch_2d`], and simpler in one way: geometry is
//! depth-tested, so a group needs no place in an order. It is stricter in
//! another: an instance carries a position, a 3x3 and a colour, and
//! everything else a node holds -- its skin, its morph, its shadow flag, its
//! light layers -- belongs to the object and so belongs in the key.

#![cfg_attr(
    not(feature = "window"),
    allow(dead_code, reason = "the grouping is the backend's, and the tests'")
)]

// Only the grouping names an entity, and that is the backend's half.
#[cfg(feature = "window")]
use balaur_core::hecs::Entity;
use balaur_core::scene::GlobalTransform;
use glamx::{Mat3, Vec3};

use crate::Renderable3d;

/// Below this a group draws node by node, as in two dimensions.
pub(crate) const MIN_GROUP: usize = 4;

/// What two nodes must share to draw in one call.
///
/// Everything here is on the object rather than the instance, so a
/// difference in any of it is a different call whatever else matches.
#[derive(Clone, PartialEq)]
pub(crate) struct BatchKey3d {
    /// The shape, which decides the geometry a built mesh spins.
    pub(crate) shape: crate::Shape3d,
    /// The `mesh` asset, for a node drawing one.
    pub(crate) mesh: Option<String>,
    pub(crate) texture: String,
    pub(crate) material: String,
    pub(crate) shadows: bool,
    pub(crate) layers: u32,
    pub(crate) render_layers: u32,
    /// The node flags and the debug drawing, which are the object's.
    pub(crate) overlay: crate::overlay::Overlay3d,
    pub(crate) debug: crate::debug_draw::DebugDraw,
}

/// Whether a node can hand its pose to an instance instead of an object.
///
/// A skinned mesh is deformed on its own node, a boolean's result is geometry
/// that node alone has, and a node scaled unevenly needs a normal matrix of
/// its own -- the instance's 3x3 goes through the normals as well as the
/// positions, and only an even scale comes out of that unchanged.
pub(crate) fn batchable(
    renderable: &Renderable3d,
    debug: &crate::debug_draw::DebugDraw,
    global: &GlobalTransform,
) -> bool {
    // A debug drawing under a material is drawn by a companion child of the
    // node, which a shared object has no one node to hang from.
    let companion = !renderable.material.is_empty() && debug.draws_lines();
    renderable.skeleton.is_empty()
        && renderable.shape != crate::Shape3d::Built
        && even(global.scale)
        && !companion
}

/// Whether a scale is the same on every axis, within a part in a thousand.
fn even(scale: Vec3) -> bool {
    let largest = scale.abs().max_element();
    if largest < 1e-6 {
        return false;
    }
    let spread = largest - scale.abs().min_element();
    spread / largest < 1e-3
}

/// A [`BatchKey3d`] read in place: what a node is compared with its kept
/// key by, each frame, and what a key is built from on a new cut.
#[derive(Clone, Copy)]
pub(crate) struct KeyView3d<'a> {
    shape: crate::Shape3d,
    mesh: Option<&'a str>,
    texture: &'a str,
    material: &'a str,
    shadows: bool,
    layers: u32,
    render_layers: u32,
    overlay: crate::overlay::Overlay3d,
    debug: crate::debug_draw::DebugDraw,
}

impl KeyView3d<'_> {
    pub(crate) fn to_key(self) -> BatchKey3d {
        BatchKey3d {
            shape: self.shape,
            mesh: self.mesh.map(str::to_owned),
            texture: self.texture.to_owned(),
            material: self.material.to_owned(),
            shadows: self.shadows,
            layers: self.layers,
            render_layers: self.render_layers,
            overlay: self.overlay,
            debug: self.debug,
        }
    }

    /// Whether a node's key now, `None` for one no group can take, is the one kept.
    pub(crate) fn same(now: Option<Self>, kept: Option<&BatchKey3d>) -> bool {
        match (now, kept) {
            (Some(now), Some(kept)) => {
                now.shape == kept.shape
                    && now.mesh == kept.mesh.as_deref()
                    && now.texture == kept.texture
                    && now.material == kept.material
                    && now.shadows == kept.shadows
                    && now.layers == kept.layers
                    && now.render_layers == kept.render_layers
                    && now.overlay == kept.overlay
                    && now.debug == kept.debug
            }
            (None, None) => true,
            _ => false,
        }
    }
}

/// The key a batchable node joins a group by.
pub(crate) fn key_of<'a>(
    renderable: &'a Renderable3d,
    debug: crate::debug_draw::DebugDraw,
    material: &'a str,
) -> KeyView3d<'a> {
    KeyView3d {
        shape: renderable.shape,
        mesh: renderable.mesh.as_deref(),
        texture: &renderable.texture,
        material,
        shadows: renderable.shadows,
        layers: renderable.layers,
        render_layers: renderable.render_layers,
        overlay: renderable.overlay,
        debug,
    }
}

/// Where a node sits and how it is turned and scaled, as its instance.
///
/// The object a group draws through sits at the origin unturned, so the
/// instance carries the node's whole linear part and its world position. The
/// shader multiplies normals by that same 3x3, which is why only an even
/// scale may come this way.
pub(crate) fn pose(global: &GlobalTransform) -> (Vec3, Mat3) {
    let turn = Mat3::from_quat(global.rotation);
    let scale = Mat3::from_diagonal(global.scale);
    (global.position, turn * scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(scale: Vec3) -> GlobalTransform {
        GlobalTransform {
            position: Vec3::new(1.0, 2.0, 3.0),
            rotation: glamx::Quat::IDENTITY,
            scale,
            skew: 0.0,
        }
    }

    #[test]
    fn an_evenly_scaled_node_can_join_a_group() {
        assert!(even(Vec3::splat(2.0)));
        assert!(even(Vec3::new(1.0, 1.0004, 1.0)));
    }

    #[test]
    fn an_unevenly_scaled_node_cannot() {
        assert!(!even(Vec3::new(1.0, 2.0, 1.0)));
        assert!(!even(Vec3::ZERO), "a flat node has no pose to hand over");
    }

    #[test]
    fn an_instance_carries_the_nodes_turn_and_scale() {
        let global = GlobalTransform {
            rotation: glamx::Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
            ..at(Vec3::splat(2.0))
        };
        let (position, linear) = pose(&global);
        assert!((position - Vec3::new(1.0, 2.0, 3.0)).length() < 1e-5);
        let turned = linear * Vec3::X;
        assert!(
            (turned - Vec3::new(0.0, 2.0, 0.0)).length() < 1e-5,
            "scaled by two, then turned a quarter: {turned:?}"
        );
    }
}

/// A group of nodes drawing through one object, and who is in it.
#[cfg(feature = "window")]
pub(crate) struct Group3d {
    key: BatchKey3d,
    node: kiss3d::scene::SceneNode3d,
    members: Vec<Entity>,
    pending: Vec<kiss3d::scene::InstanceData3d>,
    /// Every member in the order its instance was written, and where each
    /// visible one's sits in `pending`: what a member written alone rewrites.
    written: Vec<Entity>,
    at: std::collections::HashMap<Entity, usize>,
    /// Whether `pending` moved since it was last handed to the node.
    touched: bool,
}

/// Every group this frame. A group is addressed by the entity that sorts
/// first in it, which is an entity no slot is kept for.
#[cfg(feature = "window")]
#[derive(Default)]
pub(crate) struct Batches3d {
    groups: Vec<Group3d>,
    /// Keys whose object could not be built as instances after all, so the
    /// next frame does not build and tear one down again.
    refused: Vec<BatchKey3d>,
    /// Each 3D renderable's key at the last cut, `None` for one no group can
    /// take, and the group each member is in.
    keys: std::collections::HashMap<Entity, Option<BatchKey3d>>,
    member_of: std::collections::HashMap<Entity, usize>,
}

#[cfg(feature = "window")]
impl Batches3d {
    fn clear(&mut self) {
        for group in &mut self.groups {
            group.node.remove();
        }
        self.groups.clear();
    }

    /// Whether any of `nodes` would be cut otherwise than it was: a group key
    /// that moved, or a renderable that came or went.
    pub(crate) fn keys_moved(
        &self,
        world: &balaur_core::hecs::World,
        nodes: &std::collections::HashSet<Entity>,
    ) -> bool {
        // order: asks only whether any moved.
        nodes.iter().any(|&entity| {
            let mut found = world.query_one::<(&Renderable3d, &GlobalTransform)>(entity);
            match (found.get().ok(), self.keys.get(&entity)) {
                (Some((renderable, global)), Some(kept)) => {
                    !with_group_key(world, entity, renderable, global, |now| {
                        KeyView3d::same(now, kept.as_ref())
                    })
                }
                (None, None) => false,
                _ => true,
            }
        })
    }

    /// The group `entity` is drawn through, if one is.
    pub(crate) fn group_of(&self, entity: Entity) -> Option<usize> {
        self.member_of.get(&entity).copied()
    }

    /// Forget what was refused, for a frame whose materials or meshes were
    /// built again and may answer differently.
    pub(crate) fn reconsider(&mut self) {
        self.refused.clear();
    }
}

/// Group what draws alike, and answer which group each member is in.
///
/// The objects are built again only when the grouping itself moved, so a
/// frame that draws the same groups writes instances and nothing else.
#[cfg(feature = "window")]
pub(crate) fn cut_groups(
    app: &balaur_core::App,
    scene: &mut kiss3d::scene::SceneNode3d,
    materials: &mut crate::shader_material_3d::MaterialCache3d,
    channel: &str,
    batches: &mut Batches3d,
) -> std::collections::HashMap<Entity, usize> {
    let world = app.engine.world();
    let mut cut: Vec<(BatchKey3d, Vec<Entity>)> = Vec::new();
    batches.keys.clear();
    for (entity, renderable, global) in
        &mut world.query::<(Entity, &Renderable3d, &GlobalTransform)>()
    {
        let key = with_group_key(&world, entity, renderable, global, |now| {
            now.map(KeyView3d::to_key)
        });
        if let Some(key) = key.as_ref().filter(|key| !batches.refused.contains(key)) {
            match cut.iter_mut().find(|(known, _)| known == key) {
                Some((_, members)) => members.push(entity),
                // copy: once a group, which keeps its key past the cut
                None => cut.push((key.clone(), vec![entity])),
            }
        }
        batches.keys.insert(entity, key);
    }
    // Sorted, so the same scene groups the same way every frame whatever
    // order the archetypes were walked in.
    for (_, members) in &mut cut {
        members.sort_unstable();
    }
    cut.retain(|(_, members)| members.len() >= MIN_GROUP);
    cut.sort_by_key(|(_, members)| members.first().copied());

    let same = cut.len() == batches.groups.len()
        && cut
            .iter()
            .zip(batches.groups.iter())
            .all(|((key, members), live)| *key == live.key && *members == live.members);
    if !same {
        batches.clear();
        for (key, members) in cut {
            match build_group(app, scene, materials, channel, &world, &key, members) {
                Some(group) => batches.groups.push(group),
                None => batches.refused.push(key),
            }
        }
    }
    let mut member_of = std::collections::HashMap::new();
    for (index, group) in batches.groups.iter_mut().enumerate() {
        group.pending.clear();
        group.written.clear();
        group.at.clear();
        for &entity in &group.members {
            member_of.insert(entity, index);
        }
    }
    batches.member_of.clone_from(&member_of);
    member_of
}

/// The group `entity` could be drawn through, `None` where it must draw on
/// its own, handed to `answer` read in place.
#[cfg(feature = "window")]
fn with_group_key<R>(
    world: &balaur_core::hecs::World,
    entity: Entity,
    renderable: &Renderable3d,
    global: &GlobalTransform,
    answer: impl FnOnce(Option<KeyView3d<'_>>) -> R,
) -> R {
    // The material a node effectively draws with: its own, or an ancestor's.
    let inherited;
    let material: &str = if renderable.material.is_empty() {
        inherited = world
            .get::<&balaur_core::GlobalAppearance>(entity)
            .map_or(balaur_core::scene::MaterialId::NONE, |a| a.material)
            .reference();
        &inherited
    } else {
        &renderable.material
    };
    answer(group_view(world, entity, renderable, global, material))
}

#[cfg(feature = "window")]
fn group_view<'a>(
    world: &balaur_core::hecs::World,
    entity: Entity,
    renderable: &'a Renderable3d,
    global: &GlobalTransform,
    material: &'a str,
) -> Option<KeyView3d<'a>> {
    let debug = crate::debug_draw::DebugDraw::of(world, entity);
    if !batchable(renderable, &debug, global) {
        return None;
    }
    // The fork sorts a surface into the transparency pass by its object's
    // alpha, and a group's object is white: a see-through member keeps its own.
    let tint = world
        .get::<&balaur_core::GlobalAppearance>(entity)
        .map_or(1.0, |a| a.tint.to_array()[3]);
    if renderable.color[3] * tint < 1.0 {
        return None;
    }
    // A multimesh draws its node many times already, and a morph or a
    // solver deforms one node's vertices: all three are the object's, and
    // an instance has none of them.
    if world.get::<&crate::MultiMesh>(entity).is_ok()
        || world.get::<&crate::MorphWeights>(entity).is_ok()
        || world
            .get::<&balaur_geometry::mesh::SolvedMesh>(entity)
            .is_ok()
    {
        return None;
    }
    Some(key_of(renderable, debug, material))
}

/// Build the one object a group draws through, or `None` where the geometry
/// it names cannot be drawn as instances after all.
#[cfg(feature = "window")]
fn build_group(
    app: &balaur_core::App,
    scene: &mut kiss3d::scene::SceneNode3d,
    materials: &mut crate::shader_material_3d::MaterialCache3d,
    channel: &str,
    world: &balaur_core::hecs::World,
    key: &BatchKey3d,
    members: Vec<Entity>,
) -> Option<Group3d> {
    let head = *members.first()?;
    let renderable = world.get::<&Renderable3d>(head).ok()?;
    // Never a solver's mesh: one is kept off the batch path above.
    let (mut node, skin, _geometry, lods) =
        crate::kiss3d_backend::geometry::build_node(app, scene, &renderable, head)?;
    // A skinned mesh is posed on its own node and a model with levels of
    // detail swaps geometry as the eye moves; neither can share an object.
    if skin.is_some() || lods.is_some() {
        node.remove();
        return None;
    }
    if let Some(material) = materials.for_node(app, &key.material, channel) {
        node.set_material(material);
    }
    let surface = crate::material::surface_of(&app.engine, &key.material);
    crate::kiss3d_backend::apply_surface(&mut node, &surface);
    crate::overlay::apply_3d(&mut node, key.overlay, &key.debug);
    if let Some(builtin) = crate::material::builtin_of(&app.engine, &key.material) {
        crate::builtin_material::apply(app, &mut node, Some(&builtin), None);
    }
    // The object holds the frame every instance is measured from: the
    // origin, unturned, unscaled and white, with the instance carrying the
    // rest. Its shadow flag and both layer masks are the group's, by the key.
    node.set_pose(kiss3d::prelude::Pose3::IDENTITY)
        .set_local_scale(1.0, 1.0, 1.0)
        .set_color(kiss3d::prelude::Color::new(1.0, 1.0, 1.0, 1.0))
        .set_visible(true)
        .set_casts_shadows(key.shadows)
        .set_light_layers(key.layers)
        .set_render_layers(key.render_layers);
    Some(Group3d {
        key: key.clone(),
        node,
        members,
        pending: Vec::new(),
        written: Vec::new(),
        at: std::collections::HashMap::new(),
        touched: false,
    })
}

/// One member's pose and tint, as the instance its group draws it through,
/// noted in the order written.
#[cfg(feature = "window")]
pub(crate) fn write_instance(
    world: &balaur_core::hecs::World,
    entity: Entity,
    group: usize,
    batches: &mut Batches3d,
) {
    let made = instance(world, entity);
    let Some(group) = batches.groups.get_mut(group) else {
        return;
    };
    group.written.push(entity);
    if let Some(made) = made {
        group.at.insert(entity, group.pending.len());
        group.pending.push(made);
    }
}

/// One member's pose and tint as an instance, `None` while it is hidden.
#[cfg(feature = "window")]
fn instance(
    world: &balaur_core::hecs::World,
    entity: Entity,
) -> Option<kiss3d::scene::InstanceData3d> {
    let (Ok(renderable), Ok(global)) = (
        world.get::<&Renderable3d>(entity),
        world.get::<&GlobalTransform>(entity),
    ) else {
        return None;
    };
    let appearance = world
        .get::<&balaur_core::GlobalAppearance>(entity)
        .map_or_else(|_| balaur_core::GlobalAppearance::identity(), |a| *a);
    if !appearance.visible {
        return None;
    }
    let color = crate::film::color(crate::sync_2d::modulate(
        renderable.color,
        appearance.tint.to_array(),
    ));
    let (position, deformation) = pose(&global);
    Some(kiss3d::scene::InstanceData3d {
        position,
        deformation,
        color,
        lines_color: None,
        lines_width: None,
        points_color: None,
        points_size: None,
    })
}

/// Write one member's instance again where it stands among its group's; one
/// shown or hidden lays the group's out again in the order written. False
/// for a node no group draws.
#[cfg(feature = "window")]
pub(crate) fn rewrite_instance(
    world: &balaur_core::hecs::World,
    entity: Entity,
    batches: &mut Batches3d,
) -> bool {
    let Some(index) = batches.group_of(entity) else {
        return false;
    };
    let Some(group) = batches.groups.get_mut(index) else {
        return true;
    };
    match (group.at.get(&entity).copied(), instance(world, entity)) {
        (Some(at), Some(made)) => group.pending[at] = made,
        (None, None) => return true,
        _ => {
            group.pending.clear();
            group.at.clear();
            for &member in &group.written {
                if let Some(made) = instance(world, member) {
                    group.at.insert(member, group.pending.len());
                    group.pending.push(made);
                }
            }
        }
    }
    group.touched = true;
    true
}

/// Hand each group the instances its members wrote; with `all` false, only
/// a group one of them was written again in.
#[cfg(feature = "window")]
pub(crate) fn flush(batches: &mut Batches3d, all: bool) {
    for group in &mut batches.groups {
        if !all && !group.touched {
            continue;
        }
        group.touched = false;
        let instances = std::mem::take(&mut group.pending);
        group.node.set_instances(&instances);
        group.pending = instances;
    }
}
