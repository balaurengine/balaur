//! A binding row with `from` hears another node's event, matched by the
//! sender's path when the event is delivered.

use balaur::{AppConfig, standard_app};
use balaur_core::variables::Variables;

fn app_with(rows: &str, script: &str) -> (tempfile::TempDir, balaur::App) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("scenes")).unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"fixture\"\nmain_scene = \"scenes/main.toml\"\n",
    )
    .unwrap();
    let scene = format!(
        "[variables]\nsaid = {{ type = \"text\", value = \"\" }}\n\n\
         [[nodes]]\nid = \"n_ear\"\nname = \"Ear\"\nscript = {{ source = \"scenes/ear.bs\" }}\n\
         bindings = {{ rows = [{rows}] }}\n"
    );
    std::fs::write(dir.path().join("scenes/main.toml"), scene).unwrap();
    std::fs::write(dir.path().join("scenes/ear.bs"), format!("{TELL}{script}")).unwrap();
    let mut config = AppConfig::dev(dir.path().to_string_lossy().as_ref());
    config.watch = false;
    let mut app = standard_app(config).unwrap();
    app.load_project().unwrap();
    (dir, app)
}

const TELL: &str = r#"fn tell(what: str) {
    let said = scene::variable("said").as_str();
    scene::set_variable("said", said + what + ";");
}
"#;

fn said(app: &balaur::App) -> String {
    let variables = app.engine.resource::<Variables>();
    let held = variables.borrow();
    match held.get("said") {
        Some(balaur_script::Value::Str(text)) => text.clone(),
        other => panic!("said is {other:?}"),
    }
}

fn run(app: &mut balaur::App, frames: usize) {
    for _ in 0..frames {
        app.tick(1.0 / 60.0);
    }
}

/// On its first frame makes `Bell` beside itself, and on its second the bell
/// rings; `own` rings the Ear itself on the third.
const RINGS: &str = r#"
pub class Ear { node: Node, frame: int }
impl Ear {
    pub fn update(dt: float) {
        self.frame += 1;
        if self.frame == 1 {
            tell("made");
            scene::root().add_child("Bell");
        } else if self.frame == 2 {
            scene::root().get_node("Bell").emit("rang", 7);
        } else if self.frame == 3 {
            self.node.emit("rang", 8);
        }
    }
    pub fn on_rang(payload: any, source: any) {
        tell("rang {payload} from {source.as_node().name()}");
    }
    pub fn own(payload: any, source: any) {
        tell("own {payload} from {source.as_node().name()}");
    }
}
"#;

#[test]
fn a_row_hears_a_node_made_after_the_scene_loaded() {
    let (_dir, mut app) = app_with(r#"{ event = "emitted:rang", from = "../Bell" }"#, RINGS);
    run(&mut app, 5);
    assert_eq!(said(&app), "made;rang 7 from Bell;");
    let bell =
        balaur_core::scene::find_node(&app.engine.world(), app.engine.root(), "Bell").unwrap();
    assert!(
        balaur_core::events::listened_on(&app.engine, "rang").contains(&bell),
        "an engine asking who listens to the bell hears the row"
    );
}

#[test]
fn a_row_with_no_from_still_hears_its_own_node_alone() {
    let (_dir, mut app) = app_with(r#"{ event = "emitted:rang", value = "own" }"#, RINGS);
    run(&mut app, 5);
    assert_eq!(said(&app), "made;own 8 from Ear;");
}

#[test]
fn a_row_hearing_everyone_hears_an_event_said_from_no_node() {
    let (_dir, mut app) = app_with(
        r#"{ event = "emitted:rang", from = "*" }"#,
        r#"
pub class Ear { node: Node, frame: int }
impl Ear {
    pub fn update(dt: float) {
        self.frame += 1;
        if self.frame == 1 {
            events::emit("rang", 3);
        }
    }
    pub fn on_rang(payload: any, source: any) {
        tell("rang {payload} from {source == nil}");
    }
}
"#,
    );
    run(&mut app, 3);
    assert_eq!(said(&app), "rang 3 from true;");
    assert!(balaur_core::events::heard(&app.engine, "rang"));
}

/// `ping` and `pong` each send the other from their handler, for ever.
const VOLLEY: &str = r#"
pub class Ear { node: Node, frame: int }
impl Ear {
    pub fn init() {
        events::listen(self.node, "ping");
        events::listen(self.node, "pong");
    }
    pub fn update(dt: float) {
        self.frame += 1;
        if self.frame == 1 {
            events::emit("ping", 0);
        }
    }
    pub fn on_ping(n: any, source: any) {
        tell("ping {n}");
        events::emit("pong", n.as_int() + 1);
    }
    pub fn on_pong(n: any, source: any) {
        tell("pong {n}");
        events::emit("ping", n.as_int() + 1);
    }
}
"#;

fn with_limit(dir: &tempfile::TempDir, limit: u32) {
    let manifest = dir.path().join("project.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(
        manifest,
        format!("{text}\n[events]\nchain_limit = {limit}\n"),
    )
    .unwrap();
}

#[test]
fn a_chain_past_its_limit_is_dropped_with_a_warning() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("scenes")).unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"fixture\"\nmain_scene = \"scenes/main.toml\"\n",
    )
    .unwrap();
    with_limit(&dir, 3);
    std::fs::write(
        dir.path().join("scenes/main.toml"),
        "[variables]\nsaid = { type = \"text\", value = \"\" }\n\n[[nodes]]\nid = \"n_ear\"\nname = \"Ear\"\nscript = { source = \"scenes/ear.bs\" }\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("scenes/ear.bs"), format!("{TELL}{VOLLEY}")).unwrap();
    let mut config = AppConfig::dev(dir.path().to_string_lossy().as_ref());
    config.watch = false;
    let mut app = standard_app(config).unwrap();
    app.load_project().unwrap();
    balaur_core::logbuf::capture_for_test();
    run(&mut app, 10);
    assert_eq!(
        said(&app),
        "ping 0;pong 1;ping 2;",
        "the first three links arrive, the fourth is cut"
    );
    let log: Vec<String> = balaur_core::logbuf::heard()
        .into_iter()
        .map(|e| e.message)
        .collect();
    let log = log.join("\n");
    assert!(
        log.contains("`pong` dropped") && log.contains("handler of `ping`"),
        "{log}"
    );
}

