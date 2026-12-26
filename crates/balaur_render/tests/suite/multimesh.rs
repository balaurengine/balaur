//! `multimesh3d` and `multimesh2d` over the `multimesh` asset, headless:
//! where each instance lands, what the node keeps of the asset, and the
//! handle a script drives it through.

use balaur::{AppConfig, standard_app};
use balaur_core::hecs::Entity;
use balaur_core::scene::{self, GlobalTransform, Transform};
use balaur_core::{App, components};
use balaur_render::{MultiMesh, MultiMeshAsset, RenderPlugin};
use glamx::{Quat, Vec3};

use crate::LOG;

fn app() -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(balaur_core::AppConfig::bare(dir.path().to_path_buf())).unwrap();
    balaur_plugin::load(&mut app, &mut RenderPlugin).unwrap();
    (dir, app)
}

fn node(app: &App, name: &str, parent: Entity) -> Entity {
    scene::spawn_node(&mut app.engine.world_mut(), name, parent)
}

fn add(app: &App, entity: Entity, key: &str, params: &str) {
    let params: toml::Value = toml::from_str(params).unwrap();
    components::add(&app.engine, entity, key, Some(&params)).unwrap();
}

/// Scenario box drawn at each of `instances`, inline.
fn boxes(instances: &str) -> String {
    format!(
        "source = {{ type = \"multimesh\", mesh = {{ type = \"mesh\", kind = \"box\" }}, instances = [{instances}] }}"
    )
}

/// Where each drawn instance of `entity` sits in the world.
fn placed(app: &App, entity: Entity) -> Vec<Vec3> {
    let world = app.engine.world();
    let multimesh = world.get::<&MultiMesh>(entity).expect("a multimesh node");
    let global = world.get::<&GlobalTransform>(entity).expect("a posed node");
    multimesh
        .placed(&global)
        .iter()
        .map(|placed| placed.at.w_axis.truncate())
        .collect()
}

/// The first node anywhere in the tree called `name`.
fn named(app: &App, name: &str) -> Entity {
    let world = app.engine.world();
    let mut query = world.query::<(Entity, &scene::Name)>();
    query
        .iter()
        .find(|(_, n)| n.0 == name)
        .map_or_else(|| panic!("no node called {name}"), |(entity, _)| entity)
}

fn near(a: Vec3, b: Vec3) -> bool {
    (a - b).length() < 1e-4
}

fn same(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6)
}

#[test]
fn an_instance_lands_where_its_transform_puts_it() {
    let (_dir, mut app) = app();
    let owner = node(&app, "Row", app.engine.root());
    add(
        &app,
        owner,
        "multimesh3d",
        &boxes("{ position = [0.0, 0.0, 0.0] }, { position = [2.0, 1.0, 0.0] }"),
    );
    app.tick(1.0 / 60.0);
    let at = placed(&app, owner);
    assert_eq!(at.len(), 2);
    assert!(near(at[0], Vec3::ZERO), "{at:?}");
    assert!(near(at[1], Vec3::new(2.0, 1.0, 0.0)), "{at:?}");
}

// An instance's transform is in its node's space, so turning and moving the
// node carries every instance with it.
#[test]
fn turning_the_node_turns_its_instances() {
    let (_dir, mut app) = app();
    let owner = node(&app, "Row", app.engine.root());
    add(
        &app,
        owner,
        "multimesh3d",
        &boxes("{ position = [2.0, 0.0, 0.0] }"),
    );
    if let Ok(mut transform) = app.engine.world_mut().get::<&mut Transform>(owner) {
        transform.position = Vec3::new(0.0, 0.0, 5.0);
        transform.rotation = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
    }
    balaur_core::transform::written(&app.engine, owner);
    app.tick(1.0 / 60.0);
    let at = placed(&app, owner);
    assert!(near(at[0], Vec3::new(0.0, 0.0, 3.0)), "{at:?}");
}

