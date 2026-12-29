//! How a container decides where its children go: the sizing rules, the
//! containers that apply them, and the measurement a hugging child needs.
//!
//! Split from `widget_layer` because that file is the component and the walk
//! over the world, and this is the arithmetic between them.

use crate::vocabulary::words as w;
use crate::widget::layer::{Edit, Painting, draw_one};
use crate::widget::node::Widget;
use crate::widget::paint::{self, Brush};
use balaur_core::hecs::Entity;
use egui::{Color32, pos2, vec2};
use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use std::cell::RefCell;

thread_local! {
    /// What each widget drew last frame: a subtree off the clip carries its
    /// size over without drawing, and a size that moved lays the tree out
    /// again.
    static MEASURED: RefCell<FxHashMap<u64, egui::Vec2>> = const { RefCell::new(FxHashMap::with_hasher(rustc_hash::FxBuildHasher)) };
    static MEASURING: RefCell<FxHashMap<u64, egui::Vec2>> = const { RefCell::new(FxHashMap::with_hasher(rustc_hash::FxBuildHasher)) };
    /// Where each widget was drawn, for a script that has to place something
    /// against it — the editor's own chrome reads its shell back this way.
    static PLACED: RefCell<FxHashMap<u64, egui::Rect>> = const { RefCell::new(FxHashMap::with_hasher(rustc_hash::FxBuildHasher)) };
    /// Where a `tabs` page's own button in the strip was drawn, keyed by the
    /// page: the strip is painted inline and has no node to ask.
    static TAB_HEADS: RefCell<FxHashMap<u64, egui::Rect>> = const { RefCell::new(FxHashMap::with_hasher(rustc_hash::FxBuildHasher)) };
    static PLACING: RefCell<FxHashMap<u64, egui::Rect>> = const { RefCell::new(FxHashMap::with_hasher(rustc_hash::FxBuildHasher)) };
    /// Each `view` drawn so far this pass, and the moves what holds it was
    /// drawn with, innermost first; last frame's by the view.
    static VIEWS_DRAWING: RefCell<Vec<(u64, egui::LayerId, Vec<crate::widget::paint::Moved>)>> = const { RefCell::new(Vec::new()) };
    static VIEWS_DRAWN: RefCell<FxHashMap<u64, Vec<crate::widget::paint::Moved>>> = const { RefCell::new(FxHashMap::with_hasher(rustc_hash::FxBuildHasher)) };
    /// The size each widget asked for when it was last laid out, before its
    /// container grew or shrank it.
    static NATURAL: RefCell<FxHashMap<u64, egui::Vec2>> = const { RefCell::new(FxHashMap::with_hasher(rustc_hash::FxBuildHasher)) };
    /// The box each listened-to widget was last said to have, for `resized`.
    static REPORTED: RefCell<FxHashMap<u64, egui::Rect>> = const { RefCell::new(FxHashMap::with_hasher(rustc_hash::FxBuildHasher)) };
}

/// Say `resized` from every widget someone listens to it on whose box moved
/// since it was last said, and forget the ones nobody listens to any more.
pub(crate) fn report_resized(eng: &balaur_core::Engine) {
    let watched = balaur_core::events::listened_on(eng, crate::widget::input::RESIZED_EVENT);
    REPORTED.with(|reported| {
        let mut reported = reported.borrow_mut();
        if watched.is_empty() {
            reported.clear();
            return;
        }
        reported.retain(|bits, _| watched.iter().any(|e| e.to_bits().get() == *bits));
        for entity in watched {
            let bits = entity.to_bits().get();
            let now = drawn_at(entity).unwrap_or(egui::Rect::ZERO);
            if reported.get(&bits) == Some(&now) {
                continue;
            }
            // A node that never drew has nothing to say until it does.
            if now == egui::Rect::ZERO && !reported.contains_key(&bits) {
                continue;
            }
            reported.insert(bits, now);
            balaur_core::events::emit_from(
                eng,
                entity,
                crate::widget::input::RESIZED_EVENT,
                rect_value(now),
            );
        }
    });
}

/// A box as a script reads it, in design pixels.
pub(crate) fn rect_value(r: egui::Rect) -> balaur_script::Value {
    use crate::vocabulary::keys as k;
    use balaur_script::Value;
    Value::Map(vec![
        (k::X.into(), Value::Num(f64::from(r.min.x))),
        (k::Y.into(), Value::Num(f64::from(r.min.y))),
        (k::WIDTH.into(), Value::Num(f64::from(r.width()))),
        (k::HEIGHT.into(), Value::Num(f64::from(r.height()))),
    ])
}

/// What a widget asked for when it was last laid out: its content, padding
/// included, or what it or its role states, and its floor.
pub(crate) fn record_natural(entity: Entity, size: egui::Vec2) {
    NATURAL.with(|m| {
        m.borrow_mut().insert(entity.to_bits().get(), size);
    });
}

/// Forget what a widget that is gone asked for.
pub(crate) fn forget_natural(bits: u64) {
    NATURAL.with(|m| {
        m.borrow_mut().remove(&bits);
    });
}

