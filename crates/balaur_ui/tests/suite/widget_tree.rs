//! What the node tree says about a widget: whether it draws, how faded, and
//! where its handler runs. None of it is the widget's own component; all of it
//! is read off the nodes above.

#[allow(unused_imports, reason = "each suite uses part of the shared helpers")]
use crate::support::*;
use crate::widget_layout::{block, close};
use egui::pos2;

// A widget draws only while its node does, as a sprite does: a panel hidden
// with `visible = false` on its node and shown later by a script. Shown and
// hidden across passes, so the cached arena has to notice, not a rebuild.
#[test]
fn a_widget_under_a_hidden_node_draws_nothing_until_it_is_shown() {
    let (_dir, app) = app();
    let root = app.engine.root();
    let popup = balaur::scene::spawn_node(&mut app.engine.world_mut(), "Popup", root);
    let title = balaur::scene::spawn_node(&mut app.engine.world_mut(), "Title", popup);
    let params = toml::toml! { kind = "label" text = "ahoy" x = 0.0 y = 0.0 };
    balaur::components::add(&app.engine, title, "widget", Some(&params.into())).unwrap();
    let ctx = egui::Context::default();
    let show = |on: bool| {
        app.engine
            .world()
            .get::<&mut balaur::scene::Appearance>(popup)
            .unwrap()
            .visible = on;
        balaur::scene::propagate_transforms(&mut app.engine.world_mut(), root);
    };
    // A new Area is sized invisibly on its first frame, so shapes come later.
    let draws = || {
        pass(&app, &ctx, vec![]);
        pass(&app, &ctx, vec![]);
        !pass(&app, &ctx, vec![]).shapes.is_empty()
    };
    show(true);
    assert!(
        draws(),
        "control: the label drew nothing while its node showed"
    );
    show(false);
    assert!(!draws(), "the label still drew under a hidden node");
    show(true);
    assert!(
        draws(),
        "the label did not come back when its node was shown"
    );

    // A fade is the tint's alpha, inherited the same way.
    let fade = |alpha: f32| {
        app.engine
            .world()
            .get::<&mut balaur::scene::Appearance>(popup)
            .unwrap()
            .tint = balaur_core::glamx::Vec4::new(1.0, 1.0, 1.0, alpha);
        balaur::scene::propagate_transforms(&mut app.engine.world_mut(), root);
    };
    fade(0.0);
    assert!(
        !draws(),
        "the label still drew under a node faded to nothing"
    );
    fade(1.0);
    assert!(
        draws(),
        "the label did not come back when its node faded in"
    );
}

