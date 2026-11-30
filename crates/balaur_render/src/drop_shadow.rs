//! The `drop_shadow2d` component: a blurred copy of what a node and its 2D
//! subtree draw, in one flat colour, laid under them, as CSS's
//! `filter: drop-shadow(x y blur colour)` lays one under an element.
//!
//! What is copied is the subtree's picture as one shape, its alpha alone, so a
//! rig of many parts glows round its outline rather than round each part.
//! The kiss3d backend (`shadow_pass`) draws it; this side is what it reads.

use balaur_core::components::derived::Component;
use balaur_core::hecs::{Entity, World};
use balaur_plugin::Registry;

use crate::vocabulary::words;

/// A blurred copy of the picture the node and its 2D subtree draw, in one colour, laid under them as CSS's `filter: drop-shadow(x y blur color)` lays one: `offset = [0, 0]` with a light `color` is a glow. A shadow under a shadow takes the inner one in, as CSS's chained filters do.
// The picture is copied in the screen's pixels of whichever camera draws it,
// so it is as sharp in a `view` as in the window.
#[derive(Component)]
#[component(name = "drop_shadow2d", tags = [words::ORTHOGRAPHIC, "render"])]
pub struct DropShadow2d {
    /// The shadow's colour, laid where the picture's alpha is: as channel floats or #rrggbb / #rrggbbaa; transparent lays nothing
    #[property(color, default = [0.0, 0.0, 0.0, 1.0])]
    pub color: [f32; 4],
    /// How soft its edge is, in world units: CSS's blur radius, twice the Gaussian's standard deviation; 0 is a sharp copy
    #[property(default = 0.0, min = 0.0)]
    pub blur: f32,
    /// How far it falls from the picture, [x, y] in world units, y up
    #[property(default = [0.0, 0.0])]
    pub offset: [f32; 2],
}

impl DropShadow2d {
    /// Whether it lays anything at all: a transparent colour does not.
    #[must_use]
    pub fn lays(&self) -> bool {
        self.color[3] > 0.0
    }
}

pub(crate) fn register_drop_shadow_component(reg: &mut Registry<'_>) {
    reg.add_component::<DropShadow2d>();
}

/// Every node carrying a `drop_shadow2d`, in entity order.
#[must_use]
pub fn shadow_roots(world: &World) -> Vec<Entity> {
    let mut roots: Vec<Entity> = world
        .query::<(Entity, &DropShadow2d)>()
        .iter()
        .map(|(entity, _)| entity)
        .collect();
    roots.sort_unstable();
    roots
}

/// Whether `entity` or a node above it carries a `drop_shadow2d`: what it
/// draws is part of that shadow's picture.
#[must_use]
pub fn under_a_shadow(world: &World, entity: Entity) -> bool {
    let mut current = entity;
    loop {
        if world.get::<&DropShadow2d>(current).is_ok() {
            return true;
        }
        match world
            .get::<&balaur_core::scene::Parent>(current)
            .ok()
            .map(|p| p.0)
        {
            Some(parent) => current = parent,
            None => return false,
        }
    }
}