/// The size a widget asked for before its container grew or shrank it, or
/// `None` before it has been laid out.
pub(crate) fn natural_of(entity: Entity) -> Option<egui::Vec2> {
    NATURAL.with(|m| m.borrow().get(&entity.to_bits().get()).copied())
}

/// The rect a widget was last drawn at, or `None` before it has drawn.
pub(crate) fn drawn_at(entity: Entity) -> Option<egui::Rect> {
    PLACED.with(|m| m.borrow().get(&entity.to_bits().get()).copied())
}

/// Where a tab page's button in the strip was last drawn, or `None` before
/// the strip has drawn.
pub(crate) fn tab_head_at(entity: Entity) -> Option<egui::Rect> {
    TAB_HEADS.with(|m| m.borrow().get(&entity.to_bits().get()).copied())
}

/// Where a widget was drawn so far this pass, or `None` before it is.
pub(crate) fn placing_at(entity: Entity) -> Option<egui::Rect> {
    PLACING.with(|m| m.borrow().get(&entity.to_bits().get()).copied())
}

/// How many `view`s were drawn so far this pass.
pub(crate) fn views_drawn() -> usize {
    VIEWS_DRAWING.with(|views| views.borrow().len())
}

/// A `view` drawn on `layer`, for the moves of what holds it to be kept for.
pub(crate) fn record_view(entity: Entity, layer: egui::LayerId) {
    VIEWS_DRAWING.with(|views| {
        views
            .borrow_mut()
            .push((entity.to_bits().get(), layer, Vec::new()));
    });
}

/// Every `view` drawn on `layer` since the `from`th moved as a widget
/// holding it was: one a popup holds is drawn on its own layer, unmoved.
pub(crate) fn move_views_since(
    from: usize,
    layer: egui::LayerId,
    moved: crate::widget::paint::Moved,
) {
    VIEWS_DRAWING.with(|views| {
        for (_, drawn_on, moves) in views.borrow_mut().iter_mut().skip(from) {
            if *drawn_on == layer {
                moves.push(moved);
            }
        }
    });
}

/// The box a `view` laid out at `rect` reaches as it was drawn last frame:
/// its corners moved as what holds it was, innermost first.
pub(crate) fn view_reach(entity: Entity, rect: egui::Rect) -> egui::Rect {
    VIEWS_DRAWN.with(|views| {
        let views = views.borrow();
        let Some(moves) = views
            .get(&entity.to_bits().get())
            .filter(|moves| !moves.is_empty())
        else {
            return rect;
        };
        let corners = [
            rect.left_top(),
            rect.right_top(),
            rect.left_bottom(),
            rect.right_bottom(),
        ]
        .map(|corner| moves.iter().fold(corner, |at, moved| moved.apply(at)));
        egui::Rect::from_points(&corners)
    })
}

/// Where the point `at` of a `view`'s box was drawn last frame: moved as
/// what holds it was, innermost first.
pub(crate) fn view_point_drawn(entity: Entity, at: egui::Pos2) -> egui::Pos2 {
    VIEWS_DRAWN.with(|views| {
        views
            .borrow()
            .get(&entity.to_bits().get())
            .map_or(at, |moves| {
                moves.iter().fold(at, |at, moved| moved.apply(at))
            })
    })
}

/// The point of a `view`'s box drawn at `at` last frame: every move what
/// holds it was drawn with undone, outermost first. `None` where one
/// flattens it onto a line.
pub(crate) fn view_point_in(entity: Entity, at: egui::Pos2) -> Option<egui::Pos2> {
    VIEWS_DRAWN.with(|views| {
        let views = views.borrow();
        let moves = views
            .get(&entity.to_bits().get())
            .map_or(&[][..], Vec::as_slice);
        moves
            .iter()
            .rev()
            .try_fold(at, |point, moved| moved.undo(point))
    })
}

pub(crate) fn record_rect(entity: Entity, rect: egui::Rect) {
    PLACING.with(|m| {
        m.borrow_mut().insert(entity.to_bits().get(), rect);
    });
}

/// What a widget drew last frame, or zero for one that did not draw.
pub(crate) fn measured_of(entity: Entity) -> egui::Vec2 {
    MEASURED.with(|m| {
        m.borrow()
            .get(&entity.to_bits().get())
            .copied()
            .unwrap_or(egui::Vec2::ZERO)
    })
}

/// What a widget drew last frame, or `None` for one that did not draw.
pub(crate) fn drawn_size(entity: Entity) -> Option<egui::Vec2> {
    MEASURED.with(|m| m.borrow().get(&entity.to_bits().get()).copied())
}

pub(crate) fn record_measure(entity: Entity, size: egui::Vec2) {
    MEASURING.with(|m| {
        m.borrow_mut().insert(entity.to_bits().get(), size);
    });
    // What a widget drew follows from more than its component: the fonts
    // settling after the first passes, the scale. No write announces those,
    // so a size that moved is what asks for the tree to be laid out again.
    if measured_of(entity) != size {
        crate::widget::arena::widget_changed(entity);
    }
}