#[test]
fn an_instances_colour_and_custom_data_reach_the_draw() {
    let (_dir, mut app) = app();
    let owner = node(&app, "Row", app.engine.root());
    add(
        &app,
        owner,
        "multimesh3d",
        &boxes("{ color = \"#ff000080\", custom = [1.0, 2.0, 3.0, 4.0] }"),
    );
    app.tick(1.0 / 60.0);
    let world = app.engine.world();
    let multimesh = world.get::<&MultiMesh>(owner).unwrap();
    let global = world.get::<&GlobalTransform>(owner).unwrap();
    let drawn = multimesh.placed(&global);
    assert!(same(drawn[0].color, [1.0, 0.0, 0.0, 128.0 / 255.0]));
    assert!(same(drawn[0].custom, [1.0, 2.0, 3.0, 4.0]));
}

#[test]
fn an_empty_list_draws_nothing() {
    let (_dir, mut app) = app();
    let owner = node(&app, "Row", app.engine.root());
    add(&app, owner, "multimesh3d", &boxes(""));
    app.tick(1.0 / 60.0);
    assert!(placed(&app, owner).is_empty());
    balaur_render::stats::measure(&app.engine);
    let stats = app.engine.resource::<balaur_render::stats::Stats>();
    assert!(
        stats.borrow().by_node.is_empty(),
        "an empty multimesh costs nothing"
    );
}

// Scenario child is not an instance: it draws once, where it is.
#[test]
fn a_child_draws_once() {
    let (_dir, mut app) = app();
    let owner = node(&app, "Row", app.engine.root());
    add(
        &app,
        owner,
        "multimesh3d",
        &boxes(
            "{ position = [0.0, 0.0, 0.0] }, { position = [1.0, 0.0, 0.0] }, { position = [2.0, 0.0, 0.0] }",
        ),
    );
    let child = node(&app, "Label", owner);
    add(
        &app,
        child,
        "shape3d",
        "shape = { kind = \"box\", size = [1.0, 1.0, 1.0] }",
    );
    app.tick(1.0 / 60.0);
    balaur_render::stats::measure(&app.engine);
    let stats = app.engine.resource::<balaur_render::stats::Stats>();
    let stats = stats.borrow();
    let copies = |name: &str| {
        stats
            .by_node
            .iter()
            .find(|(path, _)| path.ends_with(name))
            .map(|(_, cost)| cost.copies)
    };
    assert_eq!(copies("Row"), Some(3));
    assert_eq!(copies("Label"), Some(1));
}

#[test]
fn visible_instance_count_cuts_the_draw() {
    let (_dir, mut app) = app();
    let owner = node(&app, "Row", app.engine.root());
    add(
        &app,
        owner,
        "multimesh3d",
        "source = { type = \"multimesh\", mesh = { type = \"mesh\", kind = \"box\" }, visible_instance_count = 1, instances = [{}, { position = [1.0, 0.0, 0.0] }] }",
    );
    app.tick(1.0 / 60.0);
    assert_eq!(placed(&app, owner).len(), 1);
    let world = app.engine.world();
    assert_eq!(world.get::<&MultiMesh>(owner).unwrap().instances.len(), 2);
}

// Two nodes naming one asset read one parsed definition, and each keeps a
// copy of its instances: a change to one node's leaves the other's alone.
#[test]
fn two_nodes_share_one_asset_and_part_ways_once_one_is_changed() {
    let (dir, mut app) = app();
    std::fs::create_dir_all(dir.path().join("multimeshes")).unwrap();
    std::fs::write(
        dir.path().join("multimeshes/posts.toml"),
        "type = \"multimesh\"\nmesh = { type = \"mesh\", kind = \"box\" }\ninstances = [{ position = [1.0, 0.0, 0.0] }]\n",
    )
    .unwrap();
    let a = node(&app, "Scenario", app.engine.root());
    let b = node(&app, "B", app.engine.root());
    add(
        &app,
        a,
        "multimesh3d",
        "source = \"multimeshes/posts.toml\"",
    );
    add(
        &app,
        b,
        "multimesh3d",
        "source = \"multimeshes/posts.toml\"",
    );
    let first =
        balaur_core::assets::load_typed::<MultiMeshAsset>(&app.engine, "multimeshes/posts.toml")
            .unwrap();
    let second =
        balaur_core::assets::load_typed::<MultiMeshAsset>(&app.engine, "multimeshes/posts.toml")
            .unwrap();
    assert!(std::rc::Rc::ptr_eq(&first, &second), "one parse, shared");
    app.engine
        .world_mut()
        .get::<&mut MultiMesh>(a)
        .unwrap()
        .instances[0]
        .position = Vec3::new(9.0, 0.0, 0.0);
    app.tick(1.0 / 60.0);
    assert!(near(placed(&app, a)[0], Vec3::new(9.0, 0.0, 0.0)));
    assert!(near(placed(&app, b)[0], Vec3::new(1.0, 0.0, 0.0)));
    assert!(near(first.instances[0].position, Vec3::new(1.0, 0.0, 0.0)));
}

