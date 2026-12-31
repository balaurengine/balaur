//! What a loop sleeping under `[window] low_processor` is owed.

use std::time::Duration;

use balaur_ui::NextFrame;

use crate::pass::{LAZY, LAZY_UI, Script, run, run_with};

fn sleeps_at_most(next: &NextFrame, most: Duration) -> bool {
    matches!(next, NextFrame::Sleep(Some(left)) if *left <= most && *left > most.saturating_sub(Duration::from_secs(5)))
}

#[test]
fn a_ui_nobody_asked_to_redraw_lets_the_loop_sleep() {
    let (_dir, app, ctx, errors) = run_with("");
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(
        balaur_ui::next_frame(&app.engine, &ctx),
        NextFrame::Sleep(None)
    );
}

// Writing a widget node is what asks for a pass: a handler that changes a
// label owes the sleeping loop a frame without calling `request_repaint`.
#[test]
fn a_widget_written_owes_the_sleeping_loop_a_frame() {
    let (_dir, app, ctx, errors) = run_with("");
    assert!(errors.is_empty(), "{errors:?}");
    crate::pass::feed(&app, &ctx, Vec::new());
    assert_eq!(
        balaur_ui::next_frame(&app.engine, &ctx),
        NextFrame::Sleep(None)
    );
    let root = app.engine.root();
    let label = balaur::scene::spawn_node(&mut app.engine.world_mut(), "Label", root);
    let params = toml::toml! { kind = "label" text = "saved" };
    balaur::components::add(&app.engine, label, "widget", Some(&params.into())).unwrap();
    assert_eq!(balaur_ui::next_frame(&app.engine, &ctx), NextFrame::Now);
    // Stepped as the loop steps: egui owes a pass or two of its own after a
    // new widget, and then nothing is owed.
    let mut passes = 0;
    while balaur_ui::next_frame(&app.engine, &ctx) == NextFrame::Now && passes < 4 {
        let _ = balaur_ui::wants_pass(&app.engine, &ctx, false);
        crate::pass::feed(&app, &ctx, Vec::new());
        passes += 1;
    }
    assert_eq!(
        balaur_ui::next_frame(&app.engine, &ctx),
        NextFrame::Sleep(None),
        "a written widget kept the loop awake ({passes} passes)"
    );
}

// The UI is drawn again for a widget the tree fades or hides, and not for a
// sprite's fade, which a wind of streaks does every frame.
#[test]
fn a_fade_owes_a_pass_only_where_a_widget_draws() {
    let (_dir, mut app, ctx, _) = run(&Script {
        manifest: LAZY,
        ..Script::default()
    });
    balaur_ui::honour_lazy(&app.engine);
    let root = app.engine.root();
    let (plain, holder) = {
        let mut world = app.engine.world_mut();
        let plain = balaur::scene::spawn_node(&mut world, "Streak", root);
        let holder = balaur::scene::spawn_node(&mut world, "Holder", root);
        (plain, holder)
    };
    let label = balaur::scene::spawn_node(&mut app.engine.world_mut(), "Label", holder);
    let params = toml::toml! { kind = "label" text = "saved" };
    balaur::components::add(&app.engine, label, "widget", Some(&params.into())).unwrap();
    let step = |app: &mut balaur::App| {
        app.advance(0.02);
        let wanted = balaur_ui::wants_pass(&app.engine, &ctx, false);
        if wanted {
            crate::pass::feed(app, &ctx, Vec::new());
        }
        wanted
    };
    let settled = (0..20).any(|_| !step(&mut app));
    assert!(settled, "the new widget's passes end");
    // More than once: a log line another test writes meanwhile owes a pass too.
    let quiet = (0..20).any(|turn| {
        balaur::scene::set_visible(&app.engine, plain, turn % 2 == 1);
        !step(&mut app)
    });
    assert!(quiet, "a node with no widget");
    balaur::scene::set_visible(&app.engine, holder, false);
    assert!(step(&mut app), "a node over a widget");
}

#[test]
fn a_script_s_request_is_owed_a_frame_now() {
    let (_dir, app, ctx, errors) = run_with("ui::request_repaint();");
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(balaur_ui::next_frame(&app.engine, &ctx), NextFrame::Now);
}

