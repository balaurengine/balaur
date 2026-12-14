//! The `window` kind: a panel with a title bar, moved by dragging the bar and
//! shut by its cross. What Godot's `Window` is when the project embeds its
//! subwindows, which it does unless told otherwise. Drawn by Balaur rather
//! than by `egui::Window`.

use std::cell::RefCell;

use balaur_core::hecs::Entity;
use egui::{Color32, Sense, Stroke, pos2, vec2};
use rustc_hash::FxHashMap;

use crate::vocabulary::words as vocab;
use crate::widget::arrange::{Axis, hold_to, lay_out, padding_of, solved_of};
use crate::widget::layer::{Edit, Painting};
use crate::widget::measure::Measure;
use crate::widget::node::Widget;
use crate::widget::paint::Brush;

/// The cross on the title bar.
const CLOSE: &str = "×";
/// The arrow a `collapsible` window folds by, open and folded.
const UNFOLDED: &str = "▾";
const FOLDED_MARK: &str = "▸";
/// How big a square the resize grip takes in the bottom-right corner.
const GRIP: f32 = 12.0;

thread_local! {
    /// Which windows are folded to their bar, by entity: the window's own
    /// state, as egui keeps a collapsing header's, which no property says.
    static FOLDED: RefCell<FxHashMap<u64, bool>> = RefCell::new(FxHashMap::default());
}

/// Whether a window shows only its title bar. A `collapsible` window starts
/// as `default_open` says and keeps what its arrow last made it.
pub(crate) fn folded(entity: Entity, widget: &Widget) -> bool {
    if !widget.egui.collapsible || !widget.header {
        return false;
    }
    FOLDED.with(|held| {
        *held
            .borrow_mut()
            .entry(entity.to_bits().get())
            .or_insert(!widget.egui.default_open)
    })
}

/// Let go of the fold of each window freed.
pub(crate) fn forget_freed(world: &balaur_core::hecs::World) {
    FOLDED.with(|held| {
        held.borrow_mut()
            .retain(|bits, _| Entity::from_bits(*bits).is_some_and(|node| world.contains(node)));
    });
}

fn set_folded(entity: Entity, now: bool) {
    FOLDED.with(|held| {
        held.borrow_mut().insert(entity.to_bits().get(), now);
    });
    // The layout keeps a folded window's children out of its tree.
    crate::widget::arena::widget_changed(entity);
}

pub(crate) fn window(
    ui: &mut egui::Ui,
    at: &mut Painting<'_>,
    index: usize,
    caption: &str,
    font: &egui::FontId,
    color: Color32,
) {
    let nodes = at.arena;
    let placed = &nodes[index];
    let entity = placed.entity;
    let widget = &placed.widget;
    if !widget.open {
        return;
    }
    at.shown.push(entity);
    let style = at.style(index);
    let pad = padding_of(widget, &style);
    let folded_now = folded(entity, widget);
    let mut box_size = solved_of(widget, &at.style(index), at.assigned);
    if folded_now {
        box_size.y = 0.0;
    }
    let plate = Brush::of(ui).slot();
    let min = (box_size - pad.taken()).max(egui::Vec2::ZERO);
    // Top down whatever the parent runs, as a panel's is.
    let mut inner = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(pad.inside(ui.max_rect()))
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    hold_to(&mut inner, min);
    let bar = {
        let measure = Measure::new(at.eng, at.arena, ui);
        measure.title_bar(index, &at.theme)
    };
    if widget.header {
        let rect = egui::Rect::from_min_size(
            inner.max_rect().min,
            vec2(inner.max_rect().width().max(bar.x), bar.y),
        );
        title_bar(&mut inner, at, index, (caption, font, color), rect);
        inner.advance_cursor_after_rect(rect);
    }
    if !folded_now {
        let held = std::mem::replace(&mut at.bounds, min);
        lay_out(&mut inner, at, index, Axis::Column);
        at.bounds = held;
    }
    let background = pad.around(inner.min_rect());
    Brush::of(ui).set(
        plate,
        crate::widget::frame::frame_shape(
            background,
            style.corners(background, 8.0),
            style.fill.unwrap_or(Color32::from_black_alpha(160)),
            &style,
        ),
    );
    if widget.egui.resizable && !folded_now {
        let bounds = crate::widget::arrange::bounds_of(widget, &style);
        grip(ui, at, entity, bounds, background, color);
    }
    ui.advance_cursor_after_rect(background);
}