// A `pressed` wired to the scene's root script: the handler lives on an
// ancestor, and the row's target names it.
#[test]
fn a_click_reaches_the_ancestor_its_row_names() {
    let script = "pub class Owner { node: Node, hits: int }
impl Owner {
    pub fn on_go() { self.hits += 1; }
    pub fn hits() -> int { self.hits }
}
";
    let (_dir, mut app) = app_with_script("owner.bs", script);
    let root = app.engine.root();
    let owner = balaur::scene::spawn_node(&mut app.engine.world_mut(), "Owner", root);
    let host = app.engine.script_host().unwrap();
    host.attach(balaur::node_id_of(owner), "scripts/owner.bs")
        .unwrap();
    let column = add_child_widget(
        &app,
        owner,
        "Column",
        &toml::toml! { kind = "column" x = 0.0 y = 0.0 width = 200.0 height = 80.0 }.into(),
    );
    add_child_widget(
        &app,
        column,
        "Go",
        &toml::toml! {
            kind = "button" text = "Sail"
            bindings = { rows = [{ event = "pointer_click", action = "call", target = "../..", value = "on_go" }] }
        }
        .into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let target = pos2(20.0, 12.0);
    pass(&app, &ctx, press(target, true));
    pass(&app, &ctx, press(target, false));
    consume_input(&mut app);

    let hits = host.call_on(balaur::node_id_of(owner), "hits", &[]);
    assert_eq!(
        hits,
        Some(balaur_script::Value::Int(1)),
        "the row names the owner two levels up"
    );
}

// A panel's one script answers the controls under it whose rows name it, and
// the method is told the button and which control spoke.
#[test]
fn a_row_naming_a_panel_hands_its_script_the_value_and_the_widget() {
    let script = "pub class Panel { node: Node, heard: int, last: str }
impl Panel {
    pub fn pressed(button: str, node: Node) {
        self.heard += 1;
        self.last = \"{button} click {node.name()}\";
    }
    pub fn last() -> str { self.last }
    pub fn heard() -> int { self.heard }
}
";
    let (_dir, mut app) = app_with_script("panel.bs", script);
    let root = app.engine.root();
    let panel = balaur::scene::spawn_node(&mut app.engine.world_mut(), "Panel", root);
    let host = app.engine.script_host().unwrap();
    host.attach(balaur::node_id_of(panel), "scripts/panel.bs")
        .unwrap();
    let column = add_child_widget(
        &app,
        panel,
        "Column",
        &toml::toml! { kind = "column" x = 0.0 y = 0.0 width = 200.0 height = 80.0 }.into(),
    );
    let go = add_child_widget(
        &app,
        column,
        "Go",
        &toml::toml! {
            kind = "button" text = "Go"
            bindings = { rows = [{ event = "pointer_click", action = "call", target = "../..", value = "pressed" }] }
        }
        .into(),
    );
    let stop = add_child_widget(
        &app,
        column,
        "Stop",
        &toml::toml! {
            kind = "button" text = "Stop"
            bindings = { rows = [{ event = "pointer_click", action = "call", target = "../..", value = "pressed" }] }
        }
        .into(),
    );
    app.tick(1.0 / 60.0);
    let last = || host.call_on(balaur::node_id_of(panel), "last", &[]);
    assert!(balaur_ui::click(&app.engine, go, false));
    app.tick(1.0 / 60.0);
    assert_eq!(
        last(),
        Some(balaur_script::Value::Str("left click Go".into()))
    );
    assert!(balaur_ui::click(&app.engine, stop, false));
    app.tick(1.0 / 60.0);
    assert_eq!(
        last(),
        Some(balaur_script::Value::Str("left click Stop".into()))
    );
    assert_eq!(
        host.call_on(balaur::node_id_of(panel), "heard", &[]),
        Some(balaur_script::Value::Int(2)),
        "one call a click"
    );
}

// A button's click runs its node's `pointer_click` rows, so a scene can have
// a button call any node's script, as a Godot `pressed` connected to a
// sibling's script did.
#[test]
fn a_clicked_widget_runs_its_pointer_click_bindings() {
    let (_dir, mut app) = app();
    let go = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "Sail" x = 0.0 y = 0.0 }.into(),
    );
    let rows = toml::toml! {
        rows = [{ event = "pointer_click", action = "set_variable", target = "sailed", value = 1.0 }]
    };
    balaur::components::add(&app.engine, go, "bindings", Some(&rows.into())).unwrap();
    let declared = toml::toml! { sailed = { type = "float", value = 0.0 } };
    balaur_core::variables::declare_from_toml(&app.engine, &declared).unwrap();
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let target = pos2(12.0, 10.0);
    pass(&app, &ctx, press(target, true));
    pass(&app, &ctx, press(target, false));
    consume_input(&mut app);
    let variables = app.engine.resource::<balaur_core::variables::Variables>();
    let sailed = variables
        .borrow()
        .get("sailed")
        .map(balaur_core::variables::as_num);
    assert_eq!(sailed, Some(1.0), "the click ran the row");
}

