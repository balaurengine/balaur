//! A finger a script feeds with `input::set_touch`, met by the widgets as a
//! finger the window reported: pressed, held and dragged with no egui event
//! from the test.

use balaur::{AppConfig, standard_app};
use balaur_core::App;
use balaur_core::hecs::Entity;
use balaur_script::Value;
use egui::pos2;

use crate::support::{
    add_child_widget, add_widget, clicked, consume_input, pass_at, root_rect, settle,
};
use crate::widget_menus::{context_scene, rows_drawn};
use crate::widget_scrolling::{as_touchscreen, list};

const FINGER: &str = "pub class Finger { node: Node }
impl Finger {
    pub fn touch(id: int, x: float, y: float, phase: str) {
        input::set_touch(id, vec2(x, y), phase);
    }
}
";

/// An app with an empty scene and a node whose script feeds a finger.
fn app_with_finger() -> (tempfile::TempDir, App, Entity) {
    app_feeding(FINGER)
}

/// The same, its script `source`, a class `Finger` with `touch`.
fn app_feeding(source: &str) -> (tempfile::TempDir, App, Entity) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"fixture\"\nmain_scene = \"main.toml\"\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("main.toml"), "").unwrap();
    std::fs::create_dir_all(dir.path().join("scripts")).unwrap();
    std::fs::write(dir.path().join("scripts").join("finger.bs"), source).unwrap();
    let mut config = AppConfig::dev(dir.path().to_string_lossy().as_ref());
    config.watch = false;
    let app = standard_app(config).unwrap();
    let root = app.engine.root();
    let finger = balaur::scene::spawn_node(&mut app.engine.world_mut(), "Finger", root);
    app.engine
        .script_host()
        .unwrap()
        .attach(balaur::node_id_of(finger), "scripts/finger.bs")
        .unwrap();
    (dir, app, finger)
}

/// Finger 0 at `at`, in window pixels, through `input::set_touch`.
fn feed(app: &App, finger: Entity, at: egui::Pos2, phase: &str) {
    feed_finger(app, finger, 0, at, phase);
}

/// Finger `id` at `at`, as [`feed`] does finger 0.
fn feed_finger(app: &App, finger: Entity, id: i64, at: egui::Pos2, phase: &str) {
    let args = [
        Value::Int(id),
        Value::Num(f64::from(at.x)),
        Value::Num(f64::from(at.y)),
        Value::Str(phase.into()),
    ];
    let fed = app
        .engine
        .script_host()
        .unwrap()
        .call_on(balaur::node_id_of(finger), "touch", &args);
    assert!(fed.is_some(), "the script fed no finger");
}

/// One frame for what was fed: the tick that delivers it, the pass egui
/// meets it in, and the tick that applies what the widgets heard.
fn frame(app: &mut App, ctx: &egui::Context, time: Option<f64>) -> egui::FullOutput {
    consume_input(app);
    let out = pass_at(app, ctx, vec![], time);
    consume_input(app);
    out
}

fn heard(app: &App, entity: Entity, event: &str) -> Vec<Value> {
    balaur_core::events::delivered_from(&app.engine, entity, event)
}

#[test]
fn a_fed_finger_pressed_and_lifted_on_a_button_clicks_it() {
    let (_dir, mut app, finger) = app_with_finger();
    let button = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "Go" x = 0.0 y = 0.0 }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let at = balaur_ui::widget_rect(button)
        .expect("the button drew")
        .center();
    feed(&app, finger, at, "start");
    frame(&mut app, &ctx, None);
    assert_eq!(
        heard(&app, button, "pointer_down"),
        vec![Value::Str("left".into())]
    );
    assert!(!clicked(&app, button), "a finger still down clicked");
    feed(&app, finger, at, "end");
    frame(&mut app, &ctx, None);
    assert_eq!(
        heard(&app, button, "pointer_up"),
        vec![Value::Str("left".into())]
    );
    assert!(clicked(&app, button), "the lifted finger did not click");
}