// A saved asset reaches the node holding a copy of it: the component's own
// values did not move, only the file under them.
#[test]
fn a_saved_asset_copies_its_instances_again() {
    let (dir, mut app) = app();
    std::fs::create_dir_all(dir.path().join("multimeshes")).unwrap();
    let definition = |instances: &str| -> toml::Value {
        toml::from_str(&format!(
            "type = \"multimesh\"\nmesh = {{ type = \"mesh\", kind = \"box\" }}\ninstances = [{instances}]"
        ))
        .unwrap()
    };
    let reference = "multimeshes/posts.toml";
    balaur_core::assets::save(
        &app.engine,
        reference,
        &definition("{ position = [1.0, 0.0, 0.0] }"),
    )
    .unwrap();
    let row = node(&app, "Row", app.engine.root());
    add(
        &app,
        row,
        "multimesh3d",
        "source = \"multimeshes/posts.toml\"",
    );
    app.tick(1.0 / 60.0);
    assert_eq!(placed(&app, row).len(), 1);
    balaur_core::assets::save(
        &app.engine,
        reference,
        &definition("{ position = [1.0, 0.0, 0.0] }, { position = [2.0, 0.0, 0.0] }"),
    )
    .unwrap();
    app.tick(1.0 / 60.0);
    let drawn = placed(&app, row);
    assert_eq!(drawn.len(), 2, "the saved file's two instances");
    assert!(near(drawn[1], Vec3::new(2.0, 0.0, 0.0)));
}

// Scenario patch of another key keeps what was done to the node's instances; a new
// source copies the new asset's.
#[test]
fn a_patch_that_keeps_the_source_keeps_the_nodes_instances() {
    let (_dir, mut app) = app();
    let owner = node(&app, "Row", app.engine.root());
    add(
        &app,
        owner,
        "multimesh3d",
        &boxes("{ position = [1.0, 0.0, 0.0] }"),
    );
    app.engine
        .world_mut()
        .get::<&mut MultiMesh>(owner)
        .unwrap()
        .instances[0]
        .position = Vec3::new(4.0, 0.0, 0.0);
    let patch: toml::Value = toml::from_str("cast_shadow = false").unwrap();
    components::patch(&app.engine, owner, "multimesh3d", &patch).unwrap();
    app.tick(1.0 / 60.0);
    assert!(near(placed(&app, owner)[0], Vec3::new(4.0, 0.0, 0.0)));
    let patch: toml::Value = toml::from_str(&boxes("{ position = [7.0, 0.0, 0.0] }")).unwrap();
    components::patch(&app.engine, owner, "multimesh3d", &patch).unwrap();
    app.tick(1.0 / 60.0);
    assert!(near(placed(&app, owner)[0], Vec3::new(7.0, 0.0, 0.0)));
}

// What a scene saves: the component, not a `mesh` or a `polygon` beside it.
#[test]
fn a_multimesh_reads_back_as_itself_and_nothing_else() {
    let (_dir, mut app) = app();
    let deep = node(&app, "Deep", app.engine.root());
    let flat = node(&app, "Flat", app.engine.root());
    add(&app, deep, "multimesh3d", &boxes("{}"));
    add(
        &app,
        flat,
        "multimesh2d",
        "source = { type = \"multimesh\", mesh = { type = \"mesh\", positions = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]], indices = [[0, 1, 2]] }, instances = [{}] }\ncolor = \"#00ff00\"",
    );
    app.tick(1.0 / 60.0);
    let eng = &app.engine;
    let got = components::get(eng, deep, "multimesh3d").expect("the 3D component");
    assert!(got["source"].as_str().unwrap().starts_with("#!"));
    assert_eq!(got["cast_shadow"].as_bool(), Some(true));
    assert!(components::get(eng, deep, "mesh").is_none());
    assert!(components::get(eng, deep, "multimesh2d").is_none());
    let got = components::get(eng, flat, "multimesh2d").expect("the 2D component");
    assert_eq!(got["color"][1].as_float(), Some(1.0));
    assert!(components::get(eng, flat, "polygon").is_none());
    assert!(components::get(eng, flat, "multimesh3d").is_none());
}

