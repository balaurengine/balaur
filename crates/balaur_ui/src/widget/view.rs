//! The `view` kind: the picture a `camera2d` naming the widget as its `view`
//! renders, drawn across the widget's box. The renderer renders it into a
//! texture of the box's size before the frame is presented and hands the
//! layer its id ([`crate::set_view_texture`]); the layer draws it where the
//! layout put the widget, under whatever is laid over it.

use balaur_core::Engine;
use balaur_core::hecs::Entity;
use balaur_script::Value;
use rustc_hash::FxHashMap;

use crate::vocabulary::keys as k;
use crate::vocabulary::words::view_pointer as vp;

/// Each `view` widget's texture, by its node.
#[derive(Default)]
pub(crate) struct ViewTextures(pub(crate) FxHashMap<Entity, egui::TextureId>);

/// What the pointer did on a `view`: a click, which says `view_clicked`, or
/// the pointer over it, a press dragged, its wheel and a pinch, which say
/// `view_pointer` with what it carries.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) enum Pointed {
    Click([f32; 2]),
    Over(Value),
}

/// A `view` across the box the layout gave it, sensing a click where one is
/// heard: `pointer_click`, and `view_clicked` where it landed; and where its
/// `view_pointer` is heard, the pointer over it, its wheel, which it takes
/// from the page it scrolls in unless `wheel_through`, and a pinch.
pub(crate) fn view(ui: &mut egui::Ui, at: &mut crate::widget::layer::Painting<'_>, index: usize) {
    let placed = &at.arena[index];
    let (entity, widget) = (placed.entity, &placed.widget);
    let size = crate::widget::arrange::solved_of(widget, &at.style(index), at.assigned);
    // A press held and moved past egui's threshold is a drag, and never also
    // a click.
    let sense = match (widget.hears_click, widget.hears_pointer) {
        (_, true) => egui::Sense::click_and_drag(),
        (true, false) => egui::Sense::click(),
        (false, false) => egui::Sense::hover(),
    };
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let radius = at.style(index).corner(rect, 0.0);
    paint(at.eng, ui, entity, rect, radius);
    crate::widget::arrange::record_view(entity, ui.layer_id());
    // The pointer reaches the view where it is drawn, moved as what holds
    // it was last frame, as `view_point` finds its points.
    let reach = crate::widget::arrange::view_reach(entity, rect);
    let id = crate::widget::layer::sensor_id(ui, "balaur-view", entity);
    let response = ui.interact(reach, id, widget.sense(sense));
    let on = |point: Option<egui::Pos2>| {
        point
            .and_then(|point| crate::widget::arrange::view_point_in(entity, point))
            .is_some_and(|point| rect.contains(point))
    };
    let mut said = Vec::new();
    if let Some(point) = response
        .interact_pointer_pos()
        .filter(|point| widget.hears_click && response.clicked() && on(Some(*point)))
    {
        at.clicked.push(entity);
        said.push(Pointed::Click(point.into()));
    }
    let over = response.contains_pointer() && on(ui.input(|i| i.pointer.hover_pos()));
    let hears = widget.hears_pointer && !widget.pointer_through;
    // Held past the view's edge: the drag is the view's until the press ends.
    let dragged = hears && response.dragged();
    if dragged && response.drag_delta() != egui::Vec2::ZERO {
        said.push(Pointed::Over(drag(ui, &response)));
    }
    if hears && over {
        said.extend(
            pointed(ui, dragged, widget.wheel_through)
                .into_iter()
                .map(Pointed::Over),
        );
    }
    at.edits.extend(
        said.into_iter()
            .map(|said| (entity, crate::widget::layer::Edit::View(said))),
    );
}

/// A press dragged over a view this pass: where the pointer is, where the
/// press began, and how far it moved since the last pass.
fn drag(ui: &egui::Ui, response: &egui::Response) -> Value {
    // Read before the input lock: the response reads it too.
    let delta = response.drag_delta();
    ui.input(|i| {
        let at = i.pointer.interact_pos().unwrap_or_default();
        let start = i.pointer.press_origin().unwrap_or(at);
        let moved = [
            (vp::START, Value::Vec2([start.x, start.y])),
            (vp::DELTA, Value::Vec2([delta.x, delta.y])),
        ];
        pointer(vp::DRAG, at, i.modifiers, moved)
    })
}

