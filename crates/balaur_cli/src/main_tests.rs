//! The command line's own helpers, tested apart from a run.

use crate::screen::{Screen, asked_scale, pixels, points};
use crate::{Display, joinable};
use balaur_core::devices::Device;
use std::path::{Path, PathBuf};

// The log buffer is the process's: one test's `clear` would wipe the error
// another is about to read, so every test that reads it holds this first.
static LOG: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub(crate) fn log_held() -> std::sync::MutexGuard<'static, ()> {
    LOG.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

// The editor joins `<root>/project.toml` by hand, which a `\\?\` path
// cannot open: Windows stops normalising one, so `/` is not a separator.
#[test]
fn a_canonical_windows_path_is_made_joinable() {
    assert_eq!(
        joinable(Path::new(r"\\?\D:\a\balaur\examples\hello")),
        PathBuf::from(r"D:\a\balaur\examples\hello")
    );
}

// `--scale` is the hidden display's to take: a window's display has its own.
#[test]
fn a_scale_is_an_offscreen_runs_alone() {
    let asked = |scale, display| asked_scale(scale, display).unwrap();
    assert!((asked(Some(3.0), Display::Offscreen) - 3.0).abs() < f32::EPSILON);
    assert!((asked(Some(3.0), Display::Windowed) - 1.0).abs() < f32::EPSILON);
    assert!((asked(Some(3.0), Display::Headless) - 1.0).abs() < f32::EPSILON);
    assert!((asked(None, Display::Offscreen) - 1.0).abs() < f32::EPSILON);
}

#[test]
fn a_scale_of_nothing_or_past_any_screen_is_refused() {
    for bad in [0.0, -2.0, 8.5, 1e9, f32::NAN, f32::INFINITY] {
        assert!(asked_scale(Some(bad), Display::Windowed).is_err(), "{bad}");
    }
}

// 1320 by 2868 pixels at three a point is a picture of a screen 440 by 956,
// and a side that does not divide is cut as the window cuts it.
#[test]
fn a_picture_is_of_a_screen_its_pixels_over_the_scale() {
    assert_eq!(points((1320, 2868), 3.0), (440, 956));
    assert_eq!(points((1001, 2001), 2.0), (500, 1000));
    assert_eq!(points((1, 1), 4.0), (1, 1));
    assert_eq!(pixels((393, 852), 3.0), (1179, 2556));
}

// `--size` is the picture whatever the window; with none the window is drawn
// at the scale, and a device previewed is as large as the picture shows it.
#[test]
fn a_screen_asked_for_is_the_picture_and_the_window_under_it() {
    let iphone = Device::named("iphone").unwrap();
    let poster = Screen {
        size: Some((1320, 2868)),
        device: Some(iphone),
        scale: 3.0,
    };
    assert_eq!(poster.window(iphone), (440, 956));
    assert_eq!(poster.framebuffer_of((393, 852)), (1320, 2868));
    let dense = Screen {
        size: None,
        device: Some(iphone),
        scale: 3.0,
    };
    assert_eq!(dense.window(iphone), (393, 852));
    assert_eq!(dense.framebuffer_of((393, 852)), (1179, 2556));
}

#[test]
fn a_plain_path_is_left_alone() {
    assert_eq!(
        joinable(Path::new("/Users/x/balaur/examples/hello")),
        PathBuf::from("/Users/x/balaur/examples/hello")
    );
}

/// The functions a script on `app` is offered under `module`.
#[cfg(all(feature = "editor", any(feature = "bs", feature = "bs-jit")))]
fn offered(app: &balaur::App, module: &str) -> Vec<String> {
    let prefix = format!("{module}::");
    let mut found: Vec<String> = balaur::script_bs::BsHost::of(&app.engine)
        .expect("a bs project has a bs host")
        .api()
        .functions
        .iter()
        .map(|function| function.key.clone())
        .filter(|key| key.starts_with(&prefix))
        .collect();
    found.sort();
    found
}

// `run` and `play` boot the standard app alone; `edit`, `check`, `export`
// and `api` add this binary's own modules to it.
#[cfg(all(feature = "editor", any(feature = "bs", feature = "bs-jit")))]
#[test]
fn a_game_run_is_offered_none_of_the_editor_s_modules() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"game\"\nmain_scene = \"main.toml\"\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("main.toml"), "").unwrap();
    let boot = || {
        balaur::standard_app(balaur::AppConfig::dev(
            dir.path().to_string_lossy().as_ref(),
        ))
        .unwrap()
    };
    let game = boot();
    let mut editor = boot();
    balaur_plugin::load_all(&mut editor, &mut super::own_modules(dir.path(), None)).unwrap();
    for module in ["debugger", "script", "project", "forge"] {
        assert_eq!(
            offered(&game, module),
            [""; 0],
            "a game is offered `{module}`"
        );
        assert!(
            !offered(&editor, module).is_empty(),
            "the editor lacks `{module}`"
        );
    }
    assert_eq!(
        offered(&game, "dependency"),
        ["dependency::list", "dependency::of"]
    );
    assert_eq!(
        offered(&editor, "dependency"),
        [
            "dependency::add_path",
            "dependency::install",
            "dependency::list",
            "dependency::make_local",
            "dependency::move_into",
            "dependency::of",
        ]
    );
}

