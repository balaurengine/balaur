//! The command line's own helpers, tested apart from a run.

use crate::joinable;
use std::path::{Path, PathBuf};

// The editor joins `<root>/project.toml` by hand, which a `\\?\` path
// cannot open: Windows stops normalising one, so `/` is not a separator.
#[test]
fn a_canonical_windows_path_is_made_joinable() {
    assert_eq!(
        joinable(Path::new(r"\\?\D:\a\balaur\examples\hello")),
        PathBuf::from(r"D:\a\balaur\examples\hello")
    );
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
        .into_iter()
        .map(|function| function.key)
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
