//! Readying a scene before anything switches to it.
//!
//! A switch reads the scene file, every prefab it instances, and whatever
//! their components name -- the pictures a screen draws, say -- on the frame
//! it happens. [`scene`] does the reading and parsing a frame ahead, or at
//! boot for every screen an app has, and hands each node's component values
//! to the plugins that asked ([`on_component`]), so a plugin can start its
//! own slow part off the frame: the UI decodes a widget's picture on a worker
//! thread and uploads it in a later pass. The script files a readied scene
//! attaches are built or read and linked too, one a frame
//! (`ready_scripts_system`), so the switch attaches files it has.
//!
//! A packed game warms every scene it ships, one a frame, once its first
//! frame is out (`warm_system`). A dev run reads the sources as it goes.
//!
//! Nothing here touches the world: a preloaded scene is warm caches, not
//! nodes, so a replay that never preloaded builds the same world, and a
//! switch to it builds every node new. [`unload`] is its inverse.

use anyhow::Result;
use smol_str::SmolStr;

use crate::collections::DetHashMap;
use crate::engine::Engine;

/// What a plugin does with one component's values in a scene being preloaded
/// or unloaded: the table a node, or an override inside an instance, writes.
pub type PreloadFn = fn(&Engine, &toml::Value);

/// A plugin's pair for one component: start what a preload readies, and let
/// it go.
#[derive(Clone, Copy)]
pub struct Warming {
    pub preload: PreloadFn,
    pub unload: PreloadFn,
}

/// Each component's preloaders, by the scene key it is written under.
#[derive(Default)]
pub struct Preloaders(DetHashMap<SmolStr, Vec<Warming>>);

/// Whether what one component's value names is ready to draw: its picture
/// decoded and on the GPU, say. Asked by [`ready`].
pub type ReadyFn = fn(&Engine, &toml::Value) -> bool;

/// Each component's readiness checks, by the scene key it is written under.
#[derive(Default)]
pub struct ReadyChecks(DetHashMap<SmolStr, Vec<ReadyFn>>);

/// Have `component`'s values answer [`ready`] through `check`. A component
/// with none is ready once its scene is read.
pub fn on_ready(eng: &Engine, component: &str, check: ReadyFn) {
    if eng.try_resource::<ReadyChecks>().is_none() {
        eng.insert_resource(ReadyChecks::default());
    }
    eng.resource::<ReadyChecks>()
        .borrow_mut()
        .0
        .entry(component.into())
        .or_default()
        .push(check);
}

/// Whether the scene at `path` and every prefab under it are read and
/// everything their components name is ready: what a screen waits on before
/// it shows a scene [`scene`] readied, so its first frame draws it whole
/// with nothing decoded on it.
///
/// # Errors
/// If a file does not read or a document does not parse.
pub fn ready(eng: &Engine, path: &str) -> Result<bool> {
    crate::project::scene_ready(eng, path)
}

/// Whether one scene key's value is ready, by its component's checks.
pub(crate) fn value_ready(eng: &Engine, key: &str, value: &toml::Value) -> bool {
    let checks = eng
        .try_resource::<ReadyChecks>()
        // copy: a check asks the engine, which must not hold this borrow meanwhile.
        .and_then(|checks| checks.borrow().0.get(key).cloned())
        .unwrap_or_default();
    checks.iter().all(|check| check(eng, value))
}

/// Hand `component`'s values in every scene preloaded or unloaded to `warming`.
pub fn on_component(eng: &Engine, component: &str, warming: Warming) {
    if eng.try_resource::<Preloaders>().is_none() {
        eng.insert_resource(Preloaders::default());
    }
    eng.resource::<Preloaders>()
        .borrow_mut()
        .0
        .entry(component.into())
        .or_default()
        .push(warming);
}

/// Read and parse the scene at `path` and every prefab under it, hand each
/// component value to its preloaders, and queue the script files they attach
/// for [`ready_scripts_system`].
///
/// # Errors
/// If a file does not read or a document does not parse: what a switch to it
/// would have said, said now.
pub fn scene(eng: &Engine, path: &str) -> Result<()> {
    crate::project::preload_scene(eng, path)
}

/// The script files of readied scenes still to build or read.
#[derive(Default)]
pub struct ScriptsToReady(std::collections::VecDeque<String>);