// Under `[input] long_press_seconds` the hold is still a press; past it,
// egui's long touch opens the menu the widget names.
#[test]
fn a_fed_finger_held_past_long_press_seconds_opens_the_named_menu() {
    let (_dir, mut app, finger) = app_with_finger();
    balaur_core::settings::set(
        &app.engine,
        "input/long_press_seconds",
        toml::Value::Float(0.3),
    );
    let target = context_scene(&app, "label");
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let at = root_rect(&ctx, target).center();
    feed(&app, finger, at, "start");
    frame(&mut app, &ctx, Some(1.0));
    frame(&mut app, &ctx, Some(1.1));
    let early = frame(&mut app, &ctx, Some(1.2));
    assert!(
        rows_drawn(&early, 173.0).is_none(),
        "a finger held under long_press_seconds opened the menu"
    );
    frame(&mut app, &ctx, Some(1.4));
    let held = frame(&mut app, &ctx, Some(1.45));
    assert!(
        rows_drawn(&held, 173.0).is_some(),
        "a fed finger held past long_press_seconds opened no menu"
    );
}

#[test]
fn a_fed_finger_dragged_up_a_scroll_moves_what_it_holds() {
    let (_dir, mut app, finger) = app_with_finger();
    let (_holder, _first, sixth) = list(&app, toml::toml! { axis = "vertical" }.into());
    as_touchscreen(&app);
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let before = balaur_ui::widget_rect(sixth).expect("the line drew").min.y;
    feed(&app, finger, pos2(20.0, 80.0), "start");
    frame(&mut app, &ctx, None);
    for step in 1..=6 {
        feed(&app, finger, pos2(20.0, 80.0 - 12.0 * step as f32), "move");
        frame(&mut app, &ctx, None);
    }
    frame(&mut app, &ctx, None);
    let moved = before - balaur_ui::widget_rect(sixth).expect("the line drew").min.y;
    assert!(moved > 40.0, "a fed finger's drag did not scroll: {moved}");
}

/// A card as a game's tile is: a column whose click its binding hears,
/// holding a picture button that takes no press and a wrapped name.
fn card(app: &App) -> (Entity, Entity, Entity) {
    let card = add_widget(
        app,
        &toml::toml! {
            kind = "column" x = 0.0 y = 0.0 width = 160.0 height = 160.0
            bindings = { rows = [{ event = "pointer_click", action = "call", target = "..", value = "on_go" }] }
        }
        .into(),
    );
    let icon = add_child_widget(
        app,
        card,
        "Icon",
        &toml::toml! { kind = "button" text = "*" interactive = false widget_button = { icon = "star" } }.into(),
    );
    let name = add_child_widget(
        app,
        card,
        "Name",
        &toml::toml! { kind = "label" text = "Word match" widget_text = { wrap = true } }.into(),
    );
    (card, icon, name)
}

