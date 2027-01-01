//! A popup kept inside the viewport its widget sits in. egui keeps a menu, a
//! dropdown's list and a tooltip inside the window alone, choosing which side
//! of what it hangs off to open on against the window; a widget in a viewport
//! asks for that choice against the viewport.

use std::cell::Cell;

use egui::containers::Tooltip;
use egui::{Rect, RectAlign, Vec2};

use crate::vocabulary::words as w;
use crate::widget::arena::Placed;

thread_local! {
    /// The viewport the root being drawn sits in; none for one on the window.
    static SCREEN: Cell<Option<Rect>> = const { Cell::new(None) };
    /// What the popup about to show hangs off, for `scrolled` to size it by.
    static ANCHOR: Cell<Option<(Rect, f32)>> = const { Cell::new(None) };
}

/// Begin a root's drawing: what it draws is cut at `screen`, the viewport it
/// sits in, and its popups open inside it. None for a root on the window.
pub(crate) fn confine(ui: &mut egui::Ui, screen: Option<Rect>) {
    SCREEN.set(screen);
    if let Some(screen) = screen {
        ui.set_clip_rect(ui.clip_rect().intersect(screen));
    }
}

/// The viewport the root being drawn sits in; none on the window.
pub(crate) fn screen() -> Option<Rect> {
    SCREEN.get()
}

/// `popup` on the first side of `asked`, then of `alternatives` or egui's own
/// where those are none, that keeps it inside the viewport being drawn; as
/// it is on the window. `gap` is the room the popup keeps from what it hangs
/// off, as it was built with, and `margin` what it keeps from the edges of
/// the viewport, or of the window.
pub(crate) fn kept_inside<'a>(
    popup: egui::Popup<'a>,
    asked: RectAlign,
    alternatives: &[RectAlign],
    (gap, margin): (f32, f32),
) -> egui::Popup<'a> {
    let room = gap + margin;
    ANCHOR.set(popup.get_anchor_rect().map(|anchor| (anchor, room)));
    let size = popup.get_expected_size();
    sized_inside(popup, (asked, alternatives, gap, margin), size)
}

// The same with the size it last drew at, which a tooltip keeps under an id
// of its own.
fn sized_inside<'a>(
    popup: egui::Popup<'a>,
    (asked, alternatives, gap, margin): (RectAlign, &[RectAlign], f32, f32),
    size: Option<Vec2>,
) -> egui::Popup<'a> {
    // On the window egui keeps it inside itself, but for a margin.
    let window = || (margin > 0.0).then(|| popup.ctx().viewport_rect());
    let Some(screen) = SCREEN.get().or_else(window) else {
        return popup;
    };
    let screen = screen.shrink(margin);
    // Its first frame has no size yet: egui measures it, and the next one fits.
    let (Some(anchor), Some(size)) = (popup.get_anchor_rect(), size) else {
        return popup;
    };
    let egui_own: Vec<RectAlign> = asked
        .symmetries()
        .into_iter()
        .chain(RectAlign::MENU_ALIGNS)
        .collect();
    let others = if alternatives.is_empty() {
        &egui_own[..]
    } else {
        alternatives
    };
    let mut tried = std::iter::once(asked).chain(others.iter().copied());
    if let Some(best) =
        tried.find(|align| screen.contains_rect(align.align_rect(&anchor, size, gap)))
    {
        return popup.align(best).align_alternatives(&[]);
    }
    // No side has the room: the asked one, slid inside, as egui slides a
    // popup inside the window.
    let rect = moved_inside(asked.align_rect(&anchor, size, gap), screen);
    popup
        .at_position(rect.min - egui::vec2(0.0, gap))
        .align(RectAlign::BOTTOM_START)
        .align_alternatives(&[])
}

/// A popup's rows, scrolling past the larger room either side of what it hangs
/// off, so it still opens beside that and reaches its last row in a short
/// window. A submenu, which hangs off a row, scrolls at the screen's foot.
pub(crate) fn scrolled<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    // The pass that measures a popup as it opens takes its rows whole: a
    // scroll there would stop at the size egui guesses for a new area, and
    // the popup would keep that height with the room to show every row.
    if ui.is_sizing_pass() {
        return add(ui);
    }
    let screen = SCREEN.get().unwrap_or_else(|| ui.ctx().viewport_rect());
    let room = match ANCHOR.take() {
        Some((anchor, gap)) => {
            (screen.bottom() - anchor.bottom()).max(anchor.top() - screen.top()) - gap
        }
        None => screen.bottom() - ui.cursor().top(),
    };
    // The frame round the rows, top and bottom, from where the popup stands
    // this pass: where it last drew is elsewhere once it moves.
    let frame = ui
        .stack()
        .iter()
        .find(|level| level.is_area_ui())
        .map_or(ui.spacing().menu_margin.sum().y, |area| {
            2.0 * (ui.cursor().top() - area.max_rect.top()).max(0.0)
        });
    let room = (room - frame).max(ui.spacing().interact_size.y);
    // egui hands an open popup the size it last drew at, which would hold the
    // rows that come to it later at the height it opened with.
    ui.set_max_height(room);
    egui::ScrollArea::vertical()
        .max_height(room)
        .show(ui, add)
        .inner
}

