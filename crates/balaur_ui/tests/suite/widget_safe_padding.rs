//! A box reaching under what covers the display, its content padded clear:
//! `safe_padding`, the Mac title bar's buttons, and a `viewport` previewing
//! a device.

#[allow(unused_imports, reason = "each suite uses part of the shared helpers")]
use crate::support::*;
use balaur_core::App;
use balaur_core::facts::DeviceFacts;
use balaur_core::hecs::Entity;

/// The rect a widget drew at, in design pixels.
fn drew_at(entity: Entity) -> egui::Rect {
    balaur_ui::widget_rect(entity).expect("the widget drew")
}

/// A display `size` big (the 640 by 480 the passes draw in), at a scale of one, covered by `insets` and a title
/// bar of `titlebar`.
fn display(app: &App, size: [f32; 2], insets: [f32; 4], titlebar: [f32; 3]) {
    balaur_core::facts::update_device(&app.engine, |facts: &mut DeviceFacts| {
        facts.screen_size = size;
        facts.ui_scale = 1.0;
        facts.safe_area = insets;
        facts.safe_area[1] = insets[1].max(titlebar[0]);
        facts.titlebar = titlebar;
    });
}

/// A root that lets the display's edges through, as an app drawn edge to
/// edge is: `safe_area = []`, filling the screen, laying out `kind`.
fn edge_to_edge(app: &App, kind: &str) -> Entity {
    let mut params = toml::toml! { anchor = "fill" safe_area = [] };
    params.insert("kind".into(), toml::Value::String(kind.into()));
    add_widget(app, &params.into())
}

fn drawn(app: &App) {
    let ctx = egui::Context::default();
    settle(app, &ctx);
    let _ = pass(app, &ctx, vec![]);
}

// A bar along the top reaches under the status bar, and grows by what it
// keeps its buttons clear of; the page under it starts below the bar.
#[test]
fn a_bar_reaches_under_the_notch_and_keeps_its_content_below_it() {
    let (_dir, app) = app();
    let shell = edge_to_edge(&app, "column");
    let bar = add_child_widget(
        &app,
        shell,
        "Bar",
        &toml::toml! { kind = "row" height = 64.0 safe_padding = ["left", "top", "right"] }.into(),
    );
    let title = add_child_widget(
        &app,
        bar,
        "Title",
        &toml::toml! { kind = "label" text = "Home" }.into(),
    );
    let page = add_child_widget(
        &app,
        shell,
        "Page",
        &toml::toml! { kind = "column" grow = 1.0 }.into(),
    );
    display(&app, [640.0, 480.0], [0.0, 59.0, 0.0, 34.0], [0.0; 3]);
    drawn(&app);
    let (bar, title, page) = (drew_at(bar), drew_at(title), drew_at(page));
    assert!(bar.min.y.abs() < 0.5, "the bar stops at the notch: {bar:?}");
    assert!(
        (bar.height() - 123.0).abs() < 0.5,
        "the bar did not grow by the notch: {bar:?}"
    );
    assert!(
        title.min.y >= 59.0 - 0.5,
        "the title is under the notch: {title:?}"
    );
    assert!(
        page.min.y >= bar.max.y - 0.5,
        "the page is not below the bar: {page:?}"
    );
}

// Only what covers the box where it stands: a page beside a sidebar keeps
// nothing on the sidebar's side, and the camera's side of the sidebar keeps it.
#[test]
fn a_box_away_from_the_edge_keeps_no_padding_on_that_side() {
    let (_dir, app) = app();
    let shell = edge_to_edge(&app, "row");
    let side = add_child_widget(
        &app,
        shell,
        "Side",
        &toml::toml! { kind = "column" width = 200.0 safe_padding = ["left", "bottom"] }.into(),
    );
    let entry = add_child_widget(
        &app,
        side,
        "Entry",
        &toml::toml! { kind = "label" text = "Games" }.into(),
    );
    let page = add_child_widget(
        &app,
        shell,
        "Page",
        &toml::toml! { kind = "column" grow = 1.0 safe_padding = ["left", "right", "bottom"] }
            .into(),
    );
    let body = add_child_widget(
        &app,
        page,
        "Body",
        &toml::toml! { kind = "label" text = "Words" }.into(),
    );
    display(&app, [640.0, 480.0], [59.0, 0.0, 59.0, 21.0], [0.0; 3]);
    drawn(&app);
    let (side, entry, page, body) = (drew_at(side), drew_at(entry), drew_at(page), drew_at(body));
    assert!(
        side.min.x.abs() < 0.5,
        "the sidebar stops at the island: {side:?}"
    );
    assert!(
        entry.min.x >= 59.0 - 0.5,
        "the sidebar's entry is under the island: {entry:?}"
    );
    assert!(
        (body.min.x - page.min.x).abs() < 0.5,
        "the page kept the island's padding beside the sidebar: {page:?} {body:?}"
    );
    assert!(
        body.max.x <= 640.0 - 59.0 + 0.5,
        "the page's content runs under the far side's inset: {body:?}"
    );
}

