//! Class words past the screen's: a widget's `classes` puts a project's own
//! words in force for what it lays out, and a container's `fit` takes its
//! words in order until what it holds fits on one line. A role answers a
//! word with a table of its name, as it answers `narrow`; `show_text` and
//! `truncate` are what a word most often changes.

#[allow(unused_imports, reason = "each suite uses part of the shared helpers")]
use crate::support::*;
use balaur::{AppConfig, standard_app};
use balaur_core::App;
use balaur_core::hecs::Entity;

const WORDS: &str = r#"["wf_compact", "wf_one", "wf_two", "wf_three", "wf_four", "wf_five", "wf_six",
    "wf_seven", "wf_eight", "wf_nine", "wf_ten", "wf_eleven", "wf_twelve"]"#;

/// An app whose project declares `WORDS`, with `theme` at `themes/t.toml`.
fn app_with(theme: &str) -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"fixture\"\nmain_scene = \"main.toml\"\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("main.toml"), "").unwrap();
    std::fs::create_dir_all(dir.path().join("themes")).unwrap();
    std::fs::write(
        dir.path().join("themes/t.toml"),
        format!("type = \"widget_theme\"\n\n{theme}"),
    )
    .unwrap();
    let mut config = AppConfig::dev(dir.path().to_string_lossy().as_ref());
    config.watch = false;
    let app = standard_app(config).unwrap();
    // As `project.toml` states it on a run.
    let words: toml::Value =
        toml::from_str::<toml::Table>(&format!("w = {WORDS}")).unwrap()["w"].clone();
    balaur_core::settings::set(&app.engine, "ui/classes", words);
    (dir, app)
}

/// Passes enough for a fit to climb every step it has.
fn settled(app: &App, ctx: &egui::Context) {
    for _ in 0..12 {
        pass(app, ctx, vec![]);
    }
}

fn rect(entity: Entity) -> egui::Rect {
    balaur_ui::widget_rect(entity).expect("it drew")
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.6
}

/// Three boxes of role `x`, 100 by 10, and narrower under each word.
const BOXES: &str = "[roles.x]\nwidth = 100.0\nheight = 10.0\n\
    [roles.x.wf_one]\nwidth = 60.0\n\
    [roles.x.wf_two]\nwidth = 30.0\n\
    [roles.bar]\nfit = [\"wf_one\", \"wf_two\"]\n";

/// A row of role `role`, the whole width of a column `width` wide, as a
/// page's heading is.
fn line_of(app: &App, width: f64, role: &str, padding: toml::Value) -> (Entity, Entity) {
    let page = add_widget(
        app,
        &toml::toml! {
            kind = "column" theme = "themes/t.toml" x = 0.0 y = 0.0 width = width height = 100.0
            padding = 0.0
        }
        .into(),
    );
    let row = add_child_widget(
        app,
        page,
        "line",
        &toml::toml! {
            kind = "row" role = role width_percent = 100.0 padding = padding
            widget_layout = { gap = [0.0, 0.0], align_items = "start" }
        }
        .into(),
    );
    (page, row)
}

/// Three boxes of role `x` in `row`.
fn boxes_in(app: &App, row: Entity) -> Vec<Entity> {
    (0..3)
        .map(|i| {
            add_child_widget(
                app,
                row,
                &format!("b{i}"),
                &toml::toml! { kind = "label" text = "" role = "x" }.into(),
            )
        })
        .collect()
}

/// A line of role `bar` holding three boxes.
fn bar_of(app: &App, width: f64, padding: toml::Value) -> (Entity, Entity, Vec<Entity>) {
    let (page, row) = line_of(app, width, "bar", padding);
    let boxes = boxes_in(app, row);
    (page, row, boxes)
}

