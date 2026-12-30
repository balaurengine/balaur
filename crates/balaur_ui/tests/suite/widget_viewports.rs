//! Widgets in a viewport: placed, sized, clipped and classed against it
//! rather than against the window.

#[allow(unused_imports, reason = "each suite uses part of the shared helpers")]
use crate::support::*;
use balaur_core::App;
use balaur_core::hecs::Entity;
use egui::pos2;

/// Text the pass drew, in draw order.
fn drew_texts(out: &egui::FullOutput) -> Vec<String> {
    out.shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::epaint::Shape::Text(text) => Some(text.galley.text().to_string()),
            _ => None,
        })
        .collect()
}

/// A viewport at (300, 200), 100 by 100, with `hud` in it, and `chrome` on the
/// window beside it: an editor's stage and its own shell.
fn screen_and_window(app: &App) -> (Entity, Entity, Entity) {
    let screen = add_widget(
        app,
        &toml::toml! { kind = "viewport" x = 300.0 y = 200.0 width = 100.0 height = 100.0 }.into(),
    );
    let hud = add_child_widget(
        app,
        screen,
        "Hud",
        &toml::toml! { kind = "panel" text = "hud" x = 0.0 y = 0.0 width = 40.0 height = 20.0 }
            .into(),
    );
    let chrome = add_widget(
        app,
        &toml::toml! { kind = "panel" text = "chrome" x = 0.0 y = 0.0 width = 40.0 height = 20.0 }
            .into(),
    );
    (screen, hud, chrome)
}

// A widget in a viewport is placed against it as a root is against the
// window; one beside it keeps the window.
#[test]
fn a_widget_in_a_viewport_is_placed_against_the_viewport() {
    let (_dir, app) = app();
    let (_screen, hud, chrome) = screen_and_window(&app);
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let rect = |entity: Entity| {
        ctx.memory(|m| m.area_rect(egui::Id::unique(("balaur-widget", entity))))
            .expect("it drew")
    };
    assert!(
        (rect(hud).min - pos2(300.0, 200.0)).length() < 1.0,
        "the hud is not at the viewport's corner: {:?}",
        rect(hud)
    );
    assert!(
        rect(chrome).min.x < 10.0,
        "a root beside the viewport moved with it: {:?}",
        rect(chrome)
    );
}

// A viewport with no size is a screen that is off: what is in it draws
// nothing, and the window's roots draw as before.
#[test]
fn a_viewport_with_no_size_draws_nothing_in_it() {
    let (_dir, app) = app();
    let (screen, _hud, _chrome) = screen_and_window(&app);
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let before = drew_texts(&pass(&app, &ctx, vec![]));
    assert!(
        before.iter().any(|t| t == "hud"),
        "control: the hud drew: {before:?}"
    );
    let zero = toml::Value::Float(0.0);
    balaur::components::set_property(&app.engine, screen, "widget", "width", &zero).unwrap();
    settle(&app, &ctx);
    let after = drew_texts(&pass(&app, &ctx, vec![]));
    assert!(
        after.iter().any(|t| t == "chrome") && !after.iter().any(|t| t == "hud"),
        "a viewport with no size still drew what is in it: {after:?}"
    );
}