const MOUSE: &str = "pub class Finger { node: Node }
impl Finger {
    pub fn touch(id: int, x: float, y: float, phase: str) {
        input::set_mouse_position(vec2(x, y));
        input::set_mouse_down(0, phase == \"start\");
    }
}
";

/// A fed tap at the centre of `at`, pressed and lifted a frame apart.
fn tap(app: &mut App, ctx: &egui::Context, feeder: Entity, at: Entity) {
    let at = balaur_ui::widget_rect(at)
        .expect("the widget drew")
        .center();
    feed(app, feeder, at, "start");
    frame(app, ctx, None);
    feed(app, feeder, at, "end");
    frame(app, ctx, None);
}

#[test]
fn a_fed_finger_on_a_card_s_picture_or_name_clicks_the_card() {
    for on_picture in [true, false] {
        let (_dir, mut app, finger) = app_with_finger();
        let (card, icon, name) = card(&app);
        let ctx = egui::Context::default();
        settle(&app, &ctx);
        tap(&mut app, &ctx, finger, if on_picture { icon } else { name });
        assert!(clicked(&app, card), "a tap on the picture: {on_picture}");
        assert!(!clicked(&app, icon), "the picture lets the press through");
    }
}

#[test]
fn a_fed_mouse_click_on_a_card_s_picture_clicks_the_card() {
    let (_dir, mut app, mouse) = app_feeding(MOUSE);
    let (card, icon, _name) = card(&app);
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    tap(&mut app, &ctx, mouse, icon);
    assert!(clicked(&app, card));
}

#[test]
fn a_click_on_a_view_says_where_it_landed() {
    let (_dir, mut app, mouse) = app_feeding(MOUSE);
    let view = add_widget(
        &app,
        &toml::toml! {
            kind = "view" x = 0.0 y = 0.0 width = 200.0 height = 100.0
            bindings = { rows = [{ event = "emitted:view_clicked", action = "call", target = "..", value = "on_go" }] }
        }
        .into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    feed(&app, mouse, pos2(30.0, 60.0), "start");
    frame(&mut app, &ctx, None);
    feed(&app, mouse, pos2(30.0, 60.0), "end");
    frame(&mut app, &ctx, None);
    assert_eq!(
        heard(&app, view, "view_clicked"),
        vec![Value::Vec2([30.0, 60.0])]
    );
    assert!(clicked(&app, view));
    assert!(balaur_ui::click_at(
        &app.engine,
        view,
        Some([5.0, 6.0]),
        false
    ));
    consume_input(&mut app);
    assert_eq!(
        heard(&app, view, "view_clicked"),
        vec![Value::Vec2([5.0, 6.0])]
    );
}

/// A finger down in the middle of `on` for two seconds, a frame each tenth,
/// and up again: whether `button` was clicked.
fn held_for_two_seconds(app: &mut App, finger: Entity, on: Entity, button: Entity) -> bool {
    let ctx = egui::Context::default();
    settle(app, &ctx);
    let at = balaur_ui::widget_rect(on).expect("it drew").center();
    feed(app, finger, at, "start");
    for tenth in 0..20 {
        frame(app, &ctx, Some(1.0 + f64::from(tenth) * 0.1));
    }
    feed(app, finger, at, "end");
    frame(app, &ctx, Some(3.0));
    clicked(app, button)
}

#[test]
fn a_button_held_for_long_and_let_go_is_pressed() {
    for kind in ["button", "checkbox", "switch"] {
        let (_dir, mut app, finger) = app_with_finger();
        let button = add_widget(
            &app,
            &toml::toml! { kind = kind text = "Go" x = 0.0 y = 0.0 }.into(),
        );
        assert!(
            held_for_two_seconds(&mut app, finger, button, button),
            "{kind}"
        );
    }
}

// A button shows its cut caption nowhere else, so a hold has nothing to open.
#[test]
fn a_button_that_cuts_its_caption_is_pressed_by_a_long_hold() {
    let (_dir, mut app, finger) = app_with_finger();
    let button = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "Go" x = 0.0 y = 0.0 width = 80.0 }.into(),
    );
    let cut = toml::toml! { truncate = true };
    balaur::components::patch(&app.engine, button, "widget_text", &cut.into()).unwrap();
    assert!(held_for_two_seconds(&mut app, finger, button, button));
}

// Whoever taps while a frame takes a second lets go long before the app hears
// of it.
#[test]
fn a_tap_on_a_button_that_meets_a_slow_frame_clicks_it() {
    let (_dir, mut app, finger) = app_with_finger();
    let button = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "Go" x = 0.0 y = 0.0 }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let at = balaur_ui::widget_rect(button).expect("it drew").center();
    feed(&app, finger, at, "start");
    frame(&mut app, &ctx, Some(1.0));
    feed(&app, finger, at, "end");
    frame(&mut app, &ctx, Some(2.5));
    assert!(clicked(&app, button));
}