/// What the pointer over a view did this pass: moved, unless it `dragged`,
/// turned the wheel, pinched; a pass's turns said once, summed for each unit,
/// and its pinches once, their factors multiplied. The wheel is taken from
/// whatever scrolls around the view, which reads what is left once the view
/// has drawn, unless the view leaves it `through`.
fn pointed(ui: &mut egui::Ui, dragged: bool, through: bool) -> Vec<Value> {
    ui.input_mut(|i| {
        let at = i.pointer.hover_pos().unwrap_or_default();
        let held = i.modifiers;
        let mut said = Vec::new();
        if !dragged
            && i.events
                .iter()
                .any(|event| matches!(event, egui::Event::PointerMoved(_)))
        {
            said.push(pointer(vp::MOVE, at, held, []));
        }
        let mut turns: Vec<(&str, egui::Vec2, egui::Modifiers)> = Vec::new();
        let mut pinch: Option<(egui::Pos2, f32)> = None;
        for event in &i.events {
            match event {
                egui::Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                    ..
                } => {
                    let unit = match unit {
                        egui::MouseWheelUnit::Point => vp::PIXEL,
                        egui::MouseWheelUnit::Line => vp::LINE,
                        egui::MouseWheelUnit::Page => vp::PAGE,
                    };
                    // The keys held as the wheel last turned, which the turn carries.
                    match turns.iter_mut().find(|(was, ..)| *was == unit) {
                        Some((_, sum, keys)) => {
                            *sum += *delta;
                            *keys = *modifiers;
                        }
                        None => turns.push((unit, *delta, *modifiers)),
                    }
                }
                egui::Event::Zoom(scale) => {
                    pinch = Some((at, pinch.map_or(1.0, |(_, was)| was) * scale));
                }
                _ => {}
            }
        }
        if let Some(touch) = i
            .multi_touch()
            .filter(|touch| (touch.zoom_delta - 1.0).abs() > f32::EPSILON)
        {
            let was = pinch.map_or(1.0, |(_, was)| was);
            pinch = Some((touch.center_pos, was * touch.zoom_delta));
        }
        for (unit, delta, keys) in turns {
            let turned = [
                (vp::TURN, Value::Vec2([delta.x, delta.y])),
                (vp::UNIT, Value::Str(unit.to_owned())),
            ];
            said.push(pointer(vp::WHEEL, at, keys, turned));
        }
        if let Some((point, scale)) = pinch {
            let scale = [(k::SCALE, Value::Num(f64::from(scale)))];
            said.push(pointer(vp::PINCH, point, held, scale));
        }
        // The wheel over the view is the view's: the page around it scrolls
        // by none of it while the pointer stays over the view, nor by what
        // egui spreads a turn over the frames after; a view that leaves it
        // through lets the page scroll as well.
        if !through {
            i.smooth_scroll_delta = egui::Vec2::ZERO;
        }
        said
    })
}

/// What `view_pointer` carries: what the pointer did, where, the keys held,
/// and what else the doing says.
fn pointer<const N: usize>(
    what: &str,
    at: egui::Pos2,
    held: egui::Modifiers,
    rest: [(&str, Value); N],
) -> Value {
    use crate::vocabulary::words as w;
    let mut said = vec![
        (vp::WHAT.into(), Value::Str(what.to_owned())),
        (w::AT.into(), Value::Vec2([at.x, at.y])),
        (w::SHIFT.into(), Value::Bool(held.shift)),
        (w::CTRL.into(), Value::Bool(held.ctrl)),
        (w::ALT.into(), Value::Bool(held.alt)),
        (w::CMD.into(), Value::Bool(held.command)),
    ];
    said.extend(rest.map(|(key, value)| (key.into(), value)));
    Value::Map(said)
}

/// The view's picture across `rect`, its corners cut round by `radius`.
fn paint(eng: &Engine, ui: &egui::Ui, entity: Entity, rect: egui::Rect, radius: f32) {
    let Some(texture) = eng
        .try_resource::<ViewTextures>()
        .and_then(|views| views.borrow().0.get(&entity).copied())
    else {
        return;
    };
    let whole = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    let tint = egui::Color32::WHITE;
    let picture = if radius > 0.0 {
        crate::widget::paint::rounded_picture(texture, rect, whole, tint, radius)
    } else {
        crate::widget::paint::picture(texture, rect, whole, tint)
    };
    crate::widget::paint::Brush::of(ui).add(picture);
}
