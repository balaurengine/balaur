//! Two engines in one process play a match over loopback, driven by the
//! scripts a game would write: one hosts, one joins, both load the arena,
//! and every settled tick digests the same on both.

use std::time::{Duration, Instant};

use balaur::{App, AppConfig};
use balaur_multiplayer::{MultiplayerState, State};
use balaur_script::Value;

const PROJECT: &str = "[application]\nname = \"mp\"\nmain_scene = \"lobby.toml\"\n\n[multiplayer]\nscene = \"arena.toml\"\n";

const LOBBY: &str = r#"
[[nodes]]
id = "n_lobby"
name = "Lobby"
script = { source = "scripts/lobby.bs" }
"#;

const LOBBY_SCRIPT: &str = r#"
pub class Lobby { node: Node, pub bots: [int] }
impl Lobby {
    pub fn add_bots(count: int) {
        for _ in 0..count {
            self.bots.push(multiplayer::add_bot("bot").or(-1));
        }
    }

    pub fn host_match(transport: str) {
        multiplayer::host(multiplayer::HostOptions { transport: transport, name: "host" });
    }

    pub fn start_match() {
        multiplayer::start();
    }

    pub fn join_match(url: str, hash: any) {
        multiplayer::join(url, multiplayer::JoinOptions { cert_hash: hash, name: "guest" });
    }

    pub fn leave_lobby() {
        multiplayer::leave();
    }
}
"#;

// Each slot pushes its own marker by the input it sent. The view follows
// this machine's marker, so it differs per machine and is tagged local.
const ARENA: &str = r#"
[[nodes]]
id = "n_arena"
name = "Arena"
script = { source = "scripts/arena.bs" }

[[nodes]]
id = "n_p0"
name = "P0"
parent = "n_arena"
transform = { position = [0.0, 0.0, 0.0] }

[[nodes]]
id = "n_p1"
name = "P1"
parent = "n_arena"
transform = { position = [0.0, 1.0, 0.0] }

[[nodes]]
id = "n_view"
name = "View"
parent = "n_arena"
tags = ["local"]
transform = { position = [0.0, 0.0, 0.0] }
"#;

const ARENA_SCRIPT: &str = r#"
pub class Arena { node: Node, view: Node }
impl Arena {
    pub fn init() {
        self.view = self.node.get_node("View");
    }

    pub fn fixed_update(dt: float) {
        let me = multiplayer::local_player().or(0);
        multiplayer::set_input(multiplayer::tick() % 5 + me * 10);
        for slot in [0, 1] {
            let step = rollback::input(slot);
            if step.kind() == "int" {
                let marker = self.node.get_node("P{slot}");
                let at = marker.transform.position;
                marker.transform.position = vec3(at.x + step.as_int() * 0.01, at.y, at.z);
            }
        }
        let mine = self.node.get_node("P{me}");
        self.view.transform.position = mine.transform.position;
    }

    pub fn leave_match() {
        multiplayer::leave();
    }
}
"#;

fn project() -> tempfile::TempDir {
    project_with(ARENA_SCRIPT)
}

fn project_with(arena_script: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("scripts")).unwrap();
    for (path, text) in [
        ("project.toml", PROJECT),
        ("lobby.toml", LOBBY),
        ("arena.toml", ARENA),
        ("scripts/lobby.bs", LOBBY_SCRIPT),
        ("scripts/arena.bs", arena_script),
    ] {
        std::fs::write(root.join(path), text).unwrap();
    }
    dir
}

fn boot(dir: &tempfile::TempDir) -> App {
    let mut app = balaur::standard_app(AppConfig {
        watch: false,
        ..AppConfig::dev(dir.path())
    })
    .unwrap();
    app.load_project().unwrap();
    app.advance(1.0 / 60.0);
    app
}

fn call(app: &App, method: &str, args: &[Value]) {
    app.engine
        .script_host()
        .unwrap()
        .call_all_with(method, args);
}

fn state(app: &App) -> std::rc::Rc<std::cell::RefCell<MultiplayerState>> {
    app.engine.resource::<MultiplayerState>()
}

