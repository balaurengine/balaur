//! Scene node identity: `parent` refers to an id, so renaming is safe, or
//! to a path of names, which a hand-written scene would rather write.

use balaur_core::{App, AppConfig};

const WITH_IDS: &str = r#"
[[nodes]]
id = "n_root"
name = "World"

[[nodes]]
id = "n_child"
name = "Player"
parent = "n_root"
"#;

/// The same tree after someone renames the parent in the editor.
const RENAMED: &str = r#"
[[nodes]]
id = "n_root"
name = "Level"

[[nodes]]
id = "n_child"
name = "Player"
parent = "n_root"
"#;

/// Hand-edited scenes are missing ids; they are generated, not rejected.
const NO_ID: &str = r#"
[[nodes]]
name = "Scene"

[[nodes]]
name = "World"
parent = "Scene"

[[nodes]]
name = "Player"
parent = "Scene"
"#;

/// Two nodes may share a display name; the second id is regenerated.
const DUP_NAMES: &str = r#"
[[nodes]]
name = "Scene"

[[nodes]]
name = "Pupil"
parent = "Scene"

[[nodes]]
name = "Pupil"
parent = "Scene"
"#;

/// Parents must be declared before the children that name them.
const FORWARD_REF: &str = r#"
[[nodes]]
id = "n_child"
name = "Player"
parent = "n_root"

[[nodes]]
id = "n_root"
name = "World"
"#;

/// A hand-written scene names its parents by path instead of minting ids.
const BY_PATH: &str = r#"
[[nodes]]
name = "World"

[[nodes]]
name = "Ground"
parent = "World"

[[nodes]]
name = "Pebble"
parent = "World/Ground"
"#;

/// `parent` is an id first: this one names the id of the node *above* the
/// sibling whose name it matches.
const ID_BEATS_NAME: &str = r#"
[[nodes]]
id = "Ground"
name = "World"

[[nodes]]
name = "Ground"
parent = "World"

[[nodes]]
name = "Pebble"
parent = "Ground"
"#;

/// A prefab reaching out of its own scene through a parent path.
const ESCAPING_PATH: &str = r#"
[[nodes]]
name = "World"

[[nodes]]
name = "Stray"
parent = "../Elsewhere"
"#;

const DUPLICATE: &str = r#"
[[nodes]]
id = "n_scene"
name = "Scene"

[[nodes]]
id = "same"
name = "A"
parent = "n_scene"

[[nodes]]
id = "same"
name = "B"
parent = "n_scene"
"#;

/// Two nodes with no parent: a document with no single node to address.
const TWO_ROOTS: &str = r#"
[[nodes]]
id = "n_first"
name = "World"

[[nodes]]
id = "n_second"
name = "Sky"
"#;

/// Every node's absolute path, sorted — the shape of the tree that loaded.
fn paths(source: &str) -> anyhow::Result<Vec<String>> {
    let dir = tempfile::tempdir()?;
    let app = App::new(AppConfig::bare(dir.path().to_path_buf()))?;
    let root = app.engine.root();
    balaur_core::project::instantiate_scene(&app.engine, source, root, false)?;
    let world = app.engine.world();
    let mut out: Vec<String> = balaur_core::scene::collect_subtree(&world, root)
        .into_iter()
        .map(|entity| balaur_core::scene::node_path(&world, entity))
        .filter(|path| path != "Root")
        .collect();
    out.sort();
    Ok(out)
}

fn load(source: &str) -> anyhow::Result<usize> {
    let dir = tempfile::tempdir()?;
    let app = App::new(AppConfig::bare(dir.path().to_path_buf()))?;
    let root = app.engine.root();
    balaur_core::project::instantiate_scene(&app.engine, source, root, false)?;
    let n = app.engine.world().len() as usize;
    Ok(n)
}

#[test]
fn renaming_a_parent_does_not_break_its_children() {
    let before = load(WITH_IDS).expect("scene with ids should load");
    let after = load(RENAMED).expect("renaming the parent must not break the link");
    assert_eq!(before, after, "the tree changed shape on a rename");
}

#[test]
fn missing_ids_are_generated_not_rejected() {
    let a = load(NO_ID).expect("a scene without ids should still load");
    let b = load(NO_ID).expect("and load again");
    assert_eq!(a, b, "generated ids must be deterministic across loads");
}

#[test]
fn nodes_sharing_a_name_get_distinct_ids() {
    load(DUP_NAMES).expect("two nodes may share a display name");
}

