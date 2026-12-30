//! What a label's markup can do beyond its look: the spans a click reports,
//! the spans that say something on hover, and the text a player may take.

#[allow(unused_imports, reason = "each suite uses part of the shared helpers")]
use crate::support::*;
use egui::pos2;

/// Every rect the pass painted, for finding a selection behind the glyphs.
fn rects(out: &egui::FullOutput) -> Vec<egui::Rect> {
    out.shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::epaint::Shape::Rect(rect) => Some(rect.rect),
            _ => None,
        })
        .collect()
}

// A `[url]` span reports its target to the script, and the click is the
// span's rather than the label's.
#[test]
fn a_url_span_says_link_with_its_target() {
    let script = "pub class Owner { node: Node, went: str }
impl Owner {
    pub fn on_go(target: str) { self.went = target; }
    pub fn went() -> str { self.went }
}
";
    let (_dir, mut app) = app_with_script("owner.bs", script);
    let root = app.engine.root();
    let owner = balaur::scene::spawn_node(&mut app.engine.world_mut(), "Owner", root);
    let host = app.engine.script_host().unwrap();
    host.attach(balaur::node_id_of(owner), "scripts/owner.bs")
        .unwrap();
    let label = toml::toml! {
        kind = "label" x = 10.0 y = 10.0
        text = "read the [url=docs/ui]manual[/url] first"
        widget_text = { markup = true }
        bindings = { rows = [{ event = "emitted:link_clicked", action = "call", target = "..", value = "on_go" }] }
    };
    let entity = add_child_widget(&app, owner, "Label", &label.into());
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    // Over the linked word, which sits about halfway along the line.
    let rect = balaur_ui::widget_rect(entity).expect("the label drew");
    let at = pos2(rect.min.x + rect.width() * 0.55, rect.center().y);
    pass(&app, &ctx, press(at, true));
    pass(&app, &ctx, press(at, false));
    consume_input(&mut app);
    assert_eq!(
        host.call_on(balaur::node_id_of(owner), "went", &[]),
        Some(balaur_script::Value::Str("docs/ui".into())),
        "the click on the link did not reach the handler with its target"
    );
}

// A link on a label with no row still says what was clicked, so a
// subscriber can be the one that follows it.
#[test]
fn a_url_span_says_its_target_with_no_row_on_it() {
    let (_dir, mut app) = app();
    let label = toml::toml! {
        kind = "label" x = 10.0 y = 10.0
        text = "read the [url=docs/ui]manual[/url] first"
        widget_text = { markup = true }
    };
    let entity = add_widget(&app, &label.into());
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let rect = balaur_ui::widget_rect(entity).expect("the label drew");
    let at = pos2(rect.min.x + rect.width() * 0.55, rect.center().y);
    pass(&app, &ctx, press(at, true));
    pass(&app, &ctx, press(at, false));
    consume_input(&mut app);
    assert_eq!(
        balaur_core::events::delivered_from(&app.engine, entity, balaur_ui::LINK_CLICKED_EVENT),
        vec![balaur_script::Value::Str("docs/ui".into())]
    );
}

// A click away from the link leaves the handler alone: the span is what was
// clicked, not the label around it.
#[test]
fn a_click_beside_a_url_span_reports_nothing() {
    let script = "pub class Owner { node: Node, went: str }
impl Owner {
    pub fn on_go(target: str) { self.went = target; }
    pub fn went() -> str { self.went }
}
";
    let (_dir, mut app) = app_with_script("owner.bs", script);
    let root = app.engine.root();
    let owner = balaur::scene::spawn_node(&mut app.engine.world_mut(), "Owner", root);
    let host = app.engine.script_host().unwrap();
    host.attach(balaur::node_id_of(owner), "scripts/owner.bs")
        .unwrap();
    let label = toml::toml! {
        kind = "label" x = 10.0 y = 10.0
        text = "read the [url=docs/ui]manual[/url] first"
        widget_text = { markup = true }
        bindings = { rows = [{ event = "emitted:link_clicked", action = "call", target = "..", value = "on_go" }] }
    };
    let entity = add_child_widget(&app, owner, "Label", &label.into());
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    // On the first word, which is not the link.
    let rect = balaur_ui::widget_rect(entity).expect("the label drew");
    let at = pos2(rect.min.x + 4.0, rect.center().y);
    pass(&app, &ctx, press(at, true));
    pass(&app, &ctx, press(at, false));
    consume_input(&mut app);
    assert_eq!(
        host.call_on(balaur::node_id_of(owner), "went", &[]),
        Some(balaur_script::Value::Str(String::new())),
        "a click on the plain text reported a link"
    );
}

