//! Scene-unique names: a node its scene file marks `unique = true`, found
//! from any node of that scene as `%Name`, and from no other scene's.

use balaur_core::scene::{self, find_node};
use balaur_core::{App, AppConfig};

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (name, body) in files {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }
    dir
}

fn load(files: &[(&str, &str)], scene: &str) -> (tempfile::TempDir, App) {
    let dir = project(files);
    let app = App::new(AppConfig::bare(dir.path().to_path_buf())).unwrap();
    let root = app.engine.root();
    balaur_core::project::instantiate_scene(&app.engine, scene, root, false).unwrap();
    (dir, app)
}

fn path_of(app: &App, from: &str, path: &str) -> Option<String> {
    let world = app.engine.world();
    let from = find_node(&world, app.engine.root(), from)?;
    find_node(&world, from, path).map(|found| scene::node_path(&world, found))
}

const SCREEN: &str = r#"
[[nodes]]
name = "Screen"

[[nodes]]
name = "Panel"
parent = "Screen"

[[nodes]]
name = "Body"
parent = "Screen/Panel"

[[nodes]]
name = "Rows"
parent = "Screen/Panel/Body"
unique = true

[[nodes]]
name = "First"
parent = "Screen/Panel/Body/Rows"

[[nodes]]
name = "Bar"
parent = "Screen"

[[nodes]]
name = "Button"
parent = "Screen/Bar"
"#;

#[test]
fn a_unique_node_is_found_from_anywhere_in_its_scene() {
    let (_dir, app) = load(&[], SCREEN);
    let rows = Some(String::from("Root/Screen/Panel/Body/Rows"));
    assert_eq!(path_of(&app, "Screen/Bar/Button", "%Rows"), rows);
    assert_eq!(
        path_of(&app, "Screen", "%Rows"),
        rows,
        "from the scene's root"
    );
    assert_eq!(path_of(&app, "Screen/Panel/Body/Rows", "%Rows"), rows);
    assert_eq!(
        path_of(&app, "Screen/Bar", "%Rows/First"),
        Some(String::from("Root/Screen/Panel/Body/Rows/First")),
        "a path goes on from a unique node"
    );
    assert_eq!(path_of(&app, "Screen/Bar", "%Button"), None, "not unique");
    assert_eq!(path_of(&app, "", "%Rows"), None, "not of the scene");
}

#[test]
fn a_unique_name_holds_across_a_rearranged_scene() {
    let rearranged = r#"
[[nodes]]
name = "Screen"

[[nodes]]
name = "Rows"
parent = "Screen"
unique = true

[[nodes]]
name = "Bar"
parent = "Screen"

[[nodes]]
name = "Button"
parent = "Screen/Bar"
"#;
    let (_dir, app) = load(&[], rearranged);
    assert_eq!(
        path_of(&app, "Screen/Bar/Button", "%Rows"),
        Some(String::from("Root/Screen/Rows"))
    );
    let (_dir, app) = load(&[], SCREEN);
    {
        let mut world = app.engine.world_mut();
        let screen = find_node(&world, app.engine.root(), "Screen").unwrap();
        let rows = find_node(&world, screen, "%Rows").unwrap();
        let bar = find_node(&world, screen, "Bar").unwrap();
        scene::reparent(&mut world, rows, bar).unwrap();
    }
    assert_eq!(
        path_of(&app, "Screen/Bar/Button", "%Rows"),
        Some(String::from("Root/Screen/Bar/Rows")),
        "moved at run time"
    );
}

#[test]
fn a_bare_percent_names_the_scene_root_only_while_the_node_is_under_it() {
    let (_dir, app) = load(&[], SCREEN);
    assert_eq!(
        path_of(&app, "Screen/Bar/Button", "%"),
        Some(String::from("Root/Screen"))
    );
    {
        let mut world = app.engine.world_mut();
        let bar = find_node(&world, app.engine.root(), "Screen/Bar").unwrap();
        scene::reparent(&mut world, bar, app.engine.root()).unwrap();
    }
    assert_eq!(path_of(&app, "Bar/Button", "%"), None);
}