fn app_with_bell(rows: &str, script: &str) -> (tempfile::TempDir, balaur::App) {
    let (dir, _) = app_with(rows, "pub class Ear { node: Node }\n");
    let scene = dir.path().join("scenes/main.toml");
    let text = std::fs::read_to_string(&scene).unwrap();
    std::fs::write(
        &scene,
        format!("{text}\n[[nodes]]\nid = \"n_bell\"\nname = \"Bell\"\nparent = \"n_ear\"\n"),
    )
    .unwrap();
    std::fs::write(dir.path().join("scenes/ear.bs"), format!("{TELL}{script}")).unwrap();
    let mut config = AppConfig::dev(dir.path().to_string_lossy().as_ref());
    config.watch = false;
    let mut app = standard_app(config).unwrap();
    app.load_project().unwrap();
    (dir, app)
}

fn bell(app: &balaur::App) -> balaur_core::hecs::Entity {
    balaur_core::scene::find_node(&app.engine.world(), app.engine.root(), "Ear/Bell").unwrap()
}

fn text(value: &balaur_script::Value, key: &str) -> String {
    let balaur_script::Value::Map(pairs) = value else {
        panic!("{value:?} is no map");
    };
    match pairs
        .iter()
        .find(|(k, _)| k.as_str() == key)
        .map(|(_, v)| v)
    {
        Some(balaur_script::Value::Str(s)) => s.clone(),
        Some(balaur_script::Value::Bool(b)) => b.to_string(),
        Some(balaur_script::Value::Nil) | None => "nil".into(),
        Some(other) => format!("{other:?}"),
    }
}

#[test]
fn the_engine_lists_who_hears_a_node() {
    let (_dir, mut app) = app_with_bell(
        r#"{ event = "emitted:rang", from = "Bell" }"#,
        r#"
pub class Ear { node: Node }
impl Ear {
    pub fn init() {
        events::listen(self.node, "tolled", self.node.get_node("Bell"));
        events::listen(self.node, "anything");
    }
    pub fn on_rang(payload: any, source: any) {}
    pub fn on_tolled(payload: any, source: any) {}
    pub fn on_anything(payload: any, source: any) {}
}
"#,
    );
    run(&mut app, 1);
    let listed: Vec<String> = balaur_core::events::hearers(&app.engine, bell(&app))
        .iter()
        .map(|h| {
            format!(
                "{} {} {}",
                text(h, "event"),
                text(h, "how"),
                text(h, "anyone")
            )
        })
        .collect();
    assert_eq!(
        listed,
        [
            "rang row false",
            "anything listen true",
            "tolled listen false"
        ]
    );
}

#[test]
fn a_listener_for_deliveries_hears_each_hearer_and_its_cause() {
    let (_dir, mut app) = app_with_bell(
        r#"{ event = "emitted:rang", from = "Bell" }"#,
        r#"
pub class Ear { node: Node, frame: int }
impl Ear {
    pub fn init() { events::listen(self.node, "tolled", self.node); }
    pub fn update(dt: float) {
        self.frame += 1;
        if self.frame == 1 {
            self.node.get_node("Bell").emit("rang", 1);
        } else if self.frame == 3 {
            events::listen(self.node, "events_delivered");
            self.node.get_node("Bell").emit("rang", 2);
        }
    }
    pub fn on_rang(payload: any, source: any) { self.node.emit("tolled", payload); }
    pub fn on_tolled(payload: any, source: any) {}
    pub fn on_events_delivered(list: any, source: any) {
        for one in list {
            tell("{one["event"]} {one["how"]} to {one["to"].as_node().name()} cause {one["cause"]}");
        }
    }
}
"#,
    );
    run(&mut app, 8);
    assert_eq!(
        said(&app),
        "rang row to Ear cause nil;tolled listen to Ear cause rang;",
        "what rang before anything listened is not kept"
    );
}
