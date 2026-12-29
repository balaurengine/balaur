//! The instanced draw path: one node, many copies, one call.
//!
//! The seam a `multimesh3d` or `multimesh2d` draws through. Splitting an
//! instance's world matrix into the two halves the shader reads is the whole
//! of it, and it lives here rather than in the backend so that arithmetic can
//! be read, and tested, on its own.

#![cfg_attr(
    not(feature = "window"),
    allow(dead_code, reason = "the arithmetic is the backend's, and the tests'")
)]

use balaur_core::scene::GlobalTransform;
use glamx::{Mat2, Mat3, Mat4, Vec2, Vec3};

/// The node's own model matrix, as the shader's object uniform carries it.
#[must_use]
pub(crate) fn model_of(global: &GlobalTransform) -> Mat4 {
    Mat4::from_scale_rotation_translation(global.scale, global.rotation, global.position)
}

/// [`model_of`] with the lean of a 2D node, which no object uniform carries:
/// what a copy's own transform goes through on its way to the world.
#[must_use]
pub(crate) fn leaning_model_of(global: &GlobalTransform) -> Mat4 {
    if global.skew == 0.0 {
        return model_of(global);
    }
    let (sin, cos) = (
        balaur_core::libm::sinf(global.skew),
        balaur_core::libm::cosf(global.skew),
    );
    let lean = Mat4::from_cols(
        glamx::Vec4::X,
        glamx::Vec4::new(-sin, cos, 0.0, 0.0),
        glamx::Vec4::Z,
        glamx::Vec4::W,
    );
    Mat4::from_rotation_translation(global.rotation, global.position)
        * lean
        * Mat4::from_scale(global.scale)
}

/// A 3D node's own frame, divided out of each copy's world matrix: worked out
/// once a node, since every copy shares it.
///
/// The shader computes `offset + turn * (deform * (scale * vertex)) +
/// position`, so a copy's world matrix has to be divided by the node's own
/// before it can be handed over.
pub(crate) struct Frame {
    origin: Vec3,
    /// The node's turn undone, and its whole linear part undone up to it.
    unturn: Mat3,
    undo: Mat3,
}

impl Frame {
    /// The frame of a node at `here`, turned by `rotation`. `None` when the
    /// node is squashed flat and has no inverse to divide by.
    #[must_use]
    pub(crate) fn of(here: Mat4, rotation: glamx::Quat) -> Option<Self> {
        let turn = Mat3::from_quat(rotation);
        Some(Self {
            origin: here.w_axis.truncate(),
            unturn: turn.transpose(),
            undo: inverse_of(here)? * turn,
        })
    }

    /// One copy, split into what the shader multiplies and what it adds.
    #[must_use]
    pub(crate) fn split(&self, placed: Mat4) -> (Mat3, Vec3) {
        (
            self.unturn * Mat3::from_mat4(placed) * self.undo,
            placed.w_axis.truncate() - self.origin,
        )
    }
}

fn inverse_of(here: Mat4) -> Option<Mat3> {
    let model = Mat3::from_mat4(here);
    (model.determinant().abs() >= 1e-12).then(|| model.inverse())
}

/// [`Frame`] for a 2D node, as `object2d.wgsl` reads a copy: the vertex is
/// scaled by the object, deformed by the instance, placed by the node's model,
/// then offset by the instance.
///
/// The copy does `a` to the node's frame, so the deformation is `a` seen from
/// inside the node's turn, and the offset is where the copy moved the origin.
pub(crate) struct Frame2d {
    origin: Vec2,
    inverse: Mat3,
    turn: Mat2,
}

impl Frame2d {
    /// The frame of a node at `here`, `angle` its own turn. `None` when the
    /// node is squashed flat.
    #[must_use]
    pub(crate) fn of(here: Mat4, angle: f32) -> Option<Self> {
        let (sin, cos) = (
            balaur_core::libm::sinf(angle),
            balaur_core::libm::cosf(angle),
        );
        Some(Self {
            origin: here.w_axis.truncate().truncate(),
            inverse: inverse_of(here)?,
            turn: Mat2::from_cols(Vec2::new(cos, sin), Vec2::new(-sin, cos)),
        })
    }

