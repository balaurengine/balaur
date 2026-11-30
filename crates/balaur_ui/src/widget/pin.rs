//! `widget_pin`: a root held to a node of the 2D world as a camera drawing
//! into a `view` shows it, as a CSS box positioned at a projected point. The
//! renderer finds each pinned root's point every frame ([`crate::set_pins`]);
//! the layer places the root's `anchor` there, `x` and `y` in from it.

use balaur_core::Engine;
use balaur_core::components::derived::Component;
use balaur_core::hecs::Entity;
use egui::{Align2, Pos2, Rect};
use rustc_hash::FxHashMap;

use crate::widget::node::Widget;

/// Holds a root widget to a node of the 2D world, where `camera` draws it into its `view`: the root's `anchor` sits on that point, `x` and `y` in from it, and follows it every frame. A `constrain`ed one stays inside the view. Not drawn while the point is unknown: no window, or a view not drawn yet.
#[derive(Clone, PartialEq, Component)]
#[component(
    name = "widget_pin",
    tags = [balaur_core::components::tag::UI],
    expects = [<crate::widget::properties::SharedProperties as Component>::NAME],
)]
pub struct WidgetPin {
    /// The node held to, by its path from this one: where its origin is drawn
    #[property(node)]
    pub node: String,
    /// The `camera2d` it is seen through, by its path from this one: one drawing into a `view`
    #[property(node)]
    pub camera: String,
}

/// Where a pinned root's node is drawn, in the window's design pixels, and
/// the `view` it is drawn in.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Pinned {
    pub(crate) at: Pos2,
    pub(crate) view: Entity,
}

/// Each pinned root's point this frame, by its node.
#[derive(Default)]
pub(crate) struct Pins(pub(crate) FxHashMap<Entity, Pinned>);

/// Hand the layer every pinned root's point: one missing is not drawn. A
/// point that moved owes the loop a pass, lazy or not.
pub(crate) fn set(eng: &Engine, points: FxHashMap<Entity, Pinned>) {
    if eng.try_resource::<Pins>().is_none() {
        eng.insert_resource(Pins::default());
    }
    let pins = eng.resource::<Pins>();
    let moved = pins.borrow().0 != points;
    if moved {
        pins.borrow_mut().0 = points;
        crate::pacing::ask(eng);
    }
}

/// Where a root goes, by its `widget_pin`.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Frame {
    /// Not pinned: placed as any root is.
    Free,
    /// Pinned, with no point yet: not drawn.
    Unknown,
    /// Pinned: at this position, by this corner.
    At(Pos2, Align2),
}

impl Frame {
    /// Its pinned place, else `free`, where the root's own anchor puts it.
    pub(crate) fn or(self, free: (Pos2, Align2)) -> (Pos2, Align2) {
        match self {
            Self::At(pos, align) => (pos, align),
            Self::Free | Self::Unknown => free,
        }
    }
}

pub(crate) fn frame(eng: &Engine, entity: Entity, widget: &Widget) -> Frame {
    if eng.world().get::<&WidgetPin>(entity).is_err() {
        return Frame::Free;
    }
    let pinned = eng
        .try_resource::<Pins>()
        .and_then(|pins| pins.borrow().0.get(&entity).copied());
    match pinned {
        Some(pinned) => {
            let (pos, align) = placed(entity, widget, pinned);
            Frame::At(pos, align)
        }
        None => Frame::Unknown,
    }
}

/// The root's `anchor` on the point, `x` and `y` in from it; held inside its
/// view's drawn box where it is `constrain`ed.
fn placed(entity: Entity, widget: &Widget, pinned: Pinned) -> (Pos2, Align2) {
    let (pos, align) =
        crate::widget::anchor::root_placement(widget, Rect::from_min_max(pinned.at, pinned.at));
    let within = crate::widget::arrange::drawn_at(pinned.view)
        .map(|rect| crate::widget::arrange::view_reach(pinned.view, rect));
    let Some(within) = within.filter(|_| widget.egui.constrain) else {
        return (pos, align);
    };
    let stated = crate::widget::arrange::stated_of(widget);
    let size = if stated.x > 0.0 && stated.y > 0.0 {
        stated
    } else {
        crate::widget::arrange::drawn_size(entity).unwrap_or(egui::Vec2::ZERO)
    };
    let rect = align.anchor_size(pos, size);
    (pos + held_inside(rect, within), align)
}

/// How far `rect` moves to lie inside `within`: to its start on an axis it
/// is longer along.
fn held_inside(rect: Rect, within: Rect) -> egui::Vec2 {
    let axis = |min: f32, max: f32, lo: f32, hi: f32| {
        if max > hi {
            (hi - max).max(lo - min)
        } else {
            (lo - min).max(0.0)
        }
    };
    egui::vec2(
        axis(rect.min.x, rect.max.x, within.min.x, within.max.x),
        axis(rect.min.y, rect.max.y, within.min.y, within.max.y),
    )
}

#[cfg(test)]
mod tests {
    use super::held_inside;
    use egui::{Rect, pos2, vec2};

    #[test]
    fn a_box_past_an_edge_moves_back_inside() {
        let within = Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 50.0));
        let past = Rect::from_min_size(pos2(90.0, -10.0), vec2(20.0, 20.0));
        assert_eq!(held_inside(past, within), vec2(-10.0, 10.0));
        let inside = Rect::from_min_size(pos2(10.0, 10.0), vec2(20.0, 20.0));
        assert_eq!(held_inside(inside, within), vec2(0.0, 0.0));
    }

    #[test]
    fn a_box_longer_than_the_room_keeps_its_start_inside() {
        let within = Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 50.0));
        let long = Rect::from_min_size(pos2(-30.0, 0.0), vec2(160.0, 20.0));
        assert_eq!(held_inside(long, within), vec2(30.0, 0.0));
    }
}