// A widget whose value changes emits `change` from its node, which a
// binding row answers without a script: Godot's `toggled` connected in a
// scene.
#[test]
fn a_ticked_check_emits_change_for_its_bindings() {
    let (_dir, mut app) = app();
    let tick = add_widget(
        &app,
        &toml::toml! { kind = "checkbox" text = "Sails" x = 0.0 y = 0.0 }.into(),
    );
    let rows = toml::toml! {
        rows = [{ event = "emitted:value_changed", action = "add_variable", target = "flips", value = 1.0 }]
    };
    balaur::components::add(&app.engine, tick, "bindings", Some(&rows.into())).unwrap();
    let declared = toml::toml! { flips = { type = "float", value = 0.0 } };
    balaur_core::variables::declare_from_toml(&app.engine, &declared).unwrap();
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let target = pos2(8.0, 10.0);
    pass(&app, &ctx, press(target, true));
    pass(&app, &ctx, press(target, false));
    consume_input(&mut app);
    app.tick(1.0 / 60.0);
    let variables = app.engine.resource::<balaur_core::variables::Variables>();
    let flips = variables
        .borrow()
        .get("flips")
        .map(balaur_core::variables::as_num);
    assert_eq!(flips, Some(1.0), "the tick emitted `change` once");
}

// A harness clicks with no window: `click` settles at the next tick exactly
// as a pointer click would, and refuses a widget no pointer could click.
#[test]
fn a_click_with_no_draw_pass_runs_the_buttons_rows_and_skips_a_disabled_one() {
    let (_dir, mut app) = app();
    let go = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "Sail" x = 0.0 y = 0.0 }.into(),
    );
    let shut = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "Shut" enabled = false }.into(),
    );
    let rows = toml::toml! {
        rows = [{ event = "pointer_click", action = "add_variable", target = "sailed", value = 1.0 }]
    };
    for button in [go, shut] {
        balaur::components::add(&app.engine, button, "bindings", Some(&rows.clone().into()))
            .unwrap();
    }
    let declared = toml::toml! { sailed = { type = "float", value = 0.0 } };
    balaur_core::variables::declare_from_toml(&app.engine, &declared).unwrap();
    app.tick(1.0 / 60.0);
    assert!(balaur_ui::click(&app.engine, go, false));
    assert!(
        !balaur_ui::click(&app.engine, shut, true),
        "a disabled button takes no click"
    );
    app.tick(1.0 / 60.0);
    let variables = app.engine.resource::<balaur_core::variables::Variables>();
    let sailed = variables
        .borrow()
        .get("sailed")
        .map(balaur_core::variables::as_num);
    assert_eq!(sailed, Some(1.0), "one click, from the enabled button");
    assert_eq!(
        balaur_core::events::delivered_from(&app.engine, go, balaur_core::hooks::POINTER_CLICK),
        vec![balaur_script::Value::Str("left".into())],
        "the click is the button's `pointer_click`, as a world node's is"
    );
}

// Godot's toggle mode: a click holds a `toggle` button down and the next
// releases it; in a group, pressing one lets the others up.
#[test]
fn a_toggle_button_stays_down_and_lets_its_group_up() {
    let (_dir, mut app) = app();
    let checked = |app: &balaur_core::App, entity| {
        balaur::components::get(&app.engine, entity, "widget_check")
            .and_then(|w| w.get("checked").cloned())
            .and_then(|v| v.as_bool())
    };
    let alone = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "Map" widget_check = { toggle = true } }.into(),
    );
    let tabs: Vec<_> = ["Food", "Verbs"]
        .into_iter()
        .map(|text| {
            let params =
                toml::toml! { kind = "button" text = text widget_check = { toggle = true, radio_group = "tabs" } };
            add_widget(&app, &params.into())
        })
        .collect();
    app.tick(1.0 / 60.0);
    for (entity, down) in [(alone, true), (alone, false), (tabs[0], true)] {
        assert!(balaur_ui::click(&app.engine, entity, false));
        app.tick(1.0 / 60.0);
        assert_eq!(checked(&app, entity), Some(down));
    }
    balaur_ui::click(&app.engine, tabs[1], false);
    app.tick(1.0 / 60.0);
    assert_eq!(
        (checked(&app, tabs[0]), checked(&app, tabs[1])),
        (Some(false), Some(true)),
        "the group keeps one down"
    );
}

