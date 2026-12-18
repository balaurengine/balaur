//! The threads the simulation runs on, and a resting control beside them.

use balaur_core::hecs::Entity;
use balaur_core::scene::{self, Transform};
use balaur_core::{App, AppConfig, components};
use balaur_physics::{PhysicsPlugin, PhysicsState3d};

fn app() -> App {
    let mut app = App::new(AppConfig::bare(".")).unwrap();
    balaur_plugin::load(&mut app, &mut PhysicsPlugin).unwrap();
    app
}

/// `kind` on `node`, as the scene text `asked` spells it.
fn add(app: &App, node: Entity, kind: &str, asked: &str) {
    components::add(
        &app.engine,
        node,
        kind,
        Some(&toml::from_str(asked).unwrap()),
    )
    .unwrap();
}

/// A floor a hundred units wide under `x`.
fn floor_at(app: &App, x: f32) {
    let ground = scene::spawn_node(&mut app.engine.world_mut(), "Ground", app.engine.root());
    let position = glamx::Vec3::new(x, -1.0, 0.0);
    app.engine
        .world()
        .get::<&mut Transform>(ground)
        .unwrap()
        .position = position;
    add(
        app,
        ground,
        "collider3d",
        "shape = { kind = \"box\", size = [100.0, 1.0, 100.0] }",
    );
}

/// A ball half a unit round at `position`, its body as `body` asks.
fn ball_at(app: &App, position: glamx::Vec3, body: &str) -> Entity {
    let ball = scene::spawn_node(&mut app.engine.world_mut(), "Ball", app.engine.root());
    app.engine
        .world()
        .get::<&mut Transform>(ball)
        .unwrap()
        .position = position;
    add(app, ball, "body3d", body);
    add(
        app,
        ball,
        "collider3d",
        "shape = { kind = \"sphere\", radius = 0.5 }",
    );
    ball
}

/// A ball resting on a floor, both `x` units from the origin.
fn resting_ball_at(app: &App, x: f32) -> Entity {
    floor_at(app, x);
    let still = "kind = \"dynamic\"\ncan_sleep = false";
    ball_at(app, glamx::Vec3::new(x, 0.0, 0.0), still)
}

/// How fast the ball is still moving after it should have settled.
fn residual_speed(x: f32) -> f32 {
    let mut app = app();
    let ball = resting_ball_at(&app, x);
    for _ in 0..240 {
        app.tick(1.0 / 60.0);
    }
    let state = app.engine.resource::<PhysicsState3d>();
    let state = state.borrow();
    let velocity = state.world.bodies[state.bodies[&ball]].linvel();
    velocity.length()
}

// A body on a floor settles rather than creeping.
#[test]
fn a_body_rests_near_the_origin() {
    assert!(
        residual_speed(0.0) < 0.01,
        "a resting ball at the origin still moves at {}",
        residual_speed(0.0)
    );
}

/// Balls `side` to a side over a floor, each layer a little out of line with
/// the one below, so they fall into each other and the solver has contacts
/// between many bodies to colour.
fn pile(app: &App, side: u8) {
    floor_at(app, 0.0);
    for at in 0..side.pow(3) {
        let [x, y, z] = [at % side, at / side % side, at / side / side].map(f32::from);
        let position = glamx::Vec3::new(x + y * 0.2, 1.0 + y * 1.1, z + y * 0.1);
        ball_at(app, position, "kind = \"dynamic\"");
    }
}

/// The pile's digest at each step of its fall, built and stepped inside a
/// pool of `threads`: rapier runs on the pool it is called in.
fn pile_on(threads: usize) -> Vec<u64> {
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .unwrap();
    pool.install(|| {
        assert_eq!(rayon::current_num_threads(), threads);
        let mut app = app();
        pile(&app, 5);
        (0..180)
            .map(|_| {
                app.tick(1.0 / 60.0);
                balaur_core::digest::digest(&app.engine).0
            })
            .collect()
    })
}

// The claim a threaded solver rests on: the thread count does not change
// results. Rapier's solver is coloured and staged, so this holds it to that
// rather than trusting it.
#[test]
fn the_thread_count_does_not_change_the_simulation() {
    let alone = pile_on(1);
    assert!(
        alone.windows(2).any(|pair| pair[0] != pair[1]),
        "the pile never moved"
    );
    for threads in [2, 8] {
        let parted = alone
            .iter()
            .zip(&pile_on(threads))
            .position(|(one, many)| one != many);
        assert_eq!(parted, None, "{threads} threads part from one at this step");
    }
}