/// Queue the script at `path` to be readied, once; one the host holds
/// already has nothing to wait for.
pub(crate) fn queue_script(eng: &Engine, path: &str) {
    if eng.script_host().is_none_or(|host| host.readied(path)) {
        return;
    }
    if eng.try_resource::<ScriptsToReady>().is_none() {
        eng.insert_resource(ScriptsToReady::default());
    }
    let waiting = eng.resource::<ScriptsToReady>();
    let mut waiting = waiting.borrow_mut();
    if !waiting.0.iter().any(|queued| queued == path) {
        waiting.0.push_back(path.to_string());
    }
}

/// Whether the script at `path` is queued, still to build or read.
pub(crate) fn script_queued(eng: &Engine, path: &str) -> bool {
    eng.try_resource::<ScriptsToReady>()
        .is_some_and(|waiting| waiting.borrow().0.iter().any(|queued| queued == path))
}

/// The next queued script file, once the frame is drawn: one a frame, by
/// count and not by the clock, so the same run readies the same file on the
/// same frame. A file that does not build is left for the scene that
/// attaches it to report. A device short of memory is readied nothing more,
/// as it is warmed nothing more.
pub(crate) fn ready_scripts_system(eng: &Engine, _dt: f32) {
    let Some(waiting) = eng.try_resource::<ScriptsToReady>() else {
        return;
    };
    if waiting.borrow().0.is_empty() {
        return;
    }
    if crate::facts::device(eng).memory_warnings > 0 {
        waiting.borrow_mut().0.clear();
        return;
    }
    let Some(host) = eng.script_host() else {
        return;
    };
    let next = waiting.borrow_mut().0.pop_front();
    if let Some(path) = next {
        crate::timings::measure(eng, "scripts/ready", || {
            if let Err(why) = host.ready(&path) {
                tracing::debug!("readying {path}: {why:#}");
            }
        });
    }
}

/// Let go of what [`scene`] warmed: whatever the file and its prefabs have
/// cached.
pub fn unload(eng: &Engine, path: &str) {
    crate::project::unload_scene(eng, path);
}

/// The scenes a pack ships that are still to warm.
#[derive(Default)]
pub struct ToWarm(std::collections::VecDeque<String>);

/// Queue every scene of `pack` but the one already built.
pub(crate) fn queue_pack(eng: &Engine, pack: Option<&crate::pack::Pack>, main_scene: &str) {
    let Some(pack) = pack else {
        return;
    };
    let scenes = pack
        .scenes
        .iter()
        .filter(|(path, text)| path.as_str() != main_scene && text.contains("[[nodes]]"))
        // copy: the resource outlives the pack.
        .map(|(path, _)| path.clone())
        .collect();
    eng.insert_resource(ToWarm(scenes));
}

/// Whether a scene is still to warm, which takes a frame each.
pub(crate) fn warming(eng: &Engine) -> bool {
    eng.try_resource::<ToWarm>()
        .is_some_and(|waiting| !waiting.borrow().0.is_empty())
}

/// One scene a frame, each once the frame is drawn: a memory warning ends it.
/// A scene that does not read is left for the switch to it to report.
pub(crate) fn warm_system(eng: &Engine, _dt: f32) {
    let Some(waiting) = eng.try_resource::<ToWarm>() else {
        return;
    };
    if waiting.borrow().0.is_empty() {
        return;
    }
    if crate::facts::device(eng).memory_warnings > 0 {
        waiting.borrow_mut().0.clear();
        return;
    }
    let next = waiting.borrow_mut().0.pop_front();
    // A scene whose pictures are in a named pack warms once the pack is in.
    if let Some(path) = next.as_deref() {
        match crate::packs::warmth(eng, path) {
            crate::packs::Warmth::Now => {}
            crate::packs::Warmth::Later => {
                waiting.borrow_mut().0.extend(next);
                return;
            }
            crate::packs::Warmth::Never => return,
        }
    }
    if let Some(path) = next
        && let Err(why) = scene(eng, &path)
    {
        tracing::debug!("warming {path}: {why:#}");
    }
}

/// One scene key's value, to whichever preloaders its component has.
pub(crate) fn feed(eng: &Engine, key: &str, value: &toml::Value) {
    for warming in warmings(eng, key) {
        (warming.preload)(eng, value);
    }
}

/// One scene key's value, to whichever unloaders its component has.
pub(crate) fn drop_value(eng: &Engine, key: &str, value: &toml::Value) {
    for warming in warmings(eng, key) {
        (warming.unload)(eng, value);
    }
}

fn warmings(eng: &Engine, key: &str) -> Vec<Warming> {
    eng.try_resource::<Preloaders>()
        // copy: the borrow ends before the warmings run.
        .and_then(|preloaders| preloaders.borrow().0.get(key).cloned())
        .unwrap_or_default()
}