// A bar that slid away is shown again with its `offset` put back in the same
// frame. The offset is only painted, but being shown takes room.
#[test]
fn a_widget_shown_in_the_frame_its_offset_is_written_takes_its_room() {
    let (_dir, app) = app();
    let page = add_widget(
        &app,
        &toml::toml! { kind = "column" width = 400.0 height = 100.0 padding = 0.0 x = 0.0 y = 0.0 widget_layout = { gap = [0.0, 0.0] } }
            .into(),
    );
    let content = add_child_widget(
        &app,
        page,
        "content",
        &toml::toml! { kind = "column" width = 400.0 grow = 1.0 }.into(),
    );
    let bar = add_child_widget(&app, page, "bar", &block(400.0, 20.0));
    let offset = |y: f64| {
        let to = toml::toml! { offset = [0.0, y] };
        balaur::components::patch(&app.engine, bar, "widget", &to.into()).unwrap();
    };
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    offset(20.0);
    set_shown(&app, bar, false);
    settle(&app, &ctx);
    let height = |e| balaur_ui::widget_rect(e).map_or(0.0, |rect| rect.height());
    assert!(close(height(content), 100.0), "alone: {}", height(content));

    offset(0.0);
    set_shown(&app, bar, true);
    settle(&app, &ctx);
    assert!(close(height(bar), 20.0), "the bar: {}", height(bar));
    assert!(
        close(height(content), 80.0),
        "above it: {}",
        height(content)
    );
}

/// A column of three boxes 20 high, the middle one holding a label.
fn a_stack_of_three(app: &balaur::App) -> [balaur_core::hecs::Entity; 4] {
    let root = add_widget(
        app,
        &toml::toml! { kind = "column" width = 400.0 height = 200.0 padding = 0.0 x = 0.0 y = 0.0 widget_layout = { gap = [0.0, 0.0] } }
            .into(),
    );
    let block = toml::toml! { kind = "column" padding = 0.0 width = 100.0 height = 20.0 }.into();
    let [_, middle, last] =
        ["first", "middle", "last"].map(|name| add_child_widget(app, root, name, &block));
    let inner = add_child_widget(
        app,
        middle,
        "inner",
        &toml::toml! { kind = "label" text = "x" width = 10.0 height = 10.0 }.into(),
    );
    [root, middle, last, inner]
}

/// Where the widgets of `a_stack_of_three` draw once `patch` is written to the
/// middle one, and again after a node added elsewhere walks the whole forest.
fn drawn_after(patch: &toml::Value) -> [Vec<Option<egui::Rect>>; 2] {
    let (_dir, app) = app();
    let all = a_stack_of_three(&app);
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let drawn = || all.map(balaur_ui::widget_rect).to_vec();
    let before = drawn();
    balaur::components::patch(&app.engine, all[1], "widget", patch).unwrap();
    settle(&app, &ctx);
    let written = drawn();
    assert_ne!(before, written, "the write moved nothing");
    add_widget(
        &app,
        &toml::toml! { kind = "label" text = "" x = 390.0 y = 390.0 }.into(),
    );
    settle(&app, &ctx);
    [written, drawn()]
}

#[test]
fn a_widget_put_on_top_while_shown_leaves_its_column() {
    let [written, walked] = drawn_after(&toml::toml! { on_top = true }.into());
    assert_eq!(written, walked);
}

#[test]
fn a_widget_made_a_dialog_while_shown_leaves_its_column() {
    let [written, walked] = drawn_after(&toml::toml! { kind = "dialog" }.into());
    assert_eq!(written, walked);
}

#[test]
fn a_column_made_a_label_while_shown_lets_go_of_its_children() {
    let [written, walked] = drawn_after(&toml::toml! { kind = "label" }.into());
    assert_eq!(written, walked);
}

#[test]
fn a_column_made_a_viewport_while_shown_is_its_children_s_screen() {
    let [written, walked] = drawn_after(&toml::toml! { kind = "viewport" }.into());
    assert_eq!(written, walked);
}