    /// One 2D copy, split into its deformation and its offset.
    #[must_use]
    pub(crate) fn split(&self, placed: Mat4) -> (Mat2, Vec2) {
        let world_linear = Mat3::from_mat4(placed) * self.inverse;
        let a = Mat2::from_cols(
            world_linear.x_axis.truncate(),
            world_linear.y_axis.truncate(),
        );
        (
            self.turn.transpose() * a * self.turn,
            placed.w_axis.truncate().truncate() - self.origin,
        )
    }
}

/// An instance's texture rectangle as the UV corners an instance carries,
/// against an image of `size` pixels.
#[must_use]
pub(crate) fn region_uv(region: Option<[f32; 4]>, size: Option<(u32, u32)>) -> [f32; 4] {
    match (region, size) {
        (Some([x, y, w, h]), Some((tw, th))) if tw > 0 && th > 0 => {
            let (tw, th) = (tw as f32, th as f32);
            [x / tw, y / th, (x + w) / tw, (y + h) / th]
        }
        _ => [0.0, 0.0, 1.0, 1.0],
    }
}

/// A 2D node's instances, as its object draws them.
#[cfg(feature = "window")]
fn instances_2d(
    multimesh: &crate::MultiMesh,
    global: &GlobalTransform,
    drawn: Option<(u32, u32)>,
) -> Vec<kiss3d::scene::InstanceData2d> {
    let (angle, _, _) = global.rotation.to_euler(glamx::EulerRot::ZYX);
    let Some(frame) = Frame2d::of(model_of(global), angle) else {
        return Vec::new();
    };
    multimesh
        .placed(global)
        .iter()
        .map(|placed| {
            let (deformation, position) = frame.split(placed.at);
            let instance = &placed.instance;
            kiss3d::scene::InstanceData2d {
                position,
                deformation,
                color: crate::film::rgba(placed.color),
                lines_color: instance.wireframe_color.map(crate::film::rgba),
                lines_width: instance.wireframe_width,
                points_color: instance.point_color.map(crate::film::rgba),
                points_size: instance.point_size,
                uv: region_uv(instance.region, drawn),
            }
        })
        .collect()
}

/// Put a 3D node's instances on it: the placement the shader reads, and each
/// one's custom data for a material that reads it.
#[cfg(feature = "window")]
pub(crate) fn draw_multimesh_3d(
    node: &mut kiss3d::scene::SceneNode3d,
    multimesh: &crate::MultiMesh,
    global: &GlobalTransform,
) {
    use kiss3d::scene::InstanceData3d;

    if multimesh.drawn().is_empty() {
        return;
    }
    let place = |frame: Frame| -> Vec<InstanceData3d> {
        let placed = multimesh.placed(global);
        let copies = placed.iter().map(|placed| {
            let (deformation, position) = frame.split(placed.at);
            let instance = &placed.instance;
            let colour = |c: Option<[f32; 4]>| c.map(crate::film::color);
            InstanceData3d {
                position,
                deformation,
                // An instance's colour multiplies the node's own.
                color: crate::film::color(placed.color),
                lines_color: colour(instance.wireframe_color),
                lines_width: instance.wireframe_width,
                points_color: colour(instance.point_color),
                points_size: instance.point_size,
            }
        });
        copies.collect()
    };
    let instances = Frame::of(model_of(global), global.rotation).map_or_else(Vec::new, place);
    node.set_instances(&instances);
    if let Some(object) = node.data_mut().object_mut() {
        object.set_user_data(Box::new(custom_of(multimesh)));
    }
}

/// Put a 2D node's instances on its object.
#[cfg(feature = "window")]
pub(crate) fn draw_multimesh_2d(
    object: &mut kiss3d::scene::Object2d,
    multimesh: &crate::MultiMesh,
    global: &GlobalTransform,
    drawn: Option<(u32, u32)>,
) {
    object.set_instances(&instances_2d(multimesh, global, drawn));
    crate::laid_over::set_custom(object, custom_of(multimesh).0);
}

