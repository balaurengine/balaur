//! `softbody3d` and `softbody2d`: what each layout builds, what the material
//! rows change, and that the solver's positions reach the node.

use balaur::standard_app;

use crate::{LOG, boot};

/// A project holding a closed tetrahedron mesh, a soft cuboid in 3D and a
/// soft grid in 2D, each with a script attached.
pub(crate) fn run(script: &str) -> Vec<String> {
    run_for(script, 4)
}

/// The same over `ticks` steps, for a body that has to be given time to fall,
/// settle or come apart.
fn run_for(script: &str, ticks: u32) -> Vec<String> {
    let _guard = LOG
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (_dir, _app) = boot(script, ticks);
    balaur_core::logbuf::heard()
        .into_iter()
        .filter(|e| e.level.eq_ignore_ascii_case("error"))
        .map(|e| e.message)
        .collect()
}

/// The project above, loaded and ticked, for a test that reads the world.
pub(crate) fn boot(script: &str, ticks: u32) -> (tempfile::TempDir, balaur_core::App) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("scripts")).unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"fixture\"\nmain_scene = \"main.toml\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("main.toml"),
        r#"[[assets]]
id = "wedge"
type = "mesh"
positions = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
indices = [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]]

[[assets]]
id = "square"
type = "mesh"
positions = [[-0.5, -0.5, 0.0], [0.5, -0.5, 0.0], [0.5, 0.5, 0.0], [-0.5, 0.5, 0.0]]
indices = [[0, 1, 2], [0, 2, 3]]

[[assets]]
id = "hub"
type = "mesh"
positions = [[-0.5, -0.5, 0.0], [0.5, -0.5, 0.0], [0.5, 0.5, 0.0], [-0.5, 0.5, 0.0], [0.0, 0.0, 0.0]]
indices = [[0, 1, 4], [1, 2, 4], [2, 3, 4], [3, 0, 4]]

[[nodes]]
id = "n_blob"
name = "Blob"
script = { source = "scripts/scenario.bs" }

[nodes."soft_grid3d"]
cells = [2.0, 2.0, 2.0]

[nodes.softbody3d]
kind = "box"

[[nodes]]
id = "n_blob2d"
name = "Blob2d"
parent = "n_blob"

[nodes."soft_grid2d"]
cells = [2.0, 2.0]

[nodes.softbody2d]
kind = "grid"
"#,
    )
    .unwrap();
    std::fs::write(dir.path().join("scripts/scenario.bs"), script).unwrap();

    balaur_core::logbuf::capture_for_test();
    balaur_core::logbuf::clear();
    let mut app = standard_app(crate::dev_config(dir.path())).unwrap();
    app.load_project().unwrap();
    for _ in 0..ticks {
        app.tick(1.0 / 60.0);
    }
    (dir, app)
}

/// How many soft bodies the 3D world holds.
fn bodies(app: &balaur_core::App) -> usize {
    let state = app.engine.resource::<balaur_physics::PhysicsState3d>();

    state.borrow().soft_bodies.len()
}

#[test]
fn a_cuboid_soft_body_has_the_particles_its_cell_counts_ask_for() {
    run_checked(
        r#"pub class Scenario { node: Node }
impl Scenario {
    pub fn init() {
        // Three particles an axis for two cells an axis.
        if self.node.softbody3d.particle_count() != 27 { log::error("the cuboid was not 3x3x3 particles"); }
        log::error("checked");
    }
}
"#,
        4,
        boot::CHECKED,
    );
}

#[test]
fn every_3d_layout_builds() {
    run_checked(
        r##"pub class Scenario { node: Node }
impl Scenario {
    pub fn init() {
        let n = self.node;
        scene::set_components([scene::ComponentWrite { node: n, component: "soft_sphere3d", values: { "radius": 0.5, "subdivisions": 1 } }]); scene::set_components([scene::ComponentWrite { node: n, component: "softbody3d", values: { "kind": physics3d::SOFT_SPHERE } }]);
        if n.softbody3d.particle_count() <= 0 { log::error("the sphere has no particles"); }
        scene::set_components([scene::ComponentWrite { node: n, component: "soft_grid3d", values: { "cells": [3.0, 3.0, 1.0], "size": [1.0, 0.0, 1.0] } }]); scene::set_components([scene::ComponentWrite { node: n, component: "softbody3d", values: { "kind": physics3d::SOFT_CLOTH } }]);
        if n.softbody3d.particle_count() != 16 { log::error("a 3x3 cloth is 4x4 particles"); }
        scene::set_components([scene::ComponentWrite { node: n, component: "soft_cloth_tube3d", values: { "radius": 0.3, "cells": [6.0, 4.0, 1.0] } }]); scene::set_components([scene::ComponentWrite { node: n, component: "softbody3d", values: { "kind": physics3d::SOFT_CLOTH_TUBE } }]);
        if n.softbody3d.particle_count() <= 0 { log::error("the tube has no particles"); }
        scene::set_components([scene::ComponentWrite { node: n, component: "soft_rope3d", values: { "particle_count": 8 } }]); scene::set_components([scene::ComponentWrite { node: n, component: "softbody3d", values: { "kind": physics3d::SOFT_ROPE } }]);
        if n.softbody3d.particle_count() != 8 { log::error("the rope has the wrong particle count"); }
        scene::set_components([scene::ComponentWrite { node: n, component: "softbody3d", values: { "kind": physics3d::SOFT_TRIANGLE_MESH, "mesh": "#wedge" } }]);
        if n.softbody3d.particle_count() != 4 { log::error("the wedge has four corners"); }
        log::error("checked");
    }
}
"##,
        4,
        boot::CHECKED,
    );
}

