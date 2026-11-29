//! The controls and containers past the first nine kinds: what they write
//! back, where they put their children, and what a dialog keeps out.

#[allow(unused_imports, reason = "each suite uses part of the shared helpers")]
use crate::support::*;
use balaur_core::hecs::Entity;
use egui::pos2;

#[test]
fn a_check_flips_on_click_and_reads_back() {
    let (_dir, mut app) = app();
    let params = toml::toml! { kind = "checkbox" text = "Music" x = 0.0 y = 0.0 };
    let entity = add_widget(&app, &params.into());
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    assert!(
        !balaur::components::has(&app.engine, entity, "widget_check"),
        "a check that states nothing is clear, and carries nothing beside it"
    );
    let target = pos2(8.0, 8.0);
    pass(&app, &ctx, press(target, true));
    pass(&app, &ctx, press(target, false));
    consume_input(&mut app);
    assert_eq!(
        beside_property(&app, entity, "widget_check", "checked"),
        toml::Value::Boolean(true),
        "the click did not tick the box"
    );
    assert!(
        clicked(&app, entity),
        "a check reports its click like a button"
    );
    pass(&app, &ctx, press(target, true));
    pass(&app, &ctx, press(target, false));
    consume_input(&mut app);
    assert_eq!(
        beside_property(&app, entity, "widget_check", "checked"),
        toml::Value::Boolean(false)
    );
}

#[test]
fn a_slider_click_writes_where_it_landed() {
    let (_dir, mut app) = app();
    let params = toml::toml! { kind = "slider" x = 0.0 y = 0.0 width = 200.0 widget_range = { min = 0.0, max = 10.0 }   };
    let entity = add_widget(&app, &params.into());
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let target = pos2(150.0, 10.0);
    pass(&app, &ctx, press(target, true));
    pass(&app, &ctx, press(target, false));
    consume_input(&mut app);
    let value =
        balaur_core::components::as_f64(&beside_property(&app, entity, "widget_range", "value"))
            .unwrap();
    assert!(
        value > 5.0 && value <= 10.0,
        "a click past the middle lands high: {value}"
    );
}

#[test]
fn a_drag_value_shows_its_number_and_takes_a_drag() {
    let (_dir, mut app) = app();
    let params = toml::toml! { kind = "number_field" x = 0.0 y = 0.0 width = 90.0 widget_range = { value = 2.0, step = 1.0 }   };
    let entity = add_widget(&app, &params.into());
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let shown = texts(&pass(&app, &ctx, vec![]));
    assert!(
        shown.iter().any(|(t, _)| t.contains('2')),
        "the number is drawn: {shown:?}"
    );
    let at = pos2(40.0, 10.0);
    pass(&app, &ctx, press(at, true));
    pass(
        &app,
        &ctx,
        vec![egui::Event::PointerMoved(pos2(at.x + 40.0, at.y))],
    );
    pass(&app, &ctx, press(pos2(at.x + 40.0, at.y), false));
    consume_input(&mut app);
    let value =
        balaur_core::components::as_f64(&beside_property(&app, entity, "widget_range", "value"))
            .unwrap();
    assert!(value > 2.0, "dragging right raises it: {value}");
}

#[test]
fn a_number_outside_its_range_stays_until_the_reader_moves_it() {
    let (_dir, mut app) = app();
    let params = toml::toml! { kind = "number_field" x = 0.0 y = 0.0 width = 90.0 widget_range = { value = -24.0, min = 0.0, max = 100.0, step = 1.0 }     };
    let entity = add_widget(&app, &params.into());
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    for _ in 0..3 {
        pass(&app, &ctx, vec![]);
        consume_input(&mut app);
    }
    assert_eq!(
        balaur_core::components::as_f64(&beside_property(&app, entity, "widget_range", "value")),
        Some(-24.0),
        "nobody touched it, so nothing clamped it"
    );
    let at = pos2(40.0, 10.0);
    pass(&app, &ctx, press(at, true));
    pass(
        &app,
        &ctx,
        vec![egui::Event::PointerMoved(pos2(at.x + 40.0, at.y))],
    );
    pass(&app, &ctx, press(pos2(at.x + 40.0, at.y), false));
    consume_input(&mut app);
    let value =
        balaur_core::components::as_f64(&beside_property(&app, entity, "widget_range", "value"))
            .unwrap();
    assert!(
        (0.0..=100.0).contains(&value),
        "a drag lands inside the range: {value}"
    );
}

#[test]
fn a_text_area_keeps_the_newlines_a_field_would_drop() {
    let (_dir, mut app) = app();
    let params = toml::toml! { kind = "text_area" x = 0.0 y = 0.0 width = 200.0 height = 80.0 text = "one\ntwo" };
    let entity = add_widget(&app, &params.into());
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    pass(&app, &ctx, vec![]);
    consume_input(&mut app);
    assert_eq!(
        property(&app, entity, "text"),
        toml::Value::String("one\ntwo".into()),
        "the second line survives the pass"
    );
    let mut downs: Vec<f32> = glyphs(&pass(&app, &ctx, vec![]))
        .iter()
        .map(|(at, _)| at.center().y)
        .collect();
    downs.sort_by(f32::total_cmp);
    let rows = 1 + downs.windows(2).filter(|w| w[1] - w[0] > 6.0).count();
    assert_eq!(downs.len(), 6, "every letter of both lines is drawn");
    assert_eq!(rows, 2, "one line under the other: {downs:?}");
}