#[test]
fn a_hint_span_shows_its_text_on_hover() {
    let (_dir, app) = app();
    let label = toml::toml! {
        kind = "label" x = 10.0 y = 10.0
        text = "costs [hint=one a second]stamina[/hint] to run"
        widget_text = { markup = true }
    };
    let entity = add_widget(&app, &label.into());
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let rect = balaur_ui::widget_rect(entity).expect("the label drew");
    let at = pos2(rect.min.x + rect.width() * 0.4, rect.center().y);
    pass_at(&app, &ctx, vec![egui::Event::PointerMoved(at)], Some(1.0));
    let mut shown = pass_at(&app, &ctx, vec![], Some(1.1));
    // A tooltip waits for the pointer to rest, which is time this pass owns.
    for tick in 2..14 {
        shown = pass_at(&app, &ctx, vec![], Some(1.0 + f64::from(tick) * 0.25));
    }
    assert!(
        texts(&shown).iter().any(|(text, _)| text == "one a second"),
        "the hint said nothing: {:?}",
        texts(&shown)
    );
}

// A drag over a selectable label marks what it crossed, and the copy key
// takes that text and no more.
#[test]
fn a_drag_over_a_selectable_label_selects_and_copies() {
    let (_dir, app) = app();
    let label = toml::toml! {
        kind = "label" x = 10.0 y = 10.0 text = "Balaur engine"
        widget_text = { selectable = true }
    };
    let entity = add_widget(&app, &label.into());
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let before = rects(&pass(&app, &ctx, vec![])).len();
    let rect = balaur_ui::widget_rect(entity).expect("the label drew");
    let from = pos2(rect.min.x + 1.0, rect.center().y);
    let to = pos2(rect.min.x + rect.width() * 0.5, rect.center().y);
    pass(&app, &ctx, press(from, true));
    pass(&app, &ctx, vec![egui::Event::PointerMoved(to)]);
    let dragged = pass(&app, &ctx, vec![egui::Event::PointerMoved(to)]);
    assert!(
        rects(&dragged).len() > before,
        "the drag painted no selection"
    );
    let copied = pass(
        &app,
        &ctx,
        vec![egui::Event::Key {
            key: egui::Key::C,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        }],
    );
    let taken: Vec<String> = copied
        .platform_output
        .commands
        .iter()
        .filter_map(|command| match command {
            egui::OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(taken.len(), 1, "the copy key took nothing: {taken:?}");
    assert!(
        "Balaur engine".starts_with(taken[0].as_str()) && !taken[0].is_empty(),
        "the copy took {:?}, which is not what the drag crossed",
        taken[0]
    );
}

// A `drag_value` with arrows steps by `step` and stops at `max`, and its
// `suffix` follows the number the way `prefix` leads it.
#[test]
fn a_drag_value_steps_from_its_arrows_and_wears_its_suffix() {
    let (_dir, mut app) = app();
    let params = toml::toml! {
        kind = "number_field" x = 10.0 y = 10.0
        widget_range = { value = 11.0, min = 0.0, max = 12.0, step = 1.0, arrows = true, prefix = "W", suffix = "px" }
    };
    let entity = add_widget(&app, &params.into());
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let shown = texts(&pass(&app, &ctx, vec![]));
    assert!(
        shown.iter().any(|(text, _)| text.contains("px")),
        "the number wears no suffix: {shown:?}"
    );
    let up = shown
        .iter()
        .find(|(text, _)| text == "⏶")
        .map(|(_, at)| *at)
        .expect("the arrows drew");
    let at = egui::pos2(up.x + 4.0, up.y + 4.0);
    pass(&app, &ctx, press(at, true));
    pass(&app, &ctx, press(at, false));
    consume_input(&mut app);
    assert_eq!(
        beside_property(&app, entity, "widget_range", "value"),
        toml::Value::Float(12.0),
        "the up arrow did not step the number"
    );
    // Again, against the ceiling this time.
    pass(&app, &ctx, press(at, true));
    pass(&app, &ctx, press(at, false));
    consume_input(&mut app);
    assert_eq!(
        beside_property(&app, entity, "widget_range", "value"),
        toml::Value::Float(12.0),
        "the step ran past `max`"
    );
}

// A wrapping label is as tall as its box is narrow, and the row hugging it
// takes that height rather than one line's: the settings screen's help text
// ran under the row below it.
#[test]
fn a_row_hugging_a_wrapped_label_is_as_tall_as_the_wrap() {
    let (_dir, app) = app();
    let column = toml::toml! { kind = "column" x = 0.0 y = 0.0 width = 300.0 height = 400.0 };
    let host = add_widget(&app, &column.into());
    let row = toml::toml! { kind = "row" };
    let row = add_child_widget(&app, host, "Row", &row.into());
    let cells = toml::toml! { kind = "row" grow = 1.0 };
    let cells = add_child_widget(&app, row, "Cells", &cells.into());
    let label = toml::toml! {
        kind = "label" grow = 1.0
        text = "A project-relative picture shown over the first frames, on every target."
        widget_text = { wrap = true }
    };
    let label = add_child_widget(&app, cells, "Note", &label.into());
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let said = balaur_ui::widget_rect(label).expect("the label drew");
    let box_ = balaur_ui::widget_rect(row).expect("the row drew");
    assert!(
        said.height() > 20.0,
        "the label wrapped to more than one line: {said:?}"
    );
    assert!(
        box_.height() >= said.height(),
        "the row is as tall as what it holds: row {box_:?} label {said:?}"
    );
}

#[test]
fn a_widget_takes_the_text_keys_text2d_takes() {
    let (_dir, app) = app();
    let label = toml::toml! {
        kind = "label" text = "hello"
        font = "fonts/SourceSans3-Regular.ttf"
        text_style = { underline = "double", strikethrough = true, letter_spacing = 2.0 }
        widget_text = { truncate_at = "middle", text_background = [0.0, 0.0, 1.0, 0.5] }
    };
    let entity = add_widget(&app, &label.into());
    let got = balaur::components::get(&app.engine, entity, "widget").unwrap();
    let read = |key: &str| got.get(key).cloned().unwrap();
    assert_eq!(
        beside_property(&app, entity, "widget_text", "truncate_at").as_str(),
        Some("middle")
    );
    assert_eq!(read("font").as_str(), Some("fonts/SourceSans3-Regular.ttf"));
    // The style is filed as an inline definition, and the widget takes it.
    let key = read("text_style");
    let style =
        balaur_core::assets::duplicate_definition(&app.engine, key.as_str().unwrap()).unwrap();
    assert_eq!(style["underline"].as_str(), Some("double"));
    assert_eq!(style["letter_spacing"].as_float(), Some(2.0));
}

// A wrapping label draws on one line in a box a hair short of it, as a
// layout's sums leave one (a centred word, 152.54999 for 152.55003).
#[test]
fn a_wrapping_label_in_a_box_a_hair_short_draws_on_one_line() {
    let text = "to eat out";
    let (_dir, app) = app_with_editor_fonts();
    let ctx = egui::Context::default();
    let free = toml::toml! { kind = "label" x = 0.0 y = 0.0 text = text font_size = 30.0 widget_text = { wrap = true } };
    let free = add_widget(&app, &free.into());
    settle(&app, &ctx);
    settle(&app, &ctx);
    let natural = balaur_ui::natural_size(&app.engine, free).expect("the word measured");
    let short = f64::from(natural.x) - 0.00005;
    let column = toml::toml! { kind = "column" x = 0.0 y = 100.0 width = short padding = 0.0 widget_layout = { align_items = "stretch" } };
    let column = add_widget(&app, &column.into());
    let boxed =
        toml::toml! { kind = "label" text = text font_size = 30.0 widget_text = { wrap = true } };
    let boxed = add_child_widget(&app, column, "Word", &boxed.into());
    settle(&app, &ctx);
    settle(&app, &ctx);
    let said = balaur_ui::widget_rect(boxed).expect("the boxed word drew");
    assert!(
        said.height() < natural.y * 1.5,
        "a box {short} wide for a line {} wide drew it on one: {said:?}",
        natural.x
    );
}

// A mark's colour named by the theme takes no room: a wrapping label and a
// wrapping button stand one line tall with it, as without.
#[test]
fn a_theme_colour_in_a_mark_takes_no_room() {
    let (dir, app) = app_with_editor_fonts();
    std::fs::create_dir_all(dir.path().join("themes")).unwrap();
    std::fs::write(
        dir.path().join("themes/game.toml"),
        "type = \"widget_theme\"\n\n[colors]\nquiet = \"#808080\"\n",
    )
    .unwrap();
    let ctx = egui::Context::default();
    for kind in ["label", "button"] {
        let height = |text: &str| {
            let row = toml::toml! { kind = "row" x = 0.0 y = 0.0 width = 300.0 theme = "themes/game.toml" };
            let row = add_widget(&app, &row.into());
            let said = toml::toml! { kind = kind text = text shrink = 1.0 widget_text = { wrap = true, markup = true } };
            let said = add_child_widget(&app, row, "Said", &said.into());
            settle(&app, &ctx);
            settle(&app, &ctx);
            balaur_ui::widget_rect(said).expect("it drew").height()
        };
        let plain = height("the bottle (7)");
        let marked = height("[color=quiet]the[/color] bottle [color=quiet](7)[/color]");
        assert!(
            (marked - plain).abs() < 0.01,
            "{kind}: {marked} for {plain}"
        );
    }
}
