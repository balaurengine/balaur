//! What a debugger stop holds: the subtree it was told to, and the file the
//! call is stopped in. An editor around the game keeps running.

use balaur::{App, AppConfig, DEFAULT_FIXED_DT, standard_app};
use balaur_script::{StepMode, Value};

const SHELL: &str = "pub class Shell { node: Node, pub frames: int }
impl Shell {
    pub fn update(dt: float) {
        self.frames = self.frames + 1;
    }
}
";

const GAME: &str = "pub class Game { node: Node, pub frames: int, pub reloads: int }
impl Game {
    pub fn update(dt: float) {
        self.frames = self.frames + 1;
    }
    pub fn on_hot_reload() {
        self.reloads = self.reloads + 1;
    }
}
";

const SCENE: &str = "[[nodes]]
id = \"shell\"
name = \"Shell\"
script = { source = \"scripts/shell.bs\" }

[[nodes]]
id = \"game\"
name = \"Game\"
parent = \"shell\"
script = { source = \"scripts/game.bs\" }
";

fn booted() -> (tempfile::TempDir, App) {
    booted_with(SHELL, GAME)
}

fn booted_with(shell: &str, game: &str) -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("scripts")).unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"fixture\"\nmain_scene = \"main.toml\"\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("main.toml"), SCENE).unwrap();
    std::fs::write(dir.path().join("scripts/shell.bs"), shell).unwrap();
    std::fs::write(dir.path().join("scripts/game.bs"), game).unwrap();
    let mut app = standard_app(AppConfig {
        watch: false,
        ..AppConfig::dev(dir.path().to_string_lossy().as_ref())
    })
    .unwrap();
    app.load_project().unwrap();
    (dir, app)
}

fn node(app: &App, id: &str) -> balaur::hecs::Entity {
    let world = app.engine.world();
    balaur_core::ids::find(&world, app.engine.root(), id).unwrap()
}

fn field(app: &App, id: &str, name: &str) -> i64 {
    let host = app.engine.script_host().unwrap();
    match host.script_field(balaur::node_id_of(node(app, id)), name) {
        Some(Value::Int(n)) => n,
        other => panic!("{id}.{name} is {other:?}"),
    }
}

#[test]
fn a_stop_holds_its_scope_and_the_editor_around_it_runs() {
    let (_dir, mut app) = booted();
    app.engine.set_debug_scope(Some(node(&app, "game")));
    let host = app.engine.script_host().unwrap();
    host.set_breakpoints("scripts/game.bs", &[4]).unwrap();
    app.tick(DEFAULT_FIXED_DT);
    assert!(host.paused().is_some(), "the control: it stopped");
    assert!(app.engine.is_frozen());
    let shell = field(&app, "shell", "frames");
    for _ in 0..3 {
        app.tick(DEFAULT_FIXED_DT);
    }
    assert_eq!(field(&app, "shell", "frames"), shell + 3, "the editor runs");

    host.set_breakpoints("scripts/game.bs", &[]).unwrap();
    host.resume(StepMode::Continue);
    assert!(!app.engine.is_frozen());
    assert_eq!(
        field(&app, "game", "frames"),
        1,
        "the game held: only the stopped call finished"
    );
    app.tick(DEFAULT_FIXED_DT);
    assert_eq!(field(&app, "game", "frames"), 2, "it goes on");
}

#[test]
fn a_rebuild_for_the_debugger_is_no_reload_to_the_script() {
    let (_dir, mut app) = booted();
    let host = app.engine.script_host().unwrap();
    host.set_breakpoints("scripts/game.bs", &[4]).unwrap();
    assert_eq!(field(&app, "game", "reloads"), 0, "breakpoints set");
    host.set_breakpoints("scripts/game.bs", &[]).unwrap();
    assert_eq!(field(&app, "game", "reloads"), 0, "breakpoints cleared");
    app.tick(DEFAULT_FIXED_DT);
    host.reload(&["scripts/game.bs"]).unwrap();
    assert_eq!(field(&app, "game", "reloads"), 1, "the control: a reload");
}

