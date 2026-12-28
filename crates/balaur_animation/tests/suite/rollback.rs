//! What a rollback and a desync check see of the animation player.
//!
//! A restored world has to restore the playhead that posed it: rewinding a
//! kinematic platform's transform and leaving its clip where it was makes the
//! re-simulation animate from the wrong time, and every body it pushes
//! diverges from there.

use balaur_animation::ease::Easing;
use balaur_animation::{AnimationPlugin, AnimationState};
use balaur_core::components::StableId;
use balaur_core::hecs::Entity;
use balaur_core::scene::{self, Transform};
use balaur_core::{App, AppConfig, components, digest, snapshot};

fn app() -> App {
    let mut app = App::new(AppConfig {
        builtins: balaur::builtins(),
        ..AppConfig::bare(std::path::PathBuf::from("tests/fixtures"))
    })
    .unwrap();
    balaur_plugin::load(&mut app, &mut AnimationPlugin).unwrap();
    app
}

/// A clip that lifts a node ten units over one second, written inline.
fn rise(loop_mode: &str) -> String {
    format!(
        r#"
[library]
length = 1.0
loop_mode = "{loop_mode}"

[[library.tracks]]
property = "position"
keys = [
  {{ time = 0.0, value = [0.0, 0.0, 0.0] }},
  {{ time = 1.0, value = [0.0, 10.0, 0.0] }},
]
"#
    )
}

/// A node with a stable id, which is what the snapshot keys on.
fn animated(app: &App, id: &str, params: &str) -> Entity {
    let root = app.engine.root();
    let entity = scene::spawn_node(&mut app.engine.world_mut(), id, root);
    app.engine
        .world_mut()
        .insert_one(entity, StableId(id.to_string()))
        .unwrap();
    let params: toml::Value = toml::from_str(params).unwrap();
    components::add(&app.engine, entity, "animation", Some(&params)).unwrap();
    entity
}

/// The same node with its clip running, which is what a rollback has to put
/// back. Every assertion below about a playhead needs this rather than
/// `animated`, whose player sits at zero until something plays it.
fn playing(app: &App, id: &str, params: &str) -> Entity {
    let entity = animated(app, id, params);
    balaur_animation::play(&app.engine, entity, "").unwrap();
    assert!(balaur_animation::is_playing(&app.engine, entity));
    entity
}

fn tick(app: &mut App, frames: u32) {
    for _ in 0..frames {
        app.tick(1.0 / 60.0);
    }
}

fn height(app: &App, entity: Entity) -> f32 {
    app.engine
        .world()
        .get::<&Transform>(entity)
        .unwrap()
        .position
        .y
}

#[test]
fn a_rollback_across_a_playing_clip_restores_the_playhead() {
    let mut app = app();
    let node = playing(&app, "n_platform", &rise("linear"));
    tick(&mut app, 10);
    let at = balaur_animation::time(&app.engine, node);
    let frame = snapshot::capture(&app.engine);

    tick(&mut app, 20);
    assert_ne!(
        balaur_animation::time(&app.engine, node).to_bits(),
        at.to_bits(),
        "twenty more steps have to move the playhead, or the test proves nothing"
    );

    snapshot::restore(&app.engine, &frame);
    assert_eq!(
        balaur_animation::time(&app.engine, node).to_bits(),
        at.to_bits()
    );
    assert!(balaur_animation::is_playing(&app.engine, node));
}

#[test]
fn re_simulating_from_a_snapshot_reaches_the_same_pose() {
    let mut app = app();
    let node = playing(&app, "n_platform", &rise("linear"));
    tick(&mut app, 10);
    let frame = snapshot::capture(&app.engine);
    tick(&mut app, 20);
    let expected = height(&app, node).to_bits();

    snapshot::restore(&app.engine, &frame);
    tick(&mut app, 20);

    assert_ne!(
        expected, 0,
        "a clip that never moved would pass this vacuously"
    );
    assert_eq!(
        height(&app, node).to_bits(),
        expected,
        "the same twenty steps from the same state have to land on the same bits"
    );
}

