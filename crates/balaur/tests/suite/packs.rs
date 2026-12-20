//! Named packs: a switch to a scene waits for the packs it needs, what comes
//! in is served, and what does not come in is said and can be asked again.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use balaur::packs::{self, Delivery, Load, NamedPack, NamedPacks, OpenFn, PACKS};
use balaur::project::ProjectFiles;
use balaur::{App, AppConfig, DEFAULT_FIXED_DT, Pack, digest, replay, standard_app};
use balaur_core::{scene, scene_switch};

const LATER: &str = "later.toml";
const FAR: &str = "art/far.txt";
const FILE: &str = "game.bpak.far";

fn far(text: &[u8]) -> Pack {
    let mut pack = Pack::default();
    pack.assets.insert(FAR.into(), text.to_vec());
    pack
}

/// A game whose `later.toml` needs the pack `far`.
fn game(load: Load) -> Pack {
    let mut pack = Pack {
        manifest: "[application]\nname = \"pieces\"\nmain_scene = \"main.toml\"\n".into(),
        ..Pack::default()
    };
    for (key, id, name) in [("main.toml", "first", "First"), (LATER, "later", "Later")] {
        let text = format!("[[nodes]]\nid = \"{id}\"\nname = \"{name}\"\n");
        pack.scenes.insert(key.into(), text);
    }
    let list = NamedPacks {
        packs: vec![NamedPack {
            name: "far".into(),
            file: FILE.into(),
            load,
            digest: far(b"far").digest(),
            holds: vec!["art/**".into()],
            scenes: [LATER.to_string()].into(),
            ..NamedPack::default()
        }],
    };
    pack.assets.insert(PACKS.into(), list.written().unwrap());
    pack
}

/// The deliveries the game asked for, for a test to answer when it likes.
type Asked = Rc<RefCell<Vec<Delivery>>>;

fn held() -> (Asked, OpenFn) {
    let asked = Asked::default();
    let kept = asked.clone();
    let open: OpenFn = Rc::new(move |file: &str, delivery| {
        assert_eq!(file, FILE);
        kept.borrow_mut().push(delivery);
    });
    (asked, open)
}

fn booted(load: Load, open: OpenFn) -> App {
    let mut app = standard_app(AppConfig::packed(game(load)).with_packs(open)).unwrap();
    app.load_project().unwrap();
    app
}

fn bring(asked: &Asked, text: &[u8]) {
    let delivery = asked.borrow_mut().pop().expect("the game asked");
    delivery.done(Ok(std::sync::Arc::new(far(text).encode())));
}

fn shows(app: &App, name: &str) -> bool {
    scene::find_node(&app.engine.world(), app.engine.root(), name).is_some()
}

fn read(app: &App) -> anyhow::Result<Vec<u8>> {
    app.engine.resource::<ProjectFiles>().borrow().read(FAR)
}

fn ticks(app: &mut App, count: usize) {
    for _ in 0..count {
        app.tick(DEFAULT_FIXED_DT);
    }
}

#[test]
fn a_switch_waits_for_the_pack_its_scene_needs() {
    for load in [Load::Background, Load::Request] {
        let (asked, open) = held();
        let mut app = booted(load, open);
        assert_eq!(asked.borrow().len(), usize::from(load == Load::Background));
        scene_switch::request(&app.engine, LATER);
        ticks(&mut app, 3);
        assert!(shows(&app, "First") && !shows(&app, "Later"));
        let why = read(&app).unwrap_err().to_string();
        assert!(why.contains("packs::load(\"far\")"), "{why}");
        assert_eq!(asked.borrow().len(), 1, "one ask, however many wait");
        bring(&asked, b"far");
        ticks(&mut app, 1);
        assert!(shows(&app, "Later"), "the switch goes ahead with its pack");
        assert_eq!(read(&app).unwrap(), b"far");
        assert!(packs::loaded(&app.engine, "far").unwrap());
    }
}

