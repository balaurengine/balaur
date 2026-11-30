//! What a widget asks for before its container grows or shrinks it, read by
//! a script at any time: what the last layout found, or a measure on the spot
//! of a widget the layout has not seen as it stands.

use balaur_core::Engine;
use balaur_core::hecs::Entity;

use crate::widget::arrange::{natural_of, record_natural};

/// The size `entity` asks for, in design pixels. `None` before the first
/// pass that draws, which binds the fonts text is measured in, unless the
/// widget or its role states both sides.
pub(crate) fn natural_size(eng: &Engine, entity: Entity) -> Option<egui::Vec2> {
    let held = natural_of(entity);
    if held.is_some() && !written_under(eng, entity) {
        return held;
    }
    measured(eng, entity).or(held)
}

/// Whether a widget at or under `entity` was written since the last pass.
fn written_under(eng: &Engine, entity: Entity) -> bool {
    crate::widget::arena::DIRTY.with(|dirty| {
        let dirty = dirty.borrow();
        if dirty.is_empty() {
            return false;
        }
        let world = eng.world();
        let mut stack = vec![entity];
        while let Some(at) = stack.pop() {
            if dirty.contains(&at.to_bits().get()) {
                return true;
            }
            if let Ok(children) = world.get::<&balaur_core::scene::Children>(at) {
                stack.extend(children.0.iter().copied());
            }
        }
        false
    })
}

/// `entity` measured now, against the widgets above it, and kept as what it
/// asked for until the next layout says again. Before a pass has bound the
/// fonts only a size the widget or its role states in full is known.
fn measured(eng: &Engine, entity: Entity) -> Option<egui::Vec2> {
    let (arena, index) = crate::widget::arena::under(eng, entity)?;
    let root = crate::widget::theme_files::theme_root(eng);
    let theme = crate::widget::arena::theme_at(eng, &arena, index, &root);
    let Some(ctx) = crate::bridge::last_ctx() else {
        let look = crate::widget::arena::look_of(&arena, index, &theme);
        let widget = &arena[index].widget;
        let stated = crate::widget::arrange::size_of(widget, &look.style);
        let bounds = crate::widget::arrange::bounds_of(widget, &look.style);
        return (stated.x > 0.0 && stated.y > 0.0)
            .then(|| crate::widget::arrange::held_within(stated, bounds));
    };
    let padding = ctx.global_style().spacing.button_padding * 2.0;
    let brush = crate::widget::paint::Brush::unseen(&ctx);
    let size = crate::widget::measure::Measure::with(eng, &arena, brush, padding).of(index, &theme);
    record_natural(entity, size);
    Some(size)
}