#[test]
fn a_widget_s_classes_are_in_force_for_what_it_lays_out_and_nowhere_else() {
    let (_dir, app) =
        app_with("[roles.x]\nwidth = 100.0\nheight = 10.0\n[roles.x.wf_compact]\nwidth = 40.0\n");
    let page = add_widget(
        &app,
        &toml::toml! { kind = "column" theme = "themes/t.toml" x = 0.0 y = 0.0 padding = 0.0 }
            .into(),
    );
    let compact = add_child_widget(
        &app,
        page,
        "compact",
        &toml::toml! { kind = "row" classes = ["wf_compact"] padding = 0.0 }.into(),
    );
    let plain = add_child_widget(
        &app,
        page,
        "plain",
        &toml::toml! { kind = "row" padding = 0.0 }.into(),
    );
    let inside = add_child_widget(
        &app,
        compact,
        "inside",
        &toml::toml! { kind = "label" text = "" role = "x" }.into(),
    );
    let beside = add_child_widget(
        &app,
        plain,
        "beside",
        &toml::toml! { kind = "label" text = "" role = "x" }.into(),
    );
    let held = add_child_widget(
        &app,
        plain,
        "held",
        &toml::toml! { kind = "row" padding = 0.0 }.into(),
    );
    let deep = add_child_widget(
        &app,
        held,
        "deep",
        &toml::toml! { kind = "label" text = "" role = "x" }.into(),
    );
    let ctx = egui::Context::default();
    settled(&app, &ctx);
    assert!(close(rect(inside).width(), 40.0), "{:?}", rect(inside));
    assert!(close(rect(beside).width(), 100.0), "{:?}", rect(beside));
    assert!(close(rect(deep).width(), 100.0), "{:?}", rect(deep));

    // A script's write moves it the same way, down to what it holds two
    // widgets below, and leaves the widgets beside it as they were.
    let write = |table: toml::Table| {
        balaur::components::patch(&app.engine, plain, "widget", &table.into()).unwrap();
        settled(&app, &ctx);
    };
    write(toml::toml! { classes = ["wf_compact"] });
    assert!(close(rect(beside).width(), 40.0), "{:?}", rect(beside));
    assert!(close(rect(deep).width(), 40.0), "{:?}", rect(deep));
    assert!(close(rect(inside).width(), 40.0), "{:?}", rect(inside));

    // Taken off, the word is out of force under it again.
    write(toml::toml! { classes = [] });
    assert!(close(rect(beside).width(), 100.0), "{:?}", rect(beside));
    assert!(close(rect(deep).width(), 100.0), "{:?}", rect(deep));
    assert!(close(rect(inside).width(), 40.0), "{:?}", rect(inside));
}

#[test]
fn a_fit_row_takes_its_words_in_order_until_it_fits_and_gives_them_back() {
    let (_dir, app) = app_with(BOXES);
    let (page, row, boxes) = bar_of(&app, 250.0, toml::Value::Float(0.0));
    let ctx = egui::Context::default();
    settled(&app, &ctx);
    // 300 does not fit 250; with the first word, 180 does.
    assert!(close(rect(boxes[0]).width(), 60.0), "{:?}", rect(boxes[0]));
    assert!(close(rect(row).width(), 250.0), "{:?}", rect(row));

    let narrower = toml::toml! { width = 100.0 };
    balaur::components::patch(&app.engine, page, "widget", &narrower.into()).unwrap();
    settled(&app, &ctx);
    assert!(
        close(rect(boxes[2]).width(), 30.0),
        "both words: {:?}",
        rect(boxes[2])
    );

    let wider = toml::toml! { width = 400.0 };
    balaur::components::patch(&app.engine, page, "widget", &wider.into()).unwrap();
    settled(&app, &ctx);
    assert!(
        close(rect(boxes[1]).width(), 100.0),
        "none: {:?}",
        rect(boxes[1])
    );
}

#[test]
fn a_fit_row_never_wraps_even_with_no_step_left() {
    let (_dir, app) = app_with(BOXES);
    let (_page, _row, boxes) = bar_of(&app, 50.0, toml::Value::Float(0.0));
    let ctx = egui::Context::default();
    settled(&app, &ctx);
    let tops: Vec<f32> = boxes.iter().map(|b| rect(*b).min.y).collect();
    assert!(
        tops.iter().all(|y| close(*y, tops[0])),
        "one line: {tops:?}"
    );
    assert!(close(rect(boxes[0]).width(), 30.0), "{:?}", rect(boxes[0]));
}