/// Last frame's measurements become this frame's; a widget that stopped
/// drawing drops out rather than accumulating.
pub(crate) fn roll_measurements() {
    roll(&MEASURING, &MEASURED);
}

/// Publish this frame's rects, at the end of the draw rather than the start
/// of the next one: a script reading them back is a frame behind either way,
/// and this is the smaller frame.
pub(crate) fn settle_rects() {
    roll(&PLACING, &PLACED);
    VIEWS_DRAWING.with(|drawing| {
        VIEWS_DRAWN.with(|drawn| {
            let mut drawn = drawn.borrow_mut();
            drawn.clear();
            drawn.extend(
                drawing
                    .borrow_mut()
                    .drain(..)
                    .map(|(view, _, moves)| (view, moves)),
            );
        });
    });
}

/// This frame's `next` becomes `now`, and `next` starts empty: swapped
/// rather than copied, as the maps hold an entry a widget.
fn roll<T>(
    next: &'static std::thread::LocalKey<RefCell<FxHashMap<u64, T>>>,
    now: &'static std::thread::LocalKey<RefCell<FxHashMap<u64, T>>>,
) {
    next.with(|next| {
        now.with(|now| std::mem::swap(&mut *now.borrow_mut(), &mut *next.borrow_mut()));
        next.borrow_mut().clear();
    });
}

/// The space inside a container's edge, per side and in design pixels: its
/// padding and its `border`, which is everywhere content does not go.
pub(crate) fn padding_of(widget: &Widget, style: &crate::widget::theme::Style) -> Pad {
    let pad = padding_only(widget, style);
    let [left, top, right, bottom] = widget.layout.border.map(crate::widget::node::Bits::get);
    Pad::of([
        pad.left + left,
        pad.top + top,
        pad.right + right,
        pad.bottom + bottom,
    ])
}

/// The padding alone, which taffy takes apart from the border.
///
/// One rule for every kind, wherever it is measured or drawn, side by side:
/// the widget's own `padding` on a side it states at zero or more, else the
/// theme's for its role or kind, where `padding_x` and `padding_y` win over
/// `padding` on their axis, else the built-in: 8 round a panel, the air either
/// side of a button's caption, and nothing for a box that only lays out.
pub(crate) fn padding_only(widget: &Widget, style: &crate::widget::theme::Style) -> Pad {
    let theirs = match widget.kind.as_str() {
        w::PANEL => style_padding(style, vec2(8.0, 8.0)),
        w::BUTTON | w::MENU => style_padding(style, crate::theme::BUTTON_PADDING),
        _ => style_padding(style, egui::Vec2::ZERO),
    };
    let [left, top, right, bottom] = widget.padding;
    let side = |own: f32, theirs: f32| if own >= 0.0 { own } else { theirs };
    Pad::of([
        side(left, theirs.left),
        side(top, theirs.top),
        side(right, theirs.right),
        side(bottom, theirs.bottom),
    ])
}

/// The padding a style states, `fallback` across and down on the sides it
/// leaves open.
pub(crate) fn style_padding(style: &crate::widget::theme::Style, fallback: egui::Vec2) -> Pad {
    let [left, top, right, bottom] = style.padding_sides.unwrap_or_else(|| {
        let across = style.padding.unwrap_or(fallback.x);
        let down = style.padding.unwrap_or(fallback.y);
        [across, down, across, down]
    });
    let across = |side: f32| style.padding_x.unwrap_or(side);
    let down = |side: f32| style.padding_y.unwrap_or(side);
    Pad::of([across(left), down(top), across(right), down(bottom)])
}

/// The space inside a container's edge, per side.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Pad {
    pub(crate) left: f32,
    pub(crate) top: f32,
    pub(crate) right: f32,
    pub(crate) bottom: f32,
}

impl Pad {
    /// Its left and right swapped where `flip` says: a padding's start and
    /// end in a mirrored UI.
    pub(crate) const fn turned(self, flip: bool) -> Self {
        if flip {
            Self {
                left: self.right,
                right: self.left,
                ..self
            }
        } else {
            self
        }
    }

    pub(crate) const fn of([left, top, right, bottom]: [f32; 4]) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    /// What the padding takes off a box, across and down.
    pub(crate) fn taken(self) -> egui::Vec2 {
        vec2(self.left + self.right, self.top + self.bottom)
    }

    /// The box inside the padding.
    pub(crate) fn inside(self, rect: egui::Rect) -> egui::Rect {
        egui::Rect::from_min_max(
            rect.min + vec2(self.left, self.top),
            rect.max - vec2(self.right, self.bottom),
        )
    }

    /// The box with the padding put back round it.
    pub(crate) fn around(self, rect: egui::Rect) -> egui::Rect {
        egui::Rect::from_min_max(
            rect.min - vec2(self.left, self.top),
            rect.max + vec2(self.right, self.bottom),
        )
    }
}