#[test]
fn a_color_swatch_keeps_what_the_scene_gave_it() {
    let (_dir, mut app) = app();
    let params = toml::toml! { kind = "color_picker" x = 0.0 y = 0.0 widget_color_picker = { picked_color = [1.0, 0.0, 0.0, 1.0] } };
    let entity = add_widget(&app, &params.into());
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    pass(&app, &ctx, vec![]);
    consume_input(&mut app);
    let held = beside_property(&app, entity, "widget_color_picker", "picked_color");
    let red = held
        .as_array()
        .and_then(|a| a.first())
        .and_then(balaur_core::components::as_f64)
        .unwrap();
    assert!(
        (red - 1.0).abs() < f64::EPSILON,
        "the swatch holds its own colour, not the ink: {held:?}"
    );
}

#[test]
fn a_color_swatch_paints_its_floats_as_srgb() {
    let (_dir, app) = app();
    let params = toml::toml! { kind = "color_picker" x = 0.0 y = 0.0 widget_color_picker = { picked_color = [0.5, 0.5, 0.5, 1.0] } };
    add_widget(&app, &params.into());
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let mut fills = Vec::new();
    for clipped in &out.shapes {
        if let egui::epaint::Shape::Rect(rect) = &clipped.shape {
            fills.push(rect.fill);
        }
    }
    let grey = egui::Color32::from_rgb(128, 128, 128);
    assert!(
        fills.contains(&grey),
        "0.5 is the sRGB mid-grey a label of the same colour draws, not a lighter linear one: {fills:?}"
    );
}

#[test]
fn a_dropdown_takes_the_option_that_was_clicked() {
    let (_dir, mut app) = app();
    let params = toml::toml! { kind = "dropdown" text = "One" x = 0.0 y = 0.0 widget_dropdown = { options = ["One", "Two", "Three"] } };
    let entity = add_widget(&app, &params.into());
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let head = pos2(20.0, 10.0);
    pass(&app, &ctx, press(head, true));
    pass(&app, &ctx, press(head, false));
    let open = pass(&app, &ctx, vec![]);
    let (_, at) = texts(&open)
        .into_iter()
        .find(|(text, _)| text == "Two")
        .expect("the list opened with its options");
    let target = at + egui::vec2(6.0, 6.0);
    pass(&app, &ctx, press(target, true));
    pass(&app, &ctx, press(target, false));
    consume_input(&mut app);
    assert_eq!(
        property(&app, entity, "text"),
        toml::Value::String("Two".into())
    );
}

#[test]
fn a_grid_places_children_in_rows_of_columns() {
    let (_dir, app) = app();
    let grid = add_widget(
        &app,
        &toml::toml! { kind = "grid" x = 0.0 y = 0.0 widget_grid = { grid_columns = "1fr 1fr" } widget_layout = { gap = [0.0, 0.0] } }
            .into(),
    );
    let cells: Vec<Entity> = ["a", "b", "c", "d", "e"]
        .into_iter()
        .map(|label| {
            add_child_widget(
                &app,
                grid,
                label,
                &toml::toml! { kind = "label" text = label }.into(),
            )
        })
        .collect();
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let at: Vec<egui::Rect> = cells
        .iter()
        .map(|cell| balaur_ui::widget_rect(*cell).expect("every cell drew"))
        .collect();
    assert!(
        (at[0].min.y - at[1].min.y).abs() < 0.5,
        "a and b share a row: {at:?}"
    );
    assert!(at[1].min.x > at[0].min.x, "b is to the right of a");
    assert!(at[2].min.y > at[0].min.y, "c starts the second row");
    assert!((at[2].min.x - at[0].min.x).abs() < 0.5, "c is under a");
    assert!(at[4].min.y > at[2].min.y, "the fifth starts a third row");
    assert!(
        (at[0].size() - at[3].size()).length() < 0.5,
        "every cell is the same size"
    );
}

#[test]
fn a_wrapping_row_starts_a_line_when_it_is_full() {
    let (_dir, app) = app();
    let flow = add_widget(
        &app,
        &toml::toml! { kind = "row" width = 120.0 x = 0.0 y = 0.0 widget_layout = { gap = [4.0, 4.0], wrap_children = "wrap" } }.into(),
    );
    let buttons: Vec<Entity> = ["alpha", "beta", "gamma", "delta", "epsilon"]
        .into_iter()
        .map(|label| {
            add_child_widget(
                &app,
                flow,
                label,
                &toml::toml! { kind = "button" text = label }.into(),
            )
        })
        .collect();
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let at: Vec<egui::Rect> = buttons
        .iter()
        .map(|b| balaur_ui::widget_rect(*b).expect("every button drew"))
        .collect();
    let rows: std::collections::BTreeSet<i32> = at.iter().map(|r| r.min.y.round() as i32).collect();
    assert!(
        rows.len() >= 2,
        "five buttons in 120 px should wrap: {at:?}"
    );
    assert!(
        at.iter().all(|r| r.max.x <= 121.0),
        "nothing runs past the width: {at:?}"
    );
}

