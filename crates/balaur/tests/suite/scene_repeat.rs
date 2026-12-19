//! `scene.repeat`: one instance of an item scene per key under a host, named
//! for its key, kept from call to call and hidden when no item asks for it.

use balaur::hecs::Entity;
use balaur::{App, AppConfig, standard_app};
use balaur_core::scene;
use balaur_script::Value;

const HOST: &str = "pub class Host {
    node: Node,
    pub names: [str],
    pub built: bool,
    pub answered: bool,
}
impl Host {
    pub async fn fill_async(keys: [str], file: str) {
        let items: [scene::RepeatItem] = [];
        for key in keys {
            items.push(scene::RepeatItem { key: key, scene: file });
        }
        let rows = await task::wait(scene::repeat_async(self.node, items));
        let out: [str] = [];
        for i in 0..rows.len() {
            out.push(rows[i].as_node().name());
        }
        self.names = out;
        self.answered = true;
    }
    pub async fn build_async(text: str) {
        let answer = await task::wait(scene::instantiate_text_async(text, self.node, nil));
        self.built = answer == nil;
        self.answered = true;
    }
    pub async fn build_file_async(path: str) {
        let answer = await task::wait(scene::instantiate_file_async(path, self.node, nil));
        self.built = answer == nil;
        self.answered = true;
    }
    pub fn build_file(path: str) {
        scene::instantiate_file(path, self.node, nil);
    }
    pub fn table_of(name: str) -> any {
        scene::to_table(self.node.get_node(name), nil)
    }
    pub fn table_is_its_text(name: str) -> bool {
        let found = self.node.get_node(name);
        scene::to_table(found, nil) == toml::parse(scene::to_toml(found, nil))
    }
    pub fn fill(keys: [str], file: str) -> [str] {
        let items: [scene::RepeatItem] = [];
        for key in keys {
            items.push(scene::RepeatItem { key: key, scene: file });
        }
        let out: [str] = [];
        for row in scene::repeat(self.node, items) {
            out.push(row.name());
        }
        out
    }
}
";

/// Counts its own `init`, so a reused row is told from a new one.
const ROW: &str = "pub class Row {
    node: Node,
    pub inits: int,
}
impl Row {
    pub fn init() {
        self.inits += 1;
    }
}
";

const MAIN: &str = "[[nodes]]\nid = \"host\"\nname = \"Host\"\nscript = { source = \"scripts/host.bs\" }\n\n[[nodes]]\nid = \"head\"\nname = \"Head\"\nparent = \"host\"\n";

const ROW_SCENE: &str = "[[nodes]]\nid = \"row\"\nname = \"Row\"\nscript = { source = \"scripts/row.bs\" }\n\n[[nodes]]\nid = \"label\"\nname = \"Label\"\nparent = \"row\"\n";

const PAIR_SCENE: &str =
    "[[nodes]]\nid = \"a\"\nname = \"A\"\n\n[[nodes]]\nid = \"b\"\nname = \"B\"\n";

const NESTED_SCENE: &str =
    "[[nodes]]\nid = \"a\"\nname = \"A\"\n\n[[nodes]]\nid = \"b\"\nname = \"B\"\nparent = \"a\"\n";

fn app() -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path();
    std::fs::create_dir_all(at.join("scripts")).unwrap();
    std::fs::write(
        at.join("project.toml"),
        "[application]\nname = \"fixture\"\nmain_scene = \"main.toml\"\n",
    )
    .unwrap();
    std::fs::write(at.join("main.toml"), MAIN).unwrap();
    std::fs::write(at.join("row.toml"), ROW_SCENE).unwrap();
    std::fs::write(at.join("other.toml"), ROW_SCENE).unwrap();
    std::fs::write(at.join("pair.toml"), PAIR_SCENE).unwrap();
    std::fs::write(at.join("nested.toml"), NESTED_SCENE).unwrap();
    std::fs::write(at.join("scripts/host.bs"), HOST).unwrap();
    std::fs::write(at.join("scripts/row.bs"), ROW).unwrap();
    let mut app = standard_app(AppConfig {
        watch: false,
        ..AppConfig::dev(at.to_string_lossy().as_ref())
    })
    .unwrap();
    app.load_project().unwrap();
    (dir, app)
}

fn host(app: &App) -> Entity {
    scene::find_node(&app.engine.world(), app.engine.root(), "Host").unwrap()
}

fn fill(app: &App, keys: &[&str], file: &str) -> Option<Value> {
    let list = keys.iter().map(|k| Value::Str((*k).into())).collect();
    app.engine.script_host().unwrap().call_on(
        balaur::node_id_of(host(app)),
        "fill",
        &[Value::List(list), Value::Str(file.into())],
    )
}