#[test]
fn a_forward_parent_reference_is_rejected() {
    let err = load(FORWARD_REF).expect_err("parents must come first");
    assert!(
        err.to_string().contains("no earlier node declares"),
        "unhelpful message: {err}"
    );
}

#[test]
fn a_duplicated_id_is_regenerated() {
    // The first node keeps the id it declared; the second is given a fresh one
    // rather than silently overwriting the first.
    load(DUPLICATE).expect("a duplicated id is repaired, not fatal");
}

#[test]
fn a_parent_path_of_names_builds_the_same_tree_as_ids() {
    assert_eq!(
        paths(BY_PATH).expect("a parent path should resolve"),
        [
            "Root/World",
            "Root/World/Ground",
            "Root/World/Ground/Pebble"
        ]
    );
}

#[test]
fn a_parent_id_wins_over_a_sibling_name_that_matches_it() {
    // Pebble's `parent = "Ground"` is World's id, not the sibling of that
    // name, so Pebble lands beside Ground rather than under it.
    assert_eq!(
        paths(ID_BEATS_NAME).expect("an id parent should resolve"),
        ["Root/World", "Root/World/Ground", "Root/World/Pebble"]
    );
}

#[test]
fn a_second_root_is_rejected() {
    let err = load(TWO_ROOTS).expect_err("a scene has one root");
    assert!(
        err.to_string().contains("'Sky' is a second"),
        "unhelpful message: {err}"
    );
}

#[test]
fn a_parent_path_may_not_leave_its_scene() {
    let err = load(ESCAPING_PATH).expect_err("'..' must not reparent out of a scene");
    assert!(
        err.to_string().contains("may not leave its scene"),
        "unhelpful message: {err}"
    );
}

/// Where the index and the walk each put `id`, which must agree.
fn both(app: &App, id: &str) -> Option<hecs::Entity> {
    let indexed = balaur_core::ids::node_of(&app.engine, id);
    let walked = balaur_core::ids::find(&app.engine.world(), app.engine.root(), id);
    assert_eq!(indexed, walked, "the index and the walk disagree on `{id}`");
    indexed
}

#[test]
fn a_duplicate_id_resolves_to_the_node_the_walk_finds() {
    use balaur_core::scene;
    let dir = tempfile::tempdir().expect("a temp dir");
    let app = App::new(AppConfig::bare(dir.path().to_path_buf())).expect("an app");
    let root = app.engine.root();
    let (first, second, third) = {
        let mut world = app.engine.world_mut();
        let first = scene::spawn_node_with_id(&mut world, "First", root, "twin".into());
        let holder = scene::spawn_node_with_id(&mut world, "Holder", root, "holder".into());
        let second = scene::spawn_node_with_id(&mut world, "Second", holder, "twin".into());
        let third = scene::spawn_node_with_id(&mut world, "Third", root, "twin".into());
        (first, second, third)
    };
    // The walk reaches the root's last child first.
    assert_eq!(both(&app, "twin"), Some(third));
    assert!(both(&app, "holder").is_some());
    assert_eq!(both(&app, "nobody"), None);

    scene::rename(&app.engine.world(), third, "Renamed");
    assert_eq!(both(&app, "twin"), Some(third), "a rename moved the pick");

    let last = scene::child_count(&app.engine.world(), root);
    scene::move_child_to(&app.engine.world(), root, first, last);
    assert_eq!(both(&app, "twin"), Some(first), "a reorder left the pick");

    scene::free_node(&app.engine, first);
    assert_eq!(
        both(&app, "twin"),
        Some(third),
        "the freed holder is picked"
    );

    scene::free_node(&app.engine, third);
    assert_eq!(both(&app, "twin"), Some(second));

    app.engine
        .reparent(second, root)
        .expect("a node moves under the root");
    assert_eq!(both(&app, "twin"), Some(second));

    scene::free_node(&app.engine, second);
    assert_eq!(both(&app, "twin"), None, "every holder is freed");
}

#[test]
fn a_node_despawned_behind_the_tree_s_back_is_not_resolved() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let app = App::new(AppConfig::bare(dir.path().to_path_buf())).expect("an app");
    let root = app.engine.root();
    let node = balaur_core::scene::spawn_node_with_id(
        &mut app.engine.world_mut(),
        "Lone",
        root,
        "lone".into(),
    );
    assert_eq!(both(&app, "lone"), Some(node));
    app.engine.despawn(node).expect("the node was alive");
    assert_eq!(both(&app, "lone"), None);
}