#[test]
fn a_rollback_mid_crossfade_restores_every_fade_in_the_stack() {
    let mut app = app();
    let node = playing(&app, "n_platform", &rise("linear"));
    let hold: toml::Value = toml::from_str(
        r#"
        length = 1.0
        loop_mode = "linear"
        [[tracks]]
        property = "position"
        keys = [{ time = 0.0, value = [0.0, 5.0, 0.0] }, { time = 1.0, value = [0.0, 5.0, 0.0] }]
        "#,
    )
    .unwrap();
    balaur_animation::add_clip(&app.engine, node, "hold", &hold).unwrap();
    let fades = |app: &App| {
        app.engine.resource::<AnimationState>().borrow().players[&node]
            .fades
            .len()
    };
    tick(&mut app, 10);
    balaur_animation::player::play_blended(&app.engine, node, "hold", 0.5, Easing::LINEAR, true)
        .unwrap();
    tick(&mut app, 5);
    balaur_animation::player::play_blended(&app.engine, node, "", 0.5, Easing::LINEAR, true)
        .unwrap();
    tick(&mut app, 2);
    assert_eq!(fades(&app), 2);
    let frame = snapshot::capture(&app.engine);
    tick(&mut app, 20);
    let expected = height(&app, node).to_bits();

    snapshot::restore(&app.engine, &frame);
    assert_eq!(fades(&app), 2, "both outgoing clips come back");
    tick(&mut app, 20);
    assert_eq!(height(&app, node).to_bits(), expected);
}

#[test]
fn a_paused_player_digests_differently_from_a_playing_one() {
    let mut app = app();
    let node = playing(&app, "n_platform", &rise("linear"));
    tick(&mut app, 10);
    let playing = digest::digest(&app.engine);
    let pose = height(&app, node).to_bits();

    balaur_animation::pause(&app.engine, node);

    assert_eq!(
        height(&app, node).to_bits(),
        pose,
        "pausing moves nothing, so only the player's own state can differ"
    );
    assert_ne!(digest::digest(&app.engine).0, playing.0);
}

#[test]
fn a_stopped_clip_and_a_played_one_at_the_same_pose_digest_differently() {
    let mut app = app();
    let node = playing(&app, "n_platform", &rise("linear"));
    tick(&mut app, 10);
    let before = digest::entries(&app.engine);
    balaur_animation::stop(&app.engine, node);
    let after = digest::entries(&app.engine);

    // A source labels its own rows, so the player's read `animation/<id>/…`
    // while the transform's come from core with no such prefix.
    let divergence = digest::first_divergence(&before, &after).expect("the player's row changed");
    assert!(
        divergence.starts_with("animation/n_platform"),
        "the row that moved should be the player's, not the transform's: {divergence}"
    );
}

#[test]
fn the_snapshot_carries_the_fixed_step_residual() {
    let mut app = app();
    animated(&app, "n_platform", &rise("linear"));
    // A frame that does not divide the fixed step leaves time owed; a replay
    // or a rollback that dropped it would take its steps on other frames.
    app.tick(0.03);
    let frame = snapshot::capture(&app.engine);
    let residual = frame.0["animation"]["accumulator"].as_f64().unwrap();
    assert!(residual > 0.0, "0.03 is not a whole step: {residual}");

    app.tick(0.03);
    snapshot::restore(&app.engine, &frame);
    let restored = snapshot::capture(&app.engine).0["animation"]["accumulator"]
        .as_f64()
        .unwrap();
    assert_eq!(restored.to_bits(), residual.to_bits());
}

#[test]
fn a_tween_that_finished_after_the_snapshot_comes_back_with_it() {
    let mut app = app();
    let node = animated(&app, "n_platform", "library = \"\"\n");
    let to = toml::Value::Array(vec![0.0.into(), 4.0.into(), 0.0.into()]);
    let tween =
        balaur_animation::tween::start_to(&app.engine, node, "position", &to, 0.2, None).unwrap();
    tick(&mut app, 2);
    let frame = snapshot::capture(&app.engine);

    tick(&mut app, 30);
    assert!(
        !balaur_animation::tween::is_running(&app.engine, tween),
        "thirty steps outlast a tween of a fifth of a second"
    );

    snapshot::restore(&app.engine, &frame);
    assert!(balaur_animation::tween::is_running(&app.engine, tween));
    tick(&mut app, 30);
    assert!(
        (height(&app, node) - 4.0).abs() < 1e-5,
        "the restored tween ran again to its end"
    );
}