#[test]
fn a_request_spent_by_its_own_pass_still_owes_the_next_frame() {
    let (_dir, app, ctx, errors) = run_with("ui::request_repaint();");
    assert!(errors.is_empty(), "{errors:?}");
    balaur_ui::honour_lazy(&app.engine);
    assert!(balaur_ui::wants_pass(&app.engine, &ctx, false));
    assert_eq!(balaur_ui::next_frame(&app.engine, &ctx), NextFrame::Now);
    assert_eq!(
        balaur_ui::next_frame(&app.engine, &ctx),
        NextFrame::Sleep(None)
    );
}

#[test]
fn a_repaint_asked_for_as_another_comes_due_is_kept() {
    let (_dir, app, ctx, errors) = run_with(
        r"ui::request_repaint(ui::RepaintOptions { after: 0.0 }); ui::request_repaint(ui::RepaintOptions { after: 30.0 });",
    );
    assert!(errors.is_empty(), "{errors:?}");
    balaur_ui::honour_lazy(&app.engine);
    assert!(balaur_ui::wants_pass(&app.engine, &ctx, false));
    let next = balaur_ui::next_frame(&app.engine, &ctx);
    assert!(sleeps_at_most(&next, Duration::from_secs(30)), "{next:?}");
}

#[test]
fn a_repaint_scheduled_ahead_is_how_long_the_loop_may_sleep() {
    let (_dir, app, ctx, errors) =
        run_with(r"ui::request_repaint(ui::RepaintOptions { after: 30.0 });");
    assert!(errors.is_empty(), "{errors:?}");
    let next = balaur_ui::next_frame(&app.engine, &ctx);
    assert!(sleeps_at_most(&next, Duration::from_secs(30)), "{next:?}");
}

#[test]
fn egui_s_own_requests_wake_the_loop_when_due() {
    let (_dir, app, _, _) = run_with("");
    // egui reports only a request sooner than one it already owes, and the
    // passes above left one; a context of its own starts owing nothing. The
    // first ask installs the hook it reports through.
    let ctx = egui::Context::default();
    assert_eq!(
        balaur_ui::next_frame(&app.engine, &ctx),
        NextFrame::Sleep(None)
    );
    ctx.request_repaint_after(Duration::from_secs(20));
    let next = balaur_ui::next_frame(&app.engine, &ctx);
    assert!(sleeps_at_most(&next, Duration::from_secs(20)), "{next:?}");
    ctx.request_repaint();
    assert_eq!(balaur_ui::next_frame(&app.engine, &ctx), NextFrame::Now);
}

const FIELD: &str = "[[nodes]]\nid = \"field\"\nname = \"Field\"\nparent = \"root\"\n\
     widget = { kind = \"text_field\", text = \"name\", x = 0.0, y = 0.0, width = 200.0 }\n";

/// One pass of a focused field at egui time `time`, with the loop's
/// `wants_pass` before it: how long egui lets the loop sleep after it.
fn focused_field(app: &balaur_core::App, ctx: &egui::Context, time: f64, input: bool) -> Duration {
    balaur_ui::wants_pass(&app.engine, ctx, input);
    ctx.begin_pass(egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(640.0, 480.0),
        )),
        time: Some(time),
        ..Default::default()
    });
    balaur_ui::run_pass(&app.engine, ctx);
    let mut out = ctx.end_pass();
    out.textures_delta.clear();
    out.viewport_output[&egui::ViewportId::ROOT].repaint_delay
}

#[test]
fn a_focused_caret_stops_blinking_ten_seconds_after_the_last_input() {
    let (_dir, app, ctx, errors) = crate::pass::run(&crate::pass::Script {
        scene: FIELD,
        manifest: crate::pass::LAZY,
        ..crate::pass::Script::default()
    });
    assert!(errors.is_empty(), "{errors:?}");
    balaur_ui::honour_lazy(&app.engine);
    let field = app
        .engine
        .world()
        .query::<(balaur_core::hecs::Entity, &balaur::scene::Name)>()
        .iter()
        .find(|(_, name)| name.0 == "Field")
        .map(|(entity, _)| entity)
        .expect("the field node");
    {
        let focus = app.engine.resource::<balaur_ui::UiFocus>();
        let mut focus = focus.borrow_mut();
        focus.focused = Some(field);
        focus.taking = true;
    }
    // Focus put on the field; its pass and the next answer it.
    focused_field(&app, &ctx, 0.0, true);
    focused_field(&app, &ctx, 0.1, true);
    // Then every blink is a pass egui owes, until the timeout.
    assert!(focused_field(&app, &ctx, 1.0, false) < Duration::from_secs(1));
    assert!(focused_field(&app, &ctx, 10.0, false) < Duration::from_secs(1));
    // Past it, the caret holds still and owes nothing: the loop sleeps.
    focused_field(&app, &ctx, 10.5, false);
    assert_eq!(focused_field(&app, &ctx, 11.0, false), Duration::MAX);
    assert_eq!(focused_field(&app, &ctx, 30.0, false), Duration::MAX);
    // A key or a click starts it blinking again.
    assert!(focused_field(&app, &ctx, 31.0, true) < Duration::from_secs(1));
}