#[test]
fn a_2d_instance_turns_about_z_and_lands_in_the_plane() {
    let (_dir, mut app) = app();
    let owner = node(&app, "Flat", app.engine.root());
    add(
        &app,
        owner,
        "multimesh2d",
        "source = { type = \"multimesh\", mesh = { type = \"mesh\", positions = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]], indices = [[0, 1, 2]] }, instances = [{ position = [3.0, 1.0], rotation_euler = [0.0, 0.0, 1.5707964] }] }",
    );
    app.tick(1.0 / 60.0);
    let world = app.engine.world();
    let multimesh = world.get::<&MultiMesh>(owner).unwrap();
    let global = world.get::<&GlobalTransform>(owner).unwrap();
    let at = multimesh.placed(&global)[0].at;
    assert!(near(at.w_axis.truncate(), Vec3::new(3.0, 1.0, 0.0)));
    assert!(
        near(at.x_axis.truncate(), Vec3::Y),
        "x turned onto y: {:?}",
        at.x_axis
    );
}

#[test]
fn a_skewed_node_leans_its_2d_copies_and_not_its_3d_ones() {
    let (_dir, mut app) = app();
    let corner = std::f32::consts::SQRT_2;
    let above = boxes("{ position = [0.0, 2.0, 0.0] }");
    for (component, lands) in [
        ("multimesh2d", Vec3::new(-corner, corner, 0.0)),
        ("multimesh3d", Vec3::new(0.0, 2.0, 0.0)),
    ] {
        let owner = node(&app, component, app.engine.root());
        add(&app, owner, component, &above);
        if let Ok(mut transform) = app.engine.world().get::<&mut Transform>(owner) {
            transform.skew = std::f32::consts::FRAC_PI_4;
        }
        balaur_core::transform::written(&app.engine, owner);
        app.tick(1.0 / 60.0);
        let at = placed(&app, owner);
        assert!(near(at[0], lands), "{component}: {at:?}");
    }
}

#[test]
fn a_missing_asset_draws_nothing_rather_than_failing_the_node() {
    let (dir, mut app) = app();
    std::fs::create_dir_all(dir.path().join("multimeshes")).unwrap();
    std::fs::write(
        dir.path().join("multimeshes/posts.toml"),
        "type = \"multimesh\"\nmesh = { type = \"mesh\", kind = \"box\" }\ninstances = [{ position = [1.0, 0.0, 0.0] }]\n",
    )
    .unwrap();
    let owner = node(&app, "Row", app.engine.root());
    let found = node(&app, "Found", app.engine.root());
    add(
        &app,
        owner,
        "multimesh3d",
        "source = \"multimeshes/nowhere.toml\"",
    );
    add(
        &app,
        found,
        "multimesh3d",
        "source = \"multimeshes/posts.toml\"",
    );
    app.tick(1.0 / 60.0);
    assert!(placed(&app, owner).is_empty());
    assert!(
        components::get(&app.engine, owner, "multimesh3d").is_some(),
        "the node keeps its component"
    );
    let beside = placed(&app, found);
    assert!(
        beside.len() == 1 && near(beside[0], Vec3::X),
        "an asset that is there draws: {beside:?}"
    );
}

/// Scenario project whose main scene holds one `multimesh` asset and the two nodes
/// that draw it; the first carries `script`.
fn run_shared(script: &str, frames: usize) -> (App, Vec<String>, Vec<String>) {
    run_shared_as("multimesh3d", script, frames)
}