// The hold is the tooltip's, or the menu's of what the button stands in.
#[test]
fn a_hold_that_opens_something_presses_no_button() {
    let (_dir, mut app, finger) = app_with_finger();
    let told = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "Go" tooltip = "Away" x = 0.0 y = 0.0 }.into(),
    );
    assert!(!held_for_two_seconds(&mut app, finger, told, told));

    let (_dir, mut app, finger) = app_with_finger();
    let panel = add_widget(
        &app,
        &toml::toml! { kind = "column" context = "Menu" x = 0.0 y = 0.0 }.into(),
    );
    let button = add_child_widget(
        &app,
        panel,
        "Button",
        &toml::toml! { kind = "button" text = "Go" }.into(),
    );
    assert!(!held_for_two_seconds(&mut app, finger, button, button));
}

// The press after a long one is measured again.
#[test]
fn a_menu_still_opens_for_a_hold_after_a_button_was_held() {
    let (_dir, mut app, finger) = app_with_finger();
    let button = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "Go" x = 300.0 y = 300.0 }.into(),
    );
    let target = context_scene(&app, "label");
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let at = balaur_ui::widget_rect(button).expect("it drew").center();
    feed(&app, finger, at, "start");
    frame(&mut app, &ctx, Some(1.0));
    frame(&mut app, &ctx, Some(3.0));
    feed(&app, finger, at, "end");
    frame(&mut app, &ctx, Some(3.1));
    assert!(clicked(&app, button));
    let at = root_rect(&ctx, target).center();
    feed(&app, finger, at, "start");
    frame(&mut app, &ctx, Some(4.0));
    frame(&mut app, &ctx, Some(5.5));
    let held = frame(&mut app, &ctx, Some(5.6));
    assert!(rows_drawn(&held, 173.0).is_some(), "no menu opened");
}

