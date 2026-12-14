//! The editor's control script (`editor/scripts/items/control.bs`): a
//! `ui::Control` written onto a widget node, each row to the component its
//! kind reads and only what moved, and a reader's edit reaching the method
//! the control names.

use balaur::{AppConfig, standard_app};
use balaur_core::App;
use balaur_core::hecs::Entity;

const CONTROL_SCRIPT: &str = include_str!("../../../../editor/scripts/items/control.bs");
const ROW_WORDS: &str = include_str!("../../../../editor/scripts/words/binding_fields.bs");

/// What every `Root` script opens with: the control a node runs, typed.
const HELD: &str = "use items::control;

fn held(node: Node) -> control::Control {
    let found: control::Control? = node.script;
    found.unwrap()
}

";

const CONTROL: &str =
    "script = { source = \"scripts/items/control.bs\" }\nwidget = { kind = \"label\" }\n";

/// The rows of a control that say who hears it, what it holds and whether
/// it shows: its script writes none of them onto a component.
const HEARERS: [&str; 7] = [
    "controls",
    "on_click",
    "on_change",
    "on_submit",
    "target",
    "data",
    "visible",
];

/// A `Root` running `body`, over a `Bar` row holding two controls, `A` and
/// `B`, to write.
fn app_with(body: &str) -> (tempfile::TempDir, App) {
    app_with_bar(body, None)
}

/// The same with `bar` as the row's own script, a node nearer every control
/// than the root.
fn app_with_bar(body: &str, bar: Option<&str>) -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "project.toml",
        "[application]\nname = \"p\"\nmain_scene = \"main.toml\"\n",
    );
    write(
        "main.toml",
        &format!(
            "[[nodes]]\nid = \"root\"\nname = \"Root\"\nscript = {{ source = \"scripts/root.bs\" }}\n\n\
         [[nodes]]\nid = \"bar\"\nname = \"Bar\"\nparent = \"root\"\nwidget = {{ kind = \"row\", x = 0.0, y = 0.0 }}\n{}\n\
         [[nodes]]\nid = \"a\"\nname = \"A\"\nparent = \"bar\"\n{CONTROL}\n\
         [[nodes]]\nid = \"b\"\nname = \"B\"\nparent = \"bar\"\n{CONTROL}",
            if bar.is_some() {
                "script = { source = \"scripts/bar.bs\" }"
            } else {
                ""
            }
        ),
    );
    write("scripts/root.bs", &format!("{HELD}{body}"));
    write("scripts/items/control.bs", CONTROL_SCRIPT);
    write("scripts/words/binding_fields.bs", ROW_WORDS);
    if let Some(bar) = bar {
        write("scripts/bar.bs", bar);
    }
    let mut config = AppConfig::dev(dir.path().to_string_lossy().as_ref());
    config.watch = false;
    let mut app = standard_app(config).unwrap();
    app.load_project().unwrap();
    (dir, app)
}

fn node(app: &App, path: &str) -> Entity {
    let world = app.engine.world();
    balaur_core::scene::find_node(&world, app.engine.root(), path).expect("the node")
}

fn prop(app: &App, node: Entity, component: &str, key: &str) -> Option<toml::Value> {
    balaur_core::components::property(&app.engine, node, component, key)
}

fn number(app: &App, name: &str) -> Option<f64> {
    crate::support::script_number(app, node(app, "Root"), name)
}

fn flag(app: &App, name: &str) -> Option<balaur_script::Value> {
    app.engine
        .script_host()
        .and_then(|host| host.script_field(balaur_core::node_id_of(node(app, "Root")), name))
}

