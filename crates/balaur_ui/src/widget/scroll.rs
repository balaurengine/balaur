//! A finger dragging a `scroll`: the deadzone before it scrolls, and the
//! drag and the lift egui moves the content by.

use std::cell::Cell;
use std::collections::hash_map::Entry;

use balaur_core::Engine;
use balaur_core::hecs::Entity;
use egui::scroll_area::ContentDrag;

thread_local! {
    /// What this pass's drags read once: whether a finger drives the screen
    /// (or the mouse stands in for one), and the project's deadzone.
    static PASS: Cell<(bool, f32)> = const { Cell::new((false, 0.0)) };
}

/// Read once a pass, after its classes: whether a `drag_scroll = "touch"`
/// scroll drags, which is the screen's `touch` class or `[input]
/// emulate_touch_from_mouse` (the mouse standing in for a finger, as
/// Godot's does, so a desktop tries a phone's scrolling), and `[ui]
/// scroll_deadzone`, which under a finger is also how far a tap may wobble.
/// egui's own `OnTouch` waits for touch events egui is never sent, so
/// balaur decides it.
pub(crate) fn begin_pass(eng: &Engine, ctx: &egui::Context) {
    let number = |path: &str| {
        balaur_core::settings::get(eng, path).and_then(|value| {
            value
                .as_float()
                .or_else(|| value.as_integer().map(|whole| whole as f64))
        })
    };
    let emulated = balaur_core::settings::get(eng, "input/emulate_touch_from_mouse")
        .and_then(|value| value.as_bool())
        .unwrap_or(false);
    let finger = crate::widget::theme::pass_is_touch() || emulated;
    let dead = number("ui/scroll_deadzone").unwrap_or(0.0).max(0.0) as f32;
    PASS.with(|held| held.set((finger, dead)));
    // Under a finger a tap that wobbles less than the deadzone is still a
    // tap, as a phone's touch slop is; a mouse keeps egui's own six.
    let slop = if finger {
        dead.max(CLICK_SLOP)
    } else {
        CLICK_SLOP
    };
    ctx.options_mut(|options| {
        if (options.input_options.max_click_dist - slop).abs() > f32::EPSILON {
            options.input_options.max_click_dist = slop;
        }
    });
}

/// Give a box whose `overflow` is `scroll` the scroll rows' defaults where
/// its node never stated them, as the arena reads it: a container is built
/// without them (`Beside::defaults`), and only `widget_scroll` writes a
/// container's `axis`.
pub(crate) fn fill_rows(widget: &mut crate::widget::node::Widget) {
    use crate::widget::beside::Beside;
    if widget.axis.is_empty() && crate::widget::node::scrolls_within(widget) {
        crate::widget::beside::WidgetScroll::default().put(widget);
    }
}

/// Whether dragging a scroll's content scrolls it, by its `drag_scroll`:
/// `always`, `never`, else under a finger.
pub(crate) fn drags(mode: &str) -> bool {
    use crate::vocabulary::words as w;
    match mode {
        w::ALWAYS => true,
        w::NEVER => false,
        _ => PASS.with(Cell::get).0,
    }
}

/// How far a drag travels before a scroll moves: its own `scroll_deadzone`,
/// else the project's.
pub(crate) fn deadzone(stated: f32) -> f32 {
    if stated > 0.0 {
        stated
    } else {
        PASS.with(Cell::get).1
    }
}

/// What the scroll area a box with `overflow = "scroll"` draws in is
/// salted with.
pub(crate) fn area_salt(entity: Entity) -> (&'static str, Entity) {
    ("balaur-scroll", entity)
}

/// How far a press may move and still click, egui's own default, in points.
const CLICK_SLOP: f32 = 6.0;

/// What a finger does to a scroll's content this pass, or `None` with no
/// finger on it: past the deadzone the content follows it, and a lift leaves
/// at the finger's speed. egui moves the content from there: it coasts, and
/// past an end it resists and springs back.
///
/// `axes` are the ones the area scrolls along: a finger moving across the
/// other one moves nothing.
pub(crate) fn deadzone_drag(
    ui: &egui::Ui,
    eng: &Engine,
    entity: Entity,
    (dead, axes): (f32, [bool; 2]),
) -> Option<ContentDrag> {
    let along = egui::vec2(f32::from(u8::from(axes[0])), f32::from(u8::from(axes[1])));
    let (down, origin, latest, velocity) = ui.input(|i| {
        (
            i.pointer.primary_down(),
            i.pointer.press_origin(),
            i.pointer.latest_pos(),
            i.pointer.velocity(),
        )
    });
    let state = eng.resource::<crate::UiState>();
    let mut state = state.borrow_mut();
    let key = entity.to_bits().get();
    if !down {
        let drag = state.scroll_drags.remove(&key)?;
        // A lift inside the deadzone is a tap that moved, not a flick.
        return Some(ContentDrag::Released(if drag.scrolling {
            velocity * along
        } else {
            egui::Vec2::ZERO
        }));
    }
    // A drag a child took (a slider, the bar's handle) is never the list's;
    // one a box round the list took, as egui's modal takes every drag, is,
    // where the list is in that box and not behind it.
    let around = crate::widget::arrange::drawn_at(entity);
    let taken = ui.ctx().dragged_id().is_some_and(|id| {
        ui.ctx()
            .read_response(id)
            .is_none_or(|held| around.is_none_or(|list| !held.rect.contains_rect(list)))
    });
    let taken = taken || crate::routing::covered_by(eng, entity).is_some();
    // A cancelled touch leaves the button down and the pointer nowhere.
    let (false, Some(origin), Some(latest)) = (taken, origin, latest) else {
        state.scroll_drags.remove(&key);
        return None;
    };
    let drag = match state.scroll_drags.entry(key) {
        Entry::Occupied(held) => held.into_mut(),
        Entry::Vacant(slot) => {
            if !around.is_some_and(|rect| rect.contains(origin)) {
                return None;
            }
            slot.insert(crate::ScrollDrag {
                last: origin,
                scrolling: false,
            })
        }
    };
    let moved = (latest - drag.last) * along;
    if !drag.scrolling && moved.length() < dead {
        // A finger back on a list still coasting stops it where it is.
        return Some(ContentDrag::Held(egui::Vec2::ZERO));
    }
    drag.scrolling = true;
    drag.last = latest;
    Some(ContentDrag::Held(moved))
}