/// A finger on one of two buttons: its id, the button, how far right of its
/// middle, and the phase.
type Touch = (i64, usize, f32, &'static str);

/// The buttons clicked, in order, by the touches each frame feeds, and by the
/// frames after that something is still owed.
fn clicked_by(frames: &[&[Touch]]) -> Vec<usize> {
    let (_dir, mut app, finger) = app_with_finger();
    let buttons = [
        toml::toml! { kind = "button" text = "A" x = 0.0 y = 0.0 width = 100.0 },
        toml::toml! { kind = "button" text = "B" x = 200.0 y = 0.0 width = 100.0 },
    ]
    .map(|row| add_widget(&app, &row.into()));
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let mut order = Vec::new();
    for touches in frames.iter().copied().chain([[].as_slice(); 3]) {
        for &(id, on, right, phase) in touches {
            let at = balaur_ui::widget_rect(buttons[on])
                .expect("it drew")
                .center();
            feed_finger(&app, finger, id, at + egui::vec2(right, 0.0), phase);
        }
        frame(&mut app, &ctx, None);
        for (place, button) in buttons.iter().enumerate() {
            order.extend(heard(&app, *button, "pointer_click").iter().map(|_| place));
        }
    }
    order
}

const DOWN: &str = "start";
const MOVED: &str = "move";
const UP: &str = "end";
const GONE: &str = "cancel";

#[test]
fn a_finger_that_lands_before_the_other_lifts_clicks_too() {
    let first_lifts_first: &[&[Touch]] = &[
        &[(0, 0, 0.0, DOWN)],
        &[(1, 1, 0.0, DOWN)],
        &[(0, 0, 0.0, UP)],
        &[(1, 1, 0.0, UP)],
    ];
    assert_eq!(clicked_by(first_lifts_first), [0, 1]);
    let second_lifts_first: &[&[Touch]] = &[
        &[(0, 0, 0.0, DOWN)],
        &[(1, 1, 0.0, DOWN)],
        &[(1, 1, 0.0, UP)],
        &[(0, 0, 0.0, UP)],
    ];
    assert_eq!(clicked_by(second_lifts_first), [0, 1]);
}

#[test]
fn thumbs_typing_over_each_other_are_heard_in_the_order_they_landed() {
    let frames: &[&[Touch]] = &[
        &[(0, 0, 0.0, DOWN)],
        &[(1, 1, 0.0, DOWN)],
        &[(0, 0, 0.0, UP), (2, 0, 0.0, DOWN)],
        &[(1, 1, 0.0, UP), (3, 1, 0.0, DOWN)],
        &[(2, 0, 0.0, UP)],
        &[(3, 1, 0.0, UP)],
    ];
    assert_eq!(clicked_by(frames), [0, 1, 0, 1]);
}

#[test]
fn taps_met_by_one_slow_frame_all_click() {
    let apart: &[&[Touch]] = &[&[
        (0, 0, 0.0, DOWN),
        (0, 0, 0.0, UP),
        (1, 1, 0.0, DOWN),
        (1, 1, 0.0, UP),
    ]];
    assert_eq!(clicked_by(apart), [0, 1]);
    let same: &[&[Touch]] = &[&[
        (0, 0, 0.0, DOWN),
        (0, 0, 0.0, UP),
        (1, 0, 0.0, DOWN),
        (1, 0, 0.0, UP),
    ]];
    assert_eq!(clicked_by(same), [0, 0]);
}

#[test]
fn a_pinch_and_a_canceled_finger_click_nothing() {
    let pinch: &[&[Touch]] = &[
        &[(0, 0, 0.0, DOWN)],
        &[(1, 1, 0.0, DOWN)],
        &[(0, 0, 30.0, MOVED), (1, 1, -30.0, MOVED)],
        &[(1, 1, -30.0, UP)],
        &[(0, 0, 30.0, UP)],
    ];
    assert_eq!(clicked_by(pinch), [0; 0]);
    let canceled: &[&[Touch]] = &[
        &[(0, 0, 0.0, DOWN)],
        &[(1, 1, 0.0, DOWN)],
        &[(0, 0, 0.0, GONE), (1, 1, 0.0, GONE)],
    ];
    assert_eq!(clicked_by(canceled), [0; 0]);
}

/// A finger as the window reports it: the touch, then the pointer events it
/// makes of the first finger down.
fn windowed(id: u64, pos: egui::Pos2, phase: egui::TouchPhase, first: bool) -> Vec<egui::Event> {
    let mut events = vec![egui::Event::Touch {
        device_id: egui::TouchDeviceId(0),
        id: egui::TouchId(id),
        phase,
        pos,
        force: None,
    }];
    if first && phase == egui::TouchPhase::Start {
        events.push(egui::Event::PointerMoved(pos));
        events.extend(
            crate::support::press(pos, true)
                .into_iter()
                .filter(is_button),
        );
    } else if first && phase == egui::TouchPhase::End {
        events.extend(
            crate::support::press(pos, false)
                .into_iter()
                .filter(is_button),
        );
        events.push(egui::Event::PointerGone);
    }
    events
}

fn is_button(event: &egui::Event) -> bool {
    matches!(event, egui::Event::PointerButton { .. })
}

#[test]
fn the_window_s_second_finger_clicks_and_its_first_clicks_once() {
    let (_dir, mut app, _finger) = app_with_finger();
    let [a, b] = [0.0, 200.0].map(|x| {
        let mut row = toml::toml! { kind = "button" text = "Go" y = 0.0 };
        row.insert("x".into(), toml::Value::Float(x));
        add_widget(&app, &row.into())
    });
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let [at_a, at_b] = [a, b].map(|on| balaur_ui::widget_rect(on).expect("it drew").center());
    let mut clicks = [0, 0];
    for events in [
        windowed(7, at_a, egui::TouchPhase::Start, true),
        windowed(8, at_b, egui::TouchPhase::Start, false),
        windowed(7, at_a, egui::TouchPhase::End, true),
        windowed(8, at_b, egui::TouchPhase::End, false),
        vec![],
    ] {
        consume_input(&mut app);
        pass_at(&app, &ctx, events, None);
        consume_input(&mut app);
        clicks[0] += heard(&app, a, "pointer_click").len();
        clicks[1] += heard(&app, b, "pointer_click").len();
    }
    assert_eq!(clicks, [1, 1]);
}
