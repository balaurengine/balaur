//! What a live frame is worth: how many fixed steps it runs, how far a body is
//! drawn to move, and whether the game keeps to the wall clock.

use std::cell::RefCell;
use std::rc::Rc;

use balaur_core::scene::{GlobalTransform, Transform, spawn_node, world_pose};
use balaur_core::{
    App, AppConfig, Stage, facts, fixed_dt, interpolate, replay, settings, snapshot, transform,
};

/// What a run of frames did.
#[derive(Default)]
struct Ran {
    /// Fixed steps, a frame each.
    steps: Vec<u32>,
    /// How far the body was drawn to move, in steps, from the second frame on.
    drawn: Vec<f32>,
    /// The time `update` was given over all of them.
    seen: f32,
}

/// Run the `measured` frames on a display at `rate`, with a body that moves
/// one unit a fixed step.
fn run(rate: f32, choices: &[(&str, &str)], measured: &[f32]) -> Ran {
    let mut app = App::new(AppConfig::bare(".")).unwrap();
    facts::update_device(&app.engine, |f| f.refresh_rate = rate);
    for (path, word) in choices {
        settings::set(&app.engine, path, (*word).into());
    }
    let root = app.engine.root();
    let body = spawn_node(&mut app.engine.world_mut(), "Body", root);
    interpolate::enable(&app.engine, body);
    let seen = Rc::new(RefCell::new((0_u32, 0.0_f32)));
    let (steps, time) = (seen.clone(), seen.clone());
    app.add_system(Stage::FixedUpdate, move |eng, _| {
        steps.borrow_mut().0 += 1;
        eng.world().get::<&mut Transform>(body).unwrap().position.x += 1.0;
        transform::written(eng, body);
    });
    app.add_system(Stage::Update, move |_, dt| time.borrow_mut().1 += dt);
    let mut ran = Ran::default();
    let mut at = None;
    for &dt in measured {
        app.advance(dt);
        ran.steps.push(std::mem::take(&mut seen.borrow_mut().0));
        let world = app.engine.world();
        let x = world.get::<&GlobalTransform>(body).unwrap().position.x;
        ran.drawn.extend(at.replace(x).map(|before| x - before));
    }
    ran.seen = seen.borrow().1;
    ran
}

/// `count` frames `hz` a second, timed as a CPU times them: early one frame,
/// late the next, right on average.
fn jittered(hz: f32, count: usize) -> Vec<f32> {
    let off = [-0.0004, 0.0011, -0.0013, 0.0006];
    (0..count).map(|n| 1.0 / hz + off[n % off.len()]).collect()
}

const MEASURED: (&str, &str) = ("time/frame_time", "measured");
const FIXED: (&str, &str) = ("time/frame_time", "fixed");
const ALWAYS: (&str, &str) = ("time/interpolation", "always");

#[test]
fn a_display_at_the_tick_rate_draws_one_step_a_frame_however_the_clock_jitters() {
    let frames = jittered(60.0, 240);
    let ran = run(60.0, &[], &frames);
    assert!(ran.steps.iter().all(|&n| n == 1), "{:?}", ran.steps);
    let even = ran.drawn.iter().all(|x| (x - 1.0).abs() < 1e-4);
    assert!(even, "{:?}", ran.drawn);

    // The control: the clock's own reading is what doubles the motion.
    let raw = run(60.0, &[MEASURED], &frames).steps;
    assert!(raw.contains(&0) && raw.contains(&2), "{raw:?}");
}

#[test]
fn a_faster_display_draws_the_same_distance_every_frame() {
    for rate in [75.0, 120.0, 144.0] {
        let ran = run(rate, &[], &jittered(rate, 240));
        let even = 60.0 / rate;
        // The first frames blend from the pose the body was enabled in.
        let worst = ran.drawn[8..]
            .iter()
            .map(|x| (x - even).abs())
            .fold(0.0, f32::max);
        assert!(worst < 0.01, "{worst} of a step off at {rate} Hz");
    }
}

#[test]
fn a_missed_refresh_is_caught_up_on_and_the_next_frame_runs_one_step() {
    let frames = [1.0, 1.98, 1.01, 0.99, 1.0].map(|n| n * fixed_dt());
    assert_eq!(run(60.0, &[], &frames).steps, [1, 2, 1, 1, 1]);
}

#[test]
fn a_display_a_little_off_the_tick_rate_keeps_to_the_wall_clock() {
    let frames = vec![1.0 / 59.5; 1190];
    let ran = run(59.5, &[], &frames);
    let wall: f32 = frames.iter().sum();
    let steps: u32 = ran.steps.iter().sum();
    assert!((ran.seen - wall).abs() < fixed_dt(), "{} s", ran.seen);
    assert!(steps.abs_diff(1200) <= 1, "{steps} steps in twenty seconds");
}