/// `run_shared` with the two nodes drawing through `component`.
fn run_shared_as(component: &str, script: &str, frames: usize) -> (App, Vec<String>, Vec<String>) {
    let _guard = LOG
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("scripts")).unwrap();
    std::fs::create_dir_all(root.join("multimeshes")).unwrap();
    std::fs::write(
        root.join("project.toml"),
        "[application]\nname = \"m\"\nmain_scene = \"main.toml\"\n",
    )
    .unwrap();
    std::fs::write(
        root.join("main.toml"),
        r##"[[assets]]
id = "posts"
type = "multimesh"
mesh = { type = "mesh", kind = "box" }
instances = [{ position = [0.0, 0.0, 0.0] }, { position = [1.0, 0.0, 0.0] }]

[[nodes]]
id = "w"
name = "World"

[[nodes]]
id = "a"
name = "Scenario"
parent = "w"
script = { source = "scripts/scenario.bs" }

[nodes.COMPONENT]
source = "#posts"

[[nodes]]
id = "b"
name = "B"
parent = "w"

[nodes.COMPONENT]
source = "#posts"
"##
        .replace("COMPONENT", component),
    )
    .unwrap();
    std::fs::write(root.join("scripts/scenario.bs"), script).unwrap();
    balaur_core::logbuf::capture_for_test();
    balaur_core::logbuf::clear();
    let mut config = AppConfig::dev(root.to_string_lossy().as_ref());
    config.watch = false;
    let mut app = standard_app(config).unwrap();
    app.load_project().unwrap();
    for _ in 0..frames {
        app.tick(1.0 / 60.0);
    }
    let lines = balaur_core::logbuf::heard();
    let errors = lines
        .iter()
        .filter(|e| e.level.eq_ignore_ascii_case("error"))
        .map(|e| e.message.clone())
        .collect();
    let all = lines.into_iter().map(|e| e.message).collect();
    drop(dir);
    (app, errors, all)
}

// The instance a script moves every frame reads back where it was put, and
// the other node drawing the same asset keeps its own.
#[test]
fn a_script_moves_an_instance_every_frame_and_reads_it_back() {
    let (app, errors, lines) = run_shared(
        r#"pub class Scenario { node: Node }
impl Scenario {
    pub fn update(dt: float) {
        let moved = self.node.multimesh3d.instance_transform(1);
        moved.origin.x += 1.0;
        let x = moved.origin.x;
        self.node.multimesh3d.set_instance_transform(1, moved);
        self.node.multimesh3d.set_instance_color(0, color(1.0, 0.0, 0.0, 1.0));
        log::info("moved {x} of {self.node.multimesh3d.instance_count()}");
    }
}
"#,
        3,
    );
    assert!(errors.is_empty(), "{errors:#?}");
    assert!(
        lines.iter().any(|l| l.contains("moved 4.0 of 2")),
        "expected three moves from 1, got {lines:#?}"
    );
    let a = named(&app, "Scenario");
    let b = named(&app, "B");
    let world = app.engine.world();
    let moved = world.get::<&MultiMesh>(a).unwrap();
    let kept = world.get::<&MultiMesh>(b).unwrap();
    assert!(near(moved.instances[1].position, Vec3::new(4.0, 0.0, 0.0)));
    assert!(same(moved.instances[0].color, [1.0, 0.0, 0.0, 1.0]));
    assert!(near(kept.instances[1].position, Vec3::new(1.0, 0.0, 0.0)));
    assert!(same(kept.instances[0].color, [1.0; 4]));
}

#[test]
fn the_count_grows_with_plain_instances_and_keeps_those_below_it() {
    let (app, errors, lines) = run_shared(
        r#"pub class Scenario { node: Node }
impl Scenario {
    pub fn init() {
        self.node.multimesh3d.set_instance_count(4);
        let grown = self.node.multimesh3d.instances();
        self.node.multimesh3d.set_instance_count(1);
        self.node.multimesh3d.set_visible_instance_count(0);
        let x = grown[1].position.unwrap().x;
        let scale = grown[3].scale.unwrap().y;
        let now = self.node.multimesh3d.instance_count();
        let showing = self.node.multimesh3d.visible_instance_count();
        log::info("grown {grown.len()} {x} {scale} now {now} showing {showing}");
    }
}
"#,
        1,
    );
    assert!(errors.is_empty(), "{errors:#?}");
    assert!(
        lines
            .iter()
            .any(|l| l.contains("grown 4 1.0 1.0 now 1 showing 0")),
        "{lines:#?}"
    );
    let a = named(&app, "Scenario");
    assert!(
        app.engine
            .world()
            .get::<&MultiMesh>(a)
            .unwrap()
            .drawn()
            .is_empty()
    );
}

