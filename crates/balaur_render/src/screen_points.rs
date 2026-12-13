//! Points between the window and the world: a window pixel turned into a
//! ray or a 2D world point, and a world point onto the window, through the
//! cameras the backend drew with this frame.

use balaur_core::Engine;
use balaur_script::{Effect, Module, Value};
use glamx::{Mat4, Vec2, Vec3, Vec4};

use crate::draw_2d::vec2_of;
use crate::vocabulary::keys;
use crate::{ViewportSnapshot2d, ViewportSnapshot3d};

const SCREEN_RAY: &str = "screen_ray";
const WORLD_TO_SCREEN: &str = "world_to_screen";
const SCREEN_TO_WORLD_2D: &str = "screen_to_world_2d";
const WORLD_TO_SCREEN_2D: &str = "world_to_screen_2d";
pub(crate) const DIRECTION: &str = "direction";

pub(crate) fn install_screen_points_api(m: &mut Module<Engine>) {
    m.describe(&[
        (SCREEN_RAY, &[], "(at: Vec2) -> Ray", "The ray through a window pixel, `input::mouse_position()`'s units, in world units: where it starts on the near plane and which way it goes. All zeros with no window."),
        (WORLD_TO_SCREEN, &[], "(point: Vec3) -> Vec2?", "Where a world point lands on the window, in `input::mouse_position()`'s units; nil behind the camera or with no window."),
        (SCREEN_TO_WORLD_2D, &[], "(at: Vec2) -> Vec2", "The 2D world point a window pixel, `input::mouse_position()`'s units, shows; the camera's centre with no window."),
        (WORLD_TO_SCREEN_2D, &[], "(point: Vec2) -> Vec2", "Where a 2D world point lands on the window, in `input::mouse_position()`'s units; zeros with no window."),
    ]);
    m.function(SCREEN_RAY, |eng: &Engine, at: Value| {
        let at = Vec2::from_array(vec2_of("a window pixel", &at)?);
        let cam = eng.resource::<ViewportSnapshot3d>();
        let (origin, direction) = ray(&cam.borrow(), at).unwrap_or((Vec3::ZERO, Vec3::ZERO));
        Ok(Value::Map(vec![
            (keys::ORIGIN.to_string(), Value::Vec3(origin.to_array())),
            (DIRECTION.to_string(), Value::Vec3(direction.to_array())),
        ]))
    })
    .effect(Effect::Reads);
    m.function(WORLD_TO_SCREEN, |eng: &Engine, point: Value| {
        let Value::Vec3(point) = point else {
            anyhow::bail!("a world point is a Vec3, not a {}", point.type_name());
        };
        let cam = eng.resource::<ViewportSnapshot3d>();
        let landed = onto_window(&cam.borrow(), Vec3::from_array(point));
        Ok(landed.map_or(Value::Nil, |at| Value::Vec2(at.to_array())))
    })
    .effect(Effect::Reads);
    m.function(SCREEN_TO_WORLD_2D, |eng: &Engine, at: Value| {
        let at = Vec2::from_array(vec2_of("a window pixel", &at)?);
        let vp = eng.resource::<ViewportSnapshot2d>();
        let vp = vp.borrow();
        let world = world_2d(&vp, at).unwrap_or(Vec2::from_array(vp.center));
        Ok(Value::Vec2(world.to_array()))
    })
    .effect(Effect::Reads);
    m.function(WORLD_TO_SCREEN_2D, |eng: &Engine, point: Value| {
        let point = Vec2::from_array(vec2_of("a world point", &point)?);
        let vp = eng.resource::<ViewportSnapshot2d>();
        let vp = vp.borrow();
        let off = (point - Vec2::from_array(vp.center)) * vp.zoom;
        let at = (half(&vp) + Vec2::new(off.x, -off.y)) * vp.scale_factor;
        Ok(Value::Vec2(at.to_array()))
    })
    .effect(Effect::Reads);
}

/// The ray through the pointer; `None` with no window.
pub(crate) fn pointer_ray(eng: &Engine) -> Option<(Vec3, Vec3)> {
    let at = pointer(eng)?;
    ray(&eng.resource::<ViewportSnapshot3d>().borrow(), at)
}

/// The 2D world point under the pointer; `None` with no window.
pub(crate) fn pointer_world_2d(eng: &Engine) -> Option<Vec2> {
    let at = pointer(eng)?;
    world_2d(&eng.resource::<ViewportSnapshot2d>().borrow(), at)
}

fn pointer(eng: &Engine) -> Option<Vec2> {
    let input = eng.try_resource::<balaur_input::InputSnapshot>()?;
    let (x, y) = input.borrow().mouse_pos();
    Some(Vec2::new(x, y))
}

fn world_2d(vp: &ViewportSnapshot2d, at: Vec2) -> Option<Vec2> {
    if vp.zoom <= 0.0 || vp.scale_factor <= 0.0 {
        return None;
    }
    let from_middle = at / vp.scale_factor - half(vp);
    Some(Vec2::from_array(vp.center) + Vec2::new(from_middle.x, -from_middle.y) / vp.zoom)
}

#[allow(clippy::cast_precision_loss, reason = "a window's size in points")]
fn half(vp: &ViewportSnapshot2d) -> Vec2 {
    Vec2::new(vp.width as f32, vp.height as f32) / 2.0
}

#[allow(clippy::cast_precision_loss, reason = "a window's size in points")]
fn size_of(cam: &ViewportSnapshot3d) -> Vec2 {
    Vec2::new(cam.width as f32, cam.height as f32)
}

/// kiss3d's own unprojection, from the near plane to the far one.
fn ray(cam: &ViewportSnapshot3d, at: Vec2) -> Option<(Vec3, Vec3)> {
    let view_proj = Mat4::from_cols_array(&cam.view_proj);
    let size = size_of(cam);
    if view_proj.determinant() == 0.0 || size.min_element() <= 0.0 || cam.scale_factor <= 0.0 {
        return None;
    }
    let points = at / cam.scale_factor;
    let ndc = Vec2::new(2.0 * points.x / size.x - 1.0, 1.0 - 2.0 * points.y / size.y);
    let inverse = view_proj.inverse();
    let near = inverse * Vec4::new(ndc.x, ndc.y, -1.0, 1.0);
    let far = inverse * Vec4::new(ndc.x, ndc.y, 1.0, 1.0);
    let begin = near.truncate() / near.w;
    let end = far.truncate() / far.w;
    Some((begin, (end - begin).try_normalize()?))
}

fn onto_window(cam: &ViewportSnapshot3d, point: Vec3) -> Option<Vec2> {
    let clip = Mat4::from_cols_array(&cam.view_proj) * point.extend(1.0);
    if clip.w <= 0.0 {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    let size = size_of(cam);
    let points = Vec2::new(
        f32::midpoint(ndc.x, 1.0) * size.x,
        f32::midpoint(1.0, -ndc.y) * size.y,
    );
    Some(points * cam.scale_factor)
}
