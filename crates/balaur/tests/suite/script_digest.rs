//! The digest of a run covers what its scripts hold, and the one two machines
//! of a match compare does not.

#![cfg(any(feature = "bs", feature = "bs-jit"))]

use super::bs::{booted, one_script, ticked};
use balaur::{App, digest, replay};

/// Keeps a count nothing else shows, a node, and closes the
/// recording from inside its own call.
const KEEPER: &str = "pub class Keeper { node: Node, count: int, held: Node?, stops: bool }
impl Keeper {
    pub fn init() {
        self.held = self.node;
    }
    pub fn fixed_update(dt: float) {
        self.count += 1;
        if self.stops && self.count == 3 {
            replay::stop(\"enough\");
        }
    }
    pub fn add(by: int) {
        self.count += by;
    }
    pub fn stop_at_three() {
        self.stops = true;
    }
}
";

fn project() -> tempfile::TempDir {
    one_script("Keeper", KEEPER)
}

fn keeper(app: &App) -> balaur::hecs::Entity {
    balaur_core::scene::find_node(&app.engine.world(), app.engine.root(), "Keeper").unwrap()
}

fn call(app: &App, method: &str, args: &[balaur_script::Value]) {
    let host = app.engine.script_host().unwrap();
    host.call_on(balaur::node_id_of(keeper(app)), method, args);
}

#[test]
fn a_variable_no_node_shows_moves_the_runs_digest_and_is_named() {
    let dir = project();
    let app = booted(dir.path());
    let (before, peers) = (
        digest::entries(&app.engine),
        digest::peer_digest(&app.engine),
    );
    call(&app, "add", &[balaur_script::Value::Int(5)]);
    let after = digest::entries(&app.engine);

    assert_ne!(digest::fold(&before), digest::fold(&after));
    let parted = digest::first_divergence(&before, &after).unwrap();
    assert!(parted.starts_with("scripts/keeper/count:"), "{parted}");
    assert_eq!(
        digest::peer_digest(&app.engine),
        peers,
        "a match compares no script variable"
    );
}

#[test]
fn a_node_a_script_holds_digests_by_its_id() {
    let dir = project();
    let first = digest::digest(&booted(dir.path()).engine);
    let mut config = balaur::AppConfig::dev(dir.path().to_string_lossy().as_ref());
    config.watch = false;
    let mut app = balaur::standard_app(config).unwrap();
    // Every entity the scene makes lands elsewhere than in the first run.
    app.engine.spawn((0_u8,));
    app.load_project().unwrap();
    assert_eq!(digest::digest(&app.engine), first);
}

#[test]
fn a_script_under_a_local_node_is_left_out() {
    let dir = project();
    let app = booted(dir.path());
    let tags = balaur_core::scene::Tags(vec![digest::TAG_LOCAL.to_string()]);
    app.engine.insert(keeper(&app), (tags,)).unwrap();
    let before = digest::digest(&app.engine);
    call(&app, "add", &[balaur_script::Value::Int(5)]);
    assert_eq!(digest::digest(&app.engine), before);
}

#[test]
fn a_script_may_close_the_recording_it_is_in() {
    let dir = project();
    let mut app = booted(dir.path());
    let file = dir.path().join("kept.blr");
    replay::start_recording(&app.engine, &file, "fixture", "", true).unwrap();
    call(&app, "stop_at_three", &[]);
    ticked(&mut app, 5);
    let session = replay::Session::read(&file).unwrap();
    let trailer = session.trailer.expect("closed from inside the call");
    assert_eq!(trailer.reason, "enough");
    assert!(trailer.digest.is_some());
}