#[test]
fn the_room_a_fit_row_keeps_by_its_padding_counts() {
    let (_dir, app) = app_with(BOXES);
    // 350 wide, 100 of it kept at the end: 250 left, so the first word.
    let padding = toml::Value::Array(vec![0.0.into(), 0.0.into(), 100.0.into(), 0.0.into()]);
    let (_page, _row, boxes) = bar_of(&app, 350.0, padding);
    let ctx = egui::Context::default();
    settled(&app, &ctx);
    assert!(close(rect(boxes[0]).width(), 60.0), "{:?}", rect(boxes[0]));
}

#[test]
fn a_spring_in_a_fit_row_gives_way_before_any_word_is_taken() {
    let (_dir, app) = app_with(BOXES);
    let (_page, row, boxes) = bar_of(&app, 320.0, toml::Value::Float(0.0));
    let spring = add_child_widget(
        &app,
        row,
        "spring",
        &toml::toml! { kind = "row" grow = 1.0 }.into(),
    );
    let ctx = egui::Context::default();
    settled(&app, &ctx);
    assert!(close(rect(boxes[0]).width(), 100.0), "{:?}", rect(boxes[0]));
    assert!(close(rect(spring).width(), 20.0), "{:?}", rect(spring));
}

#[test]
fn a_column_fits_by_its_height_and_a_widget_s_own_fit_wins() {
    let (_dir, app) =
        app_with("[roles.y]\nwidth = 10.0\nheight = 100.0\n[roles.y.wf_one]\nheight = 50.0\n");
    let page = add_widget(
        &app,
        &toml::toml! {
            kind = "row" theme = "themes/t.toml" x = 0.0 y = 0.0 width = 100.0 height = 200.0
            padding = 0.0 widget_layout = { align_items = "stretch" }
        }
        .into(),
    );
    let column = add_child_widget(
        &app,
        page,
        "column",
        &toml::toml! {
            kind = "column" padding = 0.0 widget_layout = { gap = [0.0, 0.0], fit = ["wf_one"] }
        }
        .into(),
    );
    let first = add_child_widget(
        &app,
        column,
        "first",
        &toml::toml! { kind = "label" text = "" role = "y" }.into(),
    );
    for i in 0..2 {
        add_child_widget(
            &app,
            column,
            &format!("more{i}"),
            &toml::toml! { kind = "label" text = "" role = "y" }.into(),
        );
    }
    let ctx = egui::Context::default();
    settled(&app, &ctx);
    assert!(close(rect(first).height(), 50.0), "{:?}", rect(first));
}