// The approximate tetrahedrization: a closed mesh is covered with cells, and
// what comes out is a body with more particles than the mesh had corners.
#[test]
fn a_volumetric_body_fills_a_closed_mesh_with_cells() {
    run_checked(
        r##"pub class Scenario { node: Node }
impl Scenario {
    pub fn init() {
        let n = self.node;
        scene::set_components([scene::ComponentWrite { node: n, component: "soft_volumetric3d", values: { "cell_size": 0.2 } }]); scene::set_components([scene::ComponentWrite { node: n, component: "softbody3d", values: { "kind": physics3d::SOFT_VOLUMETRIC, "mesh": "#wedge" } }]);
        if n.softbody3d.particle_count() <= 4 { log::error("the tetrahedrization added no particles"); }
        if n.softbody3d.volume() <= 0.0 { log::error("the filled body encloses nothing"); }
        log::error("checked");
    }
}
"##,
        4,
        boot::CHECKED,
    );
}

// The cell size is the knob that matters: a smaller one is a finer body.
#[test]
fn a_smaller_cell_size_makes_a_finer_volumetric_body() {
    run_checked(
        r##"pub class Scenario { node: Node }
impl Scenario {
    pub fn init() {
        let n = self.node;
        scene::set_components([scene::ComponentWrite { node: n, component: "soft_volumetric3d", values: { "cell_size": 0.4 } }]); scene::set_components([scene::ComponentWrite { node: n, component: "softbody3d", values: { "kind": physics3d::SOFT_VOLUMETRIC, "mesh": "#wedge" } }]);
        let coarse = n.softbody3d.particle_count();
        scene::set_components([scene::ComponentWrite { node: n, component: "soft_volumetric3d", values: { "cell_size": 0.15 } }]); scene::set_components([scene::ComponentWrite { node: n, component: "softbody3d", values: { "kind": physics3d::SOFT_VOLUMETRIC, "mesh": "#wedge" } }]);
        if n.softbody3d.particle_count() <= coarse { log::error("halving the cell size added no particles"); }
        log::error("checked");
    }
}
"##,
        4,
        boot::CHECKED,
    );
}