// A binding whose effect nobody said is taken to run a script, which throws
// away what `balaur check` proved before the call.
#[cfg(all(feature = "editor", any(feature = "bs", feature = "bs-jit")))]
#[test]
fn every_binding_the_editor_is_offered_says_its_effect() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"game\"\nmain_scene = \"main.toml\"\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("main.toml"), "").unwrap();
    let mut editor = balaur::standard_app(balaur::AppConfig::dev(
        dir.path().to_string_lossy().as_ref(),
    ))
    .unwrap();
    balaur_plugin::load_all(&mut editor, &mut super::own_modules(dir.path(), None)).unwrap();
    let host = editor.engine.script_host().unwrap();
    let mut probe = host.module("effects_probe").unwrap();
    probe.function("unsaid", |_: &balaur::Engine, (): ()| Ok(()));
    let mut unsaid = probe.effects_unsaid();
    assert!(
        unsaid.iter().any(|name| name == "effects_probe::unsaid"),
        "control: the probe's own is listed"
    );
    unsaid.retain(|name| !name.starts_with("effects_probe::"));
    assert_eq!(unsaid, [""; 0]);
}

#[cfg(all(
    feature = "editor",
    feature = "compile",
    any(feature = "bs", feature = "bs-jit")
))]
#[test]
fn the_event_map_hears_what_the_editor_s_modules_announce() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"game\"\nmain_scene = \"main.toml\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("main.toml"),
        "[[nodes]]\nid = \"ear\"\nname = \"Ear\"\nbindings = { rows = [\
         { event = \"emitted:export_event\", action = \"call\", from = \"*\" }, \
         { event = \"emitted:never_sent\", action = \"call\", from = \"*\" }] }\n",
    )
    .unwrap();
    let map = super::events_cmd::map(dir.path()).unwrap();
    let unannounced = |name: &str| {
        let said = format!("nothing announces `{name}`");
        map.findings.iter().any(|f| f.message.starts_with(&said))
    };
    assert!(
        unannounced("never_sent"),
        "control: {:?}",
        map.findings.len()
    );
    assert!(!unannounced("export_event"));
}

// `--monkey`: every call that would leave the window answers as a reader who
// shut the dialog would, and says at debug what it held.
#[cfg(all(feature = "editor", any(feature = "bs", feature = "bs-jit")))]
#[test]
fn a_monkey_s_run_answers_every_call_that_leaves_the_window_as_cancelled() {
    let dir = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    std::fs::write(
        other.path().join("project.toml"),
        "[application]\nname = \"other\"\n",
    )
    .unwrap();
    let other = other.path().to_string_lossy().replace('\\', "/");
    let here = dir.path().to_string_lossy().replace('\\', "/");
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"game\"\nmain_scene = \"main.toml\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("main.toml"),
        "[[nodes]]\nid = \"n\"\nname = \"N\"\nscript = { source = \"gate.bs\" }\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("gate.bs"),
        format!(
            "pub class Gate {{ node: Node }}\nimpl Gate {{\n    pub fn init() {{\n\
             let picked = project::pick_directory();\n\
             log::info(\"gate: picked {{picked == nil}}\");\n\
             log::info(\"gate: imported {{import::choose()}}\");\n\
             log::info(\"gate: exported {{export::start(\\\"web\\\")}}\");\n\
             let opened = project::open(\"{other}\");\n\
             log::info(\"gate: opened {{opened.error == nil}}\");\n\
             let beside = project::open_beside(\"{other}\");\n\
             log::info(\"gate: beside {{beside.error == nil}}\");\n\
             engine::open_url(\"https://example.invalid/\");\n\
             engine::reveal(\"{here}\");\n\
             log::info(\"gate: done\");\n    }}\n}}\n"
        ),
    )
    .unwrap();
    let _held = log_held();
    balaur_core::logbuf::capture_for_test();
    balaur_core::logbuf::clear();
    let mut config = balaur::AppConfig::dev(dir.path().to_string_lossy().as_ref());
    config.watch = false;
    let mut app = balaur::standard_app(config).unwrap();
    // Booted as the editor, whose own scripts may call the project module.
    balaur_plugin::load_all(
        &mut app,
        &mut super::own_modules(dir.path(), Some(dir.path().to_path_buf())),
    )
    .unwrap();
    balaur_core::replay::hold_back(&app.engine);
    app.load_project().unwrap();
    app.tick(1.0 / 60.0);
    let heard = balaur_core::logbuf::heard();
    let said = |line: &str| heard.iter().any(|entry| entry.message == line);
    assert!(said("gate: done"), "the script never ran: {heard:#?}");
    for answer in [
        "gate: picked true",
        "gate: imported false",
        "gate: exported false",
        "gate: opened true",
        "gate: beside true",
    ] {
        assert!(said(answer), "missing `{answer}`");
    }
    for call in [
        "project::pick_directory",
        "import::choose",
        "export::start",
        "project::relaunch",
        "engine::open_url",
        "engine::reveal",
    ] {
        assert!(
            said(&format!("held back {call}: answered as cancelled")),
            "{call} was not held back"
        );
    }
    assert!(
        !app.engine.quit_requested(),
        "opening another project quit the editor"
    );
}