// Under a Mac's see-through title bar, a bar as tall as it with room keeps
// its content beside the window's buttons; one without room keeps it below.
#[test]
fn a_bar_under_the_title_bar_sits_beside_the_buttons_where_it_fits() {
    let place = |width: f32| {
        let (_dir, app) = app();
        let shell = edge_to_edge(&app, "column");
        let mut params = toml::toml! { kind = "row" height = 52.0 safe_padding = ["left", "top"] };
        params.insert("width".into(), toml::Value::Float(f64::from(width)));
        let bar = add_child_widget(&app, shell, "Bar", &params.into());
        let name = add_child_widget(
            &app,
            bar,
            "Name",
            &toml::toml! { kind = "column" width = 100.0 height = 20.0 }.into(),
        );
        display(&app, [640.0, 480.0], [0.0; 4], [52.0, 92.0, 0.0]);
        drawn(&app);
        (drew_at(bar), drew_at(name))
    };
    let (bar, name) = place(600.0);
    assert!(
        name.min.x >= 92.0 - 0.5,
        "the name is under the buttons: {name:?}"
    );
    assert!(
        name.min.y < 52.0,
        "the name went below a bar it fits beside: {name:?}"
    );
    assert!(
        (bar.height() - 52.0).abs() < 0.5,
        "the bar grew though it sat beside: {bar:?}"
    );
    let (bar, name) = place(150.0);
    assert!(
        name.min.y >= 52.0 - 0.5,
        "the name is under the buttons in a bar too narrow: {name:?}"
    );
    assert!(
        (bar.height() - 104.0).abs() < 0.5,
        "the bar did not grow below the title bar: {bar:?}"
    );
}

// A bar stretched across the window, its content fitting beside the buttons
// with little to spare, stays beside them frame after frame.
#[test]
fn a_stretched_bar_beside_the_buttons_stays_there() {
    let (_dir, app) = app();
    let shell = edge_to_edge(&app, "column");
    let bar = add_child_widget(
        &app,
        shell,
        "Bar",
        &toml::toml! { kind = "row" height = 52.0 safe_padding = ["left", "top"] }.into(),
    );
    let name = add_child_widget(
        &app,
        bar,
        "Name",
        &toml::toml! { kind = "column" width = 500.0 height = 20.0 }.into(),
    );
    display(&app, [640.0, 480.0], [0.0; 4], [52.0, 92.0, 0.0]);
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let mut seen = Vec::new();
    for _ in 0..4 {
        let _ = pass(&app, &ctx, vec![]);
        seen.push(drew_at(name));
    }
    assert!(
        seen.iter()
            .all(|at| at.min.y < 52.0 && at.min.x >= 92.0 - 0.5),
        "the name left the buttons' side: {seen:?}"
    );
    assert!(
        (drew_at(bar).height() - 52.0).abs() < 0.5,
        "the bar grew below the title bar"
    );
}

// A page's scroll reaching both sides of a phone held sideways stays at the
// edges and keeps what it scrolls clear of the island and its mirror.
#[test]
fn a_scroll_pads_what_it_holds_and_not_its_box() {
    let (_dir, app) = app();
    let shell = edge_to_edge(&app, "column");
    let scroll = add_child_widget(
        &app,
        shell,
        "Scroll",
        &toml::toml! { kind = "scroll" grow = 1.0 safe_padding = ["left", "right", "bottom"] }
            .into(),
    );
    let page = add_child_widget(
        &app,
        scroll,
        "Page",
        &toml::toml! { kind = "column" }.into(),
    );
    let line = add_child_widget(
        &app,
        page,
        "Line",
        &toml::toml! { kind = "label" text = "Ahoy" }.into(),
    );
    display(&app, [640.0, 480.0], [59.0, 0.0, 59.0, 21.0], [0.0; 3]);
    drawn(&app);
    let (scroll, page, line) = (drew_at(scroll), drew_at(page), drew_at(line));
    assert!(
        scroll.min.x.abs() < 0.5 && (scroll.max.x - 640.0).abs() < 0.5,
        "the scroll left the display's edges: {scroll:?}"
    );
    assert!(
        line.min.x >= 59.0 - 0.5 && page.max.x <= 640.0 - 59.0 + 0.5,
        "what the scroll holds is under the island: {page:?} {line:?}"
    );
}

// A viewport previewing an iPhone holds the phone's screen, as large as
// fits, and keeps what sits in it clear of the island as the phone would,
// whatever the window around it does.
#[test]
fn a_viewport_previewing_a_device_keeps_its_roots_clear_of_the_island() {
    let (_dir, app) = app();
    let screen = add_widget(
        &app,
        &toml::toml! { kind = "viewport" x = 100.0 y = 50.0 width = 393.0 height = 426.0 device = "iphone" }
            .into(),
    );
    let page = add_child_widget(
        &app,
        screen,
        "Page",
        &toml::toml! { kind = "column" anchor = "fill" }.into(),
    );
    let line = add_child_widget(
        &app,
        page,
        "Line",
        &toml::toml! { kind = "label" text = "Ahoy" }.into(),
    );
    display(&app, [640.0, 480.0], [0.0; 4], [0.0; 3]);
    drawn(&app);
    // The phone at half its size: 196.5 by 426, in the middle of the box.
    let (page, line) = (drew_at(page), drew_at(line));
    assert!(
        (page.width() - 196.5).abs() < 1.0 && (page.min.x - 198.25).abs() < 1.0,
        "the screen is not the phone's shape in the middle of the box: {page:?}"
    );
    assert!(
        line.min.y >= 50.0 + 29.5 - 0.5,
        "the page is under the previewed island: {line:?}"
    );
}