#[test]
fn a_unique_node_renamed_or_freed_is_found_as_it_now_is() {
    let (_dir, app) = load(&[], SCREEN);
    {
        let world = app.engine.world();
        let rows = find_node(&world, app.engine.root(), "Screen/Panel/Body/Rows").unwrap();
        scene::rename(&world, rows, "Lines");
    }
    assert_eq!(path_of(&app, "Screen/Bar", "%Rows"), None);
    assert_eq!(
        path_of(&app, "Screen/Bar", "%Lines"),
        Some(String::from("Root/Screen/Panel/Body/Lines"))
    );
    let lines = find_node(
        &app.engine.world(),
        app.engine.root(),
        "Screen/Panel/Body/Lines",
    );
    scene::free_node(&app.engine, lines.unwrap());
    assert_eq!(path_of(&app, "Screen/Bar", "%Lines"), None);
}

const ROW: &str = r#"
[[nodes]]
name = "Row"

[[nodes]]
name = "Box"
parent = "Row"

[[nodes]]
name = "Label"
parent = "Row/Box"
unique = true
"#;

const LIST: &str = r#"
[[nodes]]
name = "List"

[[nodes]]
name = "Title"
parent = "List"
unique = true

[[nodes]]
name = "Left"
parent = "List"
instance = "scenes/row.toml"

[[nodes]]
name = "Right"
parent = "List"
instance = "scenes/row.toml"
unique = true
"#;

#[test]
fn two_parts_keep_their_unique_names_apart() {
    let (_dir, app) = load(&[("scenes/row.toml", ROW)], LIST);
    assert_eq!(
        path_of(&app, "List/Left", "%Label"),
        Some(String::from("Root/List/Left/Box/Label"))
    );
    assert_eq!(
        path_of(&app, "List/Right/Box", "%Label"),
        Some(String::from("Root/List/Right/Box/Label"))
    );
    assert_eq!(
        path_of(&app, "List/Title", "%Label"),
        None,
        "a screen's names never reach into a part's"
    );
    assert_eq!(
        path_of(&app, "List/Left/Box/Label", "%Title"),
        None,
        "nor a part's into the screen's"
    );
    assert_eq!(
        path_of(&app, "List/Title", "%Right/%Label"),
        Some(String::from("Root/List/Right/Box/Label")),
        "a placed part is the screen's, and its root reads its own"
    );
}

#[test]
fn two_unique_nodes_of_one_name_refuse_to_load() {
    let dir = project(&[]);
    let app = App::new(AppConfig::bare(dir.path().to_path_buf())).unwrap();
    let doubled = r#"
[[nodes]]
name = "Screen"

[[nodes]]
name = "Rows"
parent = "Screen"
unique = true

[[nodes]]
name = "Panel"
parent = "Screen"

[[nodes]]
name = "Rows"
parent = "Screen/Panel"
unique = true
"#;
    let root = app.engine.root();
    let refused =
        balaur_core::project::instantiate_scene(&app.engine, doubled, root, false).unwrap_err();
    assert!(
        format!("{refused:#}").contains("two nodes of the scene are unique as 'Rows'"),
        "{refused:#}"
    );
}

#[test]
fn a_scene_root_marked_unique_refuses_to_load() {
    let dir = project(&[]);
    let app = App::new(AppConfig::bare(dir.path().to_path_buf())).unwrap();
    let root = app.engine.root();
    let refused = balaur_core::project::instantiate_scene(
        &app.engine,
        "[[nodes]]\nname = \"Screen\"\nunique = true\n",
        root,
        false,
    )
    .unwrap_err();
    assert!(
        format!("{refused:#}").contains("its scene's root"),
        "{refused:#}"
    );
}