/// The gap between a container's children, across and down, in design
/// pixels: the widget's own on an axis where it states one, else the theme's
/// entry for its kind, which is where a converted Godot theme's separations
/// land.
pub(crate) fn gap_of(widget: &Widget, style: &crate::widget::theme::Style) -> egui::Vec2 {
    // 8 is the space a container has always left between its children.
    let theirs = style.gap.unwrap_or(8.0);
    let [across, down] = widget
        .gap
        .map(|axis| if axis >= 0.0 { axis } else { theirs });
    vec2(across, down)
}

/// The scroll area a box of `inner` draws what it holds in: its axes, its
/// bars, the wheel and the drag as the widget's scroll rows have them.
fn area_of(
    ui: &egui::Ui,
    eng: &balaur_core::Engine,
    entity: balaur_core::hecs::Entity,
    widget: &Widget,
    inner: egui::Vec2,
) -> egui::ScrollArea {
    let dead = crate::widget::scroll::deadzone(widget.deadzone);
    let drags = crate::widget::scroll::drags(&widget.egui.drag_scroll);
    let (sideways, downwards) = crate::widget::taffy::scroll_axes(&widget.axis);
    // The whole box on both ends, as a page's scrollport: egui's own shrinks
    // to what it holds and keeps 64 points at least, short of its row.
    let area = egui::ScrollArea::new([sideways, downwards])
        .id_salt(crate::widget::scroll::area_salt(entity))
        .auto_shrink([false, false])
        .max_width(inner.x)
        .max_height(inner.y)
        .min_scrolled_width(inner.x)
        .min_scrolled_height(inner.y);
    let mut area = crate::widget::scroll::dressed(ui, area, widget, entity);
    // With a deadzone the finger scrolls nothing until it has travelled
    // that far, so a tap on a child lands; past it, this hands egui the
    // finger's drag.
    let dragged = (dead > 0.0 && drags)
        .then(|| {
            crate::widget::scroll::deadzone_drag(ui, eng, entity, (dead, [sideways, downwards]))
        })
        .flatten();
    if dead > 0.0 {
        area = area.scroll_source(egui::scroll_area::ScrollSource {
            scroll_bar: true,
            drag: egui::scroll_area::DragScroll::Never,
            mouse_wheel: widget.egui.wheel_scroll,
        });
    }
    area.content_drag(dragged)
}

/// What a box whose `overflow` is `scroll` holds, drawn in a scroll area over
/// `viewport`, the box inside its padding.
///
/// The layout put the children where they go with everything around the
/// box, past its edge where they run on (CSS's `overflow: auto`); the area
/// moves them, and all they hold, by how far it is scrolled.
fn scroll_held(
    ui: &mut egui::Ui,
    at: &mut Painting<'_>,
    index: usize,
    axis: Axis,
    viewport: egui::Rect,
) {
    let nodes = at.arena;
    let entity = nodes[index].entity;
    let widget = &nodes[index].widget;
    let mut inner_ui = ui.new_child(egui::UiBuilder::new().max_rect(viewport));
    let ui = &mut inner_ui;
    hold_to(ui, viewport.size());
    let area = area_of(ui, at.eng, entity, widget, viewport.size());
    let shown = area.show(ui, |ui| {
        shift(
            &mut at.rects,
            nodes,
            index,
            ui.max_rect().min - viewport.min,
        );
        // Focus moved under this box comes into view from where the layout
        // put it: a row past the edge is never drawn to ask.
        if let Some(focused) = at.arrived
            && let Some(found) = nodes.iter().position(|placed| placed.entity == focused)
            && within(nodes, found, index)
            && let Some(rect) = at.rects.get(&found)
        {
            ui.scroll_to_rect(*rect, None);
        }
        lay_out(ui, at, index, axis);
    });
    crate::widget::scroll::report(ui, &mut at.edits, entity, shown.state.clamped_offset());
}

/// Move where the layout put everything under `index` by `by`: what a
/// scrolled box's contents are drawn at. A widget whose kind lays its own
/// children out holds them in a solve of its own, which follows its box.
fn shift(
    rects: &mut crate::widget::taffy::Rects,
    arena: &[crate::widget::arena::Placed],
    index: usize,
    by: egui::Vec2,
) {
    if by == egui::Vec2::ZERO {
        return;
    }
    for child in &arena[index].children {
        if let Some(rect) = rects.get_mut(child) {
            *rect = rect.translate(by);
            shift(rects, arena, *child, by);
        }
    }
}

/// Whether the widget at `index` stands somewhere under the one at `above`.
fn within(arena: &[crate::widget::arena::Placed], index: usize, above: usize) -> bool {
    let mut at = index;
    while let Some(parent) = arena[at].parent {
        if parent == above {
            return true;
        }
        at = parent;
    }
    false
}

