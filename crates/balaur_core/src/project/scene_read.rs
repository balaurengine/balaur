//! A scene file's text, found under the roots a project reads from.

use anyhow::{Context as _, Result, anyhow};

use super::path_of;
use crate::engine::Engine;

/// A scene file's text and the root that owns the paths inside it, or `None`
/// for the project's own. Reading is what knows: by the time a node's `mesh`
/// is drawn the scene it came from is long built.
pub(crate) fn scene_from_file(
    eng: &Engine,
    path: &str,
) -> Result<(String, Option<std::path::PathBuf>)> {
    match scene_reads(eng, path)? {
        SceneRead::Held(text, root) => Ok((text, root)),
        SceneRead::Tries(tries) => tries.read(&*crate::files::backend(eng)),
    }
}

/// Where a scene file's text comes from: the script host holding it, or the
/// first of the project's roots that has the file.
pub(crate) enum SceneRead {
    Held(String, Option<std::path::PathBuf>),
    Tries(SceneTries),
}

/// Each root's file and the root its paths name, in the order to try them.
pub(crate) struct SceneTries {
    path: String,
    tries: Vec<(std::path::PathBuf, Option<std::path::PathBuf>)>,
}

impl SceneTries {
    /// Read off the frame when the files are the disk.
    pub(crate) fn read(
        &self,
        fs: &dyn crate::files::FileBackend,
    ) -> Result<(String, Option<std::path::PathBuf>)> {
        let mut last = None;
        for (file, root) in &self.tries {
            match fs.read(file) {
                Ok(bytes) => {
                    let text = String::from_utf8(bytes)
                        .with_context(|| format!("scene file '{}' is not UTF-8", self.path))?;
                    return Ok((text, root.clone()));
                }
                Err(why) => last = Some(why),
            }
        }
        Err(last.unwrap_or_else(|| anyhow!("no project root to read it from")))
            .with_context(|| format!("reading scene file '{}'", self.path))
    }
}

pub(crate) fn scene_reads(eng: &Engine, path: &str) -> Result<SceneRead> {
    let path = &*path_of(eng, path)?;
    // The project's own root, then any a host added. `balaur edit <game>`
    // runs with the editor as the project root, so a scene the game names
    // relative to itself is only found under the game's.
    let mut roots = crate::file_api::project_roots(eng);
    if roots.is_empty() {
        roots.push(std::path::PathBuf::new());
    }
    // The script host reads under the project's root, so a relative path it
    // answers is the project's; an absolute one still names the root it is in.
    if let Some(source) = eng.script_host().and_then(|host| host.scene_source(path)) {
        let project = roots.first().cloned().unwrap_or_default();
        return Ok(SceneRead::Held(
            source,
            crate::document_paths::foreign_root(eng, path, &project),
        ));
    }
    let tries = roots
        .iter()
        .map(|root| {
            (
                root.join(path),
                crate::document_paths::foreign_root(eng, path, root),
            )
        })
        .collect();
    Ok(SceneRead::Tries(SceneTries {
        path: path.to_owned(),
        tries,
    }))
}
