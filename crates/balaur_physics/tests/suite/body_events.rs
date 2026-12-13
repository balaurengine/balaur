//! What a body hears beyond its own collider: a collision on any collider
//! under it, its own sleep, and a soft body's collisions and torn edges.

use balaur::standard_app;
use balaur_core::variables::Variables;

use crate::LOG;

/// Counters a script bumps, read back after the run: a script's own assert
/// logs nothing a Rust test sees.
const COUNTERS: &str = r#"[variables]
ticks = { type = "int", value = 0 }
hit = { type = "int", value = 0 }
slept = { type = "int", value = 0 }
moved = { type = "int", value = 0 }
touching = { type = "int", value = 0 }
edges = { type = "int", value = 0 }
tears = { type = "int", value = 0 }
fields = { type = "int", value = 0 }
whole = { type = "int", value = 0 }
"#;

const BUMP: &str = "fn bump(name: str, by: int) {
    scene::set_variable(name, scene::variable(name).as_int() + by);
}
";

fn run(scene: &str, script: &str, ticks: usize) -> balaur::App {
    let _guard = LOG
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("scripts")).unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"fixture\"\nmain_scene = \"main.toml\"\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("main.toml"), format!("{COUNTERS}\n{scene}")).unwrap();
    std::fs::write(
        dir.path().join("scripts/scenario.bs"),
        format!("{BUMP}\n{script}"),
    )
    .unwrap();
    let mut app = standard_app(crate::dev_config(dir.path())).unwrap();
    app.load_project().unwrap();
    for _ in 0..ticks {
        app.tick(1.0 / 60.0);
    }
    app
}

fn counter(app: &balaur::App, name: &str) -> i64 {
    let variables = app.engine.resource::<Variables>();
    let held = variables.borrow();
    held.get(name).map_or(-1.0, balaur_core::variables::as_num) as i64
}

#[test]
fn a_body_hears_its_child_collider_land_and_itself_fall_asleep() {
    let app = run(
        r#"[[nodes]]
id = "n_world"
name = "World"

[[nodes]]
id = "n_ground"
name = "Ground"
parent = "n_world"
body3d = { kind = "static" }

[nodes.collider3d]
shape = { kind = "box", size = [20.0, 1.0, 20.0] }

[[nodes]]
id = "n_crate"
name = "Crate"
parent = "n_world"
script = { source = "scripts/scenario.bs" }
body3d = { kind = "dynamic", time_to_sleep = 0.1 }

[nodes.transform]
position = [0.0, 2.0, 0.0]

[[nodes]]
id = "n_shape"
name = "Shape"
parent = "n_crate"

[nodes.collider3d]
shape = { kind = "box", size = [1.0, 1.0, 1.0] }
"#,
        r#"pub class Scenario { node: Node }
impl Scenario {
    pub fn on_collision_enter(collision: any) { bump("hit", 1); }
    pub fn on_sleeping_changed(asleep: bool) { if asleep { bump("slept", 1); } }
    pub fn fixed_update(dt: float) { bump("ticks", 1); }
}
"#,
        240,
    );
    assert!(counter(&app, "ticks") > 0, "the crate's script never ran");
    assert!(
        counter(&app, "hit") >= 1,
        "the crate never heard its collider land"
    );
    assert!(
        counter(&app, "slept") >= 1,
        "the crate never said it fell asleep"
    );
}

#[test]
fn a_2d_body_hears_the_same_and_lists_its_contacts() {
    let app = run(
        r#"[[nodes]]
id = "n_world"
name = "World"

[[nodes]]
id = "n_ground"
name = "Ground"
parent = "n_world"
body2d = { kind = "static" }

[nodes.collider2d]
shape = { kind = "rectangle", size = [20.0, 1.0] }

[[nodes]]
id = "n_crate"
name = "Crate"
parent = "n_world"
script = { source = "scripts/scenario.bs" }
body2d = { kind = "dynamic", time_to_sleep = 0.1 }

[nodes.transform]
position = [0.0, 2.0, 0.0]

[[nodes]]
id = "n_shape"
name = "Shape"
parent = "n_crate"

[nodes.collider2d]
shape = { kind = "rectangle", size = [1.0, 1.0] }
"#,
        r#"pub class Scenario { node: Node }
impl Scenario {
    pub fn on_collision_enter(collision: any) { bump("hit", 1); }
    pub fn on_sleeping_changed(asleep: bool) { if asleep { bump("slept", 1); } }
    pub fn fixed_update(dt: float) {
        bump("ticks", 1);
        if self.node.body2d.is_moving() {
            scene::set_variable("moved", 1);
        }
        let touching = self.node.get_node("Shape").collider2d.contacts().len();
        if touching > scene::variable("touching").as_int() {
            scene::set_variable("touching", touching);
        }
    }
}
"#,
        240,
    );
    assert!(counter(&app, "ticks") > 0, "the crate's script never ran");
    assert!(
        counter(&app, "hit") >= 1,
        "the crate never heard its collider land"
    );
    assert!(
        counter(&app, "slept") >= 1,
        "the crate never said it fell asleep"
    );
    assert_eq!(counter(&app, "moved"), 1, "is_moving never saw it fall");
    assert!(
        counter(&app, "touching") >= 1,
        "contacts never listed the ground"
    );
}

