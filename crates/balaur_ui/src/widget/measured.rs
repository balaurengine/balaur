//! What each child of a `stack` measured, kept from pass to pass.
//!
//! A stack places a child by the size it asks for, and asking walks the
//! child's whole subtree. The answer holds until a widget it reads is
//! written (the child, one under it, one above it) or the epoch moves: the
//! theme, the text, the scale or the fonts. A rebuilt arena drops it all.

use std::cell::{Cell, RefCell};
use std::hash::{Hash as _, Hasher as _};
use std::rc::Rc;

use balaur_core::Engine;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::widget::arena::Placed;
use crate::widget::layer::Painting;
use crate::widget::measure::Measure;
use crate::widget::theme::WidgetTheme;

thread_local! {
    static KEPT: RefCell<Kept> = RefCell::new(Kept::default());
    static MEASURED: Cell<u64> = const { Cell::new(0) };
}

#[derive(Default)]
struct Kept {
    epoch: u64,
    /// The egui pass [`begin_pass`] last ran in: a stack drawn in another
    /// has had no write checked against what is kept, so keeps nothing.
    pass: Option<u64>,
    /// By the child's arena index, which holds still until the arena is rebuilt.
    sizes: FxHashMap<usize, Size>,
}

struct Size {
    entity: u64,
    /// The theme the measure resolved from, held so no other can take its address.
    base: Rc<WidgetTheme>,
    padding: egui::Vec2,
    size: egui::Vec2,
}

/// Everything a measure reads besides the widgets, hashed: the assets (theme
/// files, text styles, pictures), the shaper's faces and atlas, the families
/// egui took, the script pictures freed, the scale, the theme in force and the spacing it wore.
fn epoch(eng: &Engine, ctx: &egui::Context) -> u64 {
    let mut hasher = rustc_hash::FxHasher::default();
    balaur_core::assets::generation(eng).hash(&mut hasher);
    balaur_text::state(eng)
        .map(|state| state.borrow().generation())
        .hash(&mut hasher);
    crate::theme::families_taken().hash(&mut hasher);
    eng.try_resource::<crate::pictures::Pictures>()
        .map(|pictures| pictures.borrow().freed)
        .hash(&mut hasher);
    ctx.pixels_per_point().to_bits().hash(&mut hasher);
    crate::theme::for_widgets(eng).hash(&mut hasher);
    if let Some(config) = eng.try_resource::<crate::UiConfig>() {
        config.borrow().worn_theme.hash(&mut hasher);
    }
    let style = ctx.global_style();
    let spacing = &style.spacing;
    for pair in [
        spacing.item_spacing,
        spacing.button_padding,
        spacing.interact_size,
    ] {
        [pair.x, pair.y].map(f32::to_bits).hash(&mut hasher);
    }
    [
        spacing.icon_width,
        spacing.icon_width_inner,
        spacing.icon_spacing,
        spacing.combo_width,
        spacing.slider_width,
        spacing.text_edit_width,
    ]
    .map(f32::to_bits)
    .hash(&mut hasher);
    for (name, font) in &style.text_styles {
        name.hash(&mut hasher);
        font.hash(&mut hasher);
    }
    hasher.finish()
}

/// Let go of every size this pass's writes reach. `touched` are the slots
/// re-read: a slot is in it whether its layout or its showing moved.
pub(crate) fn begin_pass(
    eng: &Engine,
    ctx: &egui::Context,
    (arena, fresh): (&[Placed], bool),
    touched: &[usize],
) {
    let epoch = epoch(eng, ctx);
    KEPT.with(|kept| {
        let mut kept = kept.borrow_mut();
        kept.pass = Some(ctx.cumulative_pass_nr());
        if fresh || kept.epoch != epoch {
            kept.epoch = epoch;
            kept.sizes.clear();
            return;
        }
        if touched.is_empty() || kept.sizes.is_empty() {
            return;
        }
        let written: FxHashSet<usize> = touched.iter().copied().collect();
        // Each written slot and every slot above it: a child holding one.
        let mut holding: FxHashSet<usize> = FxHashSet::default();
        for &slot in touched {
            let mut up = Some(slot);
            while let Some(at) = up.filter(|at| *at < arena.len()) {
                if !holding.insert(at) {
                    break;
                }
                up = arena[at].parent;
            }
        }
        kept.sizes.retain(|&child, _| {
            child < arena.len()
                && !holding.contains(&child)
                && !written_above(arena, child, &written)
        });
    });
}

/// Whether a slot above `child` was written: its theme or class words reach
/// the child's measure.
fn written_above(arena: &[Placed], child: usize, written: &FxHashSet<usize>) -> bool {
    let mut up = arena[child].parent;
    while let Some(at) = up {
        if written.contains(&at) {
            return true;
        }
        up = arena[at].parent;
    }
    false
}

/// What the stack's `child` measures under the theme in force at `at`.
pub(crate) fn of(at: &Painting<'_>, ui: &egui::Ui, child: usize) -> egui::Vec2 {
    let entity = at.arena[child].entity.to_bits().get();
    let padding = ui.spacing().button_padding;
    let pass = ui.ctx().cumulative_pass_nr();
    let kept = KEPT.with(|kept| {
        let kept = kept.borrow();
        if kept.pass != Some(pass) {
            return None;
        }
        kept.sizes
            .get(&child)
            .filter(|held| {
                held.entity == entity
                    && held.padding == padding
                    && Rc::ptr_eq(&held.base, &at.theme)
            })
            .map(|held| held.size)
    });
    if let Some(size) = kept {
        return size;
    }
    let size = Measure::new(at.eng, at.arena, ui).of(child, &at.theme);
    MEASURED.with(|count| count.set(count.get() + 1));
    KEPT.with(|kept| {
        let mut kept = kept.borrow_mut();
        if kept.pass == Some(pass) {
            kept.sizes.insert(
                child,
                Size {
                    entity,
                    base: Rc::clone(&at.theme),
                    padding,
                    size,
                },
            );
        }
    });
    size
}

/// How many times a stack's child was measured on this thread, rather than
/// its last answer taken.
pub(crate) fn measured() -> u64 {
    MEASURED.with(Cell::get)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn freeing_a_script_picture_moves_what_a_kept_size_holds_to() {
        let eng = Engine::default();
        eng.insert_resource(crate::pictures::Pictures::default());
        let ctx = egui::Context::default();
        let before = epoch(&eng, &ctx);
        assert_eq!(
            epoch(&eng, &ctx),
            before,
            "nothing moved, yet the epoch did"
        );
        eng.resource::<crate::pictures::Pictures>()
            .borrow_mut()
            .freed += 1;
        assert_ne!(
            epoch(&eng, &ctx),
            before,
            "a freed picture left kept sizes standing"
        );
    }
}
