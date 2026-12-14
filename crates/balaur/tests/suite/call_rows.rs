//! `call` rows: which node a row's method is called on, by its `target`, and
//! what the method is handed.

use balaur::{AppConfig, standard_app};
use balaur_core::bindings;
use balaur_script::Value;

use super::interactivity::{app_with_files, app_with_scripts, node};

/// A part two levels under the screen that holds it, a bell beside them, and
/// rows on the part's button: two naming the screen, one the bell, one the
/// part, and one naming none, which is the button's own.
const PART: &str = r#"
[[nodes]]
id = "n_scene"
name = "Scene"

[[nodes]]
id = "n_screen"
name = "Screen"
parent = "n_scene"
script = { source = "scripts/hearer.bs" }

[[nodes]]
id = "n_bell"
name = "Bell"
parent = "n_screen"
script = { source = "scripts/hearer.bs" }

[[nodes]]
id = "n_part"
name = "Part"
parent = "n_screen"

[[nodes]]
id = "n_button"
name = "Button"
parent = "n_part"

[[nodes.bindings.rows]]
event = "emitted:picked"
action = "call"
target = "../.."
value = "chosen"

[[nodes.bindings.rows]]
event = "emitted:taken"
action = "call"
target = ".."
value = "chosen"

[[nodes.bindings.rows]]
event = "emitted:own"
action = "call"
value = "chosen"

[[nodes.bindings.rows]]
event = "emitted:raised"
action = "call"
target = "^"
value = "chosen"

[[nodes.bindings.rows]]
event = "emitted:rooted"
action = "call"
target = "%"
value = "chosen"

[[nodes.bindings.rows]]
event = "emitted:rung"
action = "call"
target = "../../Bell"
value = "chosen"

[[nodes.bindings.rows]]
event = "pointer_drag"
action = "call"
target = "../.."
value = "dragged"
"#;

/// Keeps what each handler was handed, and proves it ran at all.
const HEARER: &str = r#"pub class Hearer { node: Node, got: int, from: str, calls: int, alone: int, by: str }
impl Hearer {
    pub fn chosen(payload: any, source: Node) {
        self.calls += 1;
        self.got = payload.as_int();
        self.from = source.name();
    }
    pub fn dragged(dx: float, dy: float, source: Node) {
        self.got = (dx * 10.0 + dy) as int;
        self.from = source.name();
    }
    pub fn on_ping(payload: any, source: any) {
        self.calls += 1;
        self.got = payload.as_int();
        self.by = if source == nil { "nobody" } else { "somebody" };
    }
    pub fn on_pong(payload: any) { self.alone = payload.as_int(); }
}
"#;

fn held(app: &balaur::App, name: &str, field: &str) -> Option<Value> {
    let host = app.engine.script_host().unwrap();
    host.script_field(balaur::node_id_of(node(app, name)), field)
}

/// A script whose own `chosen` is private: the file's, so no row reaches it.
const PRIVATE_PART: &str = r#"pub class Part { node: Node, taken: int, offers: bool }
impl Part {
    pub fn init() {
        self.offers = self.node.has_method("chosen");
    }
    pub fn take() { self.chosen(); }
    fn chosen() { self.taken += 1; }
}
"#;

#[test]
fn a_call_row_does_not_reach_a_private_method() {
    let scene = PART.replace(
        "name = \"Part\"\nparent = \"n_screen\"\n",
        "name = \"Part\"\nparent = \"n_screen\"\nscript = { source = \"scripts/part.bs\" }\n",
    );
    let (_dir, mut app) = app_with_scripts(
        &scene,
        &[
            ("scripts/hearer.bs", HEARER),
            ("scripts/part.bs", PRIVATE_PART),
        ],
    );
    let button = node(&app, "Screen/Part/Button");
    balaur_core::events::emit_from(&app.engine, button, "taken", Value::Int(7));
    balaur_core::events::emit_from(&app.engine, button, "picked", Value::Int(7));
    app.tick(1.0 / 60.0);
    assert_eq!(
        held(&app, "Screen", "calls"),
        Some(Value::Int(1)),
        "the control: a row naming a pub method ran"
    );
    assert_eq!(held(&app, "Screen/Part", "taken"), Some(Value::Int(0)));
    assert_eq!(
        held(&app, "Screen/Part", "offers"),
        Some(Value::Bool(false))
    );
}

