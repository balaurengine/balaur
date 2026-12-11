//! Where a game keeps its per-user files: this run's folder, or the one a
//! host named in its place.

use crate::engine::Engine;
use crate::vocabulary::words;

/// The same directory, for a plugin that keeps a file there: input
/// rebindings, say. The script binding creates it; this only names it, so a
/// reader does not make a directory just by asking where one would be.
pub fn user_data_dir_of(eng: &Engine) -> std::path::PathBuf {
    let name = eng
        .try_resource::<crate::project::ProjectManifest>()
        // copy: the borrow ends before the path is built.
        .map(|m| m.borrow().name.clone())
        .unwrap_or_default();
    user_data_dir_named(eng, &name)
}

/// The user data directory a host pointed scripts at in place of this run's.
#[derive(Default)]
pub struct DataHome(pub Option<std::path::PathBuf>);

/// What `engine::user_data_directory()` answers: this run's own, or the one
/// [`set_data_home`] named. The device id lives under it too.
pub fn data_home(eng: &Engine) -> std::path::PathBuf {
    eng.try_resource::<DataHome>()
        .and_then(|home| home.borrow().0.clone())
        .unwrap_or_else(|| user_data_dir_of(eng))
}

/// Answer `engine::user_data_directory()` with `home` from now on; `None`
/// goes back to this run's own.
pub fn set_data_home(eng: &Engine, home: Option<std::path::PathBuf>) {
    match eng.try_resource::<DataHome>() {
        Some(held) => held.borrow_mut().0 = home,
        None => eng.insert_resource(DataHome(home)),
    }
}

/// The manifest name the editor's own project carries. Its per-user folder
/// sits beside the games' rather than among them, so no game's name can
/// reach the editor's settings, themes or project list.
pub const EDITOR_NAME: &str = "balaur-editor";

/// The folder every game's per-user folder sits in, under the platform's data
/// directory.
const GAMES_DIR: &str = "balaur";

/// The data directory an entry point names where `dirs` finds none: an Android
/// app has no `HOME`, only the internal storage its activity reports.
static PLATFORM_DATA_DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Name the platform data directory before the app boots, in place of the one
/// `dirs` would find. The first call wins.
pub fn set_platform_data_dir(dir: std::path::PathBuf) {
    let _ = PLATFORM_DATA_DIR.set(dir);
}

/// Names the data directory for every run in the process: a test keeps its
/// saves, logs and preferences out of the user's own. The workspace's cargo
/// config sets it for whatever cargo launches.
pub const DATA_DIR_VAR: &str = "BALAUR_DATA_DIR";

/// The directory every per-user folder sits in: the one an entry point named,
/// else [`DATA_DIR_VAR`]'s, else the platform's own.
pub fn platform_data_dir() -> Option<std::path::PathBuf> {
    PLATFORM_DATA_DIR
        .get()
        .cloned()
        .or_else(|| std::env::var_os(DATA_DIR_VAR).map(Into::into))
        .or_else(dirs::data_dir)
}

/// The user data directory a project named `name` has, made or not:
/// `<data>/balaur/<name>` for a game and `<data>/balaur-editor` for the editor.
pub fn user_data_dir_named(eng: &Engine, name: &str) -> std::path::PathBuf {
    let fallback = words::dependencies::PROJECT;
    let name = if name.is_empty() { fallback } else { name };
    // A manifest name is free text; keep only what every filesystem accepts.
    let name: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ' ') {
                c
            } else {
                '_'
            }
        })
        .collect();
    match platform_data_dir() {
        Some(dir) if name == EDITOR_NAME => dir.join(EDITOR_NAME),
        Some(dir) => dir.join(GAMES_DIR).join(name),
        None => eng
            .resource::<crate::project::ProjectRoot>()
            .borrow()
            .0
            .join("user_data")
            .join(name),
    }
}