/// A scroll container: the box is the parent's to decide and the children are
/// free to run past it, which is what makes a list in a sized panel scroll
/// rather than stretch the panel.
pub(crate) fn scroller(ui: &mut egui::Ui, at: &mut Painting<'_>, index: usize) {
    let nodes = at.arena;
    let placed = &nodes[index];
    let (entity, widget) = (placed.entity, &placed.widget);
    let box_size = solved_of(widget, &at.style(index), at.assigned);
    let room = ui.max_rect();
    let size = vec2(
        if box_size.x > 0.0 {
            box_size.x
        } else {
            room.width()
        },
        if box_size.y > 0.0 {
            box_size.y
        } else {
            room.height()
        },
    );
    let style = at.style(index);
    // The padding is the contents' air, as CSS's is round an overflowing
    // box: the rows' solve keeps it inside the whole box, so it scrolls with
    // them and the bar runs down the box's own edge rather than inside it.
    let pad = padding_of(widget, &style);
    // The frame is painted under the box once the box is known, carrying the
    // look and no margin.
    let plate = Brush::of(ui).slot();
    {
        let frame_ui = &mut *ui;
        let held = frame_ui.max_rect();
        let mut inner_ui = frame_ui.new_child(egui::UiBuilder::new().max_rect(held));
        let ui = &mut inner_ui;
        hold_to(ui, size);
        let area = area_of(ui, at.eng, entity, widget, size);
        // A mirrored strip starts at its right end, where its first child
        // is, and stays there until the reader scrolls it, as a page under
        // `dir="rtl"` does.
        let sideways = crate::widget::taffy::scroll_axes(&widget.axis).0;
        let area = if sideways && crate::widget::direction::mirrored(nodes, index) {
            area.stick_to_right(true)
        } else {
            area
        };
        let shown = area.show(ui, |ui| {
            // Solved on its own, with the scroll's axis free: the contents
            // take what they measure and the bar makes up the difference.
            let origin = ui.max_rect().min;
            let room = crate::widget::taffy::Room::scrolling(
                egui::Rect::from_min_size(origin, size),
                &widget.axis,
            );
            let solved = crate::widget::taffy::solve_subtree(
                at.eng,
                at.arena,
                index,
                ui,
                &at.theme,
                &room,
                at.deep(index),
            );
            // Focus moved under this scroll comes into view from where the
            // layout put it: a row past the edge is never drawn to ask.
            if let Some(focused) = at.arrived
                && let Some(rect) = at
                    .arena
                    .iter()
                    .position(|placed| placed.entity == focused)
                    .and_then(|at| solved.get(&at))
            {
                ui.scroll_to_rect(*rect, None);
            }
            let held = std::mem::replace(&mut at.rects, solved);
            lay_out(ui, at, index, Axis::Column);
            crate::widget::rects::restore(&mut at.rects, held);
            // The far air is part of what scrolls: the last row ends a
            // padding short of the box's end, not on it.
            let end = ui.min_rect().max + vec2(pad.right, pad.bottom);
            ui.allocate_rect(egui::Rect::from_min_max(origin, end), egui::Sense::hover());
        });
        // Reported when it moves, against where the last pass left it.
        crate::widget::scroll::report(ui, &mut at.edits, entity, shown.state.clamped_offset());
        // The frame, and the area above it, learn the box the child took;
        // a child ui reports nothing to its parent on its own.
        let used = inner_ui.min_rect();
        frame_ui.allocate_rect(used, egui::Sense::hover());
        if style.paints() {
            Brush::of(frame_ui).set(
                plate,
                crate::widget::frame::frame_shape(
                    used,
                    style.corners(used, 0.0),
                    style.fill.unwrap_or(Color32::TRANSPARENT),
                    &style,
                ),
            );
        }
    }
}

/// One page's button on a `tabs` strip: the caption with a button's air,
/// filled while it is the page showing and washed under the pointer.
fn tab_head(
    ui: &mut egui::Ui,
    text: egui::RichText,
    label: &str,
    on: bool,
    style: &crate::widget::theme::Style,
) -> egui::Response {
    let text = egui::WidgetText::from(text).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Button,
    );
    let plate = Brush::of(ui).slot();
    let response = crate::widget::button::sensor(
        ui,
        text.size() + ui.spacing().button_padding * 2.0,
        egui::Sense::click(),
        egui::Role::Button,
        label,
    );
    let radius = egui::CornerRadius::same(style.radius.unwrap_or(5.0) as u8);
    let fill = match (on, style.fill) {
        (true, Some(fill)) => fill,
        (true, None) => Color32::from_black_alpha(96),
        (false, _) => Color32::TRANSPARENT,
    };
    Brush::of(ui).set(plate, paint::filled(response.rect, radius, fill));
    if response.hovered() {
        let held = response.is_pointer_button_down_on();
        Brush::of(ui).fill(response.rect, radius, crate::widget::theme::wash(ui, held));
    }
    let at = response.rect.center() - text.size() / 2.0;
    Brush::of(ui).galley(at, text, Color32::PLACEHOLDER);
    response
}