#[test]
fn a_hold_on_a_button_whose_theme_hides_its_caption_shows_it() {
    let (_dir, app) = app_with("[roles.bare]\nshow_text = false\n");
    crate::widget_scrolling::as_touchscreen(&app);
    add_widget(
        &app,
        &toml::toml! {
            kind = "button" text = "Settings" role = "bare" theme = "themes/t.toml"
            x = 0.0 y = 0.0 width = 80.0 height = 40.0
        }
        .into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let says = |out: &egui::FullOutput| {
        out.shapes.iter().any(|s| match &s.shape {
            egui::epaint::Shape::Text(text) => text.galley.text().contains("Settings"),
            _ => false,
        })
    };
    let down = pass_at(&app, &ctx, touch(egui::pos2(40.0, 20.0), true), Some(0.0));
    assert!(!says(&down), "the caption showed before the hold");
    pass_at(&app, &ctx, vec![], Some(1.0));
    let held = pass_at(&app, &ctx, vec![], Some(1.1));
    assert!(says(&held), "holding the button did not show its caption");
}

#[test]
fn a_theme_s_show_text_draws_a_button_without_its_caption() {
    let (_dir, app) = app_with("[roles.bare]\nshow_text = false\n");
    let row = add_widget(
        &app,
        &toml::toml! { kind = "row" theme = "themes/t.toml" x = 0.0 y = 0.0 padding = 0.0 }.into(),
    );
    let worded = add_child_widget(
        &app,
        row,
        "worded",
        &toml::toml! { kind = "button" text = "A long caption" }.into(),
    );
    let bare = add_child_widget(
        &app,
        row,
        "bare",
        &toml::toml! { kind = "button" text = "A long caption" role = "bare" }.into(),
    );
    let ctx = egui::Context::default();
    settled(&app, &ctx);
    assert!(
        rect(bare).width() + 40.0 < rect(worded).width(),
        "{:?} {:?}",
        rect(bare),
        rect(worded)
    );
}

#[test]
fn a_theme_s_truncate_lets_a_caption_give_way_in_its_row() {
    let (_dir, app) = app_with("[roles.cut]\ntruncate = true\n");
    let page = add_widget(
        &app,
        &toml::toml! {
            kind = "column" theme = "themes/t.toml" x = 0.0 y = 0.0 width = 120.0 padding = 0.0
        }
        .into(),
    );
    let row = add_child_widget(
        &app,
        page,
        "row",
        &toml::toml! { kind = "row" width_percent = 100.0 padding = 0.0 widget_layout = { gap = [0.0, 0.0] } }
            .into(),
    );
    let text = "A caption far longer than the row it sits in";
    let cut = add_child_widget(
        &app,
        row,
        "cut",
        &toml::toml! { kind = "label" text = text role = "cut" }.into(),
    );
    let ctx = egui::Context::default();
    settled(&app, &ctx);
    assert!(rect(cut).width() <= 120.6, "{:?}", rect(cut));
}

#[test]
fn a_table_named_for_a_word_no_project_declares_is_refused() {
    let (_dir, app) = app_with("");
    let node = add_widget(&app, &toml::toml! { kind = "row" }.into());
    let declared = toml::toml! { wf_compact = { width = 40.0 } };
    balaur::components::patch(&app.engine, node, "widget", &declared.into())
        .expect("a declared word's table");
    let undeclared = toml::toml! { wf_nowhere = { width = 40.0 } };
    let refused = balaur::components::patch(&app.engine, node, "widget", &undeclared.into());
    assert!(
        refused.is_err_and(|why| format!("{why:#}").contains("wf_nowhere")),
        "an undeclared word"
    );
    // A scene naming one in `classes` is refused too; a script's write of
    // one is said once and leaves it out.
    let other = balaur::scene::spawn_node(&mut app.engine.world_mut(), "Other", app.engine.root());
    let named: toml::Value = toml::toml! { kind = "row" classes = ["wf_nowhere"] }.into();
    assert!(balaur::components::add(&app.engine, other, "widget", Some(&named)).is_err());
}

/// Three boxes of role `x`, 100 by 10, each word narrower; a fit row that
/// climbs all three to fit 100.
const LADDER: &str = "[roles.x]\nwidth = 100.0\nheight = 10.0\n\
    [roles.x.wf_compact]\nwidth = 80.0\n\
    [roles.x.wf_one]\nwidth = 60.0\n\
    [roles.x.wf_two]\nwidth = 30.0\n\
    [roles.bar]\nfit = [\"wf_compact\", \"wf_one\", \"wf_two\"]\n";

/// One frame as a host runs it: egui reruns the pass while one asks.
fn frame(app: &App, ctx: &egui::Context) {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(640.0, 480.0),
        )),
        ..Default::default()
    };
    let mut out = ctx.run_pass(input, |ctx| balaur_ui::run_pass(&app.engine, ctx));
    // A renderer uploads these; unapplied, dropping them panics.
    out.textures_delta.clear();
}

#[test]
fn a_fit_row_settles_every_step_before_its_frame_draws() {
    let (_dir, app) = app_with(LADDER);
    let (_page, _row, boxes) = bar_of(&app, 100.0, toml::Value::Float(0.0));
    let ctx = egui::Context::default();
    // The first frame installs the fonts.
    pass(&app, &ctx, vec![]);
    frame(&app, &ctx);
    assert!(
        close(rect(boxes[2]).width(), 30.0),
        "the last word, in the frame that drew: {:?}",
        rect(boxes[2])
    );
}