#[test]
fn a_player_on_a_node_the_snapshot_never_saw_is_dropped_by_the_restore() {
    let mut app = app();
    let first = playing(&app, "n_first", &rise("linear"));
    tick(&mut app, 5);
    let frame = snapshot::capture(&app.engine);

    let second = playing(&app, "n_second", &rise("linear"));
    tick(&mut app, 5);
    assert!(balaur_animation::is_playing(&app.engine, second));

    snapshot::restore(&app.engine, &frame);
    let state = app.engine.resource::<AnimationState>();
    let state = state.borrow();
    assert!(state.players.contains_key(&first));
    assert!(
        !state.players.contains_key(&second),
        "a player spawned after the snapshot is not part of the world it restores"
    );
}

// A jiggle spring is simulation state this plugin owns outright, so it goes
// in the snapshot for the same reason a playhead does: restored without it,
// the chain settles from wherever it happened to be swinging.
#[test]
fn a_rollback_puts_a_jiggle_spring_back_mid_swing() {
    let mut app = app();
    let root = app.engine.root();
    let rig = scene::spawn_node(&mut app.engine.world_mut(), "Rig", root);
    app.engine
        .world_mut()
        .insert_one(rig, StableId("rig".into()))
        .unwrap();
    let bone = |name: &str, parent: Entity, rest: &str| {
        let e = scene::spawn_node(&mut app.engine.world_mut(), name, parent);
        app.engine
            .world_mut()
            .insert_one(e, StableId(name.to_string()))
            .unwrap();
        let params: toml::Value = toml::from_str(rest).unwrap();
        components::add(&app.engine, e, "bone2d", Some(&params)).unwrap();
        e
    };
    let hip = bone("Hip", rig, "rest_position = [0.0, 0.0]");
    bone("Tail", hip, "rest_position = [1.0, 0.0]\nlength = 1.0");
    crate::common::apply_rest(&app.engine.world(), rig);
    // On the Hip rather than on the rig: the rig node carries no bone, so a
    // chain starting there spends its first segment on nothing.
    let params: toml::Value =
        toml::from_str("kind = \"jiggle\"\nbone = \"Hip\"\nuse_gravity = true\nstiffness = 5.0")
            .unwrap();
    components::add(&app.engine, rig, "modifier2d", Some(&params)).unwrap();

    tick(&mut app, 20);
    let taken = snapshot::capture(&app.engine);
    let mid = digest::digest(&app.engine).0;
    let swinging = app
        .engine
        .world()
        .get::<&Transform>(hip)
        .unwrap()
        .rotation
        .to_array()
        .map(f32::to_bits);

    // Let it swing on, then put the world back where it was.
    tick(&mut app, 40);
    let later = app
        .engine
        .world()
        .get::<&Transform>(hip)
        .unwrap()
        .rotation
        .to_array()
        .map(f32::to_bits);
    assert_ne!(swinging, later, "the spring should keep moving");

    snapshot::restore(&app.engine, &taken);
    assert_eq!(
        digest::digest(&app.engine).0,
        mid,
        "a restored spring must hash the way it did"
    );

    // And re-simulating from there lands on the same pose, bit for bit: a
    // spring whose points came back wrong diverges within a tick or two.
    tick(&mut app, 40);
    let again = app
        .engine
        .world()
        .get::<&Transform>(hip)
        .unwrap()
        .rotation
        .to_array()
        .map(f32::to_bits);
    assert_eq!(later, again, "the re-simulation should retrace the swing");
}

