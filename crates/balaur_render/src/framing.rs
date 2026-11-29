//! Aiming the current 3D camera at everything a scene draws: what a picture
//! of a model or a material wants, where nobody placed a camera for it.

use balaur_core::Engine;
use balaur_core::hecs::Entity;
use balaur_core::scene::{GlobalTransform, Parent, Transform};
use glamx::{Mat3, Quat, Vec3};

use crate::{Camera3d, Renderable3d};

/// Where the camera looks from: above and to the right, as a product shot is.
const FROM: Vec3 = Vec3::new(1.0, 0.8, 1.0);

/// Room round the drawn box, as a share of its radius.
const MARGIN: f32 = 1.15;

/// The box every renderable fills in world space, as its lowest and highest
/// corner; `None` when nothing draws yet.
#[must_use]
pub fn drawn_box(eng: &Engine) -> Option<(Vec3, Vec3)> {
    let mut boxes: Vec<(GlobalTransform, Vec3, Vec3)> = Vec::new();
    let mut unmeasured: Vec<(GlobalTransform, String)> = Vec::new();
    {
        let world = eng.world();
        for (renderable, at) in &mut world.query::<(&Renderable3d, &GlobalTransform)>() {
            if let Some((centre, half)) = crate::pick::local_box(renderable) {
                boxes.push((*at, centre, half));
            } else if let Some(name) = renderable.mesh.as_deref().filter(|name| !name.is_empty()) {
                unmeasured.push((*at, name.to_string()));
            }
        }
    }
    // A mesh whose `source` is a model file has no box of its own: its
    // vertices, read through the cache picking uses, give one.
    for (at, name) in unmeasured {
        let Ok(data) = balaur_geometry::mesh::resolved(eng, &name) else {
            continue;
        };
        let mut points = data.positions.iter().map(|p| Vec3::from_array(*p));
        let Some(first) = points.next() else { continue };
        let (low, high) = points.fold((first, first), |(low, high), p| (low.min(p), high.max(p)));
        boxes.push((at, (low + high) * 0.5, (high - low) * 0.5));
    }
    let mut found: Option<(Vec3, Vec3)> = None;
    for (at, centre, half) in boxes {
        for corner in 0..8 {
            let sign = Vec3::new(
                if corner & 1 == 0 { -1.0 } else { 1.0 },
                if corner & 2 == 0 { -1.0 } else { 1.0 },
                if corner & 4 == 0 { -1.0 } else { 1.0 },
            );
            let point = at.position + at.rotation * ((centre + half * sign) * at.scale);
            found = Some(found.map_or((point, point), |(low, high)| {
                (low.min(point), high.max(point))
            }));
        }
    }
    found
}

/// Aim the current 3D camera so the box everything draws fills its frame,
/// seen from [`FROM`]. False, moving nothing, when there is no such camera,
/// its node has no `transform` to write, or nothing draws.
pub fn frame_scene(eng: &Engine) -> bool {
    let Some((low, high)) = drawn_box(eng) else {
        return false;
    };
    let world = eng.world();
    let Some((camera, fov)) = world
        .query::<(Entity, &Camera3d)>()
        .iter()
        .find(|(_, cam)| cam.current)
        .map(|(entity, cam)| (entity, cam.fov_degrees))
    else {
        return false;
    };
    let centre = (low + high) * 0.5;
    let radius = ((high - low) * 0.5).length().max(1e-3);
    let distance = radius * MARGIN / libm::sinf(fov.to_radians() * 0.5);
    let back = FROM.normalize();
    let eye = centre + back * distance;
    let side = Vec3::Y.cross(back).normalize();
    let rotation = Quat::from_mat3(&Mat3::from_cols(side, back.cross(side), back));
    // The node's own pose is under its parent's, so the world pose goes back
    // through the parent first.
    let parent = world
        .get::<&Parent>(camera)
        .ok()
        .and_then(|parent| world.get::<&GlobalTransform>(parent.0).ok().map(|at| *at));
    let (position, rotation) = parent.map_or((eye, rotation), |at| {
        let inverse = at.rotation.inverse();
        (inverse * (eye - at.position) / at.scale, inverse * rotation)
    });
    let Ok(mut transform) = world.get::<&mut Transform>(camera) else {
        return false;
    };
    transform.position = position;
    transform.rotation = rotation;
    drop(transform);
    balaur_core::transform::written(eng, camera);
    true
}