// A step can take a widget away whole: its class table's `hidden`, as the
// site's `fit-name:hidden`. The first box goes at the last step, so the
// boxes after it start the row.
#[test]
fn a_fit_step_takes_away_a_widget_its_class_table_hides() {
    let (_dir, app) = app_with(BOXES);
    let page = add_widget(
        &app,
        &toml::toml! {
            kind = "column" theme = "themes/t.toml" x = 0.0 y = 0.0 width = 100.0 height = 100.0
            padding = 0.0
        }
        .into(),
    );
    let row = add_child_widget(
        &app,
        page,
        "bar",
        &toml::toml! {
            kind = "row" role = "bar" width_percent = 100.0 padding = 0.0
            widget_layout = { gap = [0.0, 0.0], align_items = "start" }
        }
        .into(),
    );
    add_child_widget(
        &app,
        row,
        "away",
        &toml::toml! { kind = "label" text = "" role = "x" wf_two = { hidden = true } }.into(),
    );
    let boxes: Vec<Entity> = (0..3)
        .map(|i| {
            add_child_widget(
                &app,
                row,
                &format!("b{i}"),
                &toml::toml! { kind = "label" text = "" role = "x" }.into(),
            )
        })
        .collect();
    let ctx = egui::Context::default();
    settled(&app, &ctx);
    // 400, then 240 with the first word; 90 with the second, the first box gone.
    assert!(close(rect(boxes[0]).width(), 30.0), "{:?}", rect(boxes[0]));
    assert!(
        close(rect(boxes[0]).min.x, rect(row).min.x),
        "the hidden box kept its place: {:?} in {:?}",
        rect(boxes[0]),
        rect(row)
    );

    // Room for all of it: the word goes, and the widget with it comes back.
    let wider = toml::toml! { width = 500.0 };
    balaur::components::patch(&app.engine, page, "widget", &wider.into()).unwrap();
    settled(&app, &ctx);
    assert!(
        close(rect(boxes[0]).min.x, rect(row).min.x + 100.0),
        "the box back before it: {:?} in {:?}",
        rect(boxes[0]),
        rect(row)
    );
}

/// The 640 by 480 the passes draw in, at a scale of one, under a Mac's
/// see-through title bar 52 tall whose buttons reach 92 in from the left.
fn under_title_bar(app: &App) {
    balaur_core::facts::update_device(
        &app.engine,
        |facts: &mut balaur_core::facts::DeviceFacts| {
            facts.screen_size = [640.0, 480.0];
            facts.ui_scale = 1.0;
            facts.safe_area = [0.0, 52.0, 0.0, 0.0];
            facts.titlebar = [52.0, 92.0, 0.0];
        },
    );
}

/// A bar of role `bar` across a root `width` wide at the window's corner
/// that keeps nothing clear itself, the bar keeping clear of the title bar,
/// holding the three boxes of `BOXES`.
fn title_bar_row(app: &App, width: f64) -> (Entity, Vec<Entity>) {
    let shell = add_widget(
        app,
        &toml::toml! {
            kind = "column" theme = "themes/t.toml" x = 0.0 y = 0.0 width = width height = 480.0
            safe_area = [] padding = 0.0 widget_layout = { align_items = "stretch" }
        }
        .into(),
    );
    let bar = add_child_widget(
        app,
        shell,
        "bar",
        &toml::toml! {
            kind = "row" role = "bar" height = 52.0 padding = 0.0 safe_padding = ["left", "top"]
            widget_layout = { gap = [0.0, 0.0], align_items = "start" }
        }
        .into(),
    );
    let boxes = (0..3)
        .map(|i| {
            add_child_widget(
                app,
                bar,
                &format!("b{i}"),
                &toml::toml! { kind = "label" text = "" role = "x" }.into(),
            )
        })
        .collect();
    (bar, boxes)
}

// Beside a Mac window's buttons a fit gives way first (300: its first word);
// where not even its last step fits (150), the bar goes below them.
#[test]
fn a_fit_bar_gives_way_beside_the_window_s_buttons_before_it_drops_below_them() {
    let (_dir, app) = app_with(BOXES);
    let (bar, boxes) = title_bar_row(&app, 300.0);
    under_title_bar(&app);
    let ctx = egui::Context::default();
    settled(&app, &ctx);
    let first = rect(boxes[0]);
    assert!(close(first.width(), 60.0), "the first word: {first:?}");
    assert!(
        first.min.y < 52.0 && first.min.x >= 92.0 - 0.5,
        "the boxes left the buttons' side: {first:?}"
    );
    assert!(close(rect(bar).height(), 52.0), "{:?}", rect(bar));

    let (_dir, app) = app_with(BOXES);
    let (bar, boxes) = title_bar_row(&app, 150.0);
    under_title_bar(&app);
    let ctx = egui::Context::default();
    settled(&app, &ctx);
    let first = rect(boxes[0]);
    assert!(close(first.width(), 30.0), "the last word: {first:?}");
    assert!(
        first.min.y >= 52.0 - 0.5,
        "beside buttons it cannot fit beside: {first:?}"
    );
    assert!(close(rect(bar).height(), 104.0), "{:?}", rect(bar));
}