#[test]
fn a_soft_body_reports_its_own_collisions_and_the_edges_it_tore() {
    let app = run(
        r#"[[nodes]]
id = "n_world"
name = "World"

[[nodes]]
id = "n_ground"
name = "Ground"
parent = "n_world"
body3d = { kind = "static" }

[nodes.transform]
position = [0.0, -4.0, 0.0]

[nodes.collider3d]
shape = { kind = "box", size = [20.0, 1.0, 20.0] }

[[nodes]]
id = "n_rope"
name = "Rope"
parent = "n_world"
script = { source = "scripts/scenario.bs" }
"#,
        r#"pub class Scenario { node: Node }
impl Scenario {
    pub fn init() {
        // One end pinned and edges that break at a tenth of their rest length,
        // so the heavy free end tears it and falls onto the ground.
        scene::set_components([scene::ComponentWrite { node: self.node, component: "soft_rope3d", values: { "a": [0.0, 0.0, 0.0], "b": [0.0, -2.0, 0.0], "particle_count": 12 } }]);
        scene::set_components([scene::ComponentWrite { node: self.node, component: "softbody3d", values: {
            "kind": physics3d::SOFT_ROPE,
            "pinned_particles": [0],
            "mass": 400.0,
            "soft_material": { "tear_strain": 0.05, "tear_force": 2.0, "edge_hz": 4.0 },
        } }]);
    }
    pub fn on_torn(tear: any) { bump("edges", tear["edges"].len()); }
    pub fn on_collision_enter(collision: any) { bump("hit", 1); }
    pub fn fixed_update(dt: float) { bump("ticks", 1); }
}
"#,
        180,
    );
    assert!(counter(&app, "ticks") > 0, "the rope's script never ran");
    assert!(counter(&app, "edges") >= 1, "a tear named no torn edge");
    assert!(
        counter(&app, "hit") >= 1,
        "the rope never heard itself land"
    );
}

// A tear during a step tells the node what `tear()` would answer: the
// whole record, not a count.
#[test]
fn a_tear_in_a_step_hears_the_record_a_scripted_tear_answers() {
    let app = run(
        r#"[[nodes]]
id = "n_rope"
name = "Rope"
script = { source = "scripts/scenario.bs" }
"#,
        r#"pub class Scenario { node: Node }
impl Scenario {
    pub fn init() {
        scene::set_components([scene::ComponentWrite { node: self.node, component: "soft_rope3d", values: { "a": [0.0, 0.0, 0.0], "b": [0.0, -2.0, 0.0], "particle_count": 12 } }]);
        scene::set_components([scene::ComponentWrite { node: self.node, component: "softbody3d", values: {
            "kind": physics3d::SOFT_ROPE,
            "pinned_particles": [0],
            "mass": 400.0,
            "soft_material": { "tear_strain": 0.05, "tear_force": 2.0, "edge_hz": 4.0 },
        } }]);
    }
    pub fn on_torn(tear: any) {
        bump("tears", 1);
        for key in ["pieces", "edges", "cells", "removed_edges", "split_particles", "inserted_particles", "piece_particles", "clusters", "moved_joints"] {
            if tear.has(key) { bump("fields", 1); }
        }
        if tear["piece_particles"].len() == tear["pieces"].as_int() { bump("whole", 1); }
        bump("edges", tear["edges"].len());
    }
}
"#,
        45,
    );
    let tears = counter(&app, "tears");
    assert!(tears >= 1, "the rope never tore");
    assert_eq!(
        counter(&app, "fields"),
        9 * tears,
        "a tear record lacks a field"
    );
    assert_eq!(
        counter(&app, "whole"),
        tears,
        "piece_particles is not one list a piece"
    );
    assert!(counter(&app, "edges") >= 1, "no tear named a torn edge");
}
