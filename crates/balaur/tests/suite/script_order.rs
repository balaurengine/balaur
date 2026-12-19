//! The order a pass calls scripts in: a node's children before it and
//! siblings as the tree has them, however each script came to be attached.

#![cfg(any(feature = "bs", feature = "bs-jit"))]

use super::bs::{booted, field, ticked};
use balaur::App;
use balaur_core::hecs::Entity;
use balaur_core::scene;

const CLOCK: &str = "pub class Clock { node: Node, count: int }
impl Clock {
    pub fn next() -> int {
        self.count += 1;
        self.count
    }
}
";

/// Set up, and again each pass, a mark takes the next number off the clock,
/// the scene's first leaf, which is there before any mark.
const MARK: &str = "pub class Mark { node: Node, born: int, at: int }
impl Mark {
    pub fn init() {
        self.born = self.node.get_node(\"/Stage/Clock\").call(\"next\").as_int();
    }
    pub fn update(dt: float) {
        self.at = self.node.get_node(\"/Stage/Clock\").call(\"next\").as_int();
    }
}
";

/// A mark outside the tree, where no path leads to the clock: it holds it.
const LOOSE: &str = "pub class Loose { node: Node, pub clock: Node, at: int }
impl Loose {
    pub fn update(dt: float) {
        self.at = self.clock.call(\"next\").as_int();
    }
}
";

const SCENE: &str = "[[nodes]]
id = \"stage\"
name = \"Stage\"

[[nodes]]
id = \"clock\"
name = \"Clock\"
parent = \"stage\"
script = { source = \"scripts/clock.bs\" }

[[nodes]]
id = \"a\"
name = \"A\"
parent = \"stage\"
script = { source = \"scripts/mark.bs\" }

[[nodes]]
id = \"b\"
name = \"B\"
parent = \"a\"
script = { source = \"scripts/mark.bs\" }

[[nodes]]
id = \"c\"
name = \"C\"
parent = \"stage\"
script = { source = \"scripts/mark.bs\" }
";

fn stage() -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("scripts")).unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"fixture\"\nmain_scene = \"main.toml\"\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("main.toml"), SCENE).unwrap();
    std::fs::write(dir.path().join("scripts/clock.bs"), CLOCK).unwrap();
    std::fs::write(dir.path().join("scripts/mark.bs"), MARK).unwrap();
    std::fs::write(dir.path().join("scripts/loose.bs"), LOOSE).unwrap();
    let app = booted(dir.path());
    (dir, app)
}

fn node(app: &App, path: &str) -> Entity {
    scene::find_node(&app.engine.world(), app.engine.root(), path).unwrap()
}

/// A mark on a new last child of `Stage/A`, attached after the scene loaded.
fn late(app: &mut App) {
    let a = node(app, "Stage/A");
    let late = scene::spawn_node(&mut app.engine.world_mut(), "D", a);
    let host = app.engine.script_host().unwrap();
    host.attach(balaur_core::node_id_of(late), "scripts/mark.bs")
        .unwrap();
}

/// The marks at `paths` by name, in the order of the number each took as
/// `turn`.
fn turns(app: &App, paths: &[&'static str], turn: &str) -> Vec<&'static str> {
    let mut marks: Vec<(i64, &str)> = paths
        .iter()
        .map(|path| match field(app, path, turn) {
            Some(balaur_script::Value::Int(at)) => (at, path.rsplit('/').next().unwrap()),
            other => panic!("{path} has no turn: {other:?}"),
        })
        .collect();
    marks.sort_unstable();
    marks.into_iter().map(|(_, name)| name).collect()
}

/// The marks at `paths` by name, in the order one more pass calls them.
fn called(app: &mut App, paths: &[&'static str]) -> Vec<&'static str> {
    ticked(app, 1);
    turns(app, paths, "at")
}

#[test]
fn a_pass_calls_a_nodes_children_before_it_and_siblings_in_order() {
    let (_dir, mut app) = stage();
    let marks = ["Stage/A", "Stage/A/B", "Stage/C"];
    assert_eq!(called(&mut app, &marks), ["B", "A", "C"]);
}

#[test]
fn a_pass_calls_a_loaded_scenes_scripts_in_the_order_they_were_set_up() {
    let (_dir, mut app) = stage();
    let marks = ["Stage/A", "Stage/A/B", "Stage/C"];
    assert_eq!(turns(&app, &marks, "born"), called(&mut app, &marks));
}

#[test]
fn a_script_attached_late_is_called_where_its_node_stands() {
    let (_dir, mut app) = stage();
    late(&mut app);
    let marks = ["Stage/A", "Stage/A/B", "Stage/C", "Stage/A/D"];
    assert_eq!(called(&mut app, &marks), ["B", "D", "A", "C"]);
}

#[test]
fn a_node_moved_is_called_from_its_new_place() {
    let (_dir, mut app) = stage();
    let (stage, b, c) = (
        node(&app, "Stage"),
        node(&app, "Stage/A/B"),
        node(&app, "Stage/C"),
    );
    let marks = ["Stage/A", "Stage/A/B", "Stage/C"];
    assert_eq!(called(&mut app, &marks), ["B", "A", "C"]);

    scene::move_child_to(&app.engine.world(), stage, c, 0);
    assert_eq!(
        called(&mut app, &marks),
        ["C", "B", "A"],
        "moved among its siblings"
    );

    scene::reparent(&mut app.engine.world_mut(), b, c).unwrap();
    assert_eq!(
        called(&mut app, &["Stage/A", "Stage/C/B", "Stage/C"]),
        ["B", "C", "A"],
        "given another parent"
    );
}

#[test]
fn a_script_freed_leaves_the_rest_in_their_order() {
    let (_dir, mut app) = stage();
    late(&mut app);
    scene::free_node(&app.engine, node(&app, "Stage/A/B"));
    let marks = ["Stage/A", "Stage/C", "Stage/A/D"];
    assert_eq!(called(&mut app, &marks), ["D", "A", "C"]);
}

/// A plugin's node: an id and no parent, so it is in no tree.
fn loose(app: &App, id: &str) -> Entity {
    let made = app.engine.spawn((
        scene::Name(id.to_string()),
        balaur_core::components::StableId(id.to_string()),
    ));
    let host = app.engine.script_host().unwrap();
    let clock = balaur_core::node_id_of(node(app, "Stage/Clock"));
    host.attach_with_props(
        balaur_core::node_id_of(made),
        "scripts/loose.bs",
        &[("clock".into(), balaur_script::Value::Node(clock.0))],
    )
    .unwrap();
    made
}

#[test]
fn scripts_outside_the_tree_run_after_it_by_id_however_they_were_attached() {
    let orders = [["x", "y", "z"], ["z", "x", "y"]].map(|attached| {
        let (_dir, mut app) = stage();
        let mut made = attached.map(|id| (id, loose(&app, id)));
        ticked(&mut app, 1);
        let host = app.engine.script_host().unwrap();
        let at = |node: Entity| match host.script_field(balaur_core::node_id_of(node), "at") {
            Some(balaur_script::Value::Int(at)) => at,
            other => panic!("no turn: {other:?}"),
        };
        made.sort_by_key(|(_, node)| at(*node));
        let (first, last) = (at(made[0].1), at(node(&app, "Stage/C")));
        assert!(first > last, "after the tree: {first} and {last}");
        made.map(|(id, _)| id)
    });
    assert_eq!(orders, [["x", "y", "z"]; 2]);
}