/// Frame both apps until `done` says so, saying where each stood if not. A
/// loaded machine plays slowly but keeps moving, so a match fails once nothing
/// moved for a while, or once it moved for far longer than any machine needs.
#[allow(
    clippy::disallowed_methods,
    reason = "a test's stall window, not simulation"
)]
fn run(apps: &mut [&mut App], what: &str, done: impl Fn(&[&mut App]) -> bool) {
    let started = Instant::now();
    let mut seen = progress(apps);
    let mut moved_at = started;
    while !done(apps) {
        assert!(
            moved_at.elapsed() < Duration::from_secs(30),
            "stalled waiting until {what}\n{}",
            standing(apps)
        );
        assert!(
            started.elapsed() < Duration::from_secs(600),
            "moving but never {what}\n{}",
            standing(apps)
        );
        for app in apps.iter_mut() {
            app.advance(1.0 / 60.0);
        }
        let now = progress(apps);
        if now != seen {
            seen = now;
            moved_at = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Each machine's state and settled tick: what moves while a match does.
fn progress(apps: &[&mut App]) -> Vec<(&'static str, u64)> {
    apps.iter()
        .map(|app| {
            let state = state(app);
            let state = state.borrow();
            let tick = state.session().map_or(0, balaur::NetSession::tick);
            (state.state().name(), tick)
        })
        .collect()
}

/// Each machine's state, tick and links, then the engine's last log lines.
fn standing(apps: &[&mut App]) -> String {
    let mut lines = Vec::new();
    for (at, app) in apps.iter().enumerate() {
        let state = state(app);
        let state = state.borrow();
        let peers = state.session().map_or_else(
            || String::from("no session"),
            |net| {
                (0..net.link_states().len())
                    .map(|link| {
                        format!(
                            "{:?}, silent {:?}s",
                            net.link_states()[link],
                            net.silent_for(link)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("; ")
            },
        );
        let tick = state.session().map_or(0, balaur::NetSession::tick);
        lines.push(format!(
            "machine {at}: {} at tick {tick}, lead {:?}: {peers}",
            state.state().name(),
            state.session().map(balaur::NetSession::lead)
        ));
    }
    let told = balaur::logbuf::recent(200)
        .into_iter()
        .filter(|entry| matches!(entry.level.as_str(), "info" | "warn" | "error"));
    for entry in told {
        let fields: Vec<String> = entry
            .fields
            .iter()
            .filter(|(key, _)| !key.starts_with("log."))
            .map(|(key, value)| format!("{key}={value}"))
            .collect();
        lines.push(format!(
            "{} {}: {} {}",
            entry.level,
            entry.tag,
            entry.message,
            fields.join(" ")
        ));
    }
    lines.join("\n")
}

fn tick(app: &App) -> u64 {
    state(app)
        .borrow()
        .session()
        .map_or(0, balaur::NetSession::tick)
}

/// Two machines in a match, and the projects they run.
struct Pair {
    host: App,
    guest: App,
    _dirs: (tempfile::TempDir, tempfile::TempDir),
}

/// Host and join over `transport`, then play until both are well past tick
/// 150, and compare every tick both have settled.
fn play(transport: &str) -> Pair {
    let Pair {
        mut host,
        mut guest,
        _dirs: dirs,
    } = start(transport, (ARENA_SCRIPT, ARENA_SCRIPT));
    run(&mut [&mut host, &mut guest], "both pass tick 150", |apps| {
        apps.iter().all(|app| tick(app) > 150)
    });
    compare(&host, &guest);
    // This thread's own lines: the tests of this binary share the ring, and
    // one that desyncs on purpose logs an error there.
    let errors: Vec<_> = balaur::logbuf::heard()
        .into_iter()
        .filter(|entry| entry.level.eq_ignore_ascii_case("error"))
        .map(|entry| entry.message)
        .collect();
    assert!(errors.is_empty(), "the match logged errors: {errors:#?}");
    for app in [&host, &guest] {
        assert!(
            position(app, "n_p0")[0] > 1.0,
            "the host's input moved its marker"
        );
        assert!(
            position(app, "n_p1")[0] > 1.0,
            "the guest's input moved its marker"
        );
    }
    let apart = (position(&host, "n_view")[1] - position(&guest, "n_view")[1]).abs();
    assert!(
        apart > 0.5,
        "each machine's local view follows its own marker"
    );
    Pair {
        host,
        guest,
        _dirs: dirs,
    }
}

/// Host and join over `transport`, each machine running its own arena
/// script, until both play.
fn start(transport: &str, arenas: (&str, &str)) -> Pair {
    balaur::logbuf::capture_for_test();
    let dirs = (project_with(arenas.0), project_with(arenas.1));
    let mut host = boot(&dirs.0);
    let mut guest = boot(&dirs.1);
    call(&host, "host_match", &[Value::Str(transport.into())]);
    let (url, hash) = state(&host)
        .borrow()
        .address()
        .expect("the host is listening");
    call(
        &guest,
        "join_match",
        &[Value::Str(url), hash.map_or(Value::Nil, Value::text)],
    );
    run(&mut [&mut host, &mut guest], "both play", |apps| {
        apps.iter()
            .all(|app| state(app).borrow().state() == State::Playing && tick(app) > 1)
    });
    assert_eq!(state(&host).borrow().local(), Some(0));
    assert_eq!(state(&guest).borrow().local(), Some(1));
    Pair {
        host,
        guest,
        _dirs: dirs,
    }
}

/// Every tick both machines settled digests the same, and neither saw a
/// desync.
fn compare(host: &App, guest: &App) {
    let (host, guest) = (state(host), state(guest));
    let (host, guest) = (host.borrow(), guest.borrow());
    let (ours, theirs) = (host.session().unwrap(), guest.session().unwrap());
    assert_eq!(ours.desync(), None, "the host saw a desync");
    assert_eq!(theirs.desync(), None, "the guest saw a desync");
    let mut compared = 0;
    // A tick a late input has marked to run again digests stale until it does.
    let fresh = [ours.tick(), theirs.tick()]
        .into_iter()
        .chain(ours.session().rerun_from())
        .chain(theirs.session().rerun_from())
        .min()
        .unwrap_or(0);
    for at in 1..fresh {
        if !(ours.session().confirmed(at) && theirs.session().confirmed(at)) {
            continue;
        }
        if let (Some(a), Some(b)) = (ours.session().digest_at(at), theirs.session().digest_at(at)) {
            assert_eq!(a, b, "the machines first disagree on tick {at}");
            compared += 1;
        }
    }
    assert!(compared > 4, "only {compared} ticks were comparable");
}

/// Where the node with stable id `id` is.
fn position(app: &App, id: &str) -> [f32; 3] {
    let world = app.engine.world();
    let node = balaur::ids::find(&world, app.engine.root(), id).expect("the arena loaded");
    let at = world.get::<&balaur::Transform>(node).unwrap().position;
    [at.x, at.y, at.z]
}

#[test]
fn a_hosted_match_plays_the_same_on_both_machines_over_a_websocket() {
    let _ = play("websocket");
}

#[test]
fn a_hosted_match_plays_the_same_on_both_machines_over_quic() {
    let _ = play("webtransport");
}

// The guest's arena moves a marker no tag keeps out of the digest, so the two
// machines disagree; each script hears it once, as `on_multiplayer_event`.
const DRIFTING_ARENA_SCRIPT: &str = r#"
const MULTIPLAYER_EVENT: str = "multiplayer_event";

pub class Arena { node: Node }
impl Arena {
    pub fn init() {
        events::listen(self.node, MULTIPLAYER_EVENT);
    }

    pub fn fixed_update(dt: float) {
        let me = multiplayer::local_player().or(0);
        multiplayer::set_input(me);
        let marker = self.node.get_node("P0");
        let at = marker.transform.position;
        marker.transform.position = vec3(at.x + me * 0.5, at.y, at.z);
    }

    pub fn on_multiplayer_event(e: any) {
        if e["kind"] == multiplayer::EVENT_DESYNC {
            let me = multiplayer::local_player().or(0);
            let tick = e["tick"];
            log::info("player {me} heard a desync at tick {tick}");
        }
    }
}
"#;

/// What each machine's script logged hearing about a desync, by machine.
fn desyncs_heard() -> Vec<String> {
    let mut heard: Vec<String> = balaur::logbuf::heard()
        .into_iter()
        .filter(|entry| entry.tag == "script" && entry.message.contains("heard a desync"))
        .map(|entry| entry.message)
        .collect();
    heard.sort();
    heard
}

#[test]
fn a_desync_reaches_each_script_once() {
    let Pair {
        mut host,
        mut guest,
        _dirs,
    } = start("websocket", (DRIFTING_ARENA_SCRIPT, DRIFTING_ARENA_SCRIPT));
    run(&mut [&mut host, &mut guest], "both hear a desync", |_| {
        let heard = desyncs_heard();
        ["player 0", "player 1"]
            .iter()
            .all(|who| heard.iter().any(|line| line.starts_with(who)))
    });
    let at = tick(&host).max(tick(&guest));
    run(&mut [&mut host, &mut guest], "both play on", |apps| {
        apps.iter().all(|app| tick(app) > at + 60)
    });

    let heard = desyncs_heard();
    let (ours, theirs) = (desync_tick(&host), desync_tick(&guest));
    assert_eq!(ours, theirs, "both machines name the same tick");
    assert_eq!(
        heard,
        [
            format!("player 0 heard a desync at tick {ours}"),
            format!("player 1 heard a desync at tick {ours}"),
        ],
        "each script heard it once, sorted by machine"
    );
    let errors: Vec<_> = balaur::logbuf::heard()
        .into_iter()
        .filter(|entry| entry.level.eq_ignore_ascii_case("error"))
        .map(|entry| entry.message)
        .collect();
    assert!(
        errors.iter().all(|message| message.contains("desynced")),
        "nothing but the desync was an error: {errors:#?}"
    );
    assert!(!errors.is_empty(), "the session logged the desync");
}

/// The tick a machine's session says the machines first disagreed on.
fn desync_tick(app: &App) -> u64 {
    let state = state(app);
    let state = state.borrow();
    state
        .session()
        .and_then(balaur::NetSession::desync)
        .expect("the session saw it")
        .tick
}

#[test]
fn a_player_leaving_is_played_as_absent() {
    let Pair {
        mut host,
        mut guest,
        _dirs,
    } = play("websocket");
    call(&guest, "leave_match", &[]);
    run(&mut [&mut host, &mut guest], "the guest is idle", |apps| {
        state(apps[1]).borrow().state() == State::Idle
    });
    run(
        &mut [&mut host],
        "the host marks the guest absent",
        |apps| {
            let host = state(apps[0]);
            let host = host.borrow();
            host.session()
                .is_some_and(|net| !net.session().is_present(1, net.tick()))
        },
    );
    let before = tick(&host);
    run(&mut [&mut host], "the host plays on alone", |apps| {
        tick(apps[0]) > before + 30
    });
}

#[test]
fn starting_outside_a_lobby_leaves_a_machine_where_it_is() {
    let dir = project();
    let mut app = boot(&dir);
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let url = Value::Str(format!("ws://127.0.0.1:{port}"));
    call(&app, "join_match", &[url, Value::Nil]);
    let joining = state(&app).borrow().state();
    assert_eq!(joining, State::Connecting, "the control: it is dialing");
    call(&app, "start_match", &[]);
    assert_eq!(state(&app).borrow().state(), joining);
    app.tick(1.0 / 60.0);
}

// A lobby waits on the wall clock and a match steps on it, so either is owed
// its frames by a loop that would otherwise sleep.
#[test]
fn a_machine_in_a_lobby_keeps_a_sleeping_loop_awake_until_it_leaves() {
    let dir = project();
    let app = boot(&dir);
    let pends = || balaur::rest::pending_names(&app.engine).contains(&"multiplayer");
    assert!(!pends(), "an idle machine asks for no frames");

    call(&app, "host_match", &[Value::Str("websocket".into())]);
    assert!(
        state(&app).borrow().address().is_some(),
        "the control: it hosts"
    );
    assert!(pends());

    call(&app, "leave_lobby", &[]);
    assert_eq!(state(&app).borrow().state(), State::Idle);
    assert!(!pends(), "left, it is idle again");
}

#[test]
fn a_host_seats_a_bot_in_the_next_free_slot_until_the_lobby_is_full() {
    let dir = project();
    let app = boot(&dir);
    call(&app, "host_match", &[Value::Str("websocket".into())]);
    call(&app, "add_bots", &[Value::Int(2)]);
    let lobby = {
        let world = app.engine.world();
        balaur_core::ids::find(&world, app.engine.root(), "n_lobby").unwrap()
    };
    let bots = app
        .engine
        .script_host()
        .unwrap()
        .script_field(balaur::node_id_of(lobby), "bots");
    assert_eq!(
        bots,
        Some(Value::List(vec![Value::Int(1), Value::Int(-1)])),
        "slot 1 for the first, none past the two players"
    );
    call(&app, "leave_lobby", &[]);
}