fn keys(value: Option<Value>) -> Vec<String> {
    match value {
        Some(Value::List(items)) => items
            .into_iter()
            .map(|item| match item {
                Value::Str(s) => s,
                other => panic!("a key is a string, got {other:?}"),
            })
            .collect(),
        other => panic!("fill answers the keys, got {other:?}"),
    }
}

/// The host's children after `Head`, as `(name, visible)`.
fn rows(app: &App) -> Vec<(Entity, bool)> {
    let world = app.engine.world();
    let children = world.get::<&scene::Children>(host(app)).unwrap().0.clone();
    children
        .into_iter()
        .skip(1)
        .map(|child| {
            let visible = world
                .get::<&balaur_core::Appearance>(child)
                .is_ok_and(|a| a.visible);
            (child, visible)
        })
        .collect()
}

fn inits(app: &App, node: Entity) -> i64 {
    let id = balaur::node_id_of(node);
    let (_, state) = app
        .engine
        .script_host()
        .unwrap()
        .save_state(&|_| true)
        .into_iter()
        .find(|(at, _)| *at == id)
        .expect("the row keeps an instance");
    let Value::Map(fields) = state else {
        panic!("a script's state is a map");
    };
    match fields.iter().find(|(key, _)| key == "inits") {
        Some((_, Value::Int(n))) => *n,
        other => panic!("no inits, got {other:?}"),
    }
}

#[test]
fn repeat_builds_one_row_per_item_after_the_hosts_own_children() {
    let (_dir, app) = app();
    assert_eq!(
        keys(fill(&app, &["a", "b", "c"], "row.toml")),
        ["a", "b", "c"]
    );
    let rows = rows(&app);
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|(_, visible)| *visible));
    let world = app.engine.world();
    let head = world.get::<&scene::Children>(host(&app)).unwrap().0[0];
    assert_eq!(world.get::<&scene::Name>(head).unwrap().0.as_str(), "Head");
    for (row, _) in &rows {
        assert!(
            scene::find_node(&world, *row, "Label").is_some(),
            "each row is the whole item scene"
        );
    }
}

#[test]
fn each_row_and_its_children_carry_ids_of_their_own() {
    let (_dir, app) = app();
    fill(&app, &["a", "b"], "row.toml");
    let world = app.engine.world();
    let id = |node: Entity| {
        world
            .get::<&balaur_core::components::StableId>(node)
            .unwrap()
            .0
            .clone()
    };
    let rows = rows(&app);
    let labels: Vec<Entity> = rows
        .iter()
        .map(|(row, _)| scene::find_node(&world, *row, "Label").unwrap())
        .collect();
    assert_ne!(
        id(rows[0].0),
        id(rows[1].0),
        "a binding finds its own row by id"
    );
    assert_ne!(id(labels[0]), id(labels[1]));
}

#[test]
fn a_key_asked_again_keeps_its_node_and_an_order_change_moves_it() {
    let (_dir, app) = app();
    fill(&app, &["a", "b"], "row.toml");
    let first = rows(&app);
    assert_eq!(keys(fill(&app, &["b", "a"], "row.toml")), ["b", "a"]);
    let second = rows(&app);
    assert_eq!(second[0].0, first[1].0, "b kept its node and went first");
    assert_eq!(second[1].0, first[0].0);
    for (row, _) in &second {
        assert_eq!(inits(&app, *row), 1, "a kept row is not built again");
    }
}

#[test]
fn a_shorter_list_hides_the_spares_and_a_new_key_takes_one() {
    let (_dir, app) = app();
    fill(&app, &["a", "b", "c"], "row.toml");
    let built: Vec<Entity> = rows(&app).into_iter().map(|(row, _)| row).collect();
    fill(&app, &["a"], "row.toml");
    let shown: Vec<bool> = rows(&app).into_iter().map(|(_, v)| v).collect();
    assert_eq!(shown, [true, false, false], "spares are hidden, not freed");
    let world = app.engine.world();
    let names: Vec<String> = rows(&app)
        .into_iter()
        .map(|(row, _)| world.get::<&scene::Name>(row).unwrap().0.clone())
        .collect();
    assert_eq!(names, ["a", "spare0", "spare1"], "a spare gives up its key");
    drop(world);
    assert_eq!(keys(fill(&app, &["a", "z"], "row.toml")), ["a", "z"]);
    let after = rows(&app);
    assert_eq!(after.len(), 3, "no row was built for z");
    assert!(built.contains(&after[1].0));
    assert_eq!(inits(&app, after[1].0), 1);
    assert!(after[1].1, "z's row is shown again");
}

#[test]
fn an_item_of_another_scene_gets_a_node_of_its_own() {
    let (_dir, app) = app();
    fill(&app, &["a"], "row.toml");
    let first = rows(&app)[0].0;
    fill(&app, &["a"], "other.toml");
    let after = rows(&app);
    assert_eq!(after.len(), 2);
    assert_ne!(
        after[0].0, first,
        "a row of row.toml does not stand for other.toml"
    );
    assert!(!after[1].1, "the row.toml row is spare");
}