// A name its last step cuts counts as what is left of it: the bar stays
// beside the window's buttons with the name cut, not below them.
/// A bar beside the window's buttons 20 short of what its boxes and `name`,
/// put in it by `hold`, need at the last step: the name is cut, the bar stays.
fn cuts_its_name_beside_the_buttons(hold: fn(&App, Entity) -> Entity) {
    let cut = format!("{BOXES}[roles.name]\n[roles.name.wf_two]\ntruncate = true\n");
    let laid = |wide: f64| {
        let (dir, app) = app_with(&cut);
        let (bar, _) = title_bar_row(&app, wide);
        let name = add_child_widget(
            &app,
            hold(&app, bar),
            "name",
            &toml::toml! { kind = "label" text = "At the restaurant" role = "name" }.into(),
        );
        under_title_bar(&app);
        settled(&app, &egui::Context::default());
        let at = (rect(bar), rect(name));
        drop(dir);
        at
    };
    let whole = laid(400.0).1.width();
    let (bar, name) = laid(f64::from(92.0 + 90.0 + whole - 20.0));
    assert!(
        name.min.y < 52.0,
        "the bar went below the buttons: {name:?}"
    );
    assert!(name.width() < whole - 10.0, "the name is not cut: {name:?}");
    assert!(close(bar.height(), 52.0), "{bar:?}");
}

#[test]
fn a_fit_bar_cuts_its_name_before_it_drops_below_the_window_s_buttons() {
    cuts_its_name_beside_the_buttons(|_, bar| bar);
}

#[test]
fn a_fit_bar_cuts_a_name_in_a_row_it_holds() {
    cuts_its_name_beside_the_buttons(|app, bar| {
        add_child_widget(
            app,
            bar,
            "held",
            &toml::toml! { kind = "row" shrink = 1 }.into(),
        )
    });
}

#[test]
fn a_window_put_in_a_class_word_passes_it_to_what_it_holds() {
    let (_dir, app) =
        app_with("[roles.x]\nwidth = 100.0\nheight = 10.0\n[roles.x.wf_compact]\nwidth = 40.0\n");
    let window = add_widget(
        &app,
        &toml::toml! { kind = "window" text = "W" theme = "themes/t.toml" x = 0.0 y = 0.0 width = 300.0 height = 200.0 }
            .into(),
    );
    let column = add_child_widget(
        &app,
        window,
        "column",
        &toml::toml! { kind = "column" padding = 0.0 }.into(),
    );
    let label = add_child_widget(
        &app,
        column,
        "label",
        &toml::toml! { kind = "label" text = "" role = "x" }.into(),
    );
    let ctx = egui::Context::default();
    settled(&app, &ctx);
    assert!(close(rect(label).width(), 100.0), "{:?}", rect(label));

    let table = toml::toml! { classes = ["wf_compact"] };
    balaur::components::patch(&app.engine, window, "widget", &table.into()).unwrap();
    settled(&app, &ctx);
    assert!(close(rect(label).width(), 40.0), "{:?}", rect(label));
}

// A fit row that wraps keeps one line while it has words left to give way,
// and with every one in force wraps as it says rather than run past its end.
#[test]
fn a_fit_row_that_wraps_wraps_once_its_words_are_spent() {
    let (_dir, app) = app_with(BOXES);
    let page = add_widget(
        &app,
        &toml::toml! {
            kind = "column" theme = "themes/t.toml" x = 0.0 y = 0.0 width = 80.0 height = 100.0
            padding = 0.0
        }
        .into(),
    );
    let row = add_child_widget(
        &app,
        page,
        "bar",
        &toml::toml! {
            kind = "row" role = "bar" width_percent = 100.0 padding = 0.0
            widget_layout = { gap = [0.0, 0.0], align_items = "start", wrap_children = "wrap" }
        }
        .into(),
    );
    let boxes: Vec<Entity> = (0..3)
        .map(|i| {
            add_child_widget(
                &app,
                row,
                &format!("b{i}"),
                &toml::toml! { kind = "label" text = "" role = "x" }.into(),
            )
        })
        .collect();
    let ctx = egui::Context::default();
    settled(&app, &ctx);
    let drawn: Vec<egui::Rect> = boxes.iter().map(|b| rect(*b)).collect();
    assert!(
        close(drawn[0].width(), 30.0),
        "every word in force: {drawn:?}"
    );
    assert!(
        close(drawn[2].min.x, 0.0) && close(drawn[2].min.y, 10.0),
        "the third box wraps to a second line: {drawn:?}"
    );
    assert!(
        drawn.iter().all(|r| r.max.x <= 80.5),
        "nothing runs past the row's end: {drawn:?}"
    );
}