// A process that ran before leaves its step part way and a replay starts from nothing, so a kept
// remainder parts the replay from its recording.
#[test]
fn a_session_starts_the_playhead_step_from_a_frame_boundary() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app();
    // Off the tick's rate, or the first frame is evened out to a whole step.
    balaur_core::facts::update_device(&app.engine, |f| f.refresh_rate = 144.0);
    let hero = playing(&app, "hero", &rise("linear"));
    // Just short of a step: nothing moves, and the remainder is nearly one.
    app.advance(0.0166);
    assert!(height(&app, hero).abs() < f32::EPSILON);
    balaur_core::replay::start_recording(&app.engine, &dir.path().join("s.blr"), ".", "hash", true)
        .unwrap();
    // Half a step: with the remainder dropped, still nothing moves.
    app.advance(0.009);
    assert!(
        height(&app, hero).abs() < f32::EPSILON,
        "the clip stepped on the remainder the run before the session left: {}",
        height(&app, hero)
    );
    balaur_core::replay::stop_recording(&app.engine, "stop").unwrap();
}

// A window's frames are not whole steps, so the playhead carries part of a step from one frame to
// the next, through a pause its recording never had.
#[test]
fn a_replay_paused_stepped_and_resumed_moves_the_playhead_as_its_recording_did() {
    use balaur_core::replay::{self, PlayState, ReplayPlayer, Session};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.blr");
    let measured = [0.012, 0.021, 0.1, 0.009];
    let mut live = app();
    let hero = playing(&live, "hero", &rise("linear"));
    replay::start_recording(&live.engine, &path, ".", "hash", true).unwrap();
    for frame in 0..24 {
        live.advance(measured[frame % measured.len()]);
    }
    let recorded = height(&live, hero);
    replay::stop_recording(&live.engine, "stop").unwrap();

    let mut app = app();
    let hero = playing(&app, "hero", &rise("linear"));
    replay::begin(&app.engine, Session::read(&path).unwrap());
    replay::play(&app.engine);
    let player = app.engine.resource::<ReplayPlayer>();
    for _ in 0..3 {
        app.advance(2.0);
    }
    player.borrow_mut().state = PlayState::Paused;
    for _ in 0..4 {
        app.advance(2.0);
    }
    let paused_at = player.borrow().position();
    player.borrow_mut().seek(paused_at + 1);
    while replay::is_advancing(&app.engine) {
        app.advance(2.0);
    }
    for _ in 0..3 {
        app.advance(0.1);
    }
    replay::play(&app.engine);
    while replay::is_running(&app.engine) {
        app.advance(2.0);
    }
    let diverged = player.borrow().diverged;
    assert!(diverged.is_none(), "the replay parted at {diverged:?}");
    assert!(
        recorded.abs() > f32::EPSILON,
        "a clip that never moved proves nothing"
    );
    assert_eq!(height(&app, hero).to_bits(), recorded.to_bits());
}

// A script holds the number its tween was given, and an editor's docks tween while a session
// records and while it replays: the game's handles cannot move with them.
#[test]
fn a_hosted_game_takes_the_tween_handles_its_recording_did() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.blr");
    let app = app();
    let root = app.engine.root();
    let (game, tool) = {
        let mut world = app.engine.world_mut();
        let game = scene::spawn_node(&mut world, "Game", root);
        let tool = scene::spawn_node(&mut world, "Dock", root);
        (game, tool)
    };
    let hero = scene::spawn_node(&mut app.engine.world_mut(), "Hero", game);
    app.engine.set_debug_scope(Some(game));
    let to = toml::Value::Array(vec![0.0.into(), 1.0.into(), 0.0.into()]);
    let tween = |node| {
        balaur_animation::tween::start_to(&app.engine, node, "position", &to, 1.0, None).unwrap()
    };
    // A play session before this one left the game's counter running.
    tween(hero);

    balaur_core::replay::start_recording(&app.engine, &path, ".", "hash", true).unwrap();
    tween(tool);
    let recorded = tween(hero);
    balaur_core::replay::stop_recording(&app.engine, "stop").unwrap();

    let session = balaur_core::replay::Session::read(&path).unwrap();
    balaur_core::replay::begin(&app.engine, session);
    tween(tool);
    tween(tool);
    assert_eq!(tween(hero), recorded);
}