// A label whose click a row answers is clicked by the pointer, not only by
// focus and accept; one nothing hears lets the pointer be.
#[test]
fn a_label_whose_click_is_heard_takes_a_pointer_click() {
    let (_dir, mut app) = app();
    let label = add_widget(
        &app,
        &toml::toml! {
            kind = "label" text = "Continue" x = 0.0 y = 0.0
            bindings = { rows = [{ event = "pointer_click", action = "call", target = "..", value = "on_go" }] }
        }
        .into(),
    );
    let unheard = add_widget(
        &app,
        &toml::toml! { kind = "label" text = "Idle" x = 0.0 y = 100.0 }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    for entity in [label, unheard] {
        let rect = balaur_ui::widget_rect(entity).expect("the label drew");
        pass(&app, &ctx, press(rect.center(), true));
        pass(&app, &ctx, press(rect.center(), false));
        consume_input(&mut app);
        assert_eq!(clicked(&app, entity), entity == label);
    }
}

// A label somebody begins to listen to senses the click from the next pass,
// and stops when the listener does.
#[test]
fn a_label_takes_a_click_while_a_listener_names_it() {
    let (_dir, mut app) = app();
    let label = add_widget(
        &app,
        &toml::toml! { kind = "label" text = "Continue" x = 0.0 y = 0.0 }.into(),
    );
    let listener = add_widget(&app, &toml::toml! { kind = "label" y = 100.0 }.into());
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let rect = balaur_ui::widget_rect(label).expect("the label drew");
    let click = |app: &mut balaur_core::App| {
        // egui presses what the pass before drew.
        pass(app, &ctx, vec![]);
        pass(app, &ctx, press(rect.center(), true));
        pass(app, &ctx, press(rect.center(), false));
        consume_input(app);
        clicked(app, label)
    };
    assert!(!click(&mut app), "nothing hears it yet");
    let name = balaur_core::hooks::POINTER_CLICK;
    balaur_core::events::subscribe(&app.engine, listener, name, Some(label));
    assert!(click(&mut app), "a listener names the label");
    balaur_core::events::unsubscribe(&app.engine, listener, name, Some(label));
    assert!(!click(&mut app), "and has stopped");
}

#[test]
fn a_fold_hides_its_children_until_its_header_is_clicked() {
    let (_dir, mut app) = app();
    let fold = add_widget(
        &app,
        &toml::toml! { kind = "fold" text = "Advanced" x = 0.0 y = 0.0 widget_fold = { open = false } }.into(),
    );
    let inner = add_child_widget(
        &app,
        fold,
        "inner",
        &toml::toml! { kind = "label" text = "hidden line" }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    assert!(
        balaur_ui::widget_rect(inner).is_none(),
        "a closed fold drew its child"
    );
    let head = pos2(10.0, 8.0);
    pass(&app, &ctx, press(head, true));
    pass(&app, &ctx, press(head, false));
    consume_input(&mut app);
    assert_eq!(
        beside_property(&app, fold, "widget_fold", "open"),
        toml::Value::Boolean(true)
    );
    settle(&app, &ctx);
    assert!(
        balaur_ui::widget_rect(inner).is_some(),
        "an open fold shows its child"
    );
}

#[test]
fn a_title_bar_child_is_drawn_in_its_fold_s_header_while_the_fold_is_shut() {
    let (_dir, app) = app();
    let fold = add_widget(
        &app,
        &toml::toml! { kind = "fold" x = 0.0 y = 0.0 widget_fold = { open = false } }.into(),
    );
    let title = add_child_widget(
        &app,
        fold,
        "title",
        &toml::toml! { kind = "label" text = "Audio" widget_child = { title_bar = true } }.into(),
    );
    let inner = add_child_widget(
        &app,
        fold,
        "inner",
        &toml::toml! { kind = "label" text = "hidden line" }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let rect = balaur_ui::widget_rect(title).expect("the title bar child drew");
    let fold_rect = root_rect(&ctx, fold);
    assert!(
        rect.min.x > fold_rect.min.x && (rect.center().y - fold_rect.center().y).abs() < 2.0,
        "the child sits after the arrow, on the header's line: {rect:?} in {fold_rect:?}"
    );
    assert!(
        balaur_ui::widget_rect(inner).is_none(),
        "a closed fold drew its body"
    );
}

#[test]
fn a_fold_wears_its_checked_table_while_open_and_frames_what_it_shows() {
    let painted = |open: bool| {
        let (dir, app) = app();
        std::fs::create_dir_all(dir.path().join("themes")).unwrap();
        std::fs::write(
            dir.path().join("themes/t.toml"),
            "type = \"widget_theme\"\n\n[fold]\nfill = \"#102030\"\n\n[fold.checked]\nfill = \"#405060\"\n\n[fold.body]\nfill = \"#708090\"\npadding = 6.0\n",
        )
        .unwrap();
        let mut params = toml::toml! { kind = "fold" text = "Sound" theme = "themes/t.toml" x = 0.0 y = 0.0 width = 200.0 };
        let mut rows = toml::Table::new();
        rows.insert("open".into(), toml::Value::Boolean(open));
        params.insert("widget_fold".into(), rows.into());
        let fold = add_widget(&app, &params.into());
        add_child_widget(
            &app,
            fold,
            "inner",
            &toml::toml! { kind = "label" text = "Volume" }.into(),
        );
        let ctx = egui::Context::default();
        settle(&app, &ctx);
        let mut fills = Vec::new();
        for clipped in &pass(&app, &ctx, vec![]).shapes {
            if let egui::epaint::Shape::Rect(rect) = &clipped.shape {
                fills.push(rect.fill);
            }
        }
        fills
    };
    let rest = egui::Color32::from_rgb(0x10, 0x20, 0x30);
    let checked = egui::Color32::from_rgb(0x40, 0x50, 0x60);
    let body = egui::Color32::from_rgb(0x70, 0x80, 0x90);
    let shut = painted(false);
    assert!(
        shut.contains(&rest) && !shut.contains(&checked) && !shut.contains(&body),
        "a shut fold's header wears its own fill and frames nothing: {shut:?}"
    );
    let open = painted(true);
    assert!(
        open.contains(&checked) && open.contains(&body) && !open.contains(&rest),
        "an open fold wears `checked` and frames its children in `body`: {open:?}"
    );
}

#[test]
fn a_dialog_dims_the_screen_and_keeps_clicks_from_what_is_behind() {
    let (_dir, mut app) = app();
    let behind = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "behind" x = 0.0 y = 0.0 }.into(),
    );
    let dialog = add_widget(
        &app,
        &toml::toml! { kind = "dialog" text = "Sure?" width = 200.0 height = 100.0 }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let rect = root_rect(&ctx, dialog);
    assert!(
        (rect.center() - pos2(320.0, 240.0)).length() < 2.0,
        "a dialog sits in the middle of the surface: {rect:?}"
    );
    let target = pos2(10.0, 10.0);
    pass(&app, &ctx, press(target, true));
    pass(&app, &ctx, press(target, false));
    consume_input(&mut app);
    assert!(
        !clicked(&app, behind),
        "the button behind the dialog took a click"
    );
}

// A screen authors its own confirm: a dialog inside a column is still a
// root, in the middle of the surface, and a shut one draws nothing.
#[test]
fn a_dialog_inside_a_screen_opens_over_it_and_shuts() {
    let (_dir, app) = app();
    let page = add_widget(
        &app,
        &toml::toml! { kind = "column" x = 0.0 y = 0.0 width = 300.0 height = 400.0 }.into(),
    );
    let behind = toml::toml! { kind = "button" };
    add_child_widget(&app, page, "Behind", &behind.into());
    let asked = toml::toml! { kind = "dialog" text = "Sure?" width = 200.0 height = 100.0 };
    let dialog = add_child_widget(&app, page, "Sure", &asked.into());
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let rect = root_rect(&ctx, dialog);
    assert!(
        (rect.center() - pos2(320.0, 240.0)).length() < 2.0,
        "the dialog sits in the middle of the surface, not in its column: {rect:?}"
    );
    let says = |out: &egui::FullOutput| texts(out).iter().any(|(text, _)| text == "Sure?");
    assert!(
        says(&pass(&app, &ctx, vec![])),
        "an open dialog draws its words"
    );
    balaur::components::add(
        &app.engine,
        dialog,
        "widget_window",
        Some(&toml::toml! { open = false }.into()),
    )
    .unwrap();
    settle(&app, &ctx);
    assert!(
        !says(&pass(&app, &ctx, vec![])),
        "and a shut one inside a screen draws nothing"
    );
}

#[test]
fn a_fill_root_takes_the_surface_less_its_inset() {
    let (_dir, app) = app();
    let column = add_widget(
        &app,
        &toml::toml! { kind = "column" anchor = "fill" inset = [10.0, 20.0, 30.0, 40.0] }.into(),
    );
    add_child_widget(
        &app,
        column,
        "line",
        &toml::toml! { kind = "label" text = "one line" }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let rect = root_rect(&ctx, column);
    assert!(
        (rect.min.x - 10.0).abs() < 1.0 && (rect.min.y - 20.0).abs() < 1.0,
        "{rect:?}"
    );
    assert!(
        (rect.width() - 600.0).abs() < 1.0,
        "640 less 10 and 30: {rect:?}"
    );
    assert!(
        (rect.height() - 420.0).abs() < 1.0,
        "480 less 20 and 40: {rect:?}"
    );
}

#[test]
fn a_sliced_image_keeps_its_corners_at_their_own_size() {
    let (dir, app) = app();
    let mut picture = image::RgbaImage::new(8, 8);
    for pixel in picture.pixels_mut() {
        *pixel = image::Rgba([255, 0, 0, 255]);
    }
    picture.save(dir.path().join("frame.png")).unwrap();
    let entity = add_widget(
        &app,
        &toml::toml! { kind = "image" width = 100.0 height = 50.0 x = 0.0 y = 0.0 widget_image = { image = "frame.png", slice = [2.0, 2.0, 2.0, 2.0] } }
            .into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let mut pieces = Vec::new();
    for shape in &out.shapes {
        if let egui::epaint::Shape::Vec(parts) = &shape.shape {
            for part in parts {
                if let egui::epaint::Shape::Mesh(mesh) = part {
                    pieces.push(mesh.calc_bounds());
                }
            }
        }
    }
    assert_eq!(pieces.len(), 9, "a nine-patch is nine quads");
    let corner = pieces
        .iter()
        .find(|r| (r.min.x).abs() < 0.5 && (r.min.y).abs() < 0.5)
        .expect("a top-left corner");
    assert!((corner.width() - 2.0).abs() < 0.5 && (corner.height() - 2.0).abs() < 0.5);
    let whole = pieces.iter().fold(egui::Rect::NOTHING, |a, b| a.union(*b));
    assert!((whole.width() - 100.0).abs() < 0.5 && (whole.height() - 50.0).abs() < 0.5);
    let _ = entity;
}

#[test]
fn a_scroll_deadzone_lets_a_short_drag_click_and_a_long_one_scroll() {
    let (_dir, mut app) = app();
    let holder = add_widget(
        &app,
        &toml::toml! { kind = "scroll"  x = 0.0 y = 0.0 width = 200.0 height = 100.0 widget_scroll = { scroll_deadzone = 30.0, drag_scroll = "always" } widget_layout = { gap = [0.0, 0.0] } }
            .into(),
    );
    let first = add_child_widget(
        &app,
        holder,
        "first",
        &toml::toml! { kind = "button" text = "first" }.into(),
    );
    let mut lines = Vec::new();
    for n in 0..30 {
        let text = format!("line {n}");
        lines.push(add_child_widget(
            &app,
            holder,
            "line",
            &toml::toml! { kind = "label" text = text }.into(),
        ));
    }
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let before = balaur_ui::widget_rect(lines[5]).unwrap().min.y;
    // A tap with a wobble inside the deadzone is a click.
    pass(&app, &ctx, press(pos2(20.0, 10.0), true));
    pass(
        &app,
        &ctx,
        vec![egui::Event::PointerMoved(pos2(22.0, 14.0))],
    );
    pass(&app, &ctx, press(pos2(22.0, 14.0), false));
    consume_input(&mut app);
    assert!(
        clicked(&app, first),
        "a short drag should still land as a click"
    );
    // A drag past it moves the contents.
    pass(&app, &ctx, press(pos2(20.0, 80.0), true));
    for step in 1..=6 {
        pass(
            &app,
            &ctx,
            vec![egui::Event::PointerMoved(pos2(
                20.0,
                80.0 - 12.0 * step as f32,
            ))],
        );
    }
    pass(&app, &ctx, vec![]);
    let after = balaur_ui::widget_rect(lines[5]).unwrap().min.y;
    pass(&app, &ctx, press(pos2(20.0, 8.0), false));
    assert!(
        after < before - 20.0,
        "the contents did not follow the finger: {before} -> {after}"
    );
}

/// The roles the face tests read.
fn face_theme(dir: &std::path::Path) {
    std::fs::create_dir_all(dir.join("themes")).unwrap();
    std::fs::write(
        dir.join("themes/face.toml"),
        "type = \"widget_theme\"\n\n[fonts]\nicon = \"fonts/Phosphor.ttf\"\n\n[roles.row]\ntext_align = \"start\"\n\n[roles.mark]\nicon_fill = \"#ffffff\"\n\n[roles.avatar]\nicon_corner_radius = \"full\"\n",
    )
    .unwrap();
}

// A scroll is solved as a tree of its own; measuring a leaf in it must resolve the ancestor's
// theme, or the themeless look is cached and drawn.
#[test]
fn a_widget_under_a_scroll_keeps_its_ancestor_s_theme() {
    let (dir, app) = app_with_editor_fonts();
    std::fs::create_dir_all(dir.path().join("themes")).unwrap();
    std::fs::write(
        dir.path().join("themes/ink.toml"),
        "type = \"widget_theme\"\n\n[fonts]\nicon = \"fonts/Phosphor.ttf\"\n\n[colors]\nmark = \"#5b6670\"\n\n[roles.transport]\nwidth = 26\nheight = 26\ntext_color = \"mark\"\n",
    )
    .unwrap();
    let icon = "\u{e1dc}";
    let root = add_widget(
        &app,
        &toml::toml! { kind = "column" theme = "themes/ink.toml" x = 0.0 y = 0.0 width = 300.0 height = 120.0 }
            .into(),
    );
    let kid = |parent, name: &str, params: toml::Value| {
        let node = balaur::scene::spawn_node(&mut app.engine.world_mut(), name, parent);
        add_widget_to(&app, node, &params);
        node
    };
    let scroll = kid(
        root,
        "Scroll",
        toml::toml! { kind = "scroll" grow = 1 }.into(),
    );
    let strip = kid(
        scroll,
        "Strip",
        toml::toml! { kind = "row" grow = 1 }.into(),
    );
    kid(
        strip,
        "Mark",
        toml::toml! { kind = "button" text = "" role = "transport" widget_button = { icon = "cursor" } }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let ink = out
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::epaint::Shape::Text(text) if text.galley.text() == icon => {
                Some(text.fallback_color)
            }
            _ => None,
        })
        .expect("the glyph drew");
    assert_eq!(
        ink,
        egui::Color32::from_rgb(0x5b, 0x66, 0x70),
        "the glyph took no theme"
    );
}

#[test]
fn a_role_puts_a_button_s_face_at_its_left_edge() {
    let (dir, app) = app_with_editor_fonts();
    face_theme(dir.path());
    let icon = "\u{e1dc}";
    let left = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "go" width = 200.0 role = "row" theme = "themes/face.toml" x = 0.0 y = 0.0 widget_button = { icon = "cursor" } }
            .into(),
    );
    let _middle = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "go" width = 200.0 theme = "themes/face.toml" x = 0.0 y = 100.0 widget_button = { icon = "cursor" } }
            .into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let at = |upper: bool| {
        texts(&out)
            .into_iter()
            .find(|(t, p)| t == icon && (p.y < 50.0) == upper)
            .map(|(_, p)| p.x)
            .expect("the icon drew")
    };
    let edge = root_rect(&ctx, left).min.x;
    assert!(
        at(true) - edge < 20.0,
        "the row's face is not at its edge: {}",
        at(true)
    );
    assert!(
        at(false) > at(true) + 40.0,
        "the plain button is not centred"
    );
}