/// A page `width` wide with a line of role `line` across it: a fit row of
/// role `bar` holding the three boxes of `BOXES`, taking the room left, and
/// a box of role `end` after it.
fn fit_in_a_fit(app: &App, width: f64) -> (Entity, Vec<Entity>, Entity) {
    let (page, line) = line_of(app, width, "line", toml::Value::Float(0.0));
    let inner = add_child_widget(
        app,
        line,
        "inner",
        &toml::toml! {
            kind = "row" role = "bar" grow = 1.0 padding = 0.0
            widget_layout = { gap = [0.0, 0.0], align_items = "start" }
        }
        .into(),
    );
    let boxes = boxes_in(app, inner);
    let end = add_child_widget(
        app,
        line,
        "end",
        &toml::toml! { kind = "label" text = "" role = "end" }.into(),
    );
    (page, boxes, end)
}

// The row inside takes every word it has before the one holding it takes
// its first, and takes them back into the room that word made.
#[test]
fn a_fit_row_inside_another_gives_way_first() {
    let theme = format!(
        "{BOXES}[roles.line]\nfit = [\"wf_compact\"]\n\
         [roles.end]\nwidth = 100.0\nheight = 10.0\n\
         [roles.end.wf_compact]\nwidth = 5.0\n"
    );
    let (_dir, app) = app_with(&theme);
    let (page, boxes, end) = fit_in_a_fit(&app, 420.0);
    let ctx = egui::Context::default();
    // The line's width, then a box's and the end's.
    for (width, inside, after) in [
        (420.0, 100.0, 100.0),
        (300.0, 60.0, 100.0),
        (195.0, 30.0, 100.0),
        // 30 a box and 100 are 190: the end gives way, and 184 hold 60 a box.
        (189.0, 60.0, 5.0),
        (120.0, 30.0, 5.0),
        (195.0, 30.0, 100.0),
        (420.0, 100.0, 100.0),
    ] {
        let sized = toml::toml! { width = width };
        balaur::components::patch(&app.engine, page, "widget", &sized.into()).unwrap();
        settled(&app, &ctx);
        assert!(
            close(rect(boxes[0]).width(), inside) && close(rect(end).width(), after),
            "at {width}: a box {:?}, the end {:?}",
            rect(boxes[0]),
            rect(end)
        );
    }
}

// Eleven words over the two inside are more passes than one ladder takes.
#[test]
fn a_fit_row_inside_another_settles_before_its_frame_draws() {
    let theme = format!(
        "{BOXES}[roles.line]\nfit = [\"wf_compact\", \"wf_three\", \"wf_four\", \"wf_five\", \"wf_six\", \"wf_seven\", \"wf_eight\", \"wf_nine\", \"wf_ten\", \"wf_eleven\", \"wf_twelve\"]\n\
         [roles.end]\nwidth = 100.0\nheight = 10.0\n\
         [roles.end.wf_twelve]\nwidth = 5.0\n"
    );
    let (_dir, app) = app_with(&theme);
    let (_page, _boxes, end) = fit_in_a_fit(&app, 120.0);
    let ctx = egui::Context::default();
    // The first frame installs the fonts.
    pass(&app, &ctx, vec![]);
    frame(&app, &ctx);
    assert!(
        close(rect(end).width(), 5.0),
        "the last word, in the frame that drew: {:?}",
        rect(end)
    );
}