#[test]
fn a_call_row_naming_no_target_calls_its_own_node() {
    let scene = PART.replace(
        "name = \"Button\"\nparent = \"n_part\"\n",
        "name = \"Button\"\nparent = \"n_part\"\nscript = { source = \"scripts/hearer.bs\" }\n",
    );
    let (_dir, mut app) = app_with_scripts(&scene, &[("scripts/hearer.bs", HEARER)]);
    let button = node(&app, "Screen/Part/Button");
    balaur_core::events::emit_from(&app.engine, button, "own", Value::Int(4));
    app.tick(1.0 / 60.0);
    assert_eq!(held(&app, "Screen/Part/Button", "got"), Some(Value::Int(4)));
    assert_eq!(
        held(&app, "Screen", "calls"),
        Some(Value::Int(0)),
        "its own node's method answers first; nothing above it is called"
    );
}

fn said(what: &str) -> bool {
    balaur_core::logbuf::heard()
        .iter()
        .any(|e| e.level == "warn" && e.message.contains(what))
}

#[test]
fn a_call_row_naming_no_target_on_a_node_without_the_method_calls_nothing_and_says_so() {
    balaur_core::logbuf::capture_for_test();
    let (_dir, mut app) = app_with_scripts(PART, &[("scripts/hearer.bs", HEARER)]);
    let button = node(&app, "Screen/Part/Button");
    balaur_core::events::emit_from(&app.engine, button, "own", Value::Int(6));
    balaur_core::events::emit_from(&app.engine, button, "picked", Value::Int(7));
    app.tick(1.0 / 60.0);
    assert_eq!(
        held(&app, "Screen", "calls"),
        Some(Value::Int(1)),
        "the control: the row naming the screen ran, the row naming nobody did not"
    );
    assert_eq!(held(&app, "Screen", "got"), Some(Value::Int(7)));
    assert!(
        said("Button` has no method `chosen`"),
        "{:#?}",
        balaur_core::logbuf::heard()
    );
}

#[test]
fn a_call_row_targeting_above_calls_the_nearest_node_above_whose_script_has_the_method() {
    // The part's `chosen` is private, so the screen's answers; the button's
    // own, were it to have one, is not above it.
    let scene = PART
        .replace(
            "name = \"Part\"\nparent = \"n_screen\"\n",
            "name = \"Part\"\nparent = \"n_screen\"\nscript = { source = \"scripts/part.bs\" }\n",
        )
        .replace(
            "name = \"Button\"\nparent = \"n_part\"\n",
            "name = \"Button\"\nparent = \"n_part\"\nscript = { source = \"scripts/hearer.bs\" }\n",
        );
    let (_dir, mut app) = app_with_scripts(
        &scene,
        &[
            ("scripts/hearer.bs", HEARER),
            ("scripts/part.bs", PRIVATE_PART),
        ],
    );
    let button = node(&app, "Screen/Part/Button");
    balaur_core::events::emit_from(&app.engine, button, "raised", Value::Int(6));
    app.tick(1.0 / 60.0);
    assert_eq!(held(&app, "Screen", "calls"), Some(Value::Int(1)));
    assert_eq!(held(&app, "Screen", "got"), Some(Value::Int(6)));
    assert_eq!(
        held(&app, "Screen", "from"),
        Some(Value::Str("Button".into()))
    );
    assert_eq!(held(&app, "Screen/Part", "taken"), Some(Value::Int(0)));
    assert_eq!(
        held(&app, "Screen/Part/Button", "calls"),
        Some(Value::Int(0)),
        "above is above: the row's own node is not asked"
    );
}

#[test]
fn a_call_row_targeting_above_with_nothing_above_to_answer_says_so() {
    balaur_core::logbuf::capture_for_test();
    let scene = PART.replace(
        "name = \"Screen\"\nparent = \"n_scene\"\nscript = { source = \"scripts/hearer.bs\" }\n",
        "name = \"Screen\"\nparent = \"n_scene\"\n",
    );
    let (_dir, mut app) = app_with_scripts(&scene, &[("scripts/hearer.bs", HEARER)]);
    let button = node(&app, "Screen/Part/Button");
    balaur_core::events::emit_from(&app.engine, button, "raised", Value::Int(6));
    app.tick(1.0 / 60.0);
    assert_eq!(
        held(&app, "Screen/Bell", "calls"),
        Some(Value::Int(0)),
        "a sibling of an ancestor is not above"
    );
    assert!(
        said("no script above has `chosen`"),
        "{:#?}",
        balaur_core::logbuf::heard()
    );
}

/// A part whose button calls its own scene's root, whoever places the part.
const ROOTED_PART: &str = r#"
[[nodes]]
id = "n_card"
name = "Card"
script = { source = "scripts/hearer.bs" }

[[nodes]]
id = "n_row"
name = "Row"
parent = "n_card"

[[nodes]]
id = "n_press"
name = "Press"
parent = "n_row"