#[test]
fn an_index_past_the_end_is_an_error_that_names_the_count() {
    let (_app, errors, _) = run_shared(
        r"pub class Scenario { node: Node }
impl Scenario {
    pub fn init() { self.node.multimesh3d.set_instance_color(5, color(1.0, 1.0, 1.0, 1.0)); }
}
",
        1,
    );
    assert!(
        errors
            .iter()
            .any(|e| e.contains("instance 5") && e.contains("holds 2")),
        "{errors:#?}"
    );
}

// `instances()` hands back the asset's own shape, so a list read off one
// node sets another's whole.
#[test]
fn instances_read_off_one_node_set_another_whole() {
    let (app, errors, _) = run_shared(
        r#"pub class Scenario { node: Node }
impl Scenario {
    pub fn init() {
        let mine = self.node.multimesh3d.instances();
        mine[0].position = vec3(0.0, 5.0, 0.0);
        mine[1].custom = color(1.0, 2.0, 3.0, 4.0);
        self.node.get_node("../B").multimesh3d.set_instances(mine);
    }
}
"#,
        1,
    );
    assert!(errors.is_empty(), "{errors:#?}");
    let b = named(&app, "B");
    let world = app.engine.world();
    let multimesh = world.get::<&MultiMesh>(b).unwrap();
    assert!(near(
        multimesh.instances[0].position,
        Vec3::new(0.0, 5.0, 0.0)
    ));
    assert!(same(multimesh.instances[1].custom, [1.0, 2.0, 3.0, 4.0]));
}

// Scenario shear a script hands an instance is kept as its basis.
#[test]
fn a_script_keeps_a_shear() {
    let (app, errors, _) = run_shared(
        r"pub class Scenario { node: Node }
impl Scenario {
    pub fn init() {
        let sheared = Transform3d {
            x: vec3(1.0, 0.0, 0.0),
            y: vec3(0.5, 1.0, 0.0),
            z: vec3(0.0, 0.0, 1.0),
            origin: vec3(2.0, 0.0, 0.0),
        };
        self.node.multimesh3d.set_instance_transform(0, sheared);
    }
}
",
        1,
    );
    assert!(errors.is_empty(), "{errors:#?}");
    let a = named(&app, "Scenario");
    let basis = app.engine.world().get::<&MultiMesh>(a).unwrap().instances[0].basis;
    assert!(
        basis.is_some_and(|b| (b.y_axis.x - 0.5).abs() < 1e-5),
        "{basis:?}"
    );
}

#[test]
fn a_transform_read_off_one_instance_sets_another() {
    let (app, errors, _) = run_shared(
        r"pub class Scenario { node: Node }
impl Scenario {
    pub fn init() {
        let second = self.node.multimesh3d.instance_transform(1);
        self.node.multimesh3d.set_instance_transform(0, second);
    }
}
",
        1,
    );
    assert!(errors.is_empty(), "{errors:#?}");
    let a = named(&app, "Scenario");
    let world = app.engine.world();
    let multimesh = world.get::<&MultiMesh>(a).unwrap();
    assert!(near(
        multimesh.instances[0].position,
        Vec3::new(1.0, 0.0, 0.0)
    ));
}

#[test]
fn a_2d_instance_reads_and_takes_a_transform_2d() {
    let (app, errors, lines) = run_shared_as(
        "multimesh2d",
        r#"pub class Scenario { node: Node }
impl Scenario {
    pub fn init() {
        let second = self.node.multimesh2d.instance_transform(1);
        log::info("x at {second.origin.x}");
        let turned = Transform2d {
            x: vec2(0.0, 1.0),
            y: vec2(-1.0, 0.0),
            origin: vec2(3.0, 4.0),
        };
        self.node.multimesh2d.set_instance_transform(0, turned);
    }
}
"#,
        1,
    );
    assert!(errors.is_empty(), "{errors:#?}");
    assert!(lines.iter().any(|l| l.contains("x at 1.0")), "{lines:#?}");
    let a = named(&app, "Scenario");
    let world = app.engine.world();
    let local = world.get::<&MultiMesh>(a).unwrap().instances[0].local();
    assert!(near(local.w_axis.truncate(), Vec3::new(3.0, 4.0, 0.0)));
    assert!(
        near(local.x_axis.truncate(), Vec3::Y),
        "x turned onto y: {:?}",
        local.x_axis
    );
}