#[test]
fn a_loop_off_the_displays_beat_is_given_the_time_it_took() {
    let mut app = App::new(AppConfig::bare(".")).unwrap();
    let slow = 1.0 / 45.0;
    for _ in 0..8 {
        app.advance(slow);
    }
    assert!((app.engine.delta() - slow).abs() < 1e-6);
}

#[test]
fn always_interpolating_evens_a_loop_off_the_displays_beat() {
    let ran = run(60.0, &[ALWAYS], &vec![1.0 / 45.0; 60]);
    let even = 60.0 / 45.0;
    assert!(
        ran.drawn[8..].iter().all(|x| (x - even).abs() < 0.01),
        "{:?}",
        ran.drawn
    );
}

#[test]
fn a_fixed_frame_time_runs_one_step_whatever_the_frame_took() {
    let ran = run(60.0, &[FIXED], &[0.004, 0.016, 0.034, 0.1]);
    assert_eq!(ran.steps, [1, 1, 1, 1]);
}

/// An app on a 144 Hz display, a body a fixed step moves a unit, and where
/// each `update` reads it.
fn read_in_update() -> (App, Rc<RefCell<Vec<f32>>>) {
    let mut app = App::new(AppConfig::bare(".")).unwrap();
    facts::update_device(&app.engine, |f| f.refresh_rate = 144.0);
    let root = app.engine.root();
    let body = spawn_node(&mut app.engine.world_mut(), "Body", root);
    interpolate::enable(&app.engine, body);
    let read = Rc::new(RefCell::new(Vec::new()));
    let into = read.clone();
    app.add_system(Stage::Update, move |eng, _| {
        into.borrow_mut()
            .push(world_pose(eng, body).unwrap().position.x);
    });
    app.add_system(Stage::FixedUpdate, move |eng, _| {
        eng.world().get::<&mut Transform>(body).unwrap().position.x += 1.0;
        transform::written(eng, body);
    });
    (app, read)
}

#[test]
fn a_frame_of_exactly_a_step_draws_the_tick_on_any_display() {
    let (mut app, read) = read_in_update();
    for _ in 0..4 {
        app.tick(fixed_dt());
    }
    assert_eq!(*read.borrow(), [0.0, 1.0, 2.0, 3.0]);
}

#[test]
fn a_replay_of_whole_steps_reads_what_the_recording_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.blr");
    let (mut app, recorded) = read_in_update();
    app.set_fixed_dt(Some(fixed_dt()));
    replay::start_recording(&app.engine, &path, ".", "", false).unwrap();
    for _ in 0..6 {
        app.advance(0.011);
    }
    replay::stop_recording(&app.engine, "stop").unwrap();

    let (mut app, replayed) = read_in_update();
    replay::begin(&app.engine, replay::Session::read(&path).unwrap());
    replay::play(&app.engine);
    while replay::is_running(&app.engine) {
        app.advance(0.011);
    }
    assert_eq!(recorded.borrow()[5], 5.0, "{:?}", recorded.borrow());
    let count = replayed.borrow().len().min(6);
    assert_eq!(recorded.borrow()[..count], replayed.borrow()[..count]);
}

#[test]
fn a_restored_tick_reads_its_own_world_poses() {
    let (mut app, read) = read_in_update();
    app.tick(fixed_dt());
    let kept = snapshot::capture(&app.engine);
    for _ in 0..3 {
        app.tick(fixed_dt());
    }
    snapshot::restore(&app.engine, &kept);
    read.borrow_mut().clear();
    app.tick(fixed_dt());
    assert_eq!(*read.borrow(), [1.0], "not the tick rolled back from");
}

#[test]
fn a_fixed_step_reads_the_tick_and_not_the_pose_last_drawn() {
    let mut app = App::new(AppConfig::bare(".")).unwrap();
    facts::update_device(&app.engine, |f| f.refresh_rate = 144.0);
    let root = app.engine.root();
    let body = spawn_node(&mut app.engine.world_mut(), "Body", root);
    interpolate::enable(&app.engine, body);
    let read = Rc::new(RefCell::new((Vec::new(), Vec::new())));
    let into = read.clone();
    app.add_system(Stage::FixedUpdate, move |eng, _| {
        let (ticks, drawn) = &mut *into.borrow_mut();
        ticks.push(world_pose(eng, body).unwrap().position.x);
        let world = eng.world();
        drawn.push(world.get::<&GlobalTransform>(body).unwrap().position.x);
        world.get::<&mut Transform>(body).unwrap().position.x += 1.0;
        drop(world);
        transform::written(eng, body);
    });
    for _ in 0..24 {
        app.advance(1.0 / 144.0);
    }
    let (ticks, drawn) = &*read.borrow();
    let wanted: Vec<f32> = (0..ticks.len()).map(|n| n as f32).collect();
    assert_eq!(*ticks, wanted);
    // The control: the pose last drawn is a step behind, and a blend.
    assert!(drawn.iter().any(|x| x.fract() != 0.0), "{drawn:?}");
}