[[nodes.bindings.rows]]
event = "emitted:pressed"
action = "call"
target = "%"
value = "chosen"
"#;

#[test]
fn a_call_row_targeting_its_scene_calls_the_root_of_the_scene_holding_it() {
    let scene = format!(
        "{PART}\n[[nodes]]\nid = \"n_card\"\nname = \"Card\"\nparent = \"n_part\"\n\
         instance = \"scenes/card.toml\"\n\
         bindings = {{ rows = [{{ event = \"emitted:placed\", action = \"call\", target = \"%\", value = \"chosen\" }}] }}\n"
    )
    .replace(
        "id = \"n_scene\"\nname = \"Scene\"\n",
        "id = \"n_scene\"\nname = \"Scene\"\nscript = { source = \"scripts/hearer.bs\" }\n",
    );
    let (_dir, mut app) = app_with_files(
        &scene,
        &[("scripts/hearer.bs", HEARER)],
        &[("scenes/card.toml", ROOTED_PART)],
    );
    let button = node(&app, "Screen/Part/Button");
    balaur_core::events::emit_from(&app.engine, button, "rooted", Value::Int(2));
    let press = node(&app, "Screen/Part/Card/Row/Press");
    balaur_core::events::emit_from(&app.engine, press, "pressed", Value::Int(9));
    app.tick(1.0 / 60.0);
    assert_eq!(
        held(&app, "", "got"),
        Some(Value::Int(2)),
        "the scene's own button reaches its file's root, past the screen"
    );
    let card = node(&app, "Screen/Part/Card");
    balaur_core::events::emit_from(&app.engine, card, "placed", Value::Int(5));
    app.tick(1.0 / 60.0);
    assert_eq!(
        held(&app, "", "got"),
        Some(Value::Int(5)),
        "a placed scene's root is held by the scene that placed it"
    );
    assert_eq!(held(&app, "Screen/Part/Card", "calls"), Some(Value::Int(1)));
    assert_eq!(held(&app, "Screen", "calls"), Some(Value::Int(0)));
    assert_eq!(
        held(&app, "Screen/Part/Card", "got"),
        Some(Value::Int(9)),
        "the part's button reaches the part's root, not the scene that placed it"
    );
}

#[test]
fn a_call_row_naming_an_ancestor_calls_it_with_the_payload_and_its_node() {
    let (_dir, mut app) = app_with_scripts(PART, &[("scripts/hearer.bs", HEARER)]);
    let button = node(&app, "Screen/Part/Button");
    balaur_core::events::emit_from(&app.engine, button, "picked", Value::Int(7));
    app.tick(1.0 / 60.0);
    assert_eq!(held(&app, "Screen", "calls"), Some(Value::Int(1)));
    assert_eq!(held(&app, "Screen", "got"), Some(Value::Int(7)));
    assert_eq!(
        held(&app, "Screen", "from"),
        Some(Value::Str("Button".into())),
        "the source is the node the row sits on"
    );
    assert_eq!(
        held(&app, "Screen/Bell", "calls"),
        Some(Value::Int(0)),
        "only the target is called"
    );
}

#[test]
fn a_call_row_with_a_target_calls_that_node_with_the_payload_and_the_rows_node() {
    let (_dir, mut app) = app_with_scripts(PART, &[("scripts/hearer.bs", HEARER)]);
    let button = node(&app, "Screen/Part/Button");
    balaur_core::events::emit_from(&app.engine, button, "rung", Value::Int(3));
    app.tick(1.0 / 60.0);
    assert_eq!(held(&app, "Screen/Bell", "got"), Some(Value::Int(3)));
    assert_eq!(
        held(&app, "Screen/Bell", "from"),
        Some(Value::Str("Button".into()))
    );
    assert_eq!(held(&app, "Screen", "calls"), Some(Value::Int(0)));
}

#[test]
fn a_call_row_on_a_hook_of_several_values_appends_the_source() {
    let (_dir, app) = app_with_scripts(PART, &[("scripts/hearer.bs", HEARER)]);
    let button = node(&app, "Screen/Part/Button");
    let moved = [Value::Num(2.0), Value::Num(5.0)];
    bindings::fire(
        &app.engine,
        button,
        balaur_core::hooks::POINTER_DRAG,
        &moved,
    );
    assert_eq!(held(&app, "Screen", "got"), Some(Value::Int(25)));
    assert_eq!(
        held(&app, "Screen", "from"),
        Some(Value::Str("Button".into()))
    );
}