// A hover is drawn from egui's own state: it repaints the button, keeps it
// where it was laid out, and owes the sleeping loop nothing after.
#[test]
fn a_hover_repaints_and_lays_nothing_out_again() {
    let (_dir, app) = crate::support::app();
    let button = crate::support::add_widget(
        &app,
        &toml::toml! { kind = "button" text = "Go" x = 0.0 y = 0.0 }.into(),
    );
    let ctx = egui::Context::default();
    crate::support::settle(&app, &ctx);
    let rect = balaur_ui::widget_rect(button).expect("the button drew");
    let over = vec![egui::Event::PointerMoved(rect.center())];
    let mut passes = 0;
    crate::pass::feed(&app, &ctx, over);
    while balaur_ui::next_frame(&app.engine, &ctx) == NextFrame::Now && passes < 4 {
        let _ = balaur_ui::wants_pass(&app.engine, &ctx, false);
        crate::pass::feed(&app, &ctx, Vec::new());
        passes += 1;
    }
    assert_eq!(balaur_ui::widget_rect(button), Some(rect));
    assert_eq!(
        balaur_ui::next_frame(&app.engine, &ctx),
        NextFrame::Sleep(None),
        "a hover kept the loop awake ({passes} passes)"
    );
}

/// A game under `[ui] lazy`, its scene `scene`, stepped until its UI is still.
fn still_game(scene: &str) -> (tempfile::TempDir, balaur::App, egui::Context) {
    still(&Script {
        scene,
        manifest: LAZY_UI,
        ..Script::default()
    })
}

/// `script` run lazily, stepped until its UI is still.
fn still(script: &Script<'_>) -> (tempfile::TempDir, balaur::App, egui::Context) {
    let (dir, mut app, ctx, errors) = run(script);
    assert!(errors.is_empty(), "{errors:?}");
    balaur_ui::honour_lazy(&app.engine);
    assert!(
        (0..20).any(|_| !game_step(&mut app, &ctx)),
        "a UI nobody touched never came to rest"
    );
    (dir, app, ctx)
}

/// One frame as the windowed loop runs it; whether it ran the UI pass.
fn game_step(app: &mut balaur::App, ctx: &egui::Context) -> bool {
    app.advance(0.02);
    let wanted = balaur_ui::wants_pass(&app.engine, ctx, false);
    if wanted {
        crate::pass::feed(app, ctx, Vec::new());
    }
    wanted
}

const HUD: &str = "[[nodes]]\nid = \"score\"\nname = \"Score\"\nparent = \"root\"\n\
     widget = { kind = \"label\", text = \"0\", x = 0.0, y = 0.0 }\n";

fn named(app: &balaur::App, name: &str) -> balaur_core::hecs::Entity {
    app.engine
        .world()
        .query::<(balaur_core::hecs::Entity, &balaur::scene::Name)>()
        .iter()
        .find(|(_, at)| at.0 == name)
        .map(|(entity, _)| entity)
        .expect("the node")
}

// What a game does on every frame, and none of it reaches the HUD.
#[test]
fn a_game_that_moves_lays_its_still_hud_out_once() {
    let (_dir, mut app, ctx) = still_game(HUD);
    let root = app.engine.root();
    for turn in 0..10 {
        let shot = balaur::scene::spawn_node(&mut app.engine.world_mut(), "Shot", root);
        tracing::info!("frame {turn}");
        assert!(!game_step(&mut app, &ctx), "frame {turn} ran a pass");
        balaur::scene::free_node(&app.engine, shot);
    }
    let score = named(&app, "Score");
    let text = toml::toml! { text = "1" };
    balaur::components::patch(&app.engine, score, "widget", &text.into()).unwrap();
    assert!(game_step(&mut app, &ctx), "the score was written");
}

#[test]
fn a_freed_widget_owes_a_lazy_game_a_pass() {
    let (_dir, mut app, ctx) = still_game(HUD);
    let score = named(&app, "Score");
    balaur::scene::free_node(&app.engine, score);
    assert!(game_step(&mut app, &ctx));
}