/// A tab container: a strip of its children's names, then the one showing.
///
/// The label is a page's `text` where it has one and its node name otherwise,
/// so a page that is a bare panel still gets a name on the strip.
pub(crate) fn tabs(ui: &mut egui::Ui, at: &mut Painting<'_>, index: usize) {
    let nodes = at.arena;
    let placed = &nodes[index];
    let children = &placed.children;
    if children.is_empty() {
        return;
    }
    let widget = &placed.widget;
    let entity = placed.entity;
    // Each page as (index, the name `active` holds, the strip's label). Two
    // pages showing the same text are told apart by their node names.
    let pages: Vec<(usize, SmolStr, SmolStr)> = children
        .iter()
        .map(|child| {
            let page = &at.arena[*child];
            let label = if page.widget.text.is_empty() {
                &page.name
            } else {
                &page.widget.text
            };
            let name = if page.name.is_empty() {
                label
            } else {
                &page.name
            };
            // copy: handles.
            (*child, name.clone(), label.clone())
        })
        .collect();
    let showing = pages
        .iter()
        .position(|(_, name, _)| *name == widget.active)
        .unwrap_or(0);

    // The rect the layout pass gave this tab, which is the whole of it: the
    // strip takes the top and the page takes what is left.
    let rect = ui.max_rect();
    let style = at.style(index);
    // The face the theme resolves, not the raw properties: a widget that
    // states no size or colour is asking the theme for them.
    let project = at.arena[index].project;
    let (color, font) = crate::widget::theme::face(&at.theme, &style, (widget, project));
    let slant = crate::widget::theme::slanted(&style, (widget, project));
    let gap = gap_of(widget, &style);

    // The page each strip button stands for, read before the strip borrows
    // the arena, so the button can leave its box under that page's entity.
    let heads: Vec<Entity> = pages.iter().map(|(i, _, _)| at.arena[*i].entity).collect();
    let mut strip = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    // Mirrored, the first page's head is at the right.
    let runs = if crate::widget::direction::mirrored(nodes, index) {
        egui::Layout::right_to_left(egui::Align::Center)
    } else {
        egui::Layout::left_to_right(egui::Align::Center)
    };
    // As tall as `horizontal` makes a row, so the page keeps the rest.
    let row = vec2(
        strip.available_size_before_wrap().x,
        strip.spacing().interact_size.y,
    );
    let chosen = strip
        .allocate_ui_with_layout(row, runs, |ui| {
            ui.spacing_mut().item_spacing = vec2(gap.x.max(4.0), 0.0);
            let mut chosen = None;
            for (slot, (_, name, label)) in pages.iter().enumerate() {
                let on = slot == showing;
                let text = crate::widget::theme::rich(
                    label.as_str(),
                    &font,
                    color,
                    slant,
                    &widget.text_look,
                );
                let response = tab_head(ui, text, label.as_str(), on, &style);
                TAB_HEADS.with(|m| {
                    m.borrow_mut()
                        .insert(heads[slot].to_bits().get(), response.rect);
                });
                if response.clicked() {
                    chosen = Some(name.clone());
                }
            }
            chosen
        })
        .inner;
    if let Some(name) = chosen {
        at.edits.push((entity, Edit::Active(name.to_string())));
    }
    let strip_h = strip.min_rect().height();

    let page = egui::Rect::from_min_size(
        pos2(rect.min.x, rect.min.y + strip_h + gap.y),
        vec2(rect.width(), (rect.height() - strip_h - gap.y).max(0.0)),
    );
    // The page is solved on its own: only one of them is on screen, so the
    // strip's siblings never take part in the same flex line.
    let showing = pages[showing].0;
    let room = crate::widget::taffy::Room::fixed(page);
    let solved = crate::widget::taffy::solve_subtree(
        at.eng,
        at.arena,
        showing,
        ui,
        &at.theme,
        &room,
        at.deep(index),
    );
    let restore = at.assigned;
    at.assigned = page.size();
    let held = std::mem::replace(&mut at.rects, solved);
    let mut body = ui.new_child(egui::UiBuilder::new().max_rect(page));
    body.set_clip_rect(page.intersect(ui.clip_rect()));
    draw_one(&mut body, at, showing);
    crate::widget::rects::restore(&mut at.rects, held);
    at.assigned = restore;
    ui.advance_cursor_after_rect(rect);
}

/// The size the layout settles on: what the widget asks for, else the box it
/// was handed, never below its own floor.
///
/// Godot's container contract — a child fills the rect it was assigned unless
/// it names a size of its own. 0 on an axis means "hug", which is what a root
/// and every scene written before `grow` gets.
pub(crate) fn solved_of(
    widget: &Widget,
    style: &crate::widget::theme::Style,
    assigned: egui::Vec2,
) -> egui::Vec2 {
    let stated = size_of(widget, style);
    held_within(
        vec2(
            if stated.x > 0.0 { stated.x } else { assigned.x },
            if stated.y > 0.0 { stated.y } else { assigned.y },
        ),
        bounds_of(widget, style),
    )
}

