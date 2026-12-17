//! Where a widget goes in the box it was given: a corner, an edge, the
//! middle, the whole of it, or one axis of it. A root asks about its surface;
//! a child of a `stack` asks about its parent's box. Every other widget is
//! placed by the container it is in.

use egui::{Align2, pos2, vec2};

use crate::vocabulary::words as w;
use crate::widget::arena::Placed;
use crate::widget::layer::BALAUR_WIDGET;
use crate::widget::node::Widget;

/// Where a widget sits on one axis of the box it was given.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum In {
    Start,
    Middle,
    End,
    Stretch,
}

/// What an `anchor` means inside a `stack`, per axis: across, then down.
pub(crate) fn in_box(anchor: &str) -> (In, In) {
    match anchor {
        w::TOP_LEFT => (In::Start, In::Start),
        w::TOP_RIGHT => (In::End, In::Start),
        w::BOTTOM_LEFT => (In::Start, In::End),
        w::BOTTOM_RIGHT => (In::End, In::End),
        w::CENTER => (In::Middle, In::Middle),
        w::CENTER_LEFT => (In::Start, In::Middle),
        w::CENTER_RIGHT => (In::End, In::Middle),
        w::CENTER_TOP => (In::Middle, In::Start),
        w::CENTER_BOTTOM => (In::Middle, In::End),
        w::FILL_TOP => (In::Stretch, In::Start),
        w::FILL_BOTTOM => (In::Stretch, In::End),
        w::FILL_LEFT => (In::Start, In::Stretch),
        w::FILL_RIGHT => (In::End, In::Stretch),
        _ => (In::Stretch, In::Stretch),
    }
}

/// Where a root goes and what box it is handed: `fill` takes the surface
/// less its insets so a container at the root fills the screen, a dialog
/// sits in the middle over the dimmed screen, the rest anchor as before.
pub(crate) fn root_frame(
    widget: &Widget,
    area: egui::Rect,
) -> (egui::Pos2, Align2, egui::Vec2, egui::Order) {
    if widget.anchor == w::FILL {
        let inset = widget.inset.map(|v| v);
        let rect = egui::Rect::from_min_max(
            area.min + vec2(inset[0], inset[1]),
            area.max - vec2(inset[2], inset[3]),
        );
        return (
            rect.min,
            Align2::LEFT_TOP,
            rect.size().max(egui::Vec2::ZERO),
            egui::Order::Middle,
        );
    }
    if let Some((pos, align, size)) = wide(widget, area) {
        return (pos, align, size, egui::Order::Middle);
    }
    if widget.kind == w::DIALOG {
        // A dialog that states a size is placed at it; one that states none
        // hugs what is in it, which is what a message box wants. It is
        // centred unless it anchors itself, as a command palette does.
        let stated = vec2(widget.width.max(0.0), widget.height.max(0.0));
        let (pos, align) = if widget.anchor == w::TOP_LEFT {
            (area.center(), Align2::CENTER_CENTER)
        } else {
            root_placement(widget, area)
        };
        return (pos, align, stated, egui::Order::Foreground);
    }
    let (pos, align) = root_placement(widget, area);
    let order = if widget.on_top {
        egui::Order::Foreground
    } else {
        egui::Order::Middle
    };
    (pos, align, egui::Vec2::ZERO, order)
}

/// Where a root's own `anchor`, `x` and `y` put it inside its surface. Only a
/// root is placed this way; every other widget is placed by its container.
pub(crate) fn root_placement(widget: &Widget, area: egui::Rect) -> (egui::Pos2, Align2) {
    let align = match widget.anchor.as_str() {
        w::TOP_RIGHT => Align2::RIGHT_TOP,
        w::BOTTOM_LEFT => Align2::LEFT_BOTTOM,
        w::BOTTOM_RIGHT => Align2::RIGHT_BOTTOM,
        w::CENTER => Align2::CENTER_CENTER,
        w::CENTER_LEFT => Align2::LEFT_CENTER,
        w::CENTER_RIGHT => Align2::RIGHT_CENTER,
        w::CENTER_TOP => Align2::CENTER_TOP,
        w::CENTER_BOTTOM => Align2::CENTER_BOTTOM,
        _ => Align2::LEFT_TOP,
    };
    // The offset runs inward from whichever edge the anchor names, so the
    // position falls out of the alignment rather than repeating it per anchor.
    let inward = |edge, min: f32, mid: f32, max: f32, offset: f32| match edge {
        egui::Align::Min => min + offset,
        egui::Align::Center => mid + offset,
        egui::Align::Max => max - offset,
    };
    let (centre, ox, oy) = (area.center(), widget.x, widget.y);
    let pos = pos2(
        inward(align.x(), area.min.x, centre.x, area.max.x, ox),
        inward(align.y(), area.min.y, centre.y, area.max.y, oy),
    );
    (pos, align)
}

