//! What Balaur's own 2D materials read off an object beyond kiss3d's data:
//! each instance's custom floats and the colour laid over the node.
//!
//! kiss3d's own 2D shader can only multiply a colour in, so a node with an
//! overlay draws through [`crate::shader_material`]'s overlay material, a
//! polygon through its skinning material, and each reads it here.

use kiss3d::scene::{Blend2d, Object2d, ObjectData2d};

/// An object's user data in two dimensions.
#[derive(Clone, Default)]
pub(crate) struct Extras2d {
    /// One `[f32; 4]` per instance, for a material that reads them.
    pub(crate) custom: Vec<[f32; 4]>,
    /// The overlay as authored, `[r, g, b, a]`; a zero alpha lays nothing.
    pub(crate) overlay: [f32; 4],
}

impl Extras2d {
    /// What `data` carries, or nothing for an object never given any.
    pub(crate) fn of(data: &ObjectData2d) -> Option<&Self> {
        data.user_data().downcast_ref::<Self>()
    }
}

fn update(object: &mut Object2d, write: impl FnOnce(&mut Extras2d)) {
    let mut extras = Extras2d::of(object.data()).cloned().unwrap_or_default();
    write(&mut extras);
    object.set_user_data(Box::new(extras));
}

/// A multimesh's custom floats onto its object, the overlay kept.
pub(crate) fn set_custom(object: &mut Object2d, custom: Vec<[f32; 4]>) {
    update(object, |extras| extras.custom = custom);
}

/// The node's overlay onto its object, written only when it moved.
pub(crate) fn set_overlay(object: &mut Object2d, overlay: [f32; 4]) {
    let held = Extras2d::of(object.data()).map_or([0.0; 4], |e| e.overlay);
    if held.map(f32::to_bits) != overlay.map(f32::to_bits) {
        update(object, |extras| extras.overlay = overlay);
    }
}

/// Whether a node lays a colour over what it draws.
pub(crate) fn lays(overlay: glamx::Vec4) -> bool {
    overlay.w > 0.0
}

/// The overlay as a shader's uniform reads it: the colour in linear light
/// with its alpha, then `x` one where the object blends premultiplied, whose
/// colour the overlay's is scaled by the pixel's alpha to match.
pub(crate) fn uniform(data: &ObjectData2d) -> [[f32; 4]; 2] {
    let overlay = Extras2d::of(data).map_or([0.0; 4], |e| e.overlay);
    let premultiplied = f32::from(u8::from(data.blend() == Blend2d::PremultipliedAlpha));
    [crate::film::rgba(overlay), [premultiplied, 0.0, 0.0, 0.0]]
}
