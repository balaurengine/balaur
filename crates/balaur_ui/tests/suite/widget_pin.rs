//! A `widget_pin`ned root stands with its `anchor` on the point the renderer
//! hands the layer, `constrain`ed inside the `view` it is seen in, and is
//! not drawn while it has none.

use balaur_core::App;
use balaur_core::hecs::Entity;

use crate::support::{add_widget, app, pass, settle};

/// A 200 by 100 view at the top left, and a 40 by 30 root pinned by its
/// bottom middle, `constrain`ed or not.
fn pinned(app: &App, constrain: bool) -> (Entity, Entity) {
    let view = add_widget(
        app,
        &toml::toml! { kind = "view" x = 0.0 y = 0.0 width = 200.0 height = 100.0 }.into(),
    );
    let root = add_widget(
        app,
        &toml::toml! {
            kind = "panel" anchor = "center_bottom" x = 0.0 y = 0.0 width = 40.0 height = 30.0
            constrain = constrain
            widget_pin = { node = "../Mast", camera = "../Camera" }
        }
        .into(),
    );
    (view, root)
}

fn rect_at(root: Entity, at: [f32; 2]) -> bool {
    balaur_ui::widget_rect(root)
        .is_some_and(|rect| (rect.min.x - at[0]).abs() < 0.5 && (rect.min.y - at[1]).abs() < 0.5)
}

#[test]
fn a_pinned_root_is_not_drawn_until_its_point_is_known() {
    let (_dir, app) = app();
    let (_, root) = pinned(&app, false);
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    assert!(
        balaur_ui::widget_rect(root).is_none(),
        "drawn with no point"
    );
}

#[test]
fn a_pinned_root_stands_its_anchor_on_its_point() {
    let (_dir, app) = app();
    let (view, root) = pinned(&app, false);
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    balaur_ui::set_pins(&app.engine, [(root, [100.0, 80.0], view)]);
    pass(&app, &ctx, vec![]);
    pass(&app, &ctx, vec![]);
    assert!(
        rect_at(root, [80.0, 50.0]),
        "{:?}",
        balaur_ui::widget_rect(root)
    );
    balaur_ui::set_pins(&app.engine, [(root, [190.0, 80.0], view)]);
    pass(&app, &ctx, vec![]);
    pass(&app, &ctx, vec![]);
    assert!(
        rect_at(root, [170.0, 50.0]),
        "{:?}",
        balaur_ui::widget_rect(root)
    );
}

#[test]
fn a_constrained_pin_is_held_inside_its_view() {
    let (_dir, app) = app();
    let (view, root) = pinned(&app, true);
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    balaur_ui::set_pins(&app.engine, [(root, [190.0, 10.0], view)]);
    pass(&app, &ctx, vec![]);
    pass(&app, &ctx, vec![]);
    assert!(
        rect_at(root, [160.0, 0.0]),
        "{:?}",
        balaur_ui::widget_rect(root)
    );
}