// Trailing text sits after the caption and widens a button that hugs its
// content: a menu's caret, or a row's shortcut against its far edge.
#[test]
fn trailing_text_widens_a_button_and_draws() {
    let (_dir, app) = app();
    let plain = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "Open" x = 0.0 y = 0.0 }.into(),
    );
    let tailed = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "Open" x = 0.0 y = 100.0 widget_button = { trailing = "⌘K" } }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let (narrow, wide) = (root_rect(&ctx, plain), root_rect(&ctx, tailed));
    assert!(
        wide.width() > narrow.width() + 10.0,
        "{narrow:?} vs {wide:?}"
    );
    let shortcut = texts(&out).into_iter().find(|(t, _)| t == "⌘K");
    let (_, pos) = shortcut.expect("the trailing text drew");
    assert!(
        pos.x > wide.center().x,
        "the trailing text is not on the far side"
    );
}

// A button's picture draws on the disc its role asks for, and the button is
// measured wide enough to hold it.
#[test]
fn a_picture_sits_on_its_role_s_plate() {
    let (dir, app) = app();
    face_theme(dir.path());
    let mut mark = image::RgbaImage::new(8, 8);
    for pixel in mark.pixels_mut() {
        *pixel = image::Rgba([0, 0, 0, 255]);
    }
    mark.save(dir.path().join("mark.png")).unwrap();
    let bare = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "B" theme = "themes/face.toml" x = 0.0 y = 0.0 }
            .into(),
    );
    let pictured = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "B" role = "mark" theme = "themes/face.toml" x = 0.0 y = 100.0 widget_button = { image = "mark.png" } }
            .into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let (without, with) = (root_rect(&ctx, bare), root_rect(&ctx, pictured));
    assert!(
        with.width() > without.width() + 8.0,
        "{without:?} vs {with:?}"
    );
    let plate = out.shapes.iter().any(|s| match &s.shape {
        egui::epaint::Shape::Rect(r) => {
            r.fill == egui::Color32::WHITE && with.contains_rect(r.rect)
        }
        _ => false,
    });
    assert!(plate, "no white disc under the picture");
}