// What a row can give up of its width is none of a column's height: the
// column takes its own word however narrow the row in it could get.
#[test]
fn a_fit_column_counts_no_width_a_row_in_it_gives() {
    let theme = format!(
        "{BOXES}[roles.tall]\nfit = [\"wf_compact\"]\n\
         [roles.foot]\nwidth = 10.0\nheight = 60.0\n\
         [roles.foot.wf_compact]\nheight = 20.0\n"
    );
    let (_dir, app) = app_with(&theme);
    let page = add_widget(
        &app,
        &toml::toml! {
            kind = "column" role = "tall" theme = "themes/t.toml" x = 0.0 y = 0.0
            width = 200.0 height = 50.0 padding = 0.0
            widget_layout = { gap = [0.0, 0.0] }
        }
        .into(),
    );
    let bar = toml::toml! {
        kind = "row" role = "bar" padding = 0.0
        widget_layout = { gap = [0.0, 0.0], align_items = "start" }
    };
    let row = add_child_widget(&app, page, "row", &bar.into());
    boxes_in(&app, row);
    let foot = toml::toml! { kind = "label" text = "" role = "foot" };
    let foot = add_child_widget(&app, page, "foot", &foot.into());
    let ctx = egui::Context::default();
    // Wide and back, so the row has every step of its own measured.
    for width in [60.0, 200.0] {
        let sized = toml::toml! { width = width };
        balaur::components::patch(&app.engine, page, "widget", &sized.into()).unwrap();
        settled(&app, &ctx);
    }
    assert!(
        close(rect(foot).height(), 20.0),
        "70 do not fit 50: {:?}",
        rect(foot)
    );
}

#[test]
fn a_button_s_trailing_chip_answers_the_words_in_force() {
    let (_dir, app) =
        app_with("[roles.tag]\nfont_size = 40.0\n[roles.tag.wf_compact]\nfont_size = 10.0\n");
    let page = add_widget(
        &app,
        &toml::toml! {
            kind = "column" theme = "themes/t.toml" x = 0.0 y = 0.0 padding = 0.0
            widget_layout = { align_items = "start" }
        }
        .into(),
    );
    let chip = |name: &str, classes: &[&str]| {
        let classes: Vec<toml::Value> = classes.iter().map(|word| (*word).into()).collect();
        let button = toml::toml! {
            kind = "button" text = "a" classes = classes
            widget_button = { trailing = "888888", trailing_role = "tag" }
        };
        add_child_widget(&app, page, name, &button.into())
    };
    let plain = chip("plain", &[]);
    let compact = chip("compact", &["wf_compact"]);
    let ctx = egui::Context::default();
    settled(&app, &ctx);
    let (plain, compact) = (rect(plain).width(), rect(compact).width());
    assert!(compact + 40.0 < plain, "{compact} beside {plain}");
}

// A role's four sides are a dropdown's and a chip's too, over what the kind
// pads them by.
#[test]
fn a_role_s_four_sides_pad_a_dropdown_and_a_chip() {
    let (_dir, app) = app_with(
        "[dropdown]\npadding_x = 12.0\npadding_y = 2.0\n[roles.even]\npadding = 0.0\n\
         [roles.sides]\npadding = [8.0, 4.0, 28.0, 2.0]\n",
    );
    let page = add_widget(
        &app,
        &toml::toml! {
            kind = "column" theme = "themes/t.toml" x = 0.0 y = 0.0 padding = 0.0
            widget_layout = { align_items = "start" }
        }
        .into(),
    );
    let words = "a caption wider than the least box";
    let made = ["even", "sides"].map(|role| {
        let dropdown = toml::toml! { kind = "dropdown" text = words role = role widget_dropdown = { options = ["a"] } };
        let button = toml::toml! { kind = "button" text = "a" widget_button = { trailing = "8", trailing_role = role } };
        (
            add_child_widget(&app, page, &format!("d_{role}"), &dropdown.into()),
            add_child_widget(&app, page, &format!("b_{role}"), &button.into()),
        )
    });
    let ctx = egui::Context::default();
    settled(&app, &ctx);
    let [even, sides] = made.map(|(dropdown, button)| (rect(dropdown), rect(button)));
    assert!(
        close(sides.0.width() - even.0.width(), 36.0),
        "a dropdown: {sides:?} beside {even:?}"
    );
    assert!(
        close(sides.1.width() - even.1.width(), 36.0),
        "a chip: {sides:?} beside {even:?}"
    );
}