#[test]
fn a_scene_with_two_roots_or_two_items_sharing_a_key_end_the_call() {
    let (_dir, app) = app();
    fill(&app, &["a", "b"], "row.toml");
    let before = rows(&app);
    assert_eq!(fill(&app, &["a", "c"], "pair.toml"), None);
    assert_eq!(
        rows(&app),
        before,
        "a refused build leaves the host's rows as they were"
    );
    assert_eq!(fill(&app, &["a", "a"], "row.toml"), None);
    assert_eq!(fill(&app, &["a/b"], "row.toml"), None, "a key names a node");
    assert_eq!(
        keys(fill(&app, &["a"], "row.toml")),
        ["a"],
        "the host still repeats"
    );
    assert_eq!(rows(&app).len(), 2, "on the rows it had built");
}

fn field(app: &App, name: &str) -> Option<Value> {
    app.engine
        .script_host()
        .unwrap()
        .script_field(balaur::node_id_of(host(app)), name)
}

/// Ticks until the host's async call has answered, or fails after a deadline
/// far past any loaded machine's pace.
fn until_answered(app: &mut App) {
    for _ in 0..5000 {
        if field(app, "answered") == Some(Value::Bool(true)) {
            return;
        }
        app.tick(1.0 / 60.0);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    panic!("the async call never answered");
}

#[test]
fn repeat_async_answers_the_nodes_repeat_would_once_every_row_is_built() {
    let (_dir, mut app) = app();
    let keys: Vec<Value> = (0..40).map(|at| Value::Str(format!("r{at}"))).collect();
    app.engine.script_host().unwrap().call_on(
        balaur::node_id_of(host(&app)),
        "fill_async",
        &[Value::List(keys.clone()), Value::Str("row.toml".into())],
    );
    until_answered(&mut app);
    assert_eq!(field(&app, "names"), Some(Value::List(keys.clone())));
    // A sync call over the same items now builds nothing and answers the same.
    let list = (0..40).map(|at| format!("r{at}")).collect::<Vec<_>>();
    let names: Vec<&str> = list.iter().map(String::as_str).collect();
    assert_eq!(fill(&app, &names, "row.toml"), Some(Value::List(keys)));
}

#[test]
fn instantiate_text_async_builds_the_document_once_parsed() {
    let (_dir, mut app) = app();
    app.engine.script_host().unwrap().call_on(
        balaur::node_id_of(host(&app)),
        "build_async",
        &[Value::Str(NESTED_SCENE.into())],
    );
    assert!(
        scene::find_node(&app.engine.world(), host(&app), "A").is_none(),
        "built off the frame that asked"
    );
    until_answered(&mut app);
    assert_eq!(field(&app, "built"), Some(Value::Bool(true)));
    let a = scene::find_node(&app.engine.world(), host(&app), "A").expect("A built");
    assert!(scene::find_node(&app.engine.world(), a, "B").is_some());
}

#[test]
fn instantiate_file_async_reads_and_builds_the_file_off_the_frame() {
    let (_dir, mut app) = app();
    app.engine.script_host().unwrap().call_on(
        balaur::node_id_of(host(&app)),
        "build_file_async",
        &[Value::Str("nested.toml".into())],
    );
    assert!(
        scene::find_node(&app.engine.world(), host(&app), "A").is_none(),
        "built off the frame that asked"
    );
    until_answered(&mut app);
    assert_eq!(field(&app, "built"), Some(Value::Bool(true)));
    let a = scene::find_node(&app.engine.world(), host(&app), "A").expect("A built");
    assert!(scene::find_node(&app.engine.world(), a, "B").is_some());
}

#[test]
fn instantiate_file_builds_the_file_in_the_call() {
    let (_dir, app) = app();
    app.engine.script_host().unwrap().call_on(
        balaur::node_id_of(host(&app)),
        "build_file",
        &[Value::Str("nested.toml".into())],
    );
    let a = scene::find_node(&app.engine.world(), host(&app), "A").expect("A built");
    assert!(scene::find_node(&app.engine.world(), a, "B").is_some());
}

#[test]
fn to_table_answers_the_table_to_toml_writes() {
    let (_dir, app) = app();
    let host = balaur::node_id_of(host(&app));
    let call = |method: &str| {
        app.engine
            .script_host()
            .unwrap()
            .call_on(host, method, &[Value::Str("Head".into())])
    };
    let Some(Value::Map(table)) = call("table_of") else {
        panic!("a table");
    };
    let nodes = table.iter().find(|(key, _)| key == "nodes").map(|(_, v)| v);
    let Some(Value::List(nodes)) = nodes else {
        panic!("a scene table lists its nodes");
    };
    assert_eq!(nodes.len(), 1, "Head alone");
    assert_eq!(call("table_is_its_text"), Some(Value::Bool(true)));
}