#[test]
fn another_locale_owes_a_lazy_ui_a_pass() {
    let (_dir, mut app, ctx) = still_game(HUD);
    balaur_core::strings::set_locale(&app.engine, "ko");
    assert!(game_step(&mut app, &ctx));
}

#[test]
fn another_safe_area_owes_a_lazy_ui_a_pass_and_another_refresh_rate_none() {
    let (_dir, mut app, ctx) = still_game(HUD);
    balaur_core::facts::update_device(&app.engine, |device| device.refresh_rate += 0.5);
    assert!(!game_step(&mut app, &ctx), "a refresh rate");
    balaur_core::facts::update_device(&app.engine, |device| device.safe_area[1] = 90.0);
    assert!(game_step(&mut app, &ctx), "a safe area");
}

// Both are drawn from what nobody writes a widget for.
#[test]
fn a_wave_and_a_touch_control_are_drawn_every_frame() {
    for scene in [
        "[[nodes]]\nid = \"wave\"\nname = \"Wave\"\nparent = \"root\"\n\
         widget = { kind = \"label\", text = \"[wave]go[/wave]\", x = 0.0, y = 0.0 }\n\
         widget_text = { markup = true }\n",
        "[[nodes]]\nid = \"stick\"\nname = \"Stick\"\nparent = \"root\"\n\
         touch_stick = { visibility = \"always\" }\n",
    ] {
        let (_dir, mut app, ctx, errors) = run(&Script {
            scene,
            manifest: LAZY_UI,
            ..Script::default()
        });
        assert!(errors.is_empty(), "{errors:?}");
        balaur_ui::honour_lazy(&app.engine);
        for _ in 0..20 {
            assert!(game_step(&mut app, &ctx), "a frame stood still: {scene}");
        }
    }
}

const BUTTONS: &str = "[[nodes]]\nid = \"play\"\nname = \"Play\"\nparent = \"root\"\n\
     widget = { kind = \"button\", text = \"Play\", x = 0.0, y = 0.0 }\n\n\
     [[nodes]]\nid = \"quit\"\nname = \"Quit\"\nparent = \"root\"\n\
     widget = { kind = \"button\", text = \"Quit\", x = 0.0, y = 50.0 }\n";

fn focused(app: &balaur::App) -> Option<balaur_core::hecs::Entity> {
    app.engine.resource::<balaur_ui::UiFocus>().borrow().focused
}

// A pad's press is no event of the window's: the action alone owes the pass.
#[test]
fn a_menu_s_actions_reach_a_lazy_ui() {
    let (_dir, mut app, ctx) = still(&Script {
        scene: BUTTONS,
        manifest: "[ui]\nlazy = true\n\n[input.actions]\nui_next = [\"KeyN\"]\nui_accept = [\"KeyA\"]\n",
        ..Script::default()
    });
    let press = |app: &mut balaur::App, key: &str| {
        app.engine
            .resource::<balaur_input::InputSnapshot>()
            .borrow_mut()
            .key_event(key, true);
        game_step(app, &ctx)
    };
    assert!(press(&mut app, "KeyN"), "ui_next ran no pass");
    let play = named(&app, "Play");
    assert_eq!(focused(&app), Some(play));
    assert!(press(&mut app, "KeyA"), "ui_accept ran no pass");
    app.advance(0.02);
    assert!(
        crate::support::clicked(&app, play),
        "the button heard nothing"
    );
}

#[test]
fn a_script_s_focus_call_owes_a_lazy_ui_one_pass() {
    let (_dir, mut app, ctx) = still(&Script {
        scene: BUTTONS,
        manifest: LAZY_UI,
        methods: "pub fn put() { ui::set_focus(self.node.get_node(\"Quit\")); }\n\
                  pub fn next() { ui::focus_next(); }",
        ..Script::default()
    });
    let root = balaur_core::scene::find_node(&app.engine.world(), app.engine.root(), "Root")
        .expect("the scripted node");
    for (method, lands) in [("put", "Quit"), ("next", "Play")] {
        let host = app.engine.script_host().unwrap();
        assert!(
            host.call_on(balaur::node_id_of(root), method, &[])
                .is_some()
        );
        assert!(game_step(&mut app, &ctx), "{method} ran no pass");
        assert_eq!(focused(&app), Some(named(&app, lands)), "{method}");
        assert!(
            (0..20).any(|_| !game_step(&mut app, &ctx)),
            "{method} kept the UI drawing"
        );
    }
}