const WAITER: &str = "pub class Game { node: Node, pub reloads: int }
impl Game {
    pub fn init() {
        self.node.call(\"wait\");
    }
    pub async fn wait() {
        await task::seconds(60.0);
    }
    pub fn on_hot_reload() {
        self.reloads = self.reloads + 1;
    }
}
";

#[test]
fn a_rebuild_that_ends_a_task_tells_the_script_it_ran_in() {
    let (_dir, mut app) = booted_with(SHELL, WAITER);
    let host = app.engine.script_host().unwrap();
    app.tick(DEFAULT_FIXED_DT);
    host.set_profiling(true);
    app.tick(DEFAULT_FIXED_DT);
    app.tick(DEFAULT_FIXED_DT);
    assert_eq!(
        field(&app, "game", "reloads"),
        1,
        "the wait ended with the rebuild, and the script may start it again"
    );
    host.set_profiling(false);
    app.tick(DEFAULT_FIXED_DT);
    app.tick(DEFAULT_FIXED_DT);
    assert_eq!(field(&app, "game", "reloads"), 1, "no task ran this time");
}

// A stop's call lives in its instance's memory, so a reload of any file of
// that instance waits until the call goes on, and its script hears it then.
#[test]
fn a_reload_waits_for_the_stop_it_would_end() {
    let (dir, mut app) = booted();
    app.engine.set_debug_scope(Some(node(&app, "game")));
    let host = app.engine.script_host().unwrap();
    host.set_breakpoints("scripts/game.bs", &[4]).unwrap();
    app.tick(DEFAULT_FIXED_DT);
    assert!(host.paused().is_some(), "the control: it stopped");

    let edited = GAME.replace("self.frames + 1", "self.frames + 100");
    std::fs::write(dir.path().join("scripts/game.bs"), edited).unwrap();
    host.reload(&["scripts/game.bs"]).unwrap();
    assert!(host.paused().is_some(), "the stop holds through the reload");

    host.set_breakpoints("scripts/game.bs", &[]).unwrap();
    host.resume(StepMode::Continue);
    app.tick(DEFAULT_FIXED_DT);
    assert!(host.paused().is_none());
    assert_eq!(field(&app, "game", "reloads"), 1, "it lands once it may");
    assert_eq!(field(&app, "game", "frames"), 101, "the new code runs");
}

// A game's script read from outside the project is a unit of the instance
// beside it: stopping it parks nothing of the editor's, and a debugger's
// probes rebuild only that instance.
#[test]
fn a_file_from_outside_the_project_stops_beside_it() {
    let (_dir, mut app) = booted();
    let game = tempfile::tempdir().unwrap();
    let root = game.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("scripts")).unwrap();
    let outside = root.join("scripts/visitor.bs");
    std::fs::write(
        &outside,
        GAME.replace("Game", "Visitor")
            .replace("frames + 1", "frames + 2"),
    )
    .unwrap();
    balaur::file_api::add_root(&app.engine, &root);
    let path = outside.to_string_lossy().into_owned();
    let host = app.engine.script_host().unwrap();
    let visitor = node(&app, "game");
    app.engine.set_debug_scope(Some(visitor));
    host.attach_with_props(balaur::node_id_of(visitor), &path, &[])
        .unwrap();
    app.tick(DEFAULT_FIXED_DT);
    assert_eq!(field(&app, "game", "frames"), 2, "it runs");

    let shell = field(&app, "shell", "frames");
    assert_eq!(host.set_breakpoints(&path, &[4]).unwrap(), [4]);
    assert_eq!(field(&app, "game", "frames"), 2, "carried across");
    app.tick(DEFAULT_FIXED_DT);
    let stop = host.paused().expect("it stopped in its own instance");
    // A stop names its file by the host's key, forward slashes on Windows too.
    let key = path.replace('\\', "/");
    assert_eq!((stop.path.as_str(), stop.line), (key.as_str(), 4));
    for _ in 0..2 {
        app.tick(DEFAULT_FIXED_DT);
    }
    assert_eq!(
        field(&app, "shell", "frames"),
        shell + 3,
        "the shell runs on"
    );

    host.set_breakpoints(&path, &[]).unwrap();
    host.resume(StepMode::Continue);
    assert!(host.paused().is_none());
    assert_eq!(field(&app, "game", "frames"), 4);
}

const STOPPED: &str = "pub class Game { node: Node, pub frames: int }
impl Game {
    pub async fn begin() {
        await task::frames(1);
        self.frames = 1;
        await task::frames(600);
        self.frames = 2;
    }
}
";

/// `STOPPED` loaded, with its `begin` parked at the line after its first wait.
fn stopped_in_a_task() -> (tempfile::TempDir, App) {
    let (dir, mut app) = booted_with(SHELL, STOPPED);
    let game = node(&app, "game");
    app.engine.set_debug_scope(Some(game));
    let host = app.engine.script_host().unwrap();
    host.set_breakpoints("scripts/game.bs", &[5]).unwrap();
    host.call_on(balaur::node_id_of(game), "begin", &[]);
    for _ in 0..3 {
        app.tick(DEFAULT_FIXED_DT);
    }
    let stop = host.paused().expect("the control: it stopped in the task");
    assert_eq!(stop.line, 5);
    (dir, app)
}

// A stop holds the task it is in, so a script taken off its node meanwhile
// finds no task to end: the task ends as the stop lets it go.
#[test]
fn a_task_whose_script_left_its_node_under_a_stop_ends_as_it_goes_on() {
    balaur_core::logbuf::capture_for_test();
    let (_dir, mut app) = stopped_in_a_task();
    let host = app.engine.script_host().unwrap();
    host.detach(balaur::node_id_of(node(&app, "game")));
    host.resume(StepMode::Continue);
    for _ in 0..3 {
        app.tick(DEFAULT_FIXED_DT);
    }
    let errors: Vec<_> = balaur_core::logbuf::heard()
        .into_iter()
        .filter(|e| e.level == "error")
        .collect();
    assert!(errors.is_empty(), "{errors:#?}");
    assert!(host.paused().is_none());
}