// `icon_corner_radius = "full"` cuts a button's picture to a circle, with no
// disc under it.
#[test]
fn a_role_cuts_a_button_s_picture_round() {
    let (dir, app) = app();
    face_theme(dir.path());
    image::RgbaImage::from_pixel(8, 8, image::Rgba([200, 40, 120, 255]))
        .save(dir.path().join("icon.png"))
        .unwrap();
    let button = |role: &str| {
        let params = toml::toml! { kind = "button" text = "B" role = role theme = "themes/face.toml" x = 0.0 y = 0.0 widget_button = { image = "icon.png" } };
        add_widget(&app, &params.into())
    };
    let round = button("avatar");
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let within = root_rect(&ctx, round);
    let cut: Vec<_> = out
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::epaint::Shape::Rect(r) if r.brush.is_some() && within.contains_rect(r.rect) => {
                Some(r.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(cut.len(), 1, "one picture drawn as a textured box");
    let side = cut[0].rect.width().min(cut[0].rect.height());
    assert!(side > 0.0, "the picture has a size: {:?}", cut[0].rect);
    assert!(
        (f32::from(cut[0].corner_radius.nw) - side / 2.0).abs() <= 1.0,
        "a circle: corners {:?} on a side of {side}",
        cut[0].corner_radius
    );
    let plates = out.shapes.iter().filter(|s| match &s.shape {
        egui::epaint::Shape::Rect(r) => {
            r.brush.is_none() && r.fill == egui::Color32::WHITE && within.contains_rect(r.rect)
        }
        _ => false,
    });
    assert_eq!(plates.count(), 0, "no disc under a cut picture");
}

// An editor draws the game it edits under its own widgets: the game's start
// from the game's `[ui] theme`, so they look as they do when it runs.
#[test]
fn played_content_starts_from_its_own_project_s_theme() {
    let (dir, app) = app();
    let game = tempfile::tempdir().unwrap();
    let card = |fill: &str| format!("type = \"widget_theme\"\n\n[roles.card]\nfill = \"{fill}\"\n");
    for (root, name, fill) in [
        (dir.path(), "host", "#ff0000"),
        (game.path(), "game", "#00ff00"),
    ] {
        std::fs::create_dir_all(root.join("themes")).unwrap();
        std::fs::write(root.join(format!("themes/{name}.toml")), card(fill)).unwrap();
    }
    std::fs::write(
        game.path().join("project.toml"),
        "[ui]\ntheme = \"themes/game.toml\"\n",
    )
    .unwrap();
    balaur_core::settings::set(
        &app.engine,
        "ui/theme",
        toml::Value::String("themes/host.toml".into()),
    );
    let host = add_widget(
        &app,
        &toml::toml! { kind = "column" x = 0.0 y = 0.0 width = 400.0 height = 400.0 }.into(),
    );
    let tool = add_child_widget(
        &app,
        host,
        "Tool",
        &toml::toml! { kind = "panel" role = "card" width = 60.0 height = 60.0 }.into(),
    );
    let mirror = balaur::scene::spawn_node(&mut app.engine.world_mut(), "Game", host);
    app.engine.set_debug_scope(Some(mirror));
    balaur_core::project::set_content_root(&app.engine, &game.path().to_string_lossy());
    let played = add_child_widget(
        &app,
        mirror,
        "Card",
        &toml::toml! { kind = "panel" role = "card" width = 60.0 height = 60.0 }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let fill_in = |entity| {
        let at = balaur_ui::widget_rect(entity).expect("the widget was placed");
        out.shapes.iter().find_map(|s| match &s.shape {
            egui::epaint::Shape::Rect(r) if at.contains_rect(r.rect) && r.fill.a() > 0 => {
                Some(r.fill)
            }
            _ => None,
        })
    };
    assert_eq!(
        fill_in(tool),
        Some(egui::Color32::RED),
        "the host's card wears the host's theme"
    );
    assert_eq!(
        fill_in(played),
        Some(egui::Color32::GREEN),
        "the game's card wears the game's theme"
    );
}

// A `stack` lays its children over one another, each placed in the box by
// its own `anchor`: Godot's MarginContainer, and the top and bottom bars a
// phone game pins to the edges of one screen.
#[test]
fn a_stack_lays_its_children_over_one_another() {
    let (_dir, app) = app();
    let stack = add_widget(&app, &toml::toml! { kind = "stack" anchor = "fill" }.into());
    let child = |name: &str, anchor: &str| {
        let params = toml::toml! {
            kind = "panel" text = "" width = 100.0 height = 40.0 anchor = anchor
        };
        add_child_widget(&app, stack, name, &params.into())
    };
    let top = child("Top", "center_top");
    let bottom = child("Bottom", "center_bottom");
    let whole = child("Whole", "fill");
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let rect = |entity| balaur_ui::widget_rect(entity).expect("the widget was placed");
    let (top, bottom, whole) = (rect(top), rect(bottom), rect(whole));
    assert!(
        top.bottom() < bottom.top(),
        "one at each edge: {top:?} {bottom:?}"
    );
    assert!(
        (top.center().x - bottom.center().x).abs() < 1.0,
        "both centred across: {top:?} {bottom:?}"
    );
    assert!(
        whole.height() > top.height() * 4.0,
        "a child anchored `fill` takes the whole box: {whole:?}"
    );
}

// `fit` is Godot's expand and stretch modes: a picture with one is sized by
// the box it was given rather than sizing that box itself.
#[test]
fn a_picture_with_a_fit_takes_the_box_it_was_given() {
    let (dir, app) = app();
    let mut picture = image::RgbaImage::new(200, 40);
    for pixel in picture.pixels_mut() {
        *pixel = image::Rgba([0, 128, 255, 255]);
    }
    picture.save(dir.path().join("wide.png")).unwrap();
    let row = add_widget(
        &app,
        &toml::toml! { kind = "row" width = 400.0 height = 80.0 }.into(),
    );
    let params = toml::toml! { kind = "image"  width = 40.0 widget_image = { fit = "contain", image = "wide.png" } };
    let fitted = add_child_widget(&app, row, "Fitted", &params.into());
    let own = toml::toml! { kind = "image" widget_image = { image = "wide.png" } };
    let native = add_child_widget(&app, row, "Native", &own.into());
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let rect = |entity| balaur_ui::widget_rect(entity).expect("the widget was placed");
    let (fitted, native) = (rect(fitted), rect(native));
    assert!(
        fitted.width() < native.width(),
        "the fitted picture does not ask for the image's own width: {fitted:?} {native:?}"
    );
}

// `padding` takes one number for every side or four for left, top, right
// and bottom, which is what a Godot MarginContainer's margins convert to.
#[test]
fn padding_takes_one_number_or_four() {
    let (_dir, app) = app();
    let sided = add_widget(
        &app,
        &toml::toml! { kind = "panel" text = "" width = 200.0 height = 200.0 padding = [40.0, 0.0, 0.0, 0.0] }
            .into(),
    );
    let child = add_child_widget(
        &app,
        sided,
        "Inside",
        &toml::toml! { kind = "panel" text = "" height = 20.0 }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let rect = balaur_ui::widget_rect(child).expect("the child was placed");
    let outer = balaur_ui::widget_rect(sided).expect("the panel was placed");
    assert!(
        (rect.left() - outer.left() - 40.0).abs() < 1.0,
        "the left side pads by 40: {rect:?} in {outer:?}"
    );
    assert!(
        (rect.top() - outer.top()).abs() < 1.0,
        "and the top by nothing: {rect:?} in {outer:?}"
    );
}

// A theme entry's `gap` spaces a container's children and its `icon_color`
// dresses a button's picture: Godot's separations and icon colours.
#[test]
fn a_theme_spaces_a_column_and_inks_an_icon() {
    let (dir, app) = app();
    std::fs::create_dir_all(dir.path().join("themes")).unwrap();
    std::fs::write(
        dir.path().join("themes/game.toml"),
        "type = \"widget_theme\"\n\n[column]\ngap = 24.0\n\n[button]\nicon_color = \"#ff8800\"\n",
    )
    .unwrap();
    let column = add_widget(
        &app,
        &toml::toml! { kind = "column" theme = "themes/game.toml" width = 200.0 }.into(),
    );
    let rows: Vec<_> = ["One", "Two"]
        .into_iter()
        .map(|name| {
            let params = toml::toml! { kind = "button" text = name height = 30.0 };
            add_child_widget(&app, column, name, &params.into())
        })
        .collect();
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let rect = |entity| balaur_ui::widget_rect(entity).expect("the row was placed");
    let (first, second) = (rect(rows[0]), rect(rows[1]));
    assert!(
        (second.top() - first.bottom() - 24.0).abs() < 1.0,
        "the theme's gap is between them: {first:?} {second:?}"
    );
}

// A button is as wide as the box the layout gave it, not as wide as its
// caption: a row of them in a column lines up.
#[test]
fn a_button_fills_the_box_the_layout_gave_it() {
    let (_dir, app) = app();
    let column = add_widget(&app, &toml::toml! { kind = "column" width = 300.0 }.into());
    let short = add_child_widget(
        &app,
        column,
        "Short",
        &toml::toml! { kind = "button" text = "Go" }.into(),
    );
    let long = add_child_widget(
        &app,
        column,
        "Long",
        &toml::toml! { kind = "button" text = "A much longer caption" }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let rect = |entity| balaur_ui::widget_rect(entity).expect("the button was placed");
    let (short, long) = (rect(short), rect(long));
    assert!(
        (short.width() - long.width()).abs() < 1.0,
        "both take the column's width: {short:?} {long:?}"
    );
}

// A dialog is shut by Escape or by a click on the dim behind it, and says
// so through `open` and `change`, the way a window's cross does.
#[test]
fn a_dialog_closes_on_escape_and_on_the_dim_behind_it() {
    for by_escape in [true, false] {
        let (_dir, mut app) = app();
        let dialog = add_widget(
            &app,
            &toml::toml! { kind = "dialog" text = "Sure?" width = 200.0 height = 100.0 }.into(),
        );
        let ctx = egui::Context::default();
        settle(&app, &ctx);
        let outside = pos2(10.0, 10.0);
        if by_escape {
            pass(&app, &ctx, key(egui::Key::Escape));
        } else {
            pass(&app, &ctx, press(outside, true));
            pass(&app, &ctx, press(outside, false));
        }
        consume_input(&mut app);
        assert_eq!(
            beside_property(&app, dialog, "widget_window", "open"),
            toml::Value::Boolean(false),
            "by_escape = {by_escape}: the dialog is still open"
        );
        let after = pass(&app, &ctx, vec![]);
        assert!(
            !texts(&after).iter().any(|(text, _)| text == "Sure?"),
            "by_escape = {by_escape}: a shut dialog is still drawn"
        );
    }
}

// A root marked `on_top` draws above the roots that are not, so where two
// overlap the press is its, whatever order the scene made them in.
#[test]
fn an_on_top_root_takes_the_press_where_it_overlaps_another() {
    let (_dir, mut app) = app();
    let raised = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "raised" x = 0.0 y = 0.0 width = 200.0 height = 60.0 on_top = true }
            .into(),
    );
    let later = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "later" x = 0.0 y = 0.0 width = 200.0 height = 60.0 }
            .into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let at = pos2(40.0, 20.0);
    pass(&app, &ctx, press(at, true));
    pass(&app, &ctx, press(at, false));
    consume_input(&mut app);
    assert!(
        clicked(&app, raised),
        "the on_top button did not take the press"
    );
    assert!(!clicked(&app, later), "the button made later took it");
}

// A notice over the screen that the pointer passes through: `interactive`
// off leaves the press to the button it covers.
#[test]
fn an_on_top_notice_the_pointer_passes_through_leaves_the_press_below() {
    let (_dir, mut app) = app();
    let behind = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "behind" x = 0.0 y = 0.0 width = 200.0 height = 60.0 }
            .into(),
    );
    add_widget(
        &app,
        &toml::toml! {
            kind = "panel" text = "Saved" x = 0.0 y = 0.0
            width = 200.0 height = 60.0 on_top = true interactive = false
        }
        .into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let at = pos2(40.0, 20.0);
    pass(&app, &ctx, press(at, true));
    pass(&app, &ctx, press(at, false));
    consume_input(&mut app);
    assert!(
        clicked(&app, behind),
        "the notice swallowed the press meant for the button under it"
    );
}

// `icon_size` sizes a button's glyph apart from its caption; below zero the
// glyph takes the caption's size.
#[test]
fn a_button_s_icon_size_sizes_its_glyph() {
    let (dir, app) = app_with_editor_fonts();
    face_theme(dir.path());
    // Phosphor's `cursor`, asked for by name and drawn as its character.
    let icon = "\u{e1dc}";
    add_widget(
        &app,
        &toml::toml! { kind = "button" text = "go" theme = "themes/face.toml" x = 0.0 y = 0.0 widget_button = { icon = "cursor", icon_size = 24.0 } }
            .into(),
    );
    add_widget(
        &app,
        &toml::toml! { kind = "button" text = "go" theme = "themes/face.toml" x = 0.0 y = 100.0 widget_button = { icon = "cursor" } }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let mut sizes: Vec<f32> = out
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::epaint::Shape::Text(text) if text.galley.text() == icon => {
                Some(text.galley.job.sections[0].format.font_id.size)
            }
            _ => None,
        })
        .collect();
    sizes.sort_by(f32::total_cmp);
    assert_eq!(sizes.len(), 2, "both glyphs drew: {sizes:?}");
    assert!(
        (sizes[1] - 24.0).abs() < 0.01,
        "the stated size did not hold: {sizes:?}"
    );
    assert!(
        sizes[0] < 24.0,
        "the unstated glyph did not take its caption's size: {sizes:?}"
    );
}

