//! What a `drags_window` widget asks of the OS window. The UI cannot reach
//! the window; the windowed backend takes the request after each pass.

use balaur_core::Engine;

use crate::widget::layer::Painting;

/// A press on a `drags_window` widget's box that no child took.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowGesture {
    /// The pointer moved while held: the window follows it until release.
    Drag,
    /// What a double-click on the system's own title bar does.
    DoubleClick,
}

#[derive(Default)]
struct Asked(Option<WindowGesture>);

fn hand_over(eng: &Engine, gesture: WindowGesture) {
    match eng.try_resource::<Asked>() {
        Some(asked) => asked.borrow_mut().0 = Some(gesture),
        None => eng.insert_resource(Asked(Some(gesture))),
    }
}

/// The gesture the last pass heard, once.
pub fn take_window_gesture(eng: &Engine) -> Option<WindowGesture> {
    eng.try_resource::<Asked>()?.borrow_mut().0.take()
}

/// A `drags_window` widget: sensed before its children are drawn, so a
/// child's own click wins. egui hands a drag to whatever senses one under the
/// pointer, a click-only button not among them, so a press on any child that
/// takes presses is left to that child here.
pub(crate) fn sensor(ui: &egui::Ui, at: &Painting<'_>, index: usize) {
    let placed = &at.arena[index];
    if !placed.widget.drags_window || placed.widget.disabled {
        return;
    }
    let id = crate::widget::layer::sensor_id(ui, "balaur-window-drag", placed.entity);
    let held = ui.interact(ui.max_rect(), id, egui::Sense::click_and_drag());
    let gesture = if held.drag_started() {
        crate::WindowGesture::Drag
    } else if held.double_clicked() {
        crate::WindowGesture::DoubleClick
    } else {
        return;
    };
    let origin = ui.input(|i| i.pointer.press_origin());
    if origin.is_some_and(|origin| child_takes(at, index, origin)) {
        return;
    }
    hand_over(at.eng, gesture);
}

/// Whether a widget under `index` that answers a press sits at `point`.
fn child_takes(at: &Painting<'_>, index: usize, point: egui::Pos2) -> bool {
    at.arena[index].children.iter().any(|&child| {
        let placed = &at.arena[child];
        let widget = &placed.widget;
        let here = at
            .rects
            .get(&child)
            .is_some_and(|rect| rect.contains(point));
        let answers = !widget.pointer_through
            && placed.visible
            && (!crate::widget::arena::passive(widget) || widget.hears_click);
        here && (answers || child_takes(at, child, point))
    })
}