#[cfg(feature = "window")]
fn custom_of(multimesh: &crate::MultiMesh) -> crate::multimesh::InstanceCustom {
    crate::multimesh::InstanceCustom(
        multimesh
            .drawn()
            .iter()
            .map(|instance| instance.custom)
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use glamx::Quat;

    fn pose(position: Vec3, rotation: Quat, scale: Vec3) -> GlobalTransform {
        GlobalTransform {
            position,
            rotation,
            scale,
            skew: 0.0,
        }
    }

    /// What the shader works out for one vertex, spelled the way
    /// `shaders/mesh.wesl` spells it.
    fn shaded(here: &GlobalTransform, deform: Mat3, offset: Vec3, vertex: Vec3) -> Vec3 {
        let scaled = here.scale * vertex;
        let deformed = deform * scaled;
        let model = Mat4::from_rotation_translation(here.rotation, here.position);
        offset + model.transform_point3(deformed)
    }

    /// The split is only right if putting it back together lands the vertex
    /// where the copy's world matrix says it should.
    ///
    /// `copy` is what the copy does to the node's whole frame, so the matrix
    /// handed over is that applied to the node's own.
    fn round_trips(here: GlobalTransform, copy: Mat4) {
        let model = model_of(&here);
        let placed = copy * model;
        let (deform, offset) = Frame::of(model, here.rotation)
            .expect("a node with an inverse")
            .split(placed);
        for vertex in [Vec3::ZERO, Vec3::X, Vec3::new(0.3, -0.7, 1.9)] {
            let want = placed.transform_point3(vertex);
            let got = shaded(&here, deform, offset, vertex);
            assert!(
                (want - got).length() < 1e-4,
                "vertex {vertex:?} landed at {got:?}, not {want:?}"
            );
        }
    }

    #[test]
    fn a_copy_moved_sideways_lands_where_it_was_moved() {
        round_trips(
            pose(Vec3::new(0.0, 1.0, 0.0), Quat::IDENTITY, Vec3::ONE),
            Mat4::from_translation(Vec3::new(2.0, 0.0, 0.0)),
        );
    }

    #[test]
    fn a_copy_turned_about_its_node_lands_turned() {
        round_trips(
            pose(Vec3::new(1.0, 0.0, 0.0), Quat::IDENTITY, Vec3::ONE),
            Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2),
        );
    }

    // The hard case: the node itself is turned and unevenly scaled, so the
    // division by its own frame has to be exact.
    #[test]
    fn a_turned_and_scaled_node_still_lands_its_copies() {
        round_trips(
            pose(
                Vec3::new(-2.0, 0.5, 3.0),
                Quat::from_rotation_z(0.7) * Quat::from_rotation_y(1.3),
                Vec3::new(2.0, 0.5, 1.5),
            ),
            Mat4::from_scale_rotation_translation(
                Vec3::splat(1.4),
                Quat::from_rotation_x(-0.4),
                Vec3::new(4.0, -1.0, 0.25),
            ),
        );
    }

    /// What `object2d.wgsl` works out for one vertex of a node with no
    /// object scale: deformed by the instance, turned and placed by the
    /// model, then offset.
    fn shaded_2d(here: &GlobalTransform, deform: Mat2, offset: Vec2, vertex: Vec2) -> Vec2 {
        let (angle, _, _) = here.rotation.to_euler(glamx::EulerRot::ZYX);
        let turn = Mat2::from_angle(angle);
        let scaled = Vec2::new(here.scale.x, here.scale.y) * vertex;
        offset + turn * (deform * scaled) + Vec2::new(here.position.x, here.position.y)
    }

    #[test]
    fn a_2d_copy_turned_and_moved_lands_where_the_copy_puts_it() {
        let here = pose(
            Vec3::new(1.0, 2.0, 0.0),
            Quat::from_rotation_z(0.6),
            Vec3::new(2.0, 1.5, 1.0),
        );
        let model = model_of(&here);
        let copy = Mat4::from_scale_rotation_translation(
            Vec3::new(1.5, 0.5, 1.0),
            Quat::from_rotation_z(-0.9),
            Vec3::new(3.0, -1.0, 0.0),
        );
        let placed = copy * model;
        let (deform, offset) = Frame2d::of(model, 0.6)
            .expect("a node with an inverse")
            .split(placed);
        for vertex in [Vec2::ZERO, Vec2::X, Vec2::new(0.4, -1.3)] {
            let want = placed.transform_point3(vertex.extend(0.0)).truncate();
            let got = shaded_2d(&here, deform, offset, vertex);
            assert!(
                (want - got).length() < 1e-4,
                "vertex {vertex:?} landed at {got:?}, not {want:?}"
            );
        }
    }

    #[test]
    fn a_node_squashed_flat_has_no_copies_to_place() {
        let here = pose(Vec3::ZERO, Quat::IDENTITY, Vec3::new(1.0, 0.0, 1.0));
        assert!(Frame::of(model_of(&here), here.rotation).is_none());
    }
}