#[test]
fn a_listener_is_handed_the_payload_and_then_who_said_it() {
    let (_dir, mut app) = app_with_scripts(PART, &[("scripts/hearer.bs", HEARER)]);
    let (screen, bell) = (node(&app, "Screen"), node(&app, "Screen/Bell"));
    for name in ["ping", "pong"] {
        balaur_core::events::subscribe(&app.engine, screen, name, None, balaur_script::Value::Nil);
    }
    balaur_core::events::emit_from(&app.engine, bell, "ping", Value::Int(4));
    balaur_core::events::emit_from(&app.engine, bell, "pong", Value::Int(9));
    app.tick(1.0 / 60.0);
    assert_eq!(held(&app, "Screen", "got"), Some(Value::Int(4)));
    assert_eq!(
        held(&app, "Screen", "by"),
        Some(Value::Str("somebody".into())),
        "the bell said it"
    );
    assert_eq!(
        held(&app, "Screen", "alone"),
        Some(Value::Int(9)),
        "a handler naming one parameter is handed the payload alone"
    );
    balaur_core::events::emit(&app.engine, "ping", Value::Int(5));
    app.tick(1.0 / 60.0);
    assert_eq!(held(&app, "Screen", "got"), Some(Value::Int(5)));
    assert_eq!(
        held(&app, "Screen", "by"),
        Some(Value::Str("nobody".into())),
        "an event from no node has no source"
    );
}

#[test]
fn a_nodes_own_event_reaches_its_hook_with_itself_as_the_source() {
    let (_dir, app) = app_with_scripts(PART, &[("scripts/hearer.bs", HEARER)]);
    let bell = node(&app, "Screen/Bell");
    balaur_core::events::announce(&app.engine, bell, "ping", Value::Int(6));
    assert_eq!(held(&app, "Screen/Bell", "got"), Some(Value::Int(6)));
    assert_eq!(
        held(&app, "Screen/Bell", "by"),
        Some(Value::Str("somebody".into()))
    );
    assert_eq!(held(&app, "Screen", "calls"), Some(Value::Int(0)));
}

/// A part whose button calls `go_home` on the screen two levels up, instanced
/// twice: once as it is, once with the row overridden to call `go_account`.
const BAR: &str = r#"
[[nodes]]
id = "bar"
name = "Bar"
[nodes.widget]
kind = "row"

[[nodes]]
id = "left"
name = "Left"
parent = "bar"
bindings = { rows = [{ event = "pointer_click", action = "call", target = "../..", value = "go_home" }] }
[nodes.widget]
kind = "button"
text = "Back"
"#;

const TWO_BARS: &str = r#"
[[nodes]]
id = "n_scene"
name = "Scene"
script = { source = "scripts/screen.bs" }

[[nodes]]
id = "plain"
name = "Plain"
parent = "n_scene"
instance = "scenes/bar.toml"

[[nodes]]
id = "over"
name = "Over"
parent = "n_scene"
instance = "scenes/bar.toml"

[nodes.overrides.Left]
bindings = { rows = [{ event = "pointer_click", action = "call", target = "../..", value = "go_account" }] }
"#;

const SCREEN: &str = r#"pub class Screen { node: Node, went: str }
impl Screen {
    pub fn go_home(button: str, source: Node) {
        self.went = "{self.went}home by {button} from {source.name()};";
    }
    pub fn go_account() { self.went = "{self.went}account;"; }
}
"#;

#[test]
fn a_parts_button_reaches_the_screen_its_target_names_and_an_override_renames_its_method() {
    let dir = tempfile::tempdir().unwrap();
    for folder in ["scenes", "scripts"] {
        std::fs::create_dir_all(dir.path().join(folder)).unwrap();
    }
    let files = [
        (
            "project.toml",
            "[application]\nname = \"fixture\"\nmain_scene = \"scenes/main.toml\"\n",
        ),
        ("scenes/main.toml", TWO_BARS),
        ("scenes/bar.toml", BAR),
        ("scripts/screen.bs", SCREEN),
    ];
    for (path, text) in files {
        std::fs::write(dir.path().join(path), text).unwrap();
    }
    let mut config = AppConfig::dev(dir.path().to_string_lossy().as_ref());
    config.watch = false;
    let mut app = standard_app(config).unwrap();
    app.load_project().unwrap();
    app.tick(1.0 / 60.0);
    for button in ["Plain/Left", "Over/Left"] {
        assert!(balaur_ui::click(&app.engine, node(&app, button), false));
        app.tick(1.0 / 60.0);
    }
    let host = app.engine.script_host().unwrap();
    let scene = balaur::scene::find_node(&app.engine.world(), app.engine.root(), "Scene").unwrap();
    assert_eq!(
        host.script_field(balaur::node_id_of(scene), "went"),
        Some(Value::Str("home by left from Left;account;".into()))
    );
}