/// Two buttons of different captions in a column, and the width each drew at.
fn column_widths(align: Option<&str>) -> (f32, f32) {
    let (_dir, app) = app();
    let mut params =
        toml::toml! { kind = "column" x = 0.0 y = 0.0 widget_layout = { gap = [4.0, 4.0] } };
    if let Some(align) = align {
        params["widget_layout"]
            .as_table_mut()
            .unwrap()
            .insert("align_items".into(), align.into());
    }
    let column = add_widget(&app, &params.into());
    let short = add_child_widget(
        &app,
        column,
        "short",
        &toml::toml! { kind = "button" text = "Go" }.into(),
    );
    let long = add_child_widget(
        &app,
        column,
        "long",
        &toml::toml! { kind = "button" text = "A much longer caption" }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let width = |entity| {
        balaur_ui::widget_rect(entity)
            .expect("every button drew")
            .width()
    };
    (width(short), width(long))
}

#[test]
fn align_items_start_keeps_each_child_its_own_width() {
    let (short, long) = column_widths(Some("start"));
    assert!(
        short + 20.0 < long,
        "start stretched the short button: {short} against {long}"
    );
}

#[test]
fn a_column_that_names_no_align_items_stretches_its_children() {
    let (short, long) = column_widths(None);
    assert!((short - long).abs() < 0.5, "{short} against {long}");
    let (short, long) = column_widths(Some("stretch"));
    assert!((short - long).abs() < 0.5, "{short} against {long}");
}

/// The galley egui drew a checkbox's caption with, in a project that ships
/// a regular and a semibold face of one family and no italic.
fn check_caption(extra: toml::Table) -> std::sync::Arc<egui::Galley> {
    let (_dir, app) = app_with_editor_fonts();
    let caption = "Snap every node to the grid";
    let mut params = toml::toml! { kind = "checkbox" text = (caption) x = 0.0 y = 0.0 };
    params.extend(extra);
    add_widget(&app, &params.into());
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    out.shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::epaint::Shape::Text(text) if text.galley.text() == caption => {
                Some(text.galley.clone())
            }
            _ => None,
        })
        .expect("the caption drew")
}

#[test]
fn a_checkbox_draws_its_caption_at_the_weight_it_names() {
    let regular = check_caption(toml::Table::new()).size().x;
    let heavy = check_caption(toml::toml! { font_weight = 700.0 }).size().x;
    assert!(
        heavy > regular + 2.0,
        "the semibold face did not draw: {heavy} against {regular}"
    );
}

#[test]
fn an_italic_checkbox_with_no_italic_face_is_slanted_by_egui() {
    let upright = check_caption(toml::Table::new());
    let italic = check_caption(toml::toml! { font_style = "italic" });
    let slanted = |galley: &egui::Galley| galley.job.sections.iter().all(|s| s.format.italics);
    assert!(!slanted(&upright), "the upright caption was slanted");
    assert!(slanted(&italic), "the italic caption drew upright");
}