/// The bar: the arrow a collapsible window folds by, the title a drag moves
/// it by, and the cross that shuts it.
fn title_bar(
    ui: &mut egui::Ui,
    at: &mut Painting<'_>,
    index: usize,
    (caption, font, color): (&str, &egui::FontId, Color32),
    rect: egui::Rect,
) {
    let nodes = at.arena;
    let (entity, widget) = (nodes[index].entity, &nodes[index].widget);
    let line = rect.height();
    let mut left = rect.min.x;
    let mut right = rect.max.x;
    if widget.egui.collapsible {
        let arrow = egui::Rect::from_min_size(rect.min, vec2(line, line));
        let shut = folded(entity, widget);
        let mark = if shut { FOLDED_MARK } else { UNFOLDED };
        Brush::of(ui).text(
            arrow.center(),
            egui::Align2::CENTER_CENTER,
            mark,
            font.clone(),
            color,
        );
        if ui
            .interact(
                arrow,
                ui.scope_id().with((vocab::FOLD, entity)),
                Sense::click(),
            )
            .clicked()
        {
            set_folded(entity, !shut);
        }
        left = arrow.max.x;
    }
    if widget.egui.closable {
        let cross = egui::Rect::from_min_max(pos2(rect.max.x - line, rect.min.y), rect.max);
        Brush::of(ui).text(
            cross.center(),
            egui::Align2::CENTER_CENTER,
            CLOSE,
            font.clone(),
            color,
        );
        if ui
            .interact(cross, ui.scope_id().with(("close", entity)), Sense::click())
            .clicked()
        {
            at.edits.push((entity, Edit::CloseRequested));
            if widget.hide_on_close {
                at.edits.push((entity, Edit::Open(false)));
            }
        }
        right = cross.min.x;
    }
    let slant = at.slant(index);
    let words = crate::widget::theme::galley(&Brush::of(ui), caption, font, slant);
    let y = rect.center().y - words.size().y / 2.0;
    Brush::of(ui).galley(pos2(left, y), words, color);
    let handle = egui::Rect::from_min_max(pos2(left, rect.min.y), pos2(right, rect.max.y));
    if widget.egui.movable {
        let title = ui.interact(handle, ui.scope_id().with(("title", entity)), Sense::drag());
        if title.dragged() {
            let moved = constrained(at, widget, ui.max_rect(), title.drag_delta());
            at.edits.push((entity, Edit::Moved([moved.x, moved.y])));
        }
    }
}

/// A drag of `rect` by `delta`, held inside the surface where the widget asks
/// to be `constrain`ed.
pub(crate) fn constrained(
    at: &Painting<'_>,
    widget: &Widget,
    rect: egui::Rect,
    delta: egui::Vec2,
) -> egui::Vec2 {
    if !widget.egui.constrain {
        return delta;
    }
    let room = at.surface;
    let axis = |delta: f32, low: f32, high: f32| {
        // Already past an edge: let it come back, never further out.
        delta.max(low.min(0.0)).min(high.max(0.0))
    };
    vec2(
        axis(delta.x, room.min.x - rect.min.x, room.max.x - rect.max.x),
        axis(delta.y, room.min.y - rect.min.y, room.max.y - rect.max.y),
    )
}