/// `rect` moved the least that puts it inside `screen`, its top left kept
/// where it is larger.
fn moved_inside(rect: Rect, screen: Rect) -> Rect {
    let shift = |low: f32, high: f32, from: f32, to: f32| {
        if high > to {
            (to - high).max(from - low)
        } else {
            (from - low).max(0.0)
        }
    };
    rect.translate(egui::vec2(
        shift(rect.min.x, rect.max.x, screen.min.x, screen.max.x),
        shift(rect.min.y, rect.max.y, screen.min.y, screen.max.y),
    ))
}

/// A tooltip with `text` while the widget is hovered, kept inside the
/// viewport being drawn: egui's own `on_hover_text` where the root is on the
/// window.
pub(crate) fn hover_text(response: &egui::Response, text: &str) {
    if SCREEN.get().is_none() {
        response.clone().on_hover_text(text);
        return;
    }
    show(response, Tooltip::for_enabled(response), text);
}

/// The same while a finger holds the widget: shown whatever the pointer does.
pub(crate) fn held_text(response: &egui::Response, text: &str) {
    if SCREEN.get().is_none() {
        response.show_tooltip_text(text.to_owned());
        return;
    }
    show(response, Tooltip::for_widget(response), text);
}

/// The same over a widget that is disabled.
pub(crate) fn disabled_text(response: &egui::Response, text: &str) {
    if SCREEN.get().is_none() {
        response.clone().on_disabled_hover_text(text);
        return;
    }
    show(response, Tooltip::for_disabled(response), text);
}

fn show(response: &egui::Response, mut tip: Tooltip<'_>, text: &str) {
    let drew = response
        .ctx
        .memory(|m| m.area_rect(Tooltip::tooltip_id(response.id, 0)))
        .map(|rect| rect.size());
    tip.popup = sized_inside(
        tip.popup,
        (RectAlign::BOTTOM_START, &[], TOOLTIP_GAP, 0.0),
        drew,
    );
    let width = response.ctx.global_style().spacing.tooltip_width;
    tip.show(|ui| {
        ui.set_max_width(width);
        ui.add(egui::Label::new(text));
    });
}

/// The room egui's tooltip keeps from its widget.
const TOOLTIP_GAP: f32 = 4.0;

/// A tooltip a cursor gets by resting and a finger gets by holding.
///
/// Touch has no hover: a finger that lands is a click, and egui hides a
/// tooltip that a click preceded, so `on_hover_text` alone means a phone
/// never sees one. Held open until the finger lifts, since a long press is
/// one frame and a tooltip nobody can read is not one.
pub(crate) fn tip(response: &egui::Response, text: &str) {
    if text.is_empty() {
        return;
    }
    if !crate::widget::theme::pass_is_touch() {
        hover_text(response, text);
        return;
    }
    // Timed here rather than taken from `Response::long_touched`, which egui
    // only sets on a widget that senses a click: a tooltip's own rect senses
    // hover, and giving it a click would take the press off the control.
    let (down, now) = response.ctx.input(|i| (i.pointer.any_down(), i.time));
    let length = response
        .ctx
        .options(|options| options.input_options.max_click_duration);
    let over = response.contains_pointer();
    HELD_TIP.with(|held| {
        let mut held = held.borrow_mut();
        if !down || !over {
            if held.is_some_and(|(id, _)| id == response.id) {
                *held = None;
            }
            return;
        }
        let (_, since) = *held.get_or_insert((response.id, now));
        if held.is_some_and(|(id, _)| id != response.id) {
            *held = Some((response.id, now));
            return;
        }
        if now - since >= length {
            held_text(response, text);
        }
    });
}

/// Whether the pointer is down on a button and nothing drawn there opens for
/// a hold: a menu, a tooltip, or the whole of a line cut short.
pub(crate) fn holds_a_button(
    eng: &balaur_core::Engine,
    ctx: &egui::Context,
    placed: &[Placed],
) -> bool {
    let Some(at) = ctx.input(|input| input.pointer.press_origin()) else {
        return false;
    };
    let root = crate::widget::theme_files::theme_root(eng);
    let mut button = false;
    for (index, one) in placed.iter().enumerate() {
        if !one.visible
            || !crate::widget::arrange::drawn_at(one.entity).is_some_and(|rect| rect.contains(at))
            || crate::routing::covered_by(eng, one.entity).is_some()
        {
            continue;
        }
        let widget = &one.widget;
        let theme = crate::widget::arena::theme_at(eng, placed, index, &root);
        let look = crate::widget::arena::look_of(placed, index, &theme);
        let presses = matches!(widget.kind.as_str(), w::BUTTON | w::CHECKBOX | w::SWITCH);
        // Of what cuts its caption, only a label shows it whole for a hold.
        let shows_whole = widget.kind == w::LABEL
            && widget.egui.show_tooltip_when_elided
            && crate::widget::text::cuts(widget, &look.style);
        if shows_whole
            || !widget.context.is_empty()
            || !crate::widget::text::tooltip_shown(eng, widget, &look.style).is_empty()
        {
            return false;
        }
        button |= presses;
    }
    button
}

thread_local! {
    /// The widget a finger is resting on, and when it landed. One at a time,
    /// because one finger drives the pointer.
    static HELD_TIP: std::cell::RefCell<Option<(egui::Id, f64)>> =
        const { std::cell::RefCell::new(None) };
}