#[test]
fn a_node_made_at_run_time_belongs_to_the_file_it_was_made_from() {
    let (_dir, app) = load(&[("scenes/row.toml", ROW)], LIST);
    let title = find_node(&app.engine.world(), app.engine.root(), "List/Title").unwrap();
    balaur_core::project::instantiate_scene_file(&app.engine, "scenes/row.toml", title, false)
        .unwrap();
    assert_eq!(
        path_of(&app, "List/Title/Row", "%Label"),
        Some(String::from("Root/List/Title/Row/Box/Label"))
    );
    assert_eq!(
        path_of(&app, "List/Title/Row/Box", "%Title"),
        None,
        "made under the screen, but not of its file"
    );
    assert_eq!(
        path_of(&app, "List", "%Label"),
        None,
        "nor the screen's to name"
    );
}

#[test]
fn unique_is_written_back_with_the_scene() {
    let (_dir, app) = load(&[("scenes/row.toml", ROW)], LIST);
    let list = find_node(&app.engine.world(), app.engine.root(), "List").unwrap();
    let written = balaur_core::scene_toml::to_toml(&app.engine, list, None).unwrap();
    let nodes = written["nodes"].as_array().unwrap();
    let unique: Vec<&str> = nodes
        .iter()
        .filter(|node| node.get("unique").and_then(toml::Value::as_bool) == Some(true))
        .filter_map(|node| node.get("name").and_then(toml::Value::as_str))
        .collect();
    assert_eq!(unique, ["Title", "Right"], "a part's own are its file's");
    let text = toml::to_string(&written).unwrap();
    let (_dir, again) = load(&[("scenes/row.toml", ROW)], &text);
    assert_eq!(
        path_of(&again, "List/Title", "%Right"),
        Some(String::from("Root/List/Right"))
    );
}

// Two nodes share `n_box`, which the file's parse repairs, and the parse is
// kept: a second copy builds from the same document.
const DUPLICATED: &str = r#"
[[nodes]]
id = "n_card"
name = "Card"

[[nodes]]
id = "n_box"
name = "Box"
parent = "n_card"

[[nodes]]
id = "n_box"
name = "Label"
parent = "n_box"
unique = true
"#;

const TABLE: &str = r#"
[[nodes]]
name = "Table"

[[nodes]]
name = "Left"
parent = "Table"

[[nodes]]
name = "Right"
parent = "Table"
"#;

#[test]
fn a_file_instantiated_twice_builds_two_copies_apart() {
    balaur_core::logbuf::capture_for_test();
    let (_dir, app) = load(&[("scenes/card.toml", DUPLICATED)], TABLE);
    for side in ["Table/Left", "Table/Right"] {
        let under = find_node(&app.engine.world(), app.engine.root(), side).unwrap();
        balaur_core::project::instantiate_scene_file(&app.engine, "scenes/card.toml", under, false)
            .unwrap();
    }
    for side in ["Left", "Right"] {
        assert_eq!(
            path_of(&app, &format!("Table/{side}/Card/Box"), "%Label"),
            Some(format!("Root/Table/{side}/Card/Box/Label")),
            "the {side} copy built whole"
        );
    }

    let world = app.engine.world();
    let root = app.engine.root();
    let ids_under = |side: &str| -> Vec<String> {
        let card = find_node(&world, root, &format!("Table/{side}/Card")).unwrap();
        let mut ids: Vec<String> = scene::collect_subtree(&world, card)
            .into_iter()
            .map(|node| balaur_core::ids::of(&world, node).unwrap())
            .collect();
        ids.sort();
        ids
    };
    let (left, right) = (ids_under("Left"), ids_under("Right"));
    assert_eq!(
        left,
        ["n_box", "n_card", "n_label"],
        "the first keeps the file's"
    );
    assert!(
        right.iter().all(|id| !left.contains(id)),
        "the second copy's ids {right:?} are its own"
    );
    for id in &right {
        let found = balaur_core::ids::find(&world, root, id).unwrap();
        assert!(scene::node_path(&world, found).starts_with("Root/Table/Right/"));
    }

    let repairs = balaur_core::logbuf::heard()
        .into_iter()
        .filter(|entry| entry.level == "warn" && entry.message.contains("share an id"))
        .count();
    assert_eq!(
        repairs, 1,
        "the repair is the parse's, once for both copies"
    );
}