// The same script put on the node again under the stop is another instance:
// what the stop held of the first neither runs in it nor becomes its state.
#[test]
fn a_script_attached_again_under_a_stop_keeps_nothing_of_the_stopped_call() {
    let (_dir, mut app) = stopped_in_a_task();
    let host = app.engine.script_host().unwrap();
    host.attach_with_props(
        balaur::node_id_of(node(&app, "game")),
        "scripts/game.bs",
        &[],
    )
    .unwrap();
    host.set_breakpoints("scripts/game.bs", &[]).unwrap();
    host.resume(StepMode::Continue);
    for _ in 0..3 {
        app.tick(DEFAULT_FIXED_DT);
    }
    assert!(host.paused().is_none());
    assert_eq!(field(&app, "game", "frames"), 0);
}

// A stop is said with where it is, and the script going on is said once,
// with nil, under a name of its own.
#[test]
fn a_stop_and_the_resume_after_it_are_two_events() {
    let (_dir, mut app) = booted();
    app.engine.set_debug_scope(Some(node(&app, "game")));
    let ear = node(&app, "shell");
    for name in [
        balaur_core::events::DEBUGGER_STOPPED,
        balaur_core::events::DEBUGGER_RESUMED,
    ] {
        balaur_core::events::subscribe(&app.engine, ear, name, None, balaur_script::Value::Nil);
    }
    let heard = |app: &App, name: &str| balaur_core::events::delivered(&app.engine, name);
    let host = app.engine.script_host().unwrap();
    host.set_breakpoints("scripts/game.bs", &[4]).unwrap();
    app.tick(DEFAULT_FIXED_DT);
    assert!(host.paused().is_some(), "the control: it stopped");
    app.tick(DEFAULT_FIXED_DT);
    let stopped = heard(&app, balaur_core::events::DEBUGGER_STOPPED);
    assert!(
        matches!(stopped.as_slice(), [Value::Map(_)]),
        "where it stopped: {stopped:?}"
    );
    assert!(heard(&app, balaur_core::events::DEBUGGER_RESUMED).is_empty());

    host.set_breakpoints("scripts/game.bs", &[]).unwrap();
    host.resume(StepMode::Continue);
    balaur_core::events::resumed(&app.engine);
    app.tick(DEFAULT_FIXED_DT);
    assert_eq!(
        heard(&app, balaur_core::events::DEBUGGER_RESUMED),
        [Value::Nil]
    );
    assert!(heard(&app, balaur_core::events::DEBUGGER_STOPPED).is_empty());
    app.tick(DEFAULT_FIXED_DT);
    assert!(
        heard(&app, balaur_core::events::DEBUGGER_RESUMED).is_empty(),
        "said once"
    );
}

const CLOCKED: &str = "pub class Clocked { node: Node, pub now: float }
impl Clocked {
    pub fn update(dt: float) {
        self.now = time::unix_time();
    }
}
";

/// When a recording here says the clock read: long before the run replaying it.
const RECORDED_AT: f64 = 1000.0;

fn now_of(app: &App, id: &str) -> f64 {
    let host = app.engine.script_host().unwrap();
    match host.script_field(balaur::node_id_of(node(app, id)), "now") {
        Some(Value::Num(n)) => n,
        other => panic!("{id}.now is {other:?}"),
    }
}

// A replay feeds the game the time its recording read. The tool driving it,
// outside the subtree the debugger was told to, reads the machine's.
#[test]
fn a_replayed_game_reads_its_recorded_clock_and_the_tool_around_it_the_machines() {
    let (dir, mut app) = booted_with(
        &CLOCKED.replace("Clocked", "Shell"),
        &CLOCKED.replace("Clocked", "Game"),
    );
    app.engine.set_debug_scope(Some(node(&app, "game")));
    let path = dir.path().join("clock.blr");
    balaur::replay::start_recording(&app.engine, &path, ".", "", false).unwrap();
    for _ in 0..4 {
        app.tick(DEFAULT_FIXED_DT);
    }
    balaur::replay::stop_recording(&app.engine, "stop").unwrap();
    let mut session = balaur::replay::Session::read(&path).unwrap();
    for frame in &mut session.frames {
        frame.sources.insert(
            "wall_clock".into(),
            serde_json::json!({ "unix_time": RECORDED_AT }),
        );
    }

    balaur::replay::begin(&app.engine, session);
    balaur::replay::play(&app.engine);
    // A recorded frame, fed as a window's loop feeds one.
    app.advance(DEFAULT_FIXED_DT);
    #[allow(
        clippy::disallowed_methods,
        reason = "the machine's clock is what the tool is meant to read"
    )]
    let machine = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs_f64();
    assert!(
        (now_of(&app, "game") - RECORDED_AT).abs() < 1e-9,
        "the game reads the recorded clock: {}",
        now_of(&app, "game")
    );
    assert!(
        (now_of(&app, "shell") - machine).abs() < 60.0,
        "the tool reads the machine's: {}",
        now_of(&app, "shell")
    );
}