// What runs past a viewport's edge is cut there, and a click past the edge
// reaches nothing in it.
#[test]
fn a_widget_past_a_viewports_edge_is_clipped_and_takes_no_click() {
    let (_dir, mut app) = app();
    let screen = add_widget(
        &app,
        &toml::toml! { kind = "viewport" x = 100.0 y = 100.0 width = 100.0 height = 100.0 }.into(),
    );
    let strip = add_child_widget(
        &app,
        screen,
        "Strip",
        &toml::toml! { kind = "row" x = 0.0 y = 0.0 width = 300.0 height = 30.0 }.into(),
    );
    let inside = add_child_widget(
        &app,
        strip,
        "Inside",
        &toml::toml! { kind = "button" text = "in" width = 60.0 height = 30.0 }.into(),
    );
    let _gap = add_child_widget(
        &app,
        strip,
        "Gap",
        &toml::toml! { kind = "row" width = 120.0 height = 30.0 }.into(),
    );
    let outside = add_child_widget(
        &app,
        strip,
        "Outside",
        &toml::toml! { kind = "button" text = "out" width = 60.0 height = 30.0 }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let click_on = |app: &mut App, entity: Entity| {
        let at = balaur_ui::widget_rect(entity).expect("laid out").center();
        pass(app, &ctx, press(at, true));
        pass(app, &ctx, press(at, false));
        consume_input(app);
    };
    click_on(&mut app, inside);
    assert!(
        clicked(&app, inside),
        "control: a button inside the viewport takes a click"
    );
    let out_at = balaur_ui::widget_rect(outside).expect("laid out");
    assert!(
        out_at.min.x >= 200.0,
        "control: the second button is past the edge: {out_at:?}"
    );
    click_on(&mut app, outside);
    assert!(
        !clicked(&app, outside),
        "a button past the viewport's edge took a click"
    );
    let out = pass(&app, &ctx, vec![]);
    assert!(
        !out.shapes.is_empty(),
        "control: the viewport's widgets drew"
    );
    let past: Vec<egui::Rect> = out
        .shapes
        .iter()
        .map(|shape| shape.clip_rect)
        .filter(|clip| clip.max.x > 200.5)
        .collect();
    assert!(
        past.is_empty(),
        "shapes drew past the viewport's right edge: {past:?}"
    );
}

// A dialog in a viewport opens inside it, not in the middle of the window.
#[test]
fn a_dialog_in_a_viewport_opens_inside_it() {
    let (_dir, app) = app();
    let screen = add_widget(
        &app,
        &toml::toml! { kind = "viewport" x = 500.0 y = 300.0 width = 200.0 height = 160.0 }.into(),
    );
    let dialog = add_child_widget(
        &app,
        screen,
        "Ask",
        &toml::toml! { kind = "dialog" text = "sure?" width = 80.0 height = 40.0 widget_window = { open = true } }
            .into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let drawn = ctx
        .memory(|m| m.area_rect(egui::Id::unique(("balaur-widget", dialog))))
        .expect("the dialog drew");
    let viewport = egui::Rect::from_min_size(pos2(500.0, 300.0), egui::vec2(200.0, 160.0));
    assert!(
        viewport.expand(1.0).contains_rect(drawn),
        "the dialog left its viewport: {drawn:?}"
    );
}

// Two viewports of different widths each lay out as their own size: a label's
// `[narrow]` table answers in the narrow one, its `[medium]` in the other.
#[test]
fn each_viewport_picks_its_own_class() {
    let (_dir, app) = app();
    let label: toml::Value = toml::toml! {
        kind = "label" text = "x" x = 10.0 y = 10.0 width = 40.0
        narrow = { width = 120.0 }
        medium = { width = 200.0 }
    }
    .into();
    let thin = add_widget(
        &app,
        &toml::toml! { kind = "viewport" x = 0.0 y = 0.0 width = 300.0 height = 100.0 }.into(),
    );
    let small = add_child_widget(&app, thin, "Thin", &label);
    let broad = add_widget(
        &app,
        &toml::toml! { kind = "viewport" x = 0.0 y = 200.0 width = 620.0 height = 100.0 }.into(),
    );
    let middling = add_child_widget(&app, broad, "Broad", &label);
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    pass(&app, &ctx, vec![]);
    pass(&app, &ctx, vec![]);
    let width = |entity: Entity| balaur_ui::widget_rect(entity).expect("drawn").width();
    assert!(
        (width(small) - 120.0).abs() < 1.0,
        "the thin viewport's label took its narrow width: {}",
        width(small)
    );
    assert!(
        (width(middling) - 200.0).abs() < 1.0,
        "the broad viewport's label took its medium width: {}",
        width(middling)
    );
}

// A line is read against the viewport a widget sits in, not the window.
#[test]
fn hide_narrower_reads_the_viewport_a_widget_sits_in() {
    let (_dir, app) = app();
    let label: toml::Value =
        toml::toml! { kind = "label" text = "x" x = 10.0 y = 10.0 width = 40.0 hide_narrower = 400.0 }
            .into();
    let thin = add_widget(
        &app,
        &toml::toml! { kind = "viewport" x = 0.0 y = 0.0 width = 300.0 height = 100.0 }.into(),
    );
    let hidden = add_child_widget(&app, thin, "Thin", &label);
    let broad = add_widget(
        &app,
        &toml::toml! { kind = "viewport" x = 0.0 y = 200.0 width = 620.0 height = 100.0 }.into(),
    );
    let shown = add_child_widget(&app, broad, "Broad", &label);
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    pass(&app, &ctx, vec![]);
    pass(&app, &ctx, vec![]);
    assert!(
        balaur_ui::widget_rect(shown).is_some(),
        "control: the label in the broad viewport draws"
    );
    assert!(
        balaur_ui::widget_rect(hidden).is_none(),
        "the label in a viewport narrower than its line still draws"
    );
}

// A menu told to keep 40 from the screen's edges slides in by them, its
// frame ending there and no further in.
#[test]
fn a_menu_keeps_its_margin_from_the_screens_edge() {
    let (_dir, app) = app();
    let params = toml::toml! {
        kind = "menu" text = "Me" x = 590.0 y = 10.0 width = 40.0
        widget_menu = { placement = "below_end", popup_margin = 40.0 }
    };
    let host = add_widget(&app, &params.into());
    let row = toml::toml! { kind = "button" text = "row" width = 173.0 height = 22.0 };
    add_child_widget(&app, host, "R0", &row.into());
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let at = root_rect(&ctx, host).center();
    pass(&app, &ctx, press(at, true));
    pass(&app, &ctx, press(at, false));
    pass(&app, &ctx, vec![]);
    let open = pass(&app, &ctx, vec![]);
    let rows = crate::widget_menus::rows_drawn(&open, 173.0).expect("the menu did not open");
    assert!(
        (580.0..=600.5).contains(&rows.max.x),
        "the rows at {rows:?} do not end at the margin, 600"
    );
}