/// The corner a drag resizes a `resizable` window by, writing its `width` and
/// `height` inside its minimums and maximums.
fn grip(
    ui: &mut egui::Ui,
    at: &mut Painting<'_>,
    entity: Entity,
    (least, most): (egui::Vec2, egui::Vec2),
    background: egui::Rect,
    color: Color32,
) {
    let corner = egui::Rect::from_min_max(background.max - vec2(GRIP, GRIP), background.max);
    let ink = color.gamma_multiply(0.5);
    for step in 1..=3 {
        let inset = GRIP * step as f32 / 4.0;
        Brush::of(ui).segment(
            [
                pos2(corner.max.x - inset, corner.max.y - 2.0),
                pos2(corner.max.x - 2.0, corner.max.y - inset),
            ],
            Stroke::new(1.0, ink),
        );
    }
    let held = ui.interact(corner, ui.scope_id().with(("grip", entity)), Sense::drag());
    if held.hovered() || held.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeNwSe);
    }
    if !held.dragged() {
        return;
    }
    let moved = held.drag_delta();
    let bound = |now: f32, low: f32, high: f32| {
        let now = now.max(low.max(1.0));
        if high > 0.0 { now.min(high) } else { now }
    };
    if moved.x != 0.0 {
        let now = bound(background.width() + moved.x, least.x, most.x);
        at.edits.push((entity, Edit::Width(now)));
    }
    if moved.y != 0.0 {
        let now = bound(background.height() + moved.y, least.y, most.y);
        at.edits.push((entity, Edit::Height(now)));
    }
}

/// Which way `x` and `y` run for an anchor, so a drag moves the window the
/// way the pointer went: an offset from a right or bottom edge runs inward.
pub(crate) fn drag_signs(anchor: &str) -> (f32, f32) {
    use crate::vocabulary::words as w;
    let x = if matches!(
        anchor,
        w::TOP_RIGHT | w::BOTTOM_RIGHT | w::CENTER_RIGHT | w::FILL_RIGHT
    ) {
        -1.0
    } else {
        1.0
    };
    let y = if matches!(
        anchor,
        w::BOTTOM_LEFT | w::BOTTOM_RIGHT | w::CENTER_BOTTOM | w::FILL_BOTTOM
    ) {
        -1.0
    } else {
        1.0
    };
    (x, y)
}

/// What a dialog at `root` dims the screen with: its own `backdrop_color`
/// (clear is no dim), else the `backdrop` of the theme it wears (a root may
/// state its own), else black at 55 %.
pub(crate) fn dim(eng: &balaur_core::Engine, painting: &Painting<'_>, root: usize) -> Color32 {
    let placed = painting.arena;
    let theme = crate::widget::arena::theme_at(eng, placed, root, &painting.theme);
    dim_of(
        &placed[root].widget,
        &crate::widget::arena::look_of(placed, root, &theme).style,
    )
}

/// A dialog's dim from its own `backdrop_color`, else its style's: a
/// negative alpha, the default, is a colour the scene never stated.
pub(crate) fn dim_of(widget: &Widget, style: &crate::widget::theme::Style) -> Color32 {
    if widget.egui.backdrop_color[3] >= 0.0 {
        return crate::widget::node::rgba_color(widget.egui.backdrop_color);
    }
    style.backdrop.unwrap_or(DIM)
}

/// The dim no theme names.
pub(crate) const DIM: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 140);

thread_local! {
    /// The topmost dismissable dialog in a viewport this pass that Escape
    /// may shut: the last drawn, which sits above the others.
    static ESCAPABLE: std::cell::Cell<Option<Entity>> = const { std::cell::Cell::new(None) };
}