/// A root that fills one axis of its surface and is placed on the other, as
/// Godot's six wide presets are: `fill_top` spans the width along the top,
/// `fill_left` the height down the left, `fill_across` and `fill_down` the
/// middle. The spanning axis is the surface less `inset`; the other is the
/// widget's stated size, or what it measures when it states none.
fn wide(widget: &Widget, area: egui::Rect) -> Option<(egui::Pos2, Align2, egui::Vec2)> {
    let [left, top, right, bottom] = widget.inset.map(|v| v);
    let (ox, oy) = (widget.x, widget.y);
    let across = (area.width() - left - right).max(0.0);
    let down = (area.height() - top - bottom).max(0.0);
    let (tall, broad) = (widget.height, widget.width);
    let centre = area.center();
    Some(match widget.anchor.as_str() {
        w::FILL_TOP => (
            pos2(area.min.x + left, area.min.y + oy),
            Align2::LEFT_TOP,
            vec2(across, tall),
        ),
        w::FILL_BOTTOM => (
            pos2(area.min.x + left, area.max.y - oy),
            Align2::LEFT_BOTTOM,
            vec2(across, tall),
        ),
        w::FILL_ACROSS => (
            pos2(area.min.x + left, centre.y + oy),
            Align2::LEFT_CENTER,
            vec2(across, tall),
        ),
        w::FILL_LEFT => (
            pos2(area.min.x + ox, area.min.y + top),
            Align2::LEFT_TOP,
            vec2(broad, down),
        ),
        w::FILL_RIGHT => (
            pos2(area.max.x - ox, area.min.y + top),
            Align2::RIGHT_TOP,
            vec2(broad, down),
        ),
        w::FILL_DOWN => (
            pos2(centre.x + ox, area.min.y + top),
            Align2::CENTER_TOP,
            vec2(broad, down),
        ),
        _ => return None,
    })
}

/// The egui area a root draws in: at `pos` by `align`, at its `order`, kept
/// to `clip` where it sits in a viewport.
pub(crate) fn root_area(
    root: &Placed,
    (pos, align, assigned, order): (egui::Pos2, Align2, egui::Vec2, egui::Order),
    (clip, takes): (Option<egui::Rect>, bool),
) -> egui::Area {
    let mut area = egui::Area::new(egui::Id::unique((BALAUR_WIDGET, root.entity)))
        .order(order)
        .pivot(align)
        .fixed_pos(pos)
        .interactable(takes);
    if assigned != egui::Vec2::ZERO {
        // Egui's first frame otherwise guesses a size and pushes the corner
        // in to keep the guess on screen, and the cursor keeps it there.
        area = area.default_size(assigned);
    }
    if let Some(clip) = clip {
        area = area.constrain_to(clip);
    }
    // A widget appears when the scene says so, at the alpha its own theme
    // sets, unless it asks for egui's fade.
    area.fade_in(root.widget.egui.fade_in)
}

/// Whether this is the first pass of the root egui keeps as `id`, which it
/// has never shown. One that is not a dialog is handed the box the layout
/// solved, so its first pass draws it; egui's own first pass only measures,
/// and the rerun that then draws it ran every root's pass again.
pub(crate) fn first_pass(
    ctx: &egui::Context,
    (id, layer, at): (egui::Id, egui::LayerId, (egui::Pos2, Align2)),
    dialog: bool,
    rect: Option<&egui::Rect>,
    interactable: bool,
) -> bool {
    ctx.memory(|m| m.area_rect(id)).is_none()
        && (dialog || !seed_area(ctx, rect, layer, at, interactable))
}

/// Give egui the box the layout solved for a root it has never shown: with a
/// size on record, egui skips the pass that would only measure it. `false`
/// where the layout has no box for the root.
fn seed_area(
    ctx: &egui::Context,
    rect: Option<&egui::Rect>,
    layer: egui::LayerId,
    (pos, pivot): (egui::Pos2, Align2),
    interactable: bool,
) -> bool {
    let Some(rect) = rect else {
        return false;
    };
    ctx.memory_mut(|m| {
        m.areas_mut().set_state(
            layer,
            egui::AreaState {
                pivot_pos: Some(pos),
                pivot,
                size: Some(rect.size()),
                interactable,
                last_became_visible_at: None,
            },
        );
    });
    true
}