#[test]
#[should_panic(expected = "expected Transform3d, got [float]")]
fn a_list_is_no_transform() {
    run_shared(
        r"pub class Scenario { node: Node }
impl Scenario {
    pub fn init() {
        let short: [float] = [1.0, 0.0, 0.0];
        self.node.multimesh3d.set_instance_transform(0, short);
    }
}
",
        1,
    );
}

#[test]
fn an_instance_answers_the_texture_rectangle_its_row_names() {
    let (_app, errors, lines) = run_shared_as(
        "multimesh2d",
        r#"pub class Scenario { node: Node }
impl Scenario {
    pub fn init() {
        self.node.multimesh2d.set_instances([
            render::MultimeshInstance { position: vec3(0.0, 0.0, 0.0) },
            render::MultimeshInstance { position: vec3(1.0, 0.0, 0.0), region_origin: vec2(8.0, 16.0), region_size: vec2(32.0, 24.0) },
        ]);
        let region = self.node.multimesh2d.instance_region(1).unwrap();
        let whole = self.node.multimesh2d.instance_region(0) == nil;
        log::info("region {region.origin.y} {region.size.y} {whole}");
    }
}
"#,
        1,
    );
    assert!(errors.is_empty(), "{errors:#?}");
    assert!(
        lines.iter().any(|l| l.contains("region 16.0 24.0 true")),
        "{lines:#?}"
    );
}

/// What each multimesh handle writes one instance's colour and custom data
/// with reads back as written, and reaches that node's instance alone.
fn colour_and_custom_data_read_back_through(component: &str) {
    let script = r#"pub class Scenario { node: Node }
impl Scenario {
    pub fn init() {
        self.node.HANDLE.set_instance_color(1, color(0.25, 0.5, 0.75, 1.0));
        self.node.HANDLE.set_instance_custom_data(1, color(1.0, 2.0, 3.0, 4.0));
        let tint = self.node.HANDLE.instance_color(1);
        let data = self.node.HANDLE.instance_custom_data(1);
        let plain = self.node.HANDLE.instance_color(0);
        log::info("tint {tint.g} data {data.a} plain {plain.r}");
    }
}
"#
    .replace("HANDLE", component);
    let (app, errors, lines) = run_shared_as(component, &script, 1);
    assert!(errors.is_empty(), "{component}: {errors:#?}");
    assert!(
        lines.iter().any(|l| l == "tint 0.5 data 4.0 plain 1.0"),
        "{component} did not read back what it wrote: {lines:#?}"
    );
    let a = named(&app, "Scenario");
    let world = app.engine.world();
    let multimesh = world.get::<&MultiMesh>(a).unwrap();
    assert!(same(multimesh.instances[1].custom, [1.0, 2.0, 3.0, 4.0]));
}

#[test]
fn an_instances_colour_and_custom_data_read_back_in_3d() {
    colour_and_custom_data_read_back_through("multimesh3d");
}

#[test]
fn an_instances_colour_and_custom_data_read_back_in_2d() {
    colour_and_custom_data_read_back_through("multimesh2d");
}

#[test]
fn a_2d_multimesh_grows_and_cuts_its_draw_as_a_3d_one_does() {
    let (app, errors, lines) = run_shared_as(
        "multimesh2d",
        r#"pub class Scenario { node: Node }
impl Scenario {
    pub fn init() {
        self.node.multimesh2d.set_instance_count(3);
        let grown = self.node.multimesh2d.instance_count();
        self.node.multimesh2d.set_visible_instance_count(1);
        let showing = self.node.multimesh2d.visible_instance_count();
        self.node.multimesh2d.set_instance_color(2, color(0.0, 1.0, 0.0, 1.0));
        log::info("grown {grown} showing {showing}");
    }
}
"#,
        1,
    );
    assert!(errors.is_empty(), "{errors:#?}");
    assert!(lines.iter().any(|l| l == "grown 3 showing 1"), "{lines:#?}");
    let a = named(&app, "Scenario");
    let world = app.engine.world();
    let multimesh = world.get::<&MultiMesh>(a).unwrap();
    assert_eq!(multimesh.drawn().len(), 1, "one of three is drawn");
    assert!(same(multimesh.instances[2].color, [0.0, 1.0, 0.0, 1.0]));
}