/// A dialog in a viewport: a dim over the viewport alone, which keeps the
/// pointer from what it covers and shuts a `dismissable` dialog when clicked,
/// and the dialog directly above it, on `layer`. egui's own modal would dim
/// and hold the whole window, the editor's shell around a played game
/// included. Escape is [`escape_confined`]'s, once every root has drawn.
pub(crate) fn dialog_in(
    ctx: &egui::Context,
    painting: &mut Painting<'_>,
    (root, screen, layer): (usize, egui::Rect, egui::LayerId),
    area: egui::Area,
    fill: impl FnOnce(&mut egui::Ui, &mut Painting<'_>),
) -> egui::Response {
    let entity = painting.arena[root].entity;
    let dismissable = painting.arena[root].widget.egui.dismissable;
    let ink = dim(painting.eng, painting, root);
    let backdrop = dim_area(
        ctx,
        egui::Id::unique(("balaur-dialog-dim", entity)),
        (layer.order, screen),
        ink,
    );
    let shown = area.show(ctx, |ui| fill(ui, painting)).response;
    // Directly above its dim, wherever egui moves the dim; a popup the
    // dialog opens still goes above both.
    ctx.set_sublayer(backdrop.response.layer_id, layer);
    painting.root_layers.push(backdrop.response.layer_id);
    painting.hits.push(screen);
    if dismissable && backdrop.inner.clicked() {
        painting.edits.push((entity, Edit::Open(false)));
    }
    // Escape is the viewport's while the pointer is over it, or nowhere.
    let ours = ctx.pointer_hover_pos().is_none_or(|at| screen.contains(at));
    if dismissable && ours {
        ESCAPABLE.set(Some(entity));
    }
    shown
}

/// A dim over `screen` on an area of its own at `order`, which takes the
/// clicks on what it covers.
fn dim_area(
    ctx: &egui::Context,
    id: egui::Id,
    (order, screen): (egui::Order, egui::Rect),
    ink: Color32,
) -> egui::InnerResponse<egui::Response> {
    egui::Area::new(id)
        .order(order)
        .fixed_pos(screen.min)
        .constrain(false)
        .show(ctx, |ui| {
            let (rect, response) = ui.allocate_exact_size(screen.size(), Sense::click());
            Brush::of(ui).fill(rect, 0.0, ink);
            response
        })
}

/// An open dropdown at `index` dims the screen under it, as the web's
/// `::backdrop` under a popover: with its own `backdrop_color`, else its
/// style's `backdrop`, else its kind's, and not at all where none is named
/// or the colour is clear. Over every root, under every popup, the dim
/// takes the clicks on what it covers, so a click behind the menu presses
/// nothing there and shuts the menu as `close_on` says.
pub(crate) fn dim_under_menu(ctx: &egui::Context, at: &Painting<'_>, index: usize) {
    let placed = &at.arena[index];
    let stated = placed.widget.egui.backdrop_color;
    let ink = if stated[3] >= 0.0 {
        Some(crate::widget::node::rgba_color(stated))
    } else {
        at.style(index)
            .backdrop
            .or_else(|| at.theme.resolved(vocab::MENU, "").backdrop)
    };
    let Some(ink) = ink.filter(|ink| ink.a() > 0) else {
        return;
    };
    let screen = crate::widget::popups::screen().unwrap_or_else(|| ctx.viewport_rect());
    let id = egui::Id::unique(("balaur-menu-dim", placed.entity));
    let dim = dim_area(ctx, id, (egui::Order::Middle, screen), ink);
    // Above the roots, whichever was pressed last.
    ctx.move_to_top(dim.response.layer_id);
}

/// Escape, once every root has drawn, for the topmost dialog in a viewport
/// that may take it: unless a popup is open, which Escape shuts first, or a
/// root drawn after it took the key.
pub(crate) fn escape_confined(ctx: &egui::Context, painting: &mut Painting<'_>) {
    let Some(entity) = ESCAPABLE.take() else {
        return;
    };
    if egui::Popup::is_any_open(ctx) {
        return;
    }
    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        painting.edits.push((entity, Edit::Open(false)));
    }
}

/// A `movable` root that is not a window: a drag on its box where no child
/// takes the press moves it. Sensed before the children are drawn, so theirs
/// sit on top and keep their own presses.
pub(crate) fn drag_root(ui: &egui::Ui, painting: &mut Painting<'_>, root: usize) {
    let (entity, widget) = (painting.arena[root].entity, &painting.arena[root].widget);
    let Some(rect) = painting.rects.get(&root).copied() else {
        return;
    };
    let held = ui.interact(
        rect,
        egui::Id::unique(("balaur-root-drag", entity)),
        egui::Sense::drag(),
    );
    if held.dragged() {
        let moved = constrained(painting, widget, rect, held.drag_delta());
        painting
            .edits
            .push((entity, Edit::Moved([moved.x, moved.y])));
    }
}