#[test]
fn a_pack_the_start_needs_is_there_before_the_first_scene() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(FILE), far(b"far").encode()).unwrap();
    let app = booted(Load::Start, packs::beside(dir.path().into()));
    assert_eq!(read(&app).unwrap(), b"far");
    std::fs::remove_file(dir.path().join(FILE)).unwrap();
    let config = AppConfig::packed(game(Load::Start)).with_packs(packs::beside(dir.path().into()));
    let why = format!(
        "{:#}",
        standard_app(config).err().expect("no pack, no game")
    );
    assert!(why.contains("'far'"), "{why}");
}

#[test]
fn a_pack_of_another_export_is_refused_and_the_next_ask_tries_again() {
    let (asked, open) = held();
    let mut app = booted(Load::Request, open);
    scene_switch::request(&app.engine, LATER);
    ticks(&mut app, 1);
    bring(&asked, b"older");
    ticks(&mut app, 2);
    assert!(shows(&app, "First") && !shows(&app, "Later"));
    assert!(read(&app).is_err());
    scene_switch::request(&app.engine, LATER);
    ticks(&mut app, 1);
    bring(&asked, b"far");
    ticks(&mut app, 1);
    assert!(shows(&app, "Later"));
}

#[test]
fn a_run_from_the_sources_has_the_packs_it_declares_and_no_others() {
    let files: BTreeMap<&str, &str> = [
        (
            "project.toml",
            "[application]\nname = \"p\"\nmain_scene = \"main.toml\"\n[export.packs.far]\nfiles = [\"art/**\"]\nload = \"request\"\n",
        ),
        ("main.toml", "[[nodes]]\nid = \"first\"\nname = \"First\"\n"),
    ]
    .into();
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in files {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    let mut app = standard_app(AppConfig::dev(dir.path())).unwrap();
    app.load_project().unwrap();
    assert!(packs::loaded(&app.engine, "far").unwrap());
    let why = packs::load(&app.engine, "near").unwrap_err().to_string();
    assert!(why.contains("'near'") && why.contains("far"), "{why}");
}

// `[override.web.export.packs.near]` can leave a pack out of one target, whose
// scripts ask for it all the same.
#[test]
fn an_export_that_cut_no_such_pack_has_what_it_would_hold() {
    let mut pack = game(Load::Request);
    pack.manifest
        .push_str("[export.packs.near]\n[export.packs.far]\nload = \"request\"\n");
    let mut app = standard_app(AppConfig::packed(pack)).unwrap();
    app.load_project().unwrap();
    assert!(packs::loaded(&app.engine, "near").unwrap());
    packs::load(&app.engine, "near").unwrap();
    assert!(!packs::loaded(&app.engine, "far").unwrap());
    assert!(packs::load(&app.engine, "other").is_err());
}

// The recording says the tick a pack came in on: a replay whose own file opens
// at once still adds it there.
#[test]
fn a_replay_adds_a_pack_on_the_tick_the_recording_did() {
    const ASKED_AT: usize = 2;
    const IN_AT: usize = 6;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("kept.blr");
    let (asked, open) = held();
    let mut app = booted(Load::Request, open);
    replay::start_recording(&app.engine, &file, "fixture", "", true).unwrap();
    for tick in 0..10 {
        if tick == ASKED_AT {
            scene_switch::request(&app.engine, LATER);
        }
        if tick == IN_AT {
            bring(&asked, b"far");
        }
        app.tick(DEFAULT_FIXED_DT);
        assert_eq!(shows(&app, "Later"), tick >= IN_AT);
    }
    replay::stop_recording(&app.engine, "stop").unwrap();
    let session = replay::Session::read(&file).unwrap();

    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(FILE), far(b"far").encode()).unwrap();
    let mut app = booted(Load::Request, packs::beside(dir.path().into()));
    *app.engine.resource::<replay::ReplayMode>().borrow_mut() = replay::ReplayMode::Playing;
    for (tick, frame) in session.frames.iter().enumerate() {
        if tick == ASKED_AT {
            scene_switch::request(&app.engine, LATER);
        }
        replay::restore(&app.engine, &frame.sources);
        app.tick(DEFAULT_FIXED_DT);
        assert_eq!(shows(&app, "Later"), tick >= IN_AT, "tick {tick}");
        assert_eq!(Some(digest::digest(&app.engine).0), frame.digest);
    }
}