// A generator that would run the machine out of memory is an error, not a
// hang: the numbers come from a text field.
#[test]
fn a_layout_past_the_particle_cap_is_refused() {
    let errors = run(r#"pub class Scenario { node: Node }
impl Scenario {
    pub fn init() {
        scene::set_components([scene::ComponentWrite { node: self.node, component: "soft_grid3d", values: { "cells": [400.0, 400.0, 400.0] } }]); scene::set_components([scene::ComponentWrite { node: self.node, component: "softbody3d", values: { "kind": physics3d::SOFT_BOX } }]);
    }
}
"#);
    assert!(
        errors.iter().any(|e| e.contains("particles")),
        "the cap did not report the particle count: {errors:#?}"
    );
}

#[test]
fn a_cell_count_no_integer_holds_is_refused_rather_than_built() {
    let errors = run(r#"pub class Scenario { node: Node }
impl Scenario {
    pub fn init() {
        scene::set_components([scene::ComponentWrite { node: self.node, component: "soft_grid3d", values: { "cells": [1.0e30, 1.0e30, 1.0] } }]); scene::set_components([scene::ComponentWrite { node: self.node, component: "softbody3d", values: { "kind": physics3d::SOFT_CLOTH } }]);
    }
}
"#);
    assert!(
        errors.iter().any(|e| e.contains("particles")),
        "the cap did not report the particle count: {errors:#?}"
    );
}

// The point of a soft body: the solver owns the positions, and the node is
// drawn from them rather than from what was authored.
#[test]
fn a_falling_soft_body_moves_its_particles() {
    run_checked(
        r#"pub class Scenario { node: Node, first: Vec3, ticks: int }
impl Scenario {
    pub fn init() {
        self.first = self.node.softbody3d.particle(0).position;
    }

    pub fn fixed_update(dt: float) {
        self.ticks += 1;
        if self.ticks == 3 {
            let now = self.node.softbody3d.particle(0).position;
            if now.y >= self.first.y { log::error("gravity did not move the body's particles"); }
            log::error("checked");
        }
    }
}
"#,
        4,
        boot::CHECKED,
    );
}

// A pinned particle is the hook a cloth hangs from, so it must not fall with
// the rest of the body.
#[test]
fn a_pinned_particle_stays_where_it_was_put() {
    run_checked(
        r#"pub class Scenario { node: Node, first: Vec3, ticks: int }
impl Scenario {
    pub fn init() {
        scene::set_components([scene::ComponentWrite { node: self.node, component: "soft_rope3d", values: { "particle_count": 8 } }]); scene::set_components([scene::ComponentWrite { node: self.node, component: "softbody3d", values: { "kind": physics3d::SOFT_ROPE, "pinned_particles": [0] } }]);
        self.first = self.node.softbody3d.particle(0).position;
    }

    pub fn fixed_update(dt: float) {
        self.ticks += 1;
        if self.ticks == 3 {
            let held = self.node.softbody3d.particle(0).position;
            if math::abs(held.y - self.first.y) >= 0.001 { log::error("the pinned particle fell"); }
            if self.node.softbody3d.particle(7).position.y >= self.first.y { log::error("the free end did not fall"); }
            log::error("checked");
        }
    }
}
"#,
        4,
        boot::CHECKED,
    );
}

#[test]
fn the_2d_world_has_the_same_shape_of_api() {
    run_checked(
        r##"pub class Scenario { node: Node }
impl Scenario {
    pub fn init() {
        let blob = self.node.get_node("Blob2d");
        if blob.softbody2d.particle_count() != 9 { log::error("the grid was not 3x3 particles"); }
        if blob.softbody2d.rest_area() <= 0.0 { log::error("the grid encloses nothing"); }
        scene::set_components([scene::ComponentWrite { node: blob, component: "soft_circle2d", values: { "radius": 0.5, "particle_count": 12 } }]); scene::set_components([scene::ComponentWrite { node: blob, component: "softbody2d", values: { "kind": physics2d::SOFT_CIRCLE } }]);
        if blob.softbody2d.particle_count() <= 0 { log::error("the disk has no particles"); }
        scene::set_components([scene::ComponentWrite { node: blob, component: "soft_rope2d", values: { "particle_count": 6 } }]); scene::set_components([scene::ComponentWrite { node: blob, component: "softbody2d", values: { "kind": physics2d::SOFT_ROPE } }]);
        if blob.softbody2d.particle_count() != 6 { log::error("the 2D rope has the wrong count"); }
        scene::set_components([scene::ComponentWrite { node: blob, component: "softbody2d", values: { "kind": physics2d::SOFT_TRIANGLE_MESH, "mesh": "#square" } }]);
        if blob.softbody2d.particle_count() != 4 { log::error("the square has four corners"); }
        log::error("checked");
    }
}
"##,
        4,
        boot::CHECKED,
    );
}

// The 2D half of the approximate meshing: an outline is triangulated rather
// than tetrahedrized, and the same `cell_size` knob decides how finely.
#[test]
fn a_2d_volumetric_body_fills_an_outline_with_triangles() {
    run_checked(
        r##"pub class Scenario { node: Node }
impl Scenario {
    pub fn init() {
        let blob = self.node.get_node("Blob2d");
        scene::set_components([scene::ComponentWrite { node: blob, component: "soft_volumetric2d", values: { "cell_size": 0.2 } }]); scene::set_components([scene::ComponentWrite { node: blob, component: "softbody2d", values: { "kind": physics2d::SOFT_VOLUMETRIC, "mesh": "#square" } }]);
        if blob.softbody2d.particle_count() <= 4 { log::error("the triangulation added no particles"); }
        if blob.softbody2d.area() <= 0.0 { log::error("the filled body encloses nothing"); }
        log::error("checked");
    }
}
"##,
        4,
        boot::CHECKED,
    );
}

// A tear threshold is a mechanical property like any other, and what it
// does is change the body's topology mid-step: a rope stretched past its
// strain comes apart, and the node's `on_torn` hears about it.
#[test]
fn a_rope_past_its_tear_strain_comes_apart() {
    run_checked(
        r#"pub class Scenario { node: Node, torn: int, ticks: int, before: int }
impl Scenario {
    pub fn init() {
        // One end pinned, a heavy free end, and edges that break at a tenth of
        // their rest length: the rope cannot hold itself up.
        scene::set_components([scene::ComponentWrite { node: self.node, component: "soft_rope3d", values: { "a": [0.0, 0.0, 0.0], "b": [0.0, -2.0, 0.0], "particle_count": 12 } }]);
        scene::set_components([scene::ComponentWrite { node: self.node, component: "softbody3d", values: {
            "kind": physics3d::SOFT_ROPE,
            "pinned_particles": [0],
            "mass": 400.0,
            "soft_material": { "tear_strain": 0.05, "tear_force": 2.0, "edge_hz": 4.0 },
        } }]);
        self.before = self.node.softbody3d.particle_count();
    }

    pub fn on_torn(tear: any) {
        if tear.has("pieces") { self.torn += 1; }
    }

    pub fn fixed_update(dt: float) {
        self.ticks += 1;
        if self.ticks == 40 {
            if self.before != 12 { log::error("the rope was not built with twelve particles"); }
            if self.torn <= 0 { log::error("the rope never tore, after 40 steps under its own weight"); }
            log::error("checked");
        }
    }
}
"#,
        41,
        boot::CHECKED,
    );
}

// Rapier winds a sheet spanned along +x then +z with its front underneath (`du x dv` is -y), which
// draws it unlit and back-face culled.
#[test]
fn a_cloth_faces_up() {
    let _guard = LOG
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut app = balaur_core::App::new(balaur_core::AppConfig::bare(".")).unwrap();
    balaur_plugin::load(&mut app, &mut balaur_physics::PhysicsPlugin).unwrap();
    let root = app.engine.root();
    let node = balaur_core::scene::spawn_node(&mut app.engine.world_mut(), "Sheet", root);
    let grid = toml::from_str("cells = [3.0, 3.0, 1.0]\nsize = [2.0, 0.0, 2.0]").unwrap();
    balaur_core::components::add(&app.engine, node, "soft_grid3d", Some(&grid)).unwrap();
    balaur_core::components::add(
        &app.engine,
        node,
        "softbody3d",
        Some(&toml::from_str("kind = \"cloth\"").unwrap()),
    )
    .unwrap();

    let solved = app.engine.world();
    let solved = solved
        .get::<&balaur_geometry::mesh::SolvedMesh>(node)
        .expect("a soft body hands its geometry to whatever draws it");
    assert!(!solved.indices.is_empty(), "the sheet has no triangles");
    let up = solved
        .indices
        .iter()
        .map(|[a, b, c]| {
            let at = |i: &u32| glamx::Vec3::from_array(solved.positions[*i as usize]);
            (at(b) - at(a)).cross(at(c) - at(a)).y
        })
        .filter(|y| *y > 0.0)
        .count();
    assert_eq!(
        up,
        solved.indices.len(),
        "{} of {} triangles face down",
        solved.indices.len() - up,
        solved.indices.len()
    );
}

// Play-in-editor replaces the world on stop. A stale handle names whatever lands in its slot next,
// and removing the stale node takes the live body with it.
#[test]
fn clearing_the_world_forgets_the_soft_bodies_it_held() {
    let _guard = LOG
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut app = balaur_core::App::new(balaur_core::AppConfig::bare(".")).unwrap();
    balaur_plugin::load(&mut app, &mut balaur_physics::PhysicsPlugin).unwrap();
    let root = app.engine.root();
    let cells = toml::from_str("cells = [2.0, 2.0, 2.0]").unwrap();
    let cuboid = toml::from_str("kind = \"box\"").unwrap();
    let spawn = |app: &balaur_core::App, name: &str| {
        let node = balaur_core::scene::spawn_node(&mut app.engine.world_mut(), name, root);
        balaur_core::components::add(&app.engine, node, "soft_grid3d", Some(&cells)).unwrap();
        balaur_core::components::add(&app.engine, node, "softbody3d", Some(&cuboid)).unwrap();
        node
    };

    let first = spawn(&app, "First");
    balaur_physics::clear(&app.engine);
    assert_eq!(bodies(&app), 0, "the clear left a soft body behind");

    // The rebuild the editor does next: its bodies take the slots the cleared
    // ones had, so a handle left over from before would name one of them.
    let second = spawn(&app, "Second");
    assert_eq!(bodies(&app), 1, "the rebuilt node has no soft body");
    balaur_core::scene::free_node(&app.engine, first);
    app.tick(1.0 / 60.0);

    assert_eq!(
        bodies(&app),
        1,
        "pruning the cleared node took the live one too"
    );
    let state = app.engine.resource::<balaur_physics::PhysicsState3d>();
    let state = state.borrow();
    let handle = state.soft_bodies[&second];
    assert!(
        state.world.soft_bodies.get(handle).is_some(),
        "the surviving node's handle names nothing in the world"
    );
}

// A body whose node is freed leaves nothing behind: the handles here index
// rapier's arena, and a stale one is a panic a script call away.
#[test]
fn freeing_a_node_frees_its_soft_body() {
    let _guard = LOG
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut app = balaur_core::App::new(balaur_core::AppConfig::bare(".")).unwrap();
    balaur_plugin::load(&mut app, &mut balaur_physics::PhysicsPlugin).unwrap();
    let root = app.engine.root();
    let node = balaur_core::scene::spawn_node(&mut app.engine.world_mut(), "Blob", root);
    balaur_core::components::add(
        &app.engine,
        node,
        "soft_grid3d",
        Some(&toml::from_str("cells = [2.0, 2.0, 2.0]").unwrap()),
    )
    .unwrap();
    balaur_core::components::add(
        &app.engine,
        node,
        "softbody3d",
        Some(&toml::from_str("kind = \"box\"").unwrap()),
    )
    .unwrap();
    assert_eq!(bodies(&app), 1, "the soft body was not made");
    balaur_core::scene::free_node(&app.engine, node);
    app.tick(1.0 / 60.0);
    assert_eq!(bodies(&app), 0, "the freed node left its soft body behind");
}

// A rope collides through segments, which have no faces, so it draws as a
// tube; a renderer handed the segments as triangles indexes past the end.
#[test]
fn a_rope_draws_as_triangles_over_its_own_vertices() {
    let _guard = LOG
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut app = balaur_core::App::new(balaur_core::AppConfig::bare(".")).unwrap();
    balaur_plugin::load(&mut app, &mut balaur_physics::PhysicsPlugin).unwrap();
    let root = app.engine.root();
    let node = balaur_core::scene::spawn_node(&mut app.engine.world_mut(), "Rope", root);
    let count = toml::from_str("particle_count = 8").unwrap();
    balaur_core::components::add(&app.engine, node, "soft_rope3d", Some(&count)).unwrap();
    let rope = toml::from_str("kind = \"rope\"\npinned_particles = [0]").unwrap();
    balaur_core::components::add(&app.engine, node, "softbody3d", Some(&rope)).unwrap();
    for _ in 0..3 {
        app.tick(1.0 / 60.0);
    }
    let world = app.engine.world();
    let solved = world
        .get::<&balaur_geometry::mesh::SolvedMesh>(node)
        .unwrap();
    assert!(!solved.indices.is_empty(), "the rope drew nothing");
    let vertices = solved.positions.len();
    assert!(
        vertices > 8,
        "the rope drew its particles alone, with no tube around them"
    );
    let past = solved
        .indices
        .iter()
        .flatten()
        .find(|&&i| i as usize >= vertices);
    assert_eq!(
        past, None,
        "a triangle names a vertex past the {vertices} drawn"
    );
}

// What the solver drew goes with the component, or the renderer keeps
// drawing the last pose of a body that no longer exists.
#[test]
fn removing_a_soft_body_takes_its_solved_mesh_with_it() {
    let _guard = LOG
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut app = balaur_core::App::new(balaur_core::AppConfig::bare(".")).unwrap();
    balaur_plugin::load(&mut app, &mut balaur_physics::PhysicsPlugin).unwrap();
    let root = app.engine.root();
    let node = balaur_core::scene::spawn_node(&mut app.engine.world_mut(), "Blob", root);
    let cells = toml::from_str("cells = [2.0, 2.0, 2.0]").unwrap();
    balaur_core::components::add(&app.engine, node, "soft_grid3d", Some(&cells)).unwrap();
    let cuboid = toml::from_str("kind = \"box\"").unwrap();
    balaur_core::components::add(&app.engine, node, "softbody3d", Some(&cuboid)).unwrap();
    app.tick(1.0 / 60.0);
    let solved = |app: &balaur_core::App| {
        app.engine
            .world()
            .get::<&balaur_geometry::mesh::SolvedMesh>(node)
            .is_ok()
    };
    assert!(solved(&app), "the body drew nothing to begin with");
    balaur_core::components::remove(&app.engine, node, "softbody3d").unwrap();
    app.tick(1.0 / 60.0);
    assert_eq!(bodies(&app), 0, "the removed component left its soft body");
    assert!(!solved(&app), "the removed component left its solved mesh");
}

// A radius of 0 is worked out from the layout, and reading the component
// back has to say 0 still: a saved number would stay put when `cells` moves.
#[test]
fn an_automatic_particle_radius_reads_back_as_automatic() {
    run_checked(
        r#"pub class Scenario { node: Node }
impl Scenario {
    pub fn init() {
        scene::set_components([scene::ComponentWrite { node: self.node, component: "soft_grid3d", values: { "cells": [2.0, 2.0, 2.0] } }]); scene::set_components([scene::ComponentWrite { node: self.node, component: "softbody3d", values: { "kind": physics3d::SOFT_BOX, "particle_radius": 0.0 } }]);
        let read = self.node.get_component("softbody3d");
        if read["particle_radius"].as_float() != 0.0 || read["particle_radius"].kind() == "nil" { log::error("the automatic radius read back as a number"); }
        log::error("checked");
    }
}
"#,
        4,
        boot::CHECKED,
    );
}

// A 2D body a generator laid out has no polygon to deform, so its cells are
// drawn as one, and that polygon is not a component the author added.
#[test]
fn a_generated_2d_soft_body_is_drawn_from_its_cells() {
    let _guard = LOG
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (_dir, app) = boot("pub class Scenario { node: Node }\n", 2);
    let world = app.engine.world();
    let node = balaur_core::ids::find(&world, app.engine.root(), "n_blob2d").expect("the 2D blob");
    let drawn = world
        .get::<&balaur::render::Renderable2d>(node)
        .expect("the generated body draws nothing");
    let polygon = drawn.polygon.as_ref().expect("and not as a polygon");
    assert_eq!(polygon.positions.len(), 9, "a 2x2 grid is 3x3 particles");
    assert!(!polygon.indices.is_empty(), "with its cells as triangles");
    drop(drawn);
    drop(world);
    assert!(
        balaur_core::components::get(&app.engine, node, "polygon").is_none(),
        "the drawn cells read back as an authored polygon"
    );
}

// `solver = "fem"` runs the elasticity as one implicit step over the body,
// and a body on it still falls. The script logs once it has checked, so a
// run that never reached the check fails too.
#[test]
fn a_body_on_the_implicit_solver_falls() {
    let errors = run_for(
        r#"pub class Scenario { node: Node, first: Vec3, ticks: int }
impl Scenario {
    pub fn init() {
        scene::set_components([scene::ComponentWrite { node: self.node, component: "soft_grid3d", values: { "cells": [2.0, 2.0, 2.0] } }]); scene::set_components([scene::ComponentWrite { node: self.node, component: "softbody3d", values: { "kind": physics3d::SOFT_BOX, "solver": physics3d::SOFT_SOLVER_FEM, "soft_material": { "cell_model": physics3d::CELL_COROTATIONAL } } }]);
        let read = self.node.get_component("softbody3d");
        if read["solver"].as_str() != physics3d::SOFT_SOLVER_FEM { log::error("the body runs on the constraint solver"); }
        self.first = self.node.softbody3d.particle(0).position;
    }

    pub fn fixed_update(dt: float) {
        self.ticks += 1;
        if self.ticks == 3 {
            let now = self.node.softbody3d.particle(0).position;
            if now.y >= self.first.y { log::error("the implicit solver held the body still"); }
            log::error("checked: the body fell");
        }
    }
}
"#,
        8,
    );
    assert!(
        errors.len() == 1 && errors[0].contains("checked: the body fell"),
        "the check did not run clean: {errors:#?}"
    );
}

// The skin as the collision mesh: a skinned volumetric body builds with it.
#[test]
fn a_skinned_body_can_collide_through_its_skin() {
    run_checked(
        r##"pub class Scenario { node: Node }
impl Scenario {
    pub fn init() {
        scene::set_components([scene::ComponentWrite { node: self.node, component: "soft_volumetric3d", values: { "cell_size": 0.2 } }]); scene::set_components([scene::ComponentWrite { node: self.node, component: "soft_skin3d", values: { "skin": true, "skin_collision": true } }]); scene::set_components([scene::ComponentWrite { node: self.node, component: "softbody3d", values: { "kind": physics3d::SOFT_VOLUMETRIC, "mesh": "#wedge" } }]);
        if self.node.softbody3d.particle_count() <= 0 { log::error("the skinned body has no particles"); }
        log::error("checked");
    }
}
"##,
        4,
        boot::CHECKED,
    );
}

// A disk is a hoop of particles around nothing, so the area it holds is all
// that keeps it round when it lands. The script logs once it has checked.
#[test]
fn a_disk_keeps_its_area_when_it_lands() {
    let errors = run_for(
        r#"pub class Scenario { node: Node, before: float, ticks: int }
impl Scenario {
    pub fn init() {
        let floor = self.node.add_child("Floor");
        scene::set_components([scene::ComponentWrite { node: floor, component: "transform", values: { "position": [0.0, -0.8, 0.0] } }]);
        scene::set_components([scene::ComponentWrite { node: floor, component: "collider2d", values: { "shape": { "kind": physics2d::SHAPE_RECTANGLE, "size": [10.0, 0.4] } } }]);
        let blob = self.node.get_node("Blob2d");
        scene::set_components([scene::ComponentWrite { node: blob, component: "soft_circle2d", values: { "radius": 0.5, "particle_count": 24 } }]); scene::set_components([scene::ComponentWrite { node: blob, component: "softbody2d", values: { "kind": physics2d::SOFT_CIRCLE } }]);
        self.before = blob.softbody2d.area();
    }

    pub fn fixed_update(dt: float) {
        self.ticks += 1;
        if self.ticks == 90 {
            let now = self.node.get_node("Blob2d").softbody2d.area();
            if now <= self.before * 0.8 { log::error("the disk caved in when it landed"); }
            log::error("checked: the disk held");
        }
    }
}
"#,
        95,
    );
    assert!(
        errors.len() == 1 && errors[0].contains("checked: the disk held"),
        "the check did not run clean: {errors:#?}"
    );
}

/// What the 2D blob hands the renderer after `script` ran and `ticks` passed.
fn solved_2d(script: &str, ticks: u32) -> balaur_geometry::mesh::SolvedPolygon {
    let _guard = LOG
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (_dir, app) = boot(script, ticks);
    let world = app.engine.world();
    let node = balaur_core::ids::find(&world, app.engine.root(), "n_blob2d").expect("the 2D blob");
    let solved = world
        .get::<&balaur_geometry::mesh::SolvedPolygon>(node)
        .expect("the body handed nothing to the renderer");
    (*solved).clone()
}

// A volumetric body carries the mesh it filled as a skin, so what it hands
// over is that mesh's own vertices and triangles, which a `polygon` drawing
// the same mesh deforms by, rather than the cells it simulates.
#[test]
fn a_2d_volumetric_body_hands_over_the_mesh_it_filled() {
    let solved = solved_2d(
        r##"pub class Scenario { node: Node }
impl Scenario {
    pub fn init() {
        scene::set_components([scene::ComponentWrite { node: self.node.get_node("Blob2d"), component: "soft_volumetric2d", values: { "cell_size": 0.2 } }]); scene::set_components([scene::ComponentWrite { node: self.node.get_node("Blob2d"), component: "softbody2d", values: { "kind": physics2d::SOFT_VOLUMETRIC, "mesh": "#square" } }]);
    }
}
"##,
        20,
    );
    assert_eq!(solved.positions.len(), 4, "not the square's four corners");
    assert_eq!(
        solved.indices,
        vec![[0, 1, 2], [0, 2, 3]],
        "not the square's own triangles"
    );
    assert!(
        solved.positions.iter().all(|p| p[1] < 0.3),
        "the corners, from y = 0.5 at the top, did not fall with the cells: {:?}",
        solved.positions
    );
}

// A rope has segments and no inside, so it is drawn as a strip along them.
#[test]
fn a_2d_rope_hands_over_a_ribbon() {
    let solved = solved_2d(
        r#"pub class Scenario { node: Node }
impl Scenario {
    pub fn init() {
        scene::set_components([scene::ComponentWrite { node: self.node.get_node("Blob2d"), component: "soft_rope2d", values: { "a": [0.0, 0.0], "b": [1.0, 0.0], "particle_count": 5 } }]); scene::set_components([scene::ComponentWrite { node: self.node.get_node("Blob2d"), component: "softbody2d", values: { "kind": physics2d::SOFT_ROPE } }]);
    }
}
"#,
        2,
    );
    assert_eq!(solved.positions.len(), 10, "two vertices a particle");
    assert_eq!(solved.indices.len(), 8, "two triangles a segment");
}

// A `polygon` body is its outline, and a vertex inside it is held by the
// mesh's own triangle edges: left free it fell through the floor alone.
#[test]
fn a_2d_polygon_body_keeps_a_vertex_inside_its_outline() {
    let solved = solved_2d(
        r##"pub class Scenario { node: Node }
impl Scenario {
    pub fn init() {
        let floor = self.node.add_child("Floor");
        scene::set_components([scene::ComponentWrite { node: floor, component: "transform", values: { "position": [0.0, -0.8, 0.0] } }]);
        scene::set_components([scene::ComponentWrite { node: floor, component: "collider2d", values: { "shape": { "kind": physics2d::SHAPE_RECTANGLE, "size": [10.0, 0.4] } } }]);
        scene::set_components([scene::ComponentWrite { node: self.node.get_node("Blob2d"), component: "softbody2d", values: { "kind": physics2d::SOFT_POLYGON, "mesh": "#hub", "particle_radius": 0.05 } }]);
    }
}
"##,
        90,
    );
    let [x, y] = solved.positions[4];
    let low = solved.positions[..4]
        .iter()
        .map(|p| p[1])
        .fold(f32::MAX, f32::min);
    let high = solved.positions[..4]
        .iter()
        .map(|p| p[1])
        .fold(f32::MIN, f32::max);
    assert!(
        x.abs() < 0.3 && y > low && y < high,
        "the hub left its outline: {:?}",
        solved.positions
    );
}

#[test]
fn a_generated_body_is_drawn_in_its_color() {
    let _guard = LOG
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (_dir, app) = boot(
        r#"pub class Scenario { node: Node }
impl Scenario {
    pub fn init() {
        self.node.get_node("Blob2d").softbody2d.color = color(0.9, 0.3, 0.2, 1.0);
    }
}
"#,
        3,
    );
    let world = app.engine.world();
    let node = balaur_core::ids::find(&world, app.engine.root(), "n_blob2d").expect("the 2D blob");
    let drawn = world
        .get::<&balaur::render::Renderable2d>(node)
        .expect("the generated body draws nothing");
    let want = [0.9, 0.3, 0.2, 1.0];
    assert!(
        drawn
            .color
            .iter()
            .zip(want)
            .all(|(a, b)| (a - b).abs() < 1e-6),
        "drawn in {:?}",
        drawn.color
    );
}

// A ray reads the node out of the collider it met, and a soft body's
// colliders are made by rapier, not by the node's own collider component.
#[test]
fn a_ray_that_meets_a_soft_body_names_its_node() {
    let errors = run_for(
        r#"pub class Scenario { node: Node, ticks: int }
impl Scenario {
    pub fn fixed_update(dt: float) {
        self.ticks += 1;
        if self.ticks == 2 {
            let hit = physics3d::raycast(physics3d::RayQuery { origin: vec3(0.0, 5.0, 0.0), direction: vec3(0.0, -1.0, 0.0), max_distance: 20.0 });
            if hit == nil { log::error("the ray passed through the soft body"); }
            if hit != nil && hit.unwrap().node != self.node { log::error("the ray met a collider that names no node"); }
            log::error("checked: the ray named the body");
        }
    }
}
"#,
        4,
    );
    assert!(
        errors.len() == 1 && errors[0].contains("checked: the ray named the body"),
        "the check did not run clean: {errors:#?}"
    );
}

// A tear makes each piece a soft body of its own: it draws with the node
// and goes when the node does, rather than falling on unseen.
#[test]
fn a_torn_off_piece_is_drawn_and_freed_with_its_node() {
    let _guard = LOG
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (_dir, mut app) = boot(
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
}
"#,
        45,
    );
    let node = {
        let world = app.engine.world();
        balaur_core::ids::find(&world, app.engine.root(), "n_blob").expect("the blob")
    };
    {
        let state = app.engine.resource::<balaur_physics::PhysicsState3d>();
        let state = state.borrow();
        let handle = state.soft_bodies[&node];
        let kept = state.world.soft_bodies.get(handle).unwrap().num_particles();
        let everything: usize = state
            .world
            .soft_bodies
            .iter()
            .map(|(_, b)| b.num_particles())
            .sum();
        assert!(everything > kept, "the rope never came apart into pieces");
        let world = app.engine.world();
        let solved = world
            .get::<&balaur_geometry::mesh::SolvedMesh>(node)
            .unwrap();
        assert!(
            solved.positions.len() > kept,
            "only the piece the node kept is drawn: {} of {everything}",
            solved.positions.len()
        );
    }
    balaur_core::scene::free_node(&app.engine, node);
    app.tick(1.0 / 60.0);
    let state = app.engine.resource::<balaur_physics::PhysicsState3d>();
    assert_eq!(
        state.borrow().world.soft_bodies.len(),
        0,
        "a piece outlived its node"
    );
}

// A material row tuned on a live body takes effect where the body is: a
// stiffness changed mid-fall does not snap it back to where it was built.
#[test]
fn a_material_change_does_not_rebuild_the_body_from_rest() {
    let errors = run_for(
        r#"pub class Scenario { node: Node, ticks: int, before: float }
impl Scenario {
    pub fn fixed_update(dt: float) {
        self.ticks += 1;
        let n = self.node;
        if self.ticks == 6 {
            self.before = n.softbody3d.particle(0).position.y;
            scene::patch_components([scene::ComponentWrite { node: n, component: "softbody3d", values: { "soft_material": { "edge_hz": 20.0 } } }]);
        }
        if self.ticks == 7 {
            let made = assets::load(n.softbody3d.soft_material);
            if made["edge_hz"].as_float() != 20.0 { log::error("the stiffness did not take"); }
            if n.softbody3d.particle(0).position.y > self.before + 0.0001 { log::error("the change snapped the body back to rest"); }
            log::error("checked: tuned in place");
        }
    }
}
"#,
        9,
    );
    assert!(
        errors.len() == 1 && errors[0].contains("checked: tuned in place"),
        "the check did not run clean: {errors:#?}"
    );
}

/// A script checked over one run that logs `done` once it reached its end.
pub(crate) fn run_checked(script: &str, ticks: u32, done: &str) {
    let errors = run_for(script, ticks);
    assert!(
        errors.len() == 1 && errors[0].contains(done),
        "the check did not run clean: {errors:#?}"
    );
}

#[test]
fn a_body_that_does_not_collide_lets_a_ray_through() {
    run_checked(
        r#"pub class Scenario { node: Node, ticks: int }
impl Scenario {
    pub fn init() {
        scene::set_components([scene::ComponentWrite { node: self.node, component: "soft_grid3d", values: { "cells": [2.0, 2.0, 2.0] } }]); scene::set_components([scene::ComponentWrite { node: self.node, component: "softbody3d", values: { "kind": physics3d::SOFT_BOX, "collides": false } }]);
    }

    pub fn fixed_update(dt: float) {
        self.ticks += 1;
        if self.ticks == 2 {
            let hit = physics3d::raycast(physics3d::RayQuery { origin: vec3(0.0, 5.0, 0.0), direction: vec3(0.0, -1.0, 0.0), max_distance: 20.0 });
            if hit != nil { log::error("the ray met a body that does not collide"); }
            log::error("checked: passed through");
        }
    }
}
"#,
        4,
        "checked: passed through",
    );
}

#[test]
fn a_woven_cloth_and_a_2d_skin_collision_build() {
    run_checked(
        r##"pub class Scenario { node: Node }
impl Scenario {
    pub fn init() {
        scene::set_components([scene::ComponentWrite { node: self.node, component: "soft_grid3d", values: { "cells": [4.0, 4.0, 1.0] } }]); scene::set_components([scene::ComponentWrite { node: self.node, component: "softbody3d", values: { "kind": physics3d::SOFT_CLOTH, "soft_material": { "warp_hz": 80.0, "weft_hz": 10.0 } } }]);
        if self.node.softbody3d.particle_count() != 25 { log::error("a woven 4x4 cloth is not 5x5 particles"); }
        let flat = self.node.get_node("Blob2d");
        scene::set_components([scene::ComponentWrite { node: flat, component: "soft_volumetric2d", values: { "cell_size": 0.2 } }]); scene::set_components([scene::ComponentWrite { node: flat, component: "soft_skin2d", values: { "skin_collision": true } }]); scene::set_components([scene::ComponentWrite { node: flat, component: "softbody2d", values: { "kind": physics2d::SOFT_VOLUMETRIC, "mesh": "#square" } }]);
        if flat.softbody2d.particle_count() <= 4 { log::error("the skinned 2D body has no cells"); }
        log::error("checked: woven");
    }
}
"##,
        1,
        "checked: woven",
    );
}

/// What rapier built for the 3D blob after `script` rebuilt it: whether its
/// surface is oriented, and whether its root cluster is shape-matched.
fn built_with(script: &str) -> (bool, bool) {
    let _guard = LOG
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (_dir, app) = boot(script, 1);
    let errors: Vec<String> = balaur_core::logbuf::heard()
        .into_iter()
        .filter(|e| e.level.eq_ignore_ascii_case("error"))
        .map(|e| e.message)
        .collect();
    assert!(errors.is_empty(), "the rebuild logged errors: {errors:#?}");
    let node = {
        let world = app.engine.world();
        balaur_core::ids::find(&world, app.engine.root(), "n_blob").expect("the blob")
    };
    let state = app.engine.resource::<balaur_physics::PhysicsState3d>();
    let state = state.borrow();
    let body = state
        .world
        .soft_bodies
        .get(state.soft_bodies[&node])
        .unwrap();
    let oriented = body
        .collision_mesh()
        .is_some_and(balaur_physics::rapier3d::dynamics::SoftCollisionMesh::is_oriented);
    let matched = body
        .cluster(0)
        .is_some_and(balaur_physics::rapier3d::dynamics::SoftBodyCluster::shape_matching_enabled);
    (oriented, matched)
}

// rapier's oriented closed surface encloses matter and its unoriented one is
// a shell holding bodies in; `auto` orients a closed surface.
#[test]
fn orientation_picks_a_solid_or_a_shell() {
    let sphere = |orientation: &str| {
        built_with(&format!(
            "pub class Scenario {{ node: Node }}\nimpl Scenario {{ pub fn init() {{ scene::set_components([scene::ComponentWrite {{ node: self.node, component: \"soft_sphere3d\", values: {{ \"radius\": 0.5, \"subdivisions\": 1 }} }}]); scene::set_components([scene::ComponentWrite {{ node: self.node, component: \"softbody3d\", values: {{ \"kind\": physics3d::SOFT_SPHERE, \"orientation\": {orientation} }} }}]); }} }}\n"
        ))
        .0
    };
    assert!(
        sphere("physics3d::ORIENTATION_SOLID"),
        "a solid is not oriented"
    );
    assert!(
        !sphere("physics3d::ORIENTATION_SHELL"),
        "a shell is oriented"
    );
    assert!(
        sphere("physics3d::ORIENTATION_AUTO"),
        "a closed sphere left to rapier is not oriented"
    );
}

// The triangle-mesh layout shape-matches by its own choice, which `auto`
// keeps and `off` overrides.
#[test]
fn shape_matching_auto_keeps_the_layouts_own_choice() {
    let mesh = |matching: &str| {
        built_with(&format!(
            "pub class Scenario {{ node: Node }}\nimpl Scenario {{ pub fn init() {{ scene::set_components([scene::ComponentWrite {{ node: self.node, component: \"softbody3d\", values: {{ \"kind\": physics3d::SOFT_TRIANGLE_MESH, \"mesh\": \"#wedge\", \"soft_material\": {{ \"shape_matching\": {matching} }} }} }}]); }} }}\n"
        ))
        .1
    };
    assert!(
        mesh("physics3d::SHAPE_MATCHING_AUTO"),
        "auto dropped the layout's shape matching"
    );
    assert!(!mesh("physics3d::SHAPE_MATCHING_OFF"), "off kept it");
    let cuboid = built_with(
        "pub class Scenario { node: Node }\nimpl Scenario { pub fn init() { scene::set_components([scene::ComponentWrite { node: self.node, component: \"soft_grid3d\", values: { \"cells\": [2.0, 2.0, 2.0] } }]); scene::set_components([scene::ComponentWrite { node: self.node, component: \"softbody3d\", values: { \"kind\": physics3d::SOFT_BOX, \"soft_material\": { \"shape_matching\": physics3d::SHAPE_MATCHING_ON } } }]); } }\n",
    );
    assert!(cuboid.1, "on did not turn shape matching on for a cuboid");
}