/// A scroll area dressed with what the widget states: when its bars show,
/// whether it sticks to its end, how the wheel and a drag move it, and the
/// offset a scene or a script sent it to.
///
/// The offset is sent only when the widget's changed and is not one this
/// area reported: the reader's own scrolling comes back as that number a
/// tick later, and the passes drawn before it lands (a display faster than
/// the tick, a pass egui runs again) read the older one, which sent back
/// would throw the page to where it was.
pub(crate) fn dressed(
    ui: &egui::Ui,
    mut area: egui::ScrollArea,
    widget: &crate::widget::node::Widget,
    entity: Entity,
) -> egui::ScrollArea {
    use crate::vocabulary::words as w;
    use egui::scroll_area::{DragScroll, ScrollBarVisibility, ScrollSource};
    let o = &widget.egui;
    area = area
        .scroll_bar_visibility(match o.scrollbar.as_str() {
            w::ALWAYS => ScrollBarVisibility::AlwaysVisible,
            w::NEVER => ScrollBarVisibility::AlwaysHidden,
            _ => ScrollBarVisibility::VisibleWhenNeeded,
        })
        .animated(o.animated)
        .wheel_scroll_multiplier(egui::vec2(o.wheel_speed[0], o.wheel_speed[1]))
        .scroll_source(ScrollSource {
            scroll_bar: true,
            drag: if drags(&o.drag_scroll) {
                DragScroll::Always
            } else {
                DragScroll::Never
            },
            mouse_wheel: o.wheel_scroll,
        });
    if o.stick_to_end {
        area = area.stick_to_bottom(true).stick_to_right(true);
    }
    if o.min_scrolled_width > 0.0 {
        area = area.min_scrolled_width(o.min_scrolled_width);
    }
    if o.min_scrolled_height > 0.0 {
        area = area.min_scrolled_height(o.min_scrolled_height);
    }
    if let Some(icon) = crate::widget::layer::pointer_icon(&o.drag_cursor) {
        area = area.on_drag_cursor(icon);
    }
    let asked = o.scroll_offset;
    let mut said = said(ui, entity);
    let changed = said.asked != Some(asked);
    said.asked = Some(asked);
    let echo = changed
        .then(|| said.reported.iter().position(|was| same(*was, asked)))
        .flatten();
    match echo {
        Some(at) => drop(said.reported.drain(..=at)),
        None if changed => said.reported.clear(),
        None => {}
    }
    keep_said(ui, entity, said);
    if !changed || echo.is_some() {
        return area;
    }
    if asked[0] >= 0.0 {
        area = area.horizontal_scroll_offset(asked[0]);
    }
    if asked[1] >= 0.0 {
        area = area.vertical_scroll_offset(asked[1]);
    }
    area
}

/// Where the widget's scroll area is now, reported as a `Scrolled` edit when
/// it moved since the last pass; the number the widget will hold once the
/// edit lands is noted, so [`dressed`] does not send it back.
pub(crate) fn report(
    ui: &egui::Ui,
    edits: &mut Vec<(Entity, crate::widget::layer::Edit)>,
    entity: Entity,
    offset: egui::Vec2,
) {
    let last = egui::Id::unique(("balaur-scrolled", entity));
    let moved = ui
        .data(|d| d.get_temp::<egui::Vec2>(last))
        .is_some_and(|was| was != offset);
    ui.data_mut(|d| d.insert_temp(last, offset));
    if moved {
        edits.push((
            entity,
            crate::widget::layer::Edit::Scrolled([offset.x, offset.y]),
        ));
        let mut said = said(ui, entity);
        if said.reported.len() == REPORTS_HELD {
            said.reported.remove(0);
        }
        said.reported.push([offset.x, offset.y]);
        keep_said(ui, entity, said);
    }
}

/// How many reported offsets wait to come back at most: far more than a
/// tick's passes ever report.
const REPORTS_HELD: usize = 32;

/// What a scroll area and its widget have told each other.
#[derive(Clone, Default)]
struct Said {
    /// The widget's offset as the last pass read it.
    asked: Option<[f32; 2]>,
    /// The offsets reported since, oldest first, until the widget holds them.
    reported: Vec<[f32; 2]>,
}

/// Whether two offsets are the one point: a reported offset comes back as
/// the number it was written as.
fn same(a: [f32; 2], b: [f32; 2]) -> bool {
    (a[0] - b[0]).abs() <= f32::EPSILON && (a[1] - b[1]).abs() <= f32::EPSILON
}

fn said(ui: &egui::Ui, entity: Entity) -> Said {
    ui.data(|d| d.get_temp::<Said>(said_id(entity)))
        .unwrap_or_default()
}

fn keep_said(ui: &egui::Ui, entity: Entity, said: Said) {
    ui.data_mut(|d| d.insert_temp(said_id(entity), said));
}

fn said_id(entity: Entity) -> egui::Id {
    egui::Id::unique(("balaur-scroll-said", entity))
}
