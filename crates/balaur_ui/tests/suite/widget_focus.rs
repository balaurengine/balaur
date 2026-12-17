//! What the widget layer decides about a tree rather than where it puts it:
//! focus, themes, locales and surfaces.

#[allow(unused_imports, reason = "each suite uses part of the shared helpers")]
use crate::support::*;
use balaur::{AppConfig, standard_app};
use balaur_core::hecs::Entity;
use egui::pos2;

#[test]
fn a_disabled_button_is_not_a_focus_stop() {
    let (_dir, app) = app();
    let column = add_widget(
        &app,
        &toml::toml! { kind = "column" x = 0.0 y = 0.0 }.into(),
    );
    add_child_widget(
        &app,
        column,
        "Off",
        &toml::toml! { kind = "button" text = "Off" enabled = false }.into(),
    );
    let on = add_child_widget(
        &app,
        column,
        "On",
        &toml::toml! { kind = "button" text = "On" }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    pass(&app, &ctx, key(egui::Key::ArrowDown));
    assert_eq!(focused(&app), Some(on));
}

// A key moves focus among what the open dialog holds, never behind its dim.
#[test]
fn focus_stays_in_an_open_dialog() {
    let (_dir, app) = app();
    add_widget(
        &app,
        &toml::toml! { kind = "button" text = "Behind" x = 0.0 y = 0.0 }.into(),
    );
    let dialog = add_widget(
        &app,
        &toml::toml! { kind = "dialog" text = "Sure?" width = 200.0 height = 100.0 }.into(),
    );
    let yes = add_child_widget(
        &app,
        dialog,
        "Yes",
        &toml::toml! { kind = "button" text = "Yes" }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    for _ in 0..3 {
        pass(&app, &ctx, key(egui::Key::Tab));
        assert_eq!(focused(&app), Some(yes));
    }
}

// Focus follows the tree that was drawn, not the arena: an accept on a
// button under a hidden panel would be clicked where nobody could see.
#[test]
fn a_button_under_a_hidden_panel_is_not_a_focus_stop() {
    let (_dir, app) = app();
    let column = add_widget(
        &app,
        &toml::toml! { kind = "column" x = 0.0 y = 0.0 }.into(),
    );
    let panel = add_child_widget(
        &app,
        column,
        "Menu",
        &toml::toml! { kind = "panel" text = "" }.into(),
    );
    let buried = add_child_widget(
        &app,
        panel,
        "Buried",
        &toml::toml! { kind = "button" text = "Buried" }.into(),
    );
    let open = add_child_widget(
        &app,
        column,
        "Open",
        &toml::toml! { kind = "button" text = "Open" }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    pass(&app, &ctx, key(egui::Key::ArrowDown));
    assert_eq!(
        focused(&app),
        Some(buried),
        "control: it is a stop while the panel is visible"
    );

    set_shown(&app, panel, false);
    pass(&app, &ctx, vec![]);
    pass(&app, &ctx, key(egui::Key::ArrowDown));
    assert_eq!(
        focused(&app),
        Some(open),
        "focus landed inside a hidden panel"
    );
    pass(&app, &ctx, key(egui::Key::Enter));
    assert!(
        !clicked(&app, buried),
        "an accept activated a button nobody could see"
    );
}

// A viewport drawn at no size is not somewhere focus can be either: in the
// editor that is a game's HUD while neither play nor the Interface is up.
#[test]
fn a_widget_in_a_viewport_with_no_size_is_not_a_focus_stop() {
    let (_dir, app) = app();
    let screen = add_widget(
        &app,
        &toml::toml! { kind = "viewport" x = 0.0 y = 0.0 width = 300.0 height = 200.0 }.into(),
    );
    let go = add_child_widget(
        &app,
        screen,
        "Go",
        &toml::toml! { kind = "button" text = "Go" x = 10.0 y = 10.0 }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    pass(&app, &ctx, key(egui::Key::ArrowDown));
    assert_eq!(
        focused(&app),
        Some(go),
        "control: the button takes focus in a drawn viewport"
    );
    let width = toml::Value::Float(0.0);
    balaur::components::set_property(&app.engine, screen, "widget", "width", &width).unwrap();
    settle(&app, &ctx);
    pass(&app, &ctx, key(egui::Key::ArrowDown));
    pass(&app, &ctx, key(egui::Key::Enter));
    assert!(
        !clicked(&app, go),
        "an accept clicked a button in a viewport nothing draws"
    );
}

#[test]
fn focus_walks_the_menu_in_scene_order_and_wraps() {
    let (_dir, app) = app();
    let (_column, buttons) = menu(&app);
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    assert_eq!(focused(&app), None, "nothing is focused until asked");

    pass(&app, &ctx, key(egui::Key::ArrowDown));
    assert_eq!(focused(&app), Some(buttons[0]), "the first entry takes it");
    pass(&app, &ctx, key(egui::Key::ArrowDown));
    pass(&app, &ctx, key(egui::Key::ArrowDown));
    assert_eq!(focused(&app), Some(buttons[2]));
    // A menu is a ring: past the last entry is the first.
    pass(&app, &ctx, key(egui::Key::ArrowDown));
    assert_eq!(focused(&app), Some(buttons[0]));
    pass(&app, &ctx, key(egui::Key::ArrowUp));
    assert_eq!(focused(&app), Some(buttons[2]), "and back the other way");
}

#[test]
fn accepting_the_focused_widget_is_a_click() {
    let (_dir, mut app) = app();
    let (_column, buttons) = menu(&app);
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    pass(&app, &ctx, key(egui::Key::ArrowDown));
    pass(&app, &ctx, key(egui::Key::ArrowDown));
    assert_eq!(focused(&app), Some(buttons[1]));

    pass(&app, &ctx, key(egui::Key::Enter));
    consume_input(&mut app);
    assert!(clicked(&app, buttons[1]), "accept did not click the focus");
    assert!(!clicked(&app, buttons[0]), "it clicked the wrong one");
}

#[test]
fn accepting_a_focused_fold_turns_it() {
    let (_dir, mut app) = app();
    let fold = add_widget(
        &app,
        &toml::toml! { kind = "fold" text = "Advanced" x = 0.0 y = 0.0 widget_fold = { open = false } }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    pass(&app, &ctx, key(egui::Key::ArrowDown));
    assert_eq!(focused(&app), Some(fold));
    pass(&app, &ctx, key(egui::Key::Enter));
    consume_input(&mut app);
    assert_eq!(
        beside_property(&app, fold, "widget_fold", "open"),
        toml::Value::Boolean(true)
    );
}

// Every kind a click acts on is a stop, whatever draws it: a switch flips
// on accept as a checkbox does, and a menu and a dropdown are reached to be
// opened.
#[test]
fn every_kind_a_click_acts_on_is_a_focus_stop() {
    let (_dir, mut app) = app();
    let column = add_widget(
        &app,
        &toml::toml! { kind = "column" x = 0.0 y = 0.0 }.into(),
    );
    let switch = add_child_widget(
        &app,
        column,
        "Sound",
        &toml::toml! { kind = "switch" text = "Sound" }.into(),
    );
    let dropdown = add_child_widget(
        &app,
        column,
        "Speed",
        &toml::toml! { kind = "dropdown" text = "slow" widget_dropdown = { options = ["slow", "fast"] } }.into(),
    );
    let menu = add_child_widget(
        &app,
        column,
        "More",
        &toml::toml! { kind = "menu" text = "More" }.into(),
    );
    let number = add_child_widget(
        &app,
        column,
        "Count",
        &toml::toml! { kind = "number_field" widget_range = { value = 1.0 } }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let mut reached = Vec::new();
    for _ in 0..4 {
        pass(&app, &ctx, key(egui::Key::ArrowDown));
        reached.push(focused(&app));
    }
    assert_eq!(
        reached,
        vec![Some(switch), Some(dropdown), Some(menu), Some(number)],
        "focus did not walk every kind a reader acts on"
    );
    pass(&app, &ctx, key(egui::Key::ArrowDown));
    assert_eq!(focused(&app), Some(switch));
    pass(&app, &ctx, key(egui::Key::Enter));
    consume_input(&mut app);
    assert_eq!(
        beside_property(&app, switch, "widget_check", "checked"),
        toml::Value::Boolean(true),
        "accepting the focused switch did not flip it"
    );
}

// Focus exists to activate something, so a widget with nothing to activate
// is never a stop on the way to one.
#[test]
fn focus_skips_what_it_could_not_activate() {
    let (_dir, app) = app();
    let column = add_widget(
        &app,
        &toml::toml! { kind = "column" x = 0.0 y = 0.0 }.into(),
    );
    add_child_widget(
        &app,
        column,
        "Title",
        &toml::toml! { kind = "label" text = "PAUSED" }.into(),
    );
    let button = add_child_widget(
        &app,
        column,
        "Quit",
        &toml::toml! { kind = "button" text = "Quit" }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    pass(&app, &ctx, key(egui::Key::ArrowDown));
    assert_eq!(focused(&app), Some(button), "focus landed on the label");
}

// `focusable = false` takes a candidate out; it cannot put one in, because
// there would be nothing for an accept to do.
#[test]
fn focusable_false_is_skipped_and_a_plain_label_stays_out() {
    let (_dir, app) = app();
    let column = add_widget(
        &app,
        &toml::toml! { kind = "column" x = 0.0 y = 0.0 }.into(),
    );
    add_child_widget(
        &app,
        column,
        "Locked",
        &toml::toml! { kind = "button" text = "Locked" focusable = false }.into(),
    );
    let open = add_child_widget(
        &app,
        column,
        "Open",
        &toml::toml! { kind = "button" text = "Open" }.into(),
    );
    add_child_widget(
        &app,
        column,
        "Note",
        &toml::toml! { kind = "label" text = "note" focusable = true }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    pass(&app, &ctx, key(egui::Key::ArrowDown));
    assert_eq!(focused(&app), Some(open));
    // Only one stop, so a second move comes back to it.
    pass(&app, &ctx, key(egui::Key::ArrowDown));
    assert_eq!(focused(&app), Some(open));
}

// A hidden widget keeps its state but is not somewhere focus can sit, or an
// accept would activate something nobody can see.
#[test]
fn hiding_the_focused_widget_releases_focus() {
    let (_dir, app) = app();
    let (_column, buttons) = menu(&app);
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    pass(&app, &ctx, key(egui::Key::ArrowDown));
    assert_eq!(focused(&app), Some(buttons[0]));

    set_shown(&app, buttons[0], false);
    pass(&app, &ctx, vec![]);
    assert_eq!(focused(&app), None, "focus stayed on a hidden widget");
    pass(&app, &ctx, key(egui::Key::ArrowDown));
    assert_eq!(focused(&app), Some(buttons[1]), "and moves on to the next");
}

// A theme names how a kind is drawn, and a widget takes the one from the
// nearest ancestor that has it — so a screen is themed by its root.
#[test]
fn a_theme_is_inherited_by_everything_under_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"t\"\nmain_scene = \"main.toml\"\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("main.toml"), "").unwrap();
    std::fs::create_dir_all(dir.path().join("themes")).unwrap();
    // A padding a long way from the built-in 8, so the panel's size says
    // whether the theme reached it.
    std::fs::write(
        dir.path().join("themes/big.toml"),
        "type = \"widget_theme\"\n\n[panel]\npadding = 40\n",
    )
    .unwrap();
    let mut config = AppConfig::dev(dir.path().to_string_lossy().as_ref());
    config.watch = false;
    let app = standard_app(config).unwrap();

    let plain = add_widget(&app, &toml::toml! { kind = "panel" text = "p" }.into());
    let themed = add_widget(
        &app,
        &toml::toml! { kind = "panel" text = "p" anchor = "bottom_left" theme = "themes/big.toml" }
            .into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let rect = |entity: Entity| {
        ctx.memory(|m| m.area_rect(egui::Id::unique(("balaur-widget", entity))))
            .expect("the panel drew")
    };
    assert!(
        rect(themed).height() > rect(plain).height() + 40.0,
        "the theme's padding did not reach the panel: plain {:?} themed {:?}",
        rect(plain),
        rect(themed)
    );
}

// A kind the theme is silent about keeps the look it always had, which is
// what lets a three-line theme restyle buttons alone.
#[test]
fn a_kind_the_theme_does_not_mention_is_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"t\"\nmain_scene = \"main.toml\"\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("main.toml"), "").unwrap();
    std::fs::create_dir_all(dir.path().join("themes")).unwrap();
    std::fs::write(
        dir.path().join("themes/buttons.toml"),
        "type = \"widget_theme\"\n\n[button]\nradius = 2\n",
    )
    .unwrap();
    let mut config = AppConfig::dev(dir.path().to_string_lossy().as_ref());
    config.watch = false;
    let app = standard_app(config).unwrap();

    let plain = add_widget(&app, &toml::toml! { kind = "panel" text = "p" }.into());
    let themed = add_widget(
        &app,
        &toml::toml! { kind = "panel" text = "p" anchor = "bottom_left" theme = "themes/buttons.toml" }
            .into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let rect = |entity: Entity| {
        ctx.memory(|m| m.area_rect(egui::Id::unique(("balaur-widget", entity))))
            .expect("the panel drew")
    };
    assert_eq!(
        rect(plain).size(),
        rect(themed).size(),
        "a button-only theme changed the panel"
    );
}

// Measured shrinking on purpose: under this harness `area_rect` reports an Area that got smaller
// and not one that got bigger.
#[test]
fn a_text_key_follows_the_locale() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"t\"\nmain_scene = \"main.toml\"\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("main.toml"), "").unwrap();
    std::fs::create_dir_all(dir.path().join("strings")).unwrap();
    std::fs::write(
        dir.path().join("strings/en.toml"),
        "\"menu.play\" = \"An English caption long enough to measure\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("strings/ro.toml"),
        "\"menu.play\" = \"Joaca\"\n",
    )
    .unwrap();
    let mut config = AppConfig::dev(dir.path().to_string_lossy().as_ref());
    config.watch = false;
    let app = standard_app(config).unwrap();

    let label = add_widget(
        &app,
        &toml::toml! { kind = "label" text_key = "menu.play" }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let width = || {
        ctx.memory(|m| m.area_rect(egui::Id::unique(("balaur-widget", label))))
            .expect("the widget drew")
            .width()
    };
    let english = width();
    assert!(
        english > 100.0,
        "control: the key did not resolve ({english})"
    );

    balaur_core::strings::set_locale(&app.engine, "ro");
    settle(&app, &ctx);
    assert!(
        width() < english - 40.0,
        "the caption did not follow the locale: {english} then {}",
        width()
    );
}

// Focus put on a field by a script takes the caret with it, so what is typed
// next lands there: a command palette opens ready to be typed into.
#[test]
fn focus_put_on_a_field_takes_the_caret() {
    let (_dir, mut app) = app();
    let column = add_widget(
        &app,
        &toml::toml! { kind = "column" x = 0.0 y = 0.0 width = 200.0 }.into(),
    );
    let field = add_child_widget(
        &app,
        column,
        "Query",
        &toml::toml! { kind = "text_field" text = "" }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    {
        let focus = app.engine.resource::<balaur_ui::UiFocus>();
        let mut focus = focus.borrow_mut();
        focus.focused = Some(field);
        focus.taking = true;
    }
    pass(&app, &ctx, vec![]);
    pass(&app, &ctx, vec![egui::Event::Text("go".to_owned())]);
    consume_input(&mut app);
    let held = balaur::components::get(&app.engine, field, "widget").unwrap();
    let text = held
        .get("text")
        .and_then(toml::Value::as_str)
        .unwrap_or_default();
    assert_eq!(text, "go", "what was typed did not reach the focused field");
}

// `ui::click` presses as a pointer would, and a pointer's press into a field
// puts the caret there: a harness's click, then its typing, reach the field.
#[test]
fn a_click_into_a_field_takes_the_caret() {
    let (_dir, mut app) = app();
    let column = add_widget(
        &app,
        &toml::toml! { kind = "column" x = 0.0 y = 0.0 width = 200.0 }.into(),
    );
    let field = add_child_widget(
        &app,
        column,
        "Query",
        &toml::toml! { kind = "text_field" text = "" }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    assert!(balaur_ui::click(&app.engine, field, false));
    assert_eq!(focused(&app), Some(field), "the click left focus elsewhere");
    pass(&app, &ctx, vec![]);
    pass(&app, &ctx, vec![egui::Event::Text("go".to_owned())]);
    consume_input(&mut app);
    let held = balaur::components::get(&app.engine, field, "widget").unwrap();
    let text = held
        .get("text")
        .and_then(toml::Value::as_str)
        .unwrap_or_default();
    assert_eq!(
        text, "go",
        "what was typed after the click did not reach the field"
    );
}

// The pointer into a field, out of it onto nothing, and back: focus follows
// each time, as a reader sees the caret come and go.
#[test]
fn a_field_left_and_clicked_again_takes_focus_again() {
    let (_dir, mut app) = app();
    let field = add_widget(
        &app,
        &toml::toml! { kind = "text_field" x = 0.0 y = 0.0 width = 120.0 text = "" }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let (inside, outside) = (pos2(40.0, 10.0), pos2(300.0, 300.0));
    for round in 0..3 {
        pass(&app, &ctx, press(inside, true));
        pass(&app, &ctx, press(inside, false));
        pass(&app, &ctx, vec![]);
        consume_input(&mut app);
        assert_eq!(
            focused(&app),
            Some(field),
            "round {round}: the click left focus elsewhere"
        );
        pass(&app, &ctx, press(outside, true));
        pass(&app, &ctx, press(outside, false));
        pass(&app, &ctx, vec![]);
        consume_input(&mut app);
        assert_eq!(
            focused(&app),
            None,
            "round {round}: a click elsewhere kept focus"
        );
    }
}

// A number field opened for typing by the pointer holds focus as a text
// field does, so Tab walks on from it and a script reading focus finds it.
#[test]
fn a_pointer_opening_a_number_field_gives_it_focus() {
    let (_dir, mut app) = app();
    let number = add_widget(
        &app,
        &toml::toml! { kind = "number_field" x = 0.0 y = 0.0 width = 90.0 widget_range = { value = 2.0 } }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let at = pos2(40.0, 10.0);
    pass(&app, &ctx, press(at, true));
    pass(&app, &ctx, press(at, false));
    pass(&app, &ctx, vec![]);
    consume_input(&mut app);
    assert_eq!(
        focused(&app),
        Some(number),
        "the open number field did not hold focus"
    );
    pass(&app, &ctx, press(pos2(300.0, 300.0), true));
    pass(&app, &ctx, press(pos2(300.0, 300.0), false));
    pass(&app, &ctx, vec![]);
    consume_input(&mut app);
    assert_eq!(
        focused(&app),
        None,
        "a click elsewhere left focus on the closed field"
    );
}

// Tab, or a script, putting focus on a number field opens it for typing,
// the whole number chosen, so what is typed replaces it.
#[test]
fn focus_put_on_a_number_field_opens_it_for_typing() {
    let (_dir, mut app) = app();
    let number = add_widget(
        &app,
        &toml::toml! { kind = "number_field" x = 0.0 y = 0.0 width = 90.0 widget_range = { value = 2.0 } }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    {
        let focus = app.engine.resource::<balaur_ui::UiFocus>();
        let mut focus = focus.borrow_mut();
        focus.focused = Some(number);
        focus.taking = true;
    }
    pass(&app, &ctx, vec![]);
    pass(&app, &ctx, vec![egui::Event::Text("7".to_owned())]);
    pass(&app, &ctx, key(egui::Key::Enter));
    pass(&app, &ctx, vec![]);
    consume_input(&mut app);
    let value =
        balaur_core::components::as_f64(&beside_property(&app, number, "widget_range", "value"))
            .unwrap();
    assert!(
        (value - 7.0).abs() < 1e-9,
        "what was typed did not replace the number: {value}"
    );
}

fn key_with(k: egui::Key, modifiers: egui::Modifiers) -> Vec<egui::Event> {
    vec![egui::Event::Key {
        key: k,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }]
}

// While a field is typed into, a plain key is a character for it, so the
// button `h` hides nothing; a command chord and a function key still fire,
// unless the button says the field has a use for its chord.
#[test]
fn a_shortcut_leaves_the_keys_of_a_field_being_typed_into() {
    let (_dir, mut app) = app();
    let column = add_widget(
        &app,
        &toml::toml! { kind = "column" x = 0.0 y = 0.0 width = 200.0 }.into(),
    );
    let field = add_child_widget(
        &app,
        column,
        "Name",
        &toml::toml! { kind = "text_field" text = "" }.into(),
    );
    let plain = add_child_widget(
        &app,
        column,
        "Hide",
        &toml::toml! { kind = "button" text = "hide" widget_shortcut = { shortcut = "KeyH" } }
            .into(),
    );
    let save = add_child_widget(
        &app,
        column,
        "Save",
        &toml::toml! { kind = "button" text = "save" widget_shortcut = { shortcut = "cmd+KeyS" } }
            .into(),
    );
    let undo = add_child_widget(
        &app,
        column,
        "Undo",
        &toml::toml! { kind = "button" text = "undo" widget_shortcut = { shortcut = "cmd+KeyZ", while_typing = false } }
            .into(),
    );
    let step = add_child_widget(
        &app,
        column,
        "Step",
        &toml::toml! { kind = "button" text = "step" widget_shortcut = { shortcut = "F10" } }
            .into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    {
        let focus = app.engine.resource::<balaur_ui::UiFocus>();
        let mut focus = focus.borrow_mut();
        focus.focused = Some(field);
        focus.taking = true;
    }
    pass(&app, &ctx, vec![]);
    pass(&app, &ctx, vec![]);
    assert!(
        ctx.egui_wants_keyboard_input(),
        "the field did not take the keyboard"
    );
    for (button, event, fires) in [
        (plain, key_with(egui::Key::H, egui::Modifiers::NONE), false),
        (save, key_with(egui::Key::S, egui::Modifiers::COMMAND), true),
        (
            undo,
            key_with(egui::Key::Z, egui::Modifiers::COMMAND),
            false,
        ),
        (step, key_with(egui::Key::F10, egui::Modifiers::NONE), true),
    ] {
        pass(&app, &ctx, event);
        consume_input(&mut app);
        assert_eq!(clicked(&app, button), fires, "{button:?}");
    }
}

// A widget naming its neighbour that way wins over where the widgets were
// drawn, and an arrow from one naming none still goes by geometry.
#[test]
fn a_named_neighbour_wins_over_the_widget_drawn_nearer() {
    let (_dir, app) = app();
    let column = add_widget(
        &app,
        &toml::toml! { kind = "column" x = 0.0 y = 0.0 }.into(),
    );
    let first = add_child_widget(
        &app,
        column,
        "First",
        &toml::toml! { kind = "button" text = "First" neighbour_down = "Third" }.into(),
    );
    let second = add_child_widget(
        &app,
        column,
        "Second",
        &toml::toml! { kind = "button" text = "Second" }.into(),
    );
    let third = add_child_widget(
        &app,
        column,
        "Third",
        &toml::toml! { kind = "button" text = "Third" }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    pass(&app, &ctx, key(egui::Key::ArrowDown));
    assert_eq!(focused(&app), Some(first), "from nothing, the first stop");
    pass(&app, &ctx, key(egui::Key::ArrowDown));
    assert_eq!(focused(&app), Some(third), "the neighbour First names");
    pass(&app, &ctx, key(egui::Key::ArrowUp));
    assert_eq!(focused(&app), Some(second), "Third names none: geometry");
}

// What a stick or a d-pad's action calls moves focus as the arrow does, and
// a back button leaves it nowhere.
#[test]
fn a_pad_moves_focus_as_an_arrow_does_and_leaves_it() {
    let (_dir, app) = app();
    let (_, buttons) = menu(&app);
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let ask = |asked: balaur_ui::Move| {
        app.engine
            .resource::<balaur_ui::UiFocus>()
            .borrow_mut()
            .pending = Some(asked);
        pass(&app, &ctx, vec![]);
    };
    ask(balaur_ui::Move::Down);
    assert_eq!(focused(&app), Some(buttons[0]));
    ask(balaur_ui::Move::Down);
    assert_eq!(focused(&app), Some(buttons[1]));
    ask(balaur_ui::Move::Up);
    assert_eq!(focused(&app), Some(buttons[0]));
    ask(balaur_ui::Move::Leave);
    assert_eq!(focused(&app), None, "back leaves focus nowhere");
}

#[test]
fn focus_an_arrow_moves_is_scrolled_into_view() {
    let (_dir, app) = app();
    let scroll = add_widget(
        &app,
        &toml::toml! {
            kind = "scroll" x = 0.0 y = 0.0 width = 200.0 height = 100.0
            widget_scroll = { animated = false }
        }
        .into(),
    );
    let column = add_child_widget(
        &app,
        scroll,
        "Column",
        &toml::toml! { kind = "column" }.into(),
    );
    let rows: Vec<Entity> = (0..20)
        .map(|n| {
            let name = format!("Row{n}");
            let params: toml::Value = toml::toml! { kind = "button" height = 30.0 }.into();
            let row = add_child_widget(&app, column, &name, &params);
            balaur::components::patch(
                &app.engine,
                row,
                "widget",
                &toml::Value::Table(toml::map::Map::from_iter([(
                    "text".to_string(),
                    toml::Value::String(name),
                )])),
            )
            .unwrap();
            row
        })
        .collect();
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    for _ in 0..10 {
        pass(&app, &ctx, key(egui::Key::ArrowDown));
    }
    settle(&app, &ctx);
    assert_eq!(focused(&app), Some(rows[9]));
    let shown = balaur_ui::widget_rect(rows[9]).expect("the focused row was drawn");
    let held = balaur_ui::widget_rect(scroll).expect("the scroll was drawn");
    assert!(
        held.contains_rect(shown.shrink(1.0)),
        "the focused row {shown:?} lies outside the scroll {held:?}"
    );
}

/// A field holding the keyboard, in a column, and the context it is typed in.
fn typing_field() -> (tempfile::TempDir, balaur_core::App, Entity, egui::Context) {
    typing_into(&toml::toml! { kind = "text_field" text = "" }.into())
}

/// A field of `spec` holding the keyboard, as [`typing_field`].
fn typing_into(spec: &toml::Value) -> (tempfile::TempDir, balaur_core::App, Entity, egui::Context) {
    let (dir, app) = app();
    let column = add_widget(
        &app,
        &toml::toml! { kind = "column" x = 0.0 y = 0.0 width = 200.0 }.into(),
    );
    let field = add_child_widget(&app, column, "Query", spec);
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    {
        let focus = app.engine.resource::<balaur_ui::UiFocus>();
        let mut focus = focus.borrow_mut();
        focus.focused = Some(field);
        focus.taking = true;
    }
    pass(&app, &ctx, vec![]);
    pass(&app, &ctx, vec![]);
    assert!(
        ctx.egui_wants_keyboard_input(),
        "the field took the keyboard"
    );
    (dir, app, field, ctx)
}

// A phone's keyboard is up while a field is typed into: a tapped button
// that checks, as a picker's icon does, raises no keyboard.
#[test]
fn only_a_field_typed_into_asks_for_the_on_screen_keyboard() {
    let (_dir, mut app, field, ctx) = typing_field();
    assert!(
        balaur_ui::typing(&app.engine).is_some(),
        "a field typed into"
    );
    let button = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "Go" x = 0.0 y = 200.0 widget_check = { checked = false } }.into(),
    );
    consume_input(&mut app);
    settle(&app, &ctx);
    let on = balaur_ui::widget_rect(button).unwrap().center();
    pass(&app, &ctx, touch(on, true));
    pass(&app, &ctx, touch(on, false));
    pass(&app, &ctx, vec![]);
    assert!(
        balaur_ui::typing(&app.engine).is_none(),
        "a tapped check button"
    );
    set_shown(&app, field, false);
    consume_input(&mut app);
    pass(&app, &ctx, vec![]);
    assert!(balaur_ui::typing(&app.engine).is_none(), "a field hidden");
}

// The keyboard a phone raises is the one the field names: its input and
// the label on Return, and a text area's Return breaks the line.
#[test]
fn a_field_asks_for_the_keyboard_its_input_names() {
    use balaur_ui::{EnterKey, Input, Keyboard};
    let (_dir, app, _, _ctx) = typing_into(
        &toml::toml! {
            kind = "text_field"
            text = ""
            widget_field = { input = "email", enter_key = "go" }
        }
        .into(),
    );
    assert_eq!(
        balaur_ui::typing(&app.engine),
        Some(Keyboard {
            input: Input::Email,
            enter_key: EnterKey::Go,
            multiline: false,
        })
    );
    let (_dir, app, _, _ctx) = typing_into(&toml::toml! { kind = "text_area" text = "" }.into());
    assert_eq!(
        balaur_ui::typing(&app.engine),
        Some(Keyboard {
            input: Input::Text,
            enter_key: EnterKey::Enter,
            multiline: true,
        })
    );
}

// `ui::clear_focus` is how a script takes focus off a field: the keyboard
// goes with it, as it does from a field folded away.
#[test]
fn a_field_cleared_or_hidden_lets_the_keyboard_go() {
    let (_dir, mut app, _field, ctx) = typing_field();
    app.engine
        .resource::<balaur_ui::UiFocus>()
        .borrow_mut()
        .pending = Some(balaur_ui::Move::Leave);
    consume_input(&mut app);
    pass(&app, &ctx, vec![]);
    pass(&app, &ctx, vec![]);
    assert!(!ctx.egui_wants_keyboard_input(), "cleared");
    assert_eq!(focused(&app), None);

    let (_dir, mut app, field, ctx) = typing_field();
    set_shown(&app, field, false);
    consume_input(&mut app);
    pass(&app, &ctx, vec![]);
    pass(&app, &ctx, vec![]);
    assert!(!ctx.egui_wants_keyboard_input(), "hidden");
    assert_eq!(focused(&app), None);
}

/// A script that moves focus with every `ui` verb a game has for it, on the
/// node it is attached to, and reads where focus went.
const FOCUS_SCRIPT: &str = "pub class Mover { node: Node }
impl Mover {
    pub fn next() { ui::focus_next(); }
    pub fn previous() { ui::focus_previous(); }
    pub fn up() { ui::focus_up(); }
    pub fn down() { ui::focus_down(); }
    pub fn left() { ui::focus_left(); }
    pub fn right() { ui::focus_right(); }
    pub fn put(target: Node) { ui::set_focus(target); }
    pub fn clear() { ui::clear_focus(); }
    pub fn is_on(target: Node) -> bool { ui::focused_widget() == target }
    pub fn on_nothing() -> bool { !ui::focused_widget().is_valid() }
}
";

/// A `Mover` attached under the root, and what calls it then draws a pass.
fn mover(app: &mut balaur_core::App) -> Entity {
    let root = app.engine.root();
    let owner = balaur::scene::spawn_node(&mut app.engine.world_mut(), "Mover", root);
    app.engine
        .script_host()
        .unwrap()
        .attach(balaur::node_id_of(owner), "scripts/mover.bs")
        .unwrap();
    owner
}

fn call(
    app: &balaur_core::App,
    owner: Entity,
    method: &str,
    args: &[Entity],
) -> balaur_script::Value {
    let args: Vec<_> = args
        .iter()
        .map(|&e| balaur_script::Value::Node(balaur::node_id_of(e).0))
        .collect();
    app.engine
        .script_host()
        .unwrap()
        .call_on(balaur::node_id_of(owner), method, &args)
        .unwrap_or_else(|| panic!("the script's `{method}` did not run"))
}

// The pad's verbs are what a game reaches focus with; the keyboard's own
// tests drive egui, and these drive the script bindings a stick or a d-pad's
// action calls, Next and Previous among them, which no key test reaches.
#[test]
fn a_script_walks_a_menu_with_the_focus_verbs_and_reads_where_focus_is() {
    let (_dir, mut app) = app_with_script("mover.bs", FOCUS_SCRIPT);
    let owner = mover(&mut app);
    let (column, buttons) = menu(&app);
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let step = |method: &str, args: &[Entity]| {
        call(&app, owner, method, args);
        pass(&app, &ctx, vec![]);
        focused(&app)
    };
    assert_eq!(
        call(&app, owner, "on_nothing", &[]),
        balaur_script::Value::Bool(true),
        "nothing is focused before a verb"
    );

    assert_eq!(step("next", &[]), Some(buttons[0]), "next from nothing");
    assert_eq!(step("next", &[]), Some(buttons[1]), "next");
    assert_eq!(step("previous", &[]), Some(buttons[0]), "previous");
    assert_eq!(
        step("previous", &[]),
        Some(buttons[2]),
        "previous wraps past the first"
    );
    assert_eq!(
        step("next", &[]),
        Some(buttons[0]),
        "next wraps past the last"
    );
    assert_eq!(step("down", &[]), Some(buttons[1]), "down");
    assert_eq!(step("up", &[]), Some(buttons[0]), "up");
    assert_eq!(step("put", &[buttons[2]]), Some(buttons[2]), "set_focus");
    assert_eq!(
        call(&app, owner, "is_on", &[buttons[2]]),
        balaur_script::Value::Bool(true),
        "focused_widget answers the node focus is on"
    );
    assert_eq!(step("clear", &[]), None, "clear_focus");
    assert_eq!(
        call(&app, owner, "on_nothing", &[]),
        balaur_script::Value::Bool(true),
        "focused_widget answers no node once focus is cleared"
    );

    // A column draws no control of its own, so focus put there is refused
    // when the layer next draws rather than resting on nothing visible.
    step("put", &[column]);
    pass(&app, &ctx, vec![]);
    assert_ne!(focused(&app), Some(column), "a container kept focus");
}

#[test]
fn a_script_moves_focus_sideways_along_a_row() {
    let (_dir, mut app) = app_with_script("mover.bs", FOCUS_SCRIPT);
    let owner = mover(&mut app);
    let row = add_widget(&app, &toml::toml! { kind = "row" x = 0.0 y = 0.0 }.into());
    let [first, second] = ["Yes", "No"].map(|label| {
        add_child_widget(
            &app,
            row,
            label,
            &toml::toml! { kind = "button" text = label }.into(),
        )
    });
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let step = |method: &str, args: &[Entity]| {
        call(&app, owner, method, args);
        pass(&app, &ctx, vec![]);
        focused(&app)
    };
    assert_eq!(step("put", &[first]), Some(first), "set_focus");
    assert_eq!(step("right", &[]), Some(second), "right");
    assert_eq!(step("left", &[]), Some(first), "left");
}

// Enter sends a field's form, as on a phone's Return: `enter_pressed` is
// heard then and not on a click away, which `submitted` hears too.
#[test]
fn only_enter_presses_enter() {
    let heard = |app: &balaur_core::App, field, event| {
        balaur_core::events::delivered_from(&app.engine, field, event).len()
    };
    let (_dir, mut app, field, ctx) = typing_field();
    pass(&app, &ctx, key(egui::Key::Enter));
    consume_input(&mut app);
    assert_eq!(
        heard(&app, field, balaur_ui::ENTER_PRESSED_EVENT),
        1,
        "Enter"
    );
    assert_eq!(
        heard(&app, field, balaur_ui::SUBMITTED_EVENT),
        1,
        "Enter submits"
    );

    let (_dir, mut app, field, ctx) = typing_field();
    let away = egui::pos2(190.0, 400.0);
    pass(&app, &ctx, press(away, true));
    pass(&app, &ctx, press(away, false));
    consume_input(&mut app);
    assert_eq!(
        heard(&app, field, balaur_ui::SUBMITTED_EVENT),
        1,
        "a click away submits"
    );
    assert_eq!(
        heard(&app, field, balaur_ui::ENTER_PRESSED_EVENT),
        0,
        "a click away"
    );
}