/// The size a widget asks for before the layout offers it one: what the node
/// states, else what its role does, and zero for "measure me".
///
/// The node wins outright. A theme is where a size lives by default, never
/// something a node has to fight. Both sizing paths read this: `solved_of` for
/// the kinds that place themselves, and `taffy::style_of` for the containers.
pub(crate) fn size_of(widget: &Widget, style: &crate::widget::theme::Style) -> egui::Vec2 {
    vec2(
        stated_or(widget.width, style.width),
        stated_or(widget.height, style.height),
    )
}

/// The least and greatest box a widget takes, in design pixels: on each side
/// what the node states, else its role's, and 0 for none.
pub(crate) fn bounds_of(
    widget: &Widget,
    style: &crate::widget::theme::Style,
) -> (egui::Vec2, egui::Vec2) {
    let layout = &widget.layout;
    (
        vec2(
            stated_or(widget.min_width, style.min_width),
            stated_or(widget.min_height, style.min_height),
        ),
        vec2(
            stated_or(layout.max_width.get(), style.max_width),
            stated_or(layout.max_height.get(), style.max_height),
        ),
    )
}

/// `size` held at least `least` and, on a side that has one, at most `most`;
/// the least wins where the two cross, as CSS's `min-width` does.
pub(crate) fn held_within(size: egui::Vec2, (least, most): (egui::Vec2, egui::Vec2)) -> egui::Vec2 {
    let held =
        |size: f32, low: f32, high: f32| if high > 0.0 { size.min(high) } else { size }.max(low);
    vec2(held(size.x, least.x, most.x), held(size.y, least.y, most.y))
}

fn stated_or(stated: f32, role: Option<f32>) -> f32 {
    if stated > 0.0 {
        stated
    } else {
        role.unwrap_or(0.0)
    }
}

/// Hold a ui to a box on the axes the box names, so `available_size` inside it
/// is the room the children actually have to divide.
pub(crate) fn hold_to(ui: &mut egui::Ui, size: egui::Vec2) {
    if size.x > 0.0 {
        ui.set_max_width(size.x);
        ui.set_min_width(size.x);
    }
    if size.y > 0.0 {
        ui.set_max_height(size.y);
        ui.set_min_height(size.y);
    }
}

/// Which way a container stacks what is inside it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Axis {
    Row,
    Column,
}

impl Axis {
    /// The component along the container's own direction.
    fn along(self, v: egui::Vec2) -> f32 {
        match self {
            Axis::Row => v.x,
            Axis::Column => v.y,
        }
    }
}

/// A box's own stated size, in design pixels: what a seam drag writes back.
pub(crate) fn stated_of(widget: &Widget) -> egui::Vec2 {
    vec2(widget.width, widget.height)
}

/// A bare container: its own frame where the theme gives it one, then the
/// children at the rects the layout pass decided, in a scroll area where its
/// `overflow` is `scroll`.
///
/// A `row` or a `column` paints nothing unless asked, which is what keeps a
/// box that only lays out invisible; a `fill` or a `stroke` makes it a tile,
/// and that is how a pair of buttons reads as one control.
pub(crate) fn contain(ui: &mut egui::Ui, at: &mut Painting<'_>, index: usize, axis: Axis) {
    let style = at.style(index);
    if style.paints() {
        Brush::of(ui).add(crate::widget::frame::frame_shape(
            ui.max_rect(),
            style.corners(ui.max_rect(), 0.0),
            style.fill.unwrap_or(Color32::TRANSPARENT),
            &style,
        ));
    }
    let inside = padding_of(&at.arena[index].widget, &style).inside(ui.max_rect());
    lay_out_within(ui, at, index, axis, inside);
}

/// A box's children at the rects the layout decided: scrolled over
/// `viewport`, the box inside its padding and under what it draws itself,
/// where its `overflow` is `scroll`.
pub(crate) fn lay_out_within(
    ui: &mut egui::Ui,
    at: &mut Painting<'_>,
    index: usize,
    axis: Axis,
    viewport: egui::Rect,
) {
    let widget = &at.arena[index].widget;
    if crate::widget::node::scrolls_within(widget) {
        scroll_held(ui, at, index, axis, viewport);
    } else if crate::widget::node::clips_within(widget) {
        // What it holds is cut at its padding box, inside the border, as
        // CSS's `overflow: clip`.
        let style = at.style(index);
        let edge = padding_only(widget, &style).around(viewport);
        let corners = style.corners(edge, 0.0);
        let held = ui.clip_rect();
        let mark = Brush::of(ui).mark();
        ui.set_clip_rect(held.intersect(edge));
        lay_out(ui, at, index, axis);
        ui.set_clip_rect(held);
        Brush::of(ui).round_since(mark, edge, corners);
    } else {
        lay_out(ui, at, index, axis);
    }
}