// Each row goes to the component its kind reads, and a node that turns into
// another kind drops what the last one wore.
#[test]
fn a_control_s_row_goes_to_the_component_its_kind_reads() {
    let (_dir, mut app) = app_with(
        "pub class Root { node: Node, frames: int }
impl Root {
    pub fn update(dt: float) {
        self.frames += 1;
        let a = self.node.get_node(\"Bar/A\");
        if self.frames == 1 {
            held(a).write(ui::Control { kind: \"text_field\", prefix: \"at\" });
        } else {
            held(a).write(ui::Control { kind: \"label\", text: \"plain\" });
        }
        held(self.node.get_node(\"Bar/B\")).write(ui::Control { kind: \"number_field\", prefix: \"at\" });
    }
}
",
    );
    app.tick(1.0 / 60.0);
    let (a, b) = (node(&app, "Root/Bar/A"), node(&app, "Root/Bar/B"));
    let at = Some(toml::Value::String("at".into()));
    assert_eq!(prop(&app, a, "widget_field", "prefix"), at);
    assert_eq!(prop(&app, b, "widget_range", "prefix"), at);
    assert!(!balaur_core::components::has(
        &app.engine,
        a,
        "widget_range"
    ));
    app.tick(1.0 / 60.0);
    assert!(
        !balaur_core::components::has(&app.engine, a, "widget_field"),
        "a node that became a label still wears its field's rows"
    );
    assert_eq!(
        prop(&app, a, "widget", "text"),
        Some(toml::Value::String("plain".into()))
    );
}

#[test]
fn a_reader_s_click_reaches_the_method_a_control_names_and_a_script_s_write_does_not() {
    let (_dir, mut app) = app_with(
        "pub class Root { node: Node, on: bool, edits: int, of: int }
impl Root {
    pub fn update(dt: float) {
        let boxed = held(self.node.get_node(\"Bar/A\"));
        let spec = ui::Control { kind: \"checkbox\", checked: self.on, on_change: \"toggled\", target: self.node, data: 7 };
        boxed.write(spec);
        boxed.bind(spec);
    }
    pub fn toggled(v: any, control: control::Control) {
        self.edits += 1;
        self.on = v.as_bool();
        self.of = control.data().as_int();
    }
}
",
    );
    app.tick(1.0 / 60.0);
    let boxed = node(&app, "Root/Bar/A");
    assert_eq!(
        prop(&app, boxed, "widget_check", "checked"),
        Some(toml::Value::Boolean(false))
    );
    assert!(balaur_ui::click(&app.engine, boxed, false));
    app.tick(1.0 / 60.0);
    assert_eq!(number(&app, "edits"), Some(1.0));
    assert_eq!(number(&app, "of"), Some(7.0), "the control holds its data");
    assert_eq!(
        prop(&app, boxed, "widget_check", "checked"),
        Some(toml::Value::Boolean(true))
    );
    // A write that is not the reader's is no edit.
    let mut write = toml::map::Map::new();
    write.insert("checked".into(), toml::Value::Boolean(false));
    balaur_core::components::patch(&app.engine, boxed, "widget_check", &write.into()).unwrap();
    app.tick(1.0 / 60.0);
    assert_eq!(
        number(&app, "edits"),
        Some(1.0),
        "a script's write is not an edit"
    );
    assert_eq!(
        prop(&app, boxed, "widget_check", "checked"),
        Some(toml::Value::Boolean(true)),
        "and the control's next write holds the box to what it asks"
    );
}

// Every row of the record, but those that say who hears a control, what it
// holds and whether it shows.
#[test]
fn the_control_script_writes_every_row_a_control_names() {
    let (_dir, app) = app_with("pub class Root { node: Node }\n");
    let host = balaur::script_bs::BsHost::of(&app.engine).expect("the script host");
    let api = host.api();
    let (_, fields) = api
        .structs
        .iter()
        .find(|(name, _)| name == "ui::Control")
        .expect("the record a control is");
    assert!(fields.len() > 60, "the control: the record whole");
    let unwritten: Vec<&str> = fields
        .iter()
        .map(|(name, _)| name.as_str())
        .filter(|name| !HEARERS.contains(name))
        .filter(|name| !CONTROL_SCRIPT.contains(&format!("self.was.{name} = ")))
        .collect();
    assert!(
        unwritten.is_empty(),
        "rows the script never writes: {unwritten:?}"
    );
}

// A node written again wears only what its new table states. The range an
// earlier control left on it clamped the next one's number to 0.
#[test]
fn a_control_keeps_nothing_the_last_one_on_its_node_stated() {
    let (_dir, mut app) = app_with(
        "pub class Root { node: Node, frames: int }
impl Root {
    pub fn update(dt: float) {
        self.frames += 1;
        let control: ui::Control = if self.frames < 3 {
            ui::Control { kind: \"number_field\", value: 0.5, min: 0.01, max: 2.0, prefix: \"px\", tooltip_key: \"back\", scale: vec2(1.05, 1.05) }
        } else {
            ui::Control { kind: \"number_field\", value: -24.0, tooltip: \"Start\" }
        };
        held(self.node.get_node(\"Bar/A\")).write(control);
    }
}
",
    );
    for _ in 0..4 {
        app.tick(1.0 / 60.0);
    }
    let field = node(&app, "Root/Bar/A");
    assert_eq!(
        prop(&app, field, "widget_range", "value"),
        Some(toml::Value::Float(-24.0))
    );
    assert_eq!(
        prop(&app, field, "widget_range", "max"),
        Some(toml::Value::Float(1.0)),
        "the range went with the control that stated it"
    );
    assert_eq!(
        prop(&app, field, "widget_range", "prefix"),
        Some(toml::Value::String(String::new())),
        "and so did its letter"
    );
    assert_eq!(
        prop(&app, field, "widget", "tooltip_key"),
        Some(toml::Value::String(String::new())),
        "and the key that would win over its words"
    );
    let scale: Option<Vec<f64>> = prop(&app, field, "widget", "scale").and_then(|v| {
        v.as_array()?
            .iter()
            .map(|axis| {
                axis.as_float()
                    .or_else(|| axis.as_integer().map(|i| i as f64))
            })
            .collect()
    });
    assert_eq!(scale, Some(vec![1.0, 1.0]), "drawn at its size");
}

/// A label written, then its text patched twice, then a write asking for
/// what it first held.
const PATCHED_THEN_WRITTEN: &str =
    "pub class Root { node: Node, frame: int, wrote: bool, again: bool }
impl Root {
    pub fn update(dt: float) {
        self.frame += 1;
        let a = self.node.get_node(\"Bar/A\");
        if self.frame == 1 {
            held(a).write(ui::Control { kind: \"label\", text: \"first\" });
        } else if self.frame == 2 {
            self.wrote = held(a).patch(ui::Control { text: \"moved\" });
        } else if self.frame == 3 {
            self.again = held(a).patch(ui::Control { text: \"moved\" });
        } else if self.frame == 4 {
            held(a).write(ui::Control { kind: \"label\", text: \"first\" });
        }
    }
}
";

#[test]
fn a_patch_writes_what_moved_and_the_next_write_compares_against_it() {
    let (_dir, mut app) = app_with(PATCHED_THEN_WRITTEN);
    let text = |app: &App| prop(app, node(app, "Root/Bar/A"), "widget", "text");
    app.tick(1.0 / 60.0);
    assert_eq!(text(&app), Some(toml::Value::String("first".into())));
    app.tick(1.0 / 60.0);
    assert_eq!(text(&app), Some(toml::Value::String("moved".into())));
    assert_eq!(flag(&app, "wrote"), Some(balaur_script::Value::Bool(true)));
    app.tick(1.0 / 60.0);
    assert_eq!(
        flag(&app, "again"),
        Some(balaur_script::Value::Bool(false)),
        "what it holds already is not written"
    );
    app.tick(1.0 / 60.0);
    assert_eq!(
        text(&app),
        Some(toml::Value::String("first".into())),
        "a write reads the patch, not what it last wrote itself"
    );
}

#[test]
fn a_row_a_script_writes_calls_its_target_and_not_a_nearer_node_with_the_method() {
    let (_dir, mut app) = app_with_bar(
        "pub class Root { node: Node, frames: int, picks: int }
impl Root {
    pub fn update(dt: float) {
        self.frames += 1;
        let a = self.node.get_node(\"Bar/A\");
        if self.frames == 1 {
            scene::set_components([scene::ComponentWrite { node: a, component: \"widget\", values: { \"kind\": \"button\", \"text\": \"Go\" } }]);
            let row: any = { \"event\": \"pointer_click\", \"action\": \"call\", \"target\": \"../..\", \"value\": \"pick\" };
            scene::set_components([scene::ComponentWrite { node: a, component: \"bindings\", values: { \"rows\": [row] } }]);
        }
        if self.frames == 2 {
            ui::click(a);
        }
    }
    pub fn pick(button: any, control: Node) { self.picks += 1; }
}
",
        Some(
            "pub class Bar { node: Node, stolen: int }
impl Bar {
    pub fn pick(button: any, control: Node) { self.stolen += 1; }
}
",
        ),
    );
    for _ in 0..4 {
        app.tick(1.0 / 60.0);
    }
    assert_eq!(number(&app, "picks"), Some(1.0));
    assert_eq!(
        crate::support::script_number(&app, node(&app, "Root/Bar"), "stolen"),
        Some(0.0),
        "the bar between them declares `pick` too, and is not called"
    );
}

// `scene.repeat` shows every node it hands back, and a heading's label is
// written hidden: the next write of the same table hides it again.
#[test]
fn a_hidden_control_shown_by_another_stays_hidden_on_its_next_write() {
    let (_dir, mut app) = app_with(
        "pub class Root { node: Node, frames: int }
impl Root {
    pub fn update(dt: float) {
        self.frames += 1;
        let a = self.node.get_node(\"Bar/A\");
        if self.frames == 2 {
            a.set_visible(true);
        }
        held(a).write(ui::Control { kind: \"label\", text: \"\", visible: false });
    }
}
",
    );
    for _ in 0..3 {
        app.tick(1.0 / 60.0);
    }
    assert_eq!(number(&app, "frames"), Some(3.0));
    assert!(
        !crate::support::own_visible(&app, node(&app, "Root/Bar/A")),
        "shown by another write, and hidden again by its own"
    );
}

// The range a number wore goes when its next table names none, whether or
// not the reader edited it between.
#[test]
fn an_edit_between_two_writes_keeps_what_the_node_wore_from_lingering() {
    let (_dir, mut app) = app_with(
        "pub class Root { node: Node, frames: int }
impl Root {
    pub fn update(dt: float) {
        self.frames += 1;
        let a = self.node.get_node(\"Bar/A\");
        let control: ui::Control = if self.frames < 3 {
            ui::Control { kind: \"number_field\", value: 0.5, min: 0.01, max: 2.0, prefix: \"px\" }
        } else {
            ui::Control { kind: \"number_field\", value: -24.0 }
        };
        held(a).write(control);
        if self.frames == 2 {
            ui::edit(a, 0.75);
        }
    }
}
",
    );
    for _ in 0..5 {
        app.tick(1.0 / 60.0);
    }
    let field = node(&app, "Root/Bar/A");
    assert_eq!(
        prop(&app, field, "widget_range", "value"),
        Some(toml::Value::Float(-24.0))
    );
    assert_eq!(
        prop(&app, field, "widget_range", "max"),
        Some(toml::Value::Float(1.0)),
        "the edit did not keep the range the next table dropped"
    );
}

#[test]
fn a_listener_hears_a_reader_s_edit_in_the_tick_that_applies_it() {
    let (_dir, mut app) = app_with(
        "pub class Root { node: Node, edits: int, at: int, frames: int, got: int }
impl Root {
    pub fn init() {
        let a = self.node.get_node(\"Bar/A\");
        scene::set_components([scene::ComponentWrite { node: a, component: \"widget\", values: { \"kind\": \"checkbox\" } }]);
        events::listen(self.node, \"value_changed\", a, 7);
    }
    pub fn update(dt: float) { self.frames += 1; }
    pub fn on_value_changed(value: any, source: Node, data: any) {
        self.edits += 1;
        self.at = self.frames;
        self.got = data.as_int();
    }
}
",
    );
    app.tick(1.0 / 60.0);
    let boxed = node(&app, "Root/Bar/A");
    assert!(balaur_ui::click(&app.engine, boxed, false));
    app.tick(1.0 / 60.0);
    assert_eq!(number(&app, "edits"), Some(1.0), "heard in the one tick");
    assert_eq!(
        number(&app, "at"),
        Some(1.0),
        "and before that tick's update"
    );
    assert_eq!(number(&app, "got"), Some(7.0));
}