/// The children themselves, each drawn into the rect the layout pass gave it.
///
/// Nothing is divided here: `widget_taffy` solved the whole subtree
/// before the first pixel, so this walks the answers and pins a `Ui` to each.
pub(crate) fn lay_out(ui: &mut egui::Ui, at: &mut Painting<'_>, index: usize, axis: Axis) {
    let placed = &at.arena[index];
    if placed.children.is_empty() {
        return;
    }
    let grab = placed.widget.handle;
    let cross = match placed.widget.align.as_str() {
        w::CENTER => egui::Align::Center,
        w::END => egui::Align::Max,
        _ => egui::Align::Min,
    };
    let layout = match axis {
        Axis::Row => egui::Layout::left_to_right(cross),
        Axis::Column => egui::Layout::top_down(cross),
    };
    let children = &placed.children;
    for (slot, child) in children.iter().enumerate() {
        let entity = at.arena[*child].entity;
        let Some(rect) = at.rects.get(child).copied() else {
            continue;
        };
        record_rect(entity, rect);
        if rect.width() <= 0.0 || rect.height() <= 0.0 {
            continue;
        }
        // Off the clip nothing is seen or reached, so the subtree is skipped
        // and its measurement carries over. Only once it has one, though, or
        // a bootstrap frame settles the layout at zero.
        let measured = measured_of(entity);
        if measured != egui::Vec2::ZERO && !ui.clip_rect().intersects(rect) {
            record_measure(entity, measured);
            ui.advance_cursor_after_rect(rect);
            continue;
        }
        // Salted by the node: egui names an unsalted child after its parent
        // alone, so two trees as deep as each other shared a caret's id.
        let mut child_ui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(("balaur-node", entity))
                .max_rect(rect)
                .layout(layout),
        );
        // The box the solve gave this child, so a kind that sizes itself from
        // what it was handed — a slider's track, a dropdown's width — reads
        // the same number the layout decided.
        let restore = at.assigned;
        at.assigned = rect.size();
        draw_one(&mut child_ui, at, *child);
        at.assigned = restore;
        record_measure(entity, child_ui.min_rect().size());
        ui.advance_cursor_after_rect(rect);
        if grab > 0.0 && slot + 1 < children.len() {
            // Centred on the seam between this child and the next, so a grab
            // wider than the gap reaches into both rather than only one.
            let next = at.rects.get(&children[slot + 1]).copied().unwrap_or(rect);
            let seam = match axis {
                Axis::Row => egui::Rect::from_min_size(
                    pos2((rect.max.x + next.min.x - grab) / 2.0, rect.min.y),
                    vec2(grab, rect.height()),
                ),
                Axis::Column => egui::Rect::from_min_size(
                    pos2(rect.min.x, (rect.max.y + next.min.y - grab) / 2.0),
                    vec2(rect.width(), grab),
                ),
            };
            drag_seam(ui, at, children, slot, axis, seam);
        }
    }
}

/// Where a child starts, given how far along the axis the container has got.
/// states a size, so the other keeps growing into what is left.
fn drag_seam(
    ui: &mut egui::Ui,
    at: &mut Painting<'_>,
    children: &[usize],
    slot: usize,
    axis: Axis,
    seam: egui::Rect,
) {
    let before = children[slot];
    let after = children[slot + 1];
    // The one that states a size takes the drag; between two growers there is
    // nothing to write, so the seam is not a handle at all.
    let (target, sign) = if axis.along(stated_of(&at.arena[before].widget)) > 0.0 {
        (before, 1.0)
    } else if axis.along(stated_of(&at.arena[after].widget)) > 0.0 {
        (after, -1.0)
    } else {
        return;
    };
    at.take_pointer(ui.clip_rect().intersect(seam));
    let handle = ui.interact(
        seam,
        crate::widget::layer::sensor_id(ui, "balaur-seam", (at.arena[target].entity, slot)),
        egui::Sense::drag(),
    );
    if handle.hovered() || handle.dragged() {
        ui.output_mut(|out| {
            out.cursor_icon = match axis {
                Axis::Row => egui::CursorIcon::ResizeHorizontal,
                Axis::Column => egui::CursorIcon::ResizeVertical,
            };
        });
    }
    if !handle.dragged() {
        return;
    }
    let widget = &at.arena[target].widget;
    let was = axis.along(vec2(widget.width, widget.height));
    // From the size at the press and the pointer's whole travel since, so a
    // size held at a bound, or rewritten by its owner, never parts the seam
    // from the pointer.
    let start = ui.ctx().data_mut(|data| {
        if handle.drag_started() {
            data.insert_temp(handle.id, was);
        }
        *data.get_temp_mut_or(handle.id, was)
    });
    let travel = ui.input(|input| {
        input
            .pointer
            .press_origin()
            .zip(input.pointer.latest_pos())
            .map_or(egui::Vec2::ZERO, |(from, to)| to - from)
    });
    let (least, most) = bounds_of(widget, &at.style(target));
    let asked = start + axis.along(travel) * sign;
    let now = axis.along(held_within(
        vec2(asked, asked),
        (least.max(vec2(1.0, 1.0)), most),
    ));
    if (now - was).abs() < f32::EPSILON {
        return;
    }
    let entity = at.arena[target].entity;
    at.edits.push((
        entity,
        match axis {
            Axis::Row => Edit::Width(now),
            Axis::Column => Edit::Height(now),
        },
    ));
}
