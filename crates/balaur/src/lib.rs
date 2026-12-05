//! Batteries-included entry points for Balaur games and tools.
//!
//! A shipped game binary is three lines:
//!
//! ```ignore
//! fn main() -> anyhow::Result<()> {
//!     balaur::boot_pack(include_bytes!(concat!(env!("OUT_DIR"), "/game.bpak")))
//! }
//! ```

pub use balaur_animation::AnimationPlugin;
pub use balaur_asset::*;
pub use balaur_core::*;
pub use balaur_debug::*;
pub use balaur_geometry::*;
pub use balaur_input::InputPlugin;
pub use balaur_net::*;
pub use balaur_physics::PhysicsPlugin;
pub use balaur_platform::PlatformPlugin;
pub use balaur_project::*;
pub use balaur_render::RenderPlugin;
pub use balaur_ui::UiPlugin;

pub use balaur_animation as animation;
pub use balaur_input as input;
pub use balaur_physics as physics;
pub use balaur_platform as platform;
pub use balaur_render as render;
#[cfg(feature = "bs-backend")]
pub use balaur_script_bs as script_bs;
pub use balaur_ui as ui;

// A `Transport` a project names at run time, not a plugin: nothing to load.
#[cfg(feature = "webtransport")]
pub use balaur_webtransport as webtransport;

#[cfg(all(feature = "bs-backend", feature = "compile"))]
pub mod event_map;
#[cfg(all(feature = "bs-backend", feature = "compile"))]
mod event_names;
mod interact;
mod tools;

pub use tools::ToolsPlugin;

use std::collections::BTreeMap;

#[cfg(any(feature = "bs-backend", feature = "extensions", feature = "compile"))]
use anyhow::Context;
use anyhow::{Result, bail};

const BALAUR: &str = "balaur";
#[cfg(feature = "compile")]
const ERROR: &str = "error";
#[cfg(feature = "compile")]
const WARNING: &str = "warning";
const UI_ACCEPT: &str = "ui_accept";
const UI_NEXT: &str = "ui_next";
const UI_PREVIOUS: &str = "ui_previous";

/// Every optional module: the name it goes by, the build that has it (a
/// cargo feature, or a target), and the plugin it registers.
///
/// One line each: the fact is written once, so no restatement goes stale.
macro_rules! modules {
    ($($alias:ident = ($when:meta) => $krate:ident::$plugin:ident),* $(,)?) => {
        $(
            #[cfg($when)]
            pub use $krate::$plugin;
            #[cfg($when)]
            pub use $krate as $alias;
        )*

        /// The optional modules this build linked in.
        // Pushed rather than `vec![]` because `#[cfg]` does not apply to an
        // element inside it; a build with no optional module pushes nothing.
        #[allow(unused_mut, clippy::vec_init_then_push, reason = "see above")]
        fn optional_modules() -> Vec<Box<dyn balaur_plugin::Plugin>> {
            let mut found: Vec<Box<dyn balaur_plugin::Plugin>> = Vec::new();
            $(
                #[cfg($when)]
                found.push(Box::new($krate::$plugin::default()));
            )*
            found
        }
    };
}

modules! {
    apple = (feature = "apple") => balaur_apple::ApplePlugin,
    // After Apple's: a Mac game started by Steam answers as Steam. Every
    // desktop has it; the library is opened, not linked.
    steam = (any(target_os = "windows", target_os = "macos", target_os = "linux"))
        => balaur_steam::SteamPlugin,
    google = (feature = "google") => balaur_google::GooglePlugin,
    audio = (feature = "audio") => balaur_audio::AudioPlugin,
    http = (feature = "http") => balaur_http::HttpPlugin,
    multiplayer = (feature = "multiplayer") => balaur_multiplayer::MultiplayerPlugin,
    browser = (feature = "browser") => balaur_browser::BrowserPlugin,
    websocket = (feature = "websocket") => balaur_websocket::WebSocketPlugin,
}

/// The project's manifest, read the way `standard_app` needs it: before the
/// app exists, so it cannot come from `App::manifest`.
///
/// A file as text through the backend in force, or `None`: the browser's
/// project is a store rather than a disk, and every reader here takes it.
fn text_of(path: &std::path::Path) -> Option<String> {
    String::from_utf8(balaur_core::files::default_backend().read(path).ok()?).ok()
}

/// A manifest that will not parse reads as absent. `App::load_project` is
/// where that becomes the error a person can act on.
fn manifest_of(config: &AppConfig) -> Option<balaur_core::project::ProjectManifest> {
    let text = match &config.pack {
        Some(pack) => pack.manifest.clone(),
        None => text_of(&config.project_root.join("project.toml"))?,
    };
    balaur_core::project::ProjectManifest::parse(&text).ok()
}

/// Build an export pack with the script backend `standard_app` installs.
///
/// A script compiles against the engine's modules, so an export boots the app
/// the game would boot and compiles through its host.
pub fn build_pack(project_root: &std::path::Path) -> Result<Pack> {
    build_pack_with(project_root, false)
}

/// [`build_pack`], keeping script sources in the pack when `keep_sources`
/// — see [`balaur_project::packing::build_with`] for when a runtime needs that.
pub fn build_pack_with(project_root: &std::path::Path, keep_sources: bool) -> Result<Pack> {
    build_pack_using(project_root, keep_sources, &mut [])
}

/// [`build_pack_with`], with the caller's own modules registered first. The
/// editor's plugins, under `editor/` and each addon's, stay out of the pack, and
/// a scene that attaches one fails it, as loading the scene would.
pub fn build_pack_using(
    project_root: &std::path::Path,
    keep_sources: bool,
    extra: ExtraPlugins<'_>,
) -> Result<Pack> {
    build_pack_for(project_root, keep_sources, extra, false, None)
}

/// [`build_pack_using`], its script units built for a browser, which count
/// their own fuel, when `browser`, and for an export the scripts its target
/// answers to (`variants`, [`balaur_project::packing::Variants`]).
pub fn build_pack_for(
    project_root: &std::path::Path,
    keep_sources: bool,
    extra: ExtraPlugins<'_>,
    browser: bool,
    variants: Option<&balaur_project::packing::Variants>,
) -> Result<Pack> {
    with_host(project_root, extra, |engine, host| {
        #[cfg(feature = "bs-backend")]
        host.compile_for_browser(browser);
        #[cfg(not(feature = "bs-backend"))]
        let _ = browser;
        let refused: Vec<String> = balaur_core::attachments::scene_attachments(project_root)
            .into_keys()
            .filter_map(|script| balaur_core::project::plugin_attached(engine, &script))
            .collect();
        if !refused.is_empty() {
            bail!(
                "a scene attaches the editor's files:\n{}",
                refused.join("\n")
            );
        }
        let plugin = |rel: &str| {
            let judged = file_api::editors_script(engine, std::path::Path::new(rel));
            judged == Some(file_api::EditorsScript::Plugin)
        };
        #[cfg_attr(
            not(feature = "bs-backend"),
            allow(
                unused_mut,
                reason = "only a Balaur Script build adds the project's unit"
            )
        )]
        let mut pack = balaur_project::packing::build_with(
            project_root,
            host,
            keep_sources,
            &plugin,
            variants,
        )?;
        // The unit every instance starts from, built as the scripts' units
        // were, and theirs written over it.
        #[cfg(feature = "bs-backend")]
        if !keep_sources {
            host.pack_units(&mut pack)?;
        }
        #[cfg(feature = "compile")]
        let pack = with_shaders(engine, pack)?;
        #[cfg(not(feature = "compile"))]
        let _ = engine;
        Ok(pack)
    })
}

/// Every built-in an engine registers before its plugins, the kernel's and
/// the crates' around it, in the order an app has always made them: the order
/// is the components' places in the registry, and with it the digest.
#[must_use]
pub fn builtins() -> Builtins {
    use balaur_core::engine_api::{ApiPart, KERNEL_MODULES, KERNEL_OPS};
    Builtins {
        steps: vec![
            balaur_asset::glb::register_model_reader,
            balaur_geometry::mesh::register_mesh_asset,
            balaur_asset::texture_asset::register_texture_asset,
            balaur_geometry::path::register_path_assets,
            balaur_geometry::heightfield::register_heightfield_asset,
            balaur_geometry::voxels::register_voxels_asset,
            balaur_core::transform::register_transform_component,
            balaur_geometry::skeleton::register_bone2d_component,
            balaur_geometry::skeleton::register_bone3d_component,
            balaur_core::app::register_scene_content,
            balaur_core::snapshot::build_core_sources,
            balaur_net::netsession::build_session_source,
            balaur_core::app::register_facts,
            balaur_core::app::register_core_settings,
        ],
        api: vec![
            ApiPart::Ops(KERNEL_OPS[0]),
            ApiPart::Ops(balaur_project::desktop_api::OPS),
            ApiPart::Ops(KERNEL_OPS[1]),
            ApiPart::Ops(balaur_debug::profile_api::OPS),
            ApiPart::Ops(KERNEL_OPS[2]),
            ApiPart::Ops(balaur_geometry::skeleton::OPS),
            ApiPart::Ops(KERNEL_OPS[3]),
            KERNEL_MODULES[0],
            KERNEL_MODULES[1],
            KERNEL_MODULES[2],
            KERNEL_MODULES[3],
            ApiPart::Module("rollback", balaur_net::rollback_api::install_rollback_api),
            KERNEL_MODULES[4],
            KERNEL_MODULES[5],
            KERNEL_MODULES[6],
            ApiPart::Module(
                "geometry2d",
                balaur_geometry::geometry2d::install_geometry2d_api,
            ),
        ],
    }
}

/// A game's `.bs` scripts as C, for an export to a platform that runs no
/// JIT: the export compiles each file apart and links them into a framework
/// of this name beside the app, and each script then runs as native code.
pub struct NativeScripts {
    pub framework: &'static str,
    /// The C files, the first listing the modules the others hold.
    pub files: Vec<String>,
    pub modules: usize,
}

/// The `.bs` scripts in `pack` as [`NativeScripts`], compiled through the
/// project's own engine as its runtime compiles them; `None` when it has none
/// or this build runs no `.bs`.
///
/// # Errors
/// If the project does not boot, or a script does not compile.
pub fn native_scripts(
    project_root: &std::path::Path,
    extra: ExtraPlugins<'_>,
    pack: &Pack,
) -> Result<Option<NativeScripts>> {
    #[cfg(all(feature = "bs-backend", feature = "compile"))]
    return with_host(project_root, extra, |engine, _| {
        Ok(
            balaur_script_bs::native_source(engine, &pack.scripts)?.map(|(files, modules)| {
                NativeScripts {
                    framework: balaur_core::standalone::NATIVE_SCRIPTS,
                    files,
                    modules,
                }
            }),
        )
    });
    #[cfg(not(all(feature = "bs-backend", feature = "compile")))]
    {
        let _ = (project_root, extra, pack);
        Ok(None)
    }
}

/// `pack` with every shader the game can draw with linked into it, for a
/// template that has no linker of its own.
#[cfg(feature = "compile")]
fn with_shaders(engine: &balaur_core::Engine, mut pack: Pack) -> Result<Pack> {
    let shaders = balaur_render::prelinked::record(|| {
        balaur_render::prelinked::link_everything(engine, &pack);
        Ok(())
    })?;
    pack.assets
        .insert(balaur_render::prelinked::PRELINKED.into(), shaders);
    if balaur_render::tony_lut::named_in(&pack) {
        let lut = balaur_render::tony_lut::deflated()?.context(
            "this game uses the Tony McMapface tonemap, and a build with no renderer has no LUT \
             to carry: export it from the editor",
        )?;
        pack.assets
            .insert(balaur_render::tony_lut::TONY_LUT.into(), lut);
    }
    Ok(pack)
}

/// Modules the calling binary registers on top of the standard set. The CLI's
/// `export` is one: the editor's scripts call it, so a tool that compiles the
/// editor has to load it first.
pub type ExtraPlugins<'a> = &'a mut [Box<dyn balaur_plugin::Plugin>];

/// Boot the project as a build tool does and hand its engine and script host
/// to `f`.
#[cfg(feature = "bs-backend")]
pub(crate) fn with_host<R>(
    project_root: &std::path::Path,
    extra: ExtraPlugins<'_>,
    f: impl FnOnce(&balaur_core::Engine, &balaur_script_bs::BsHost) -> Result<R>,
) -> Result<R> {
    let mut app = standard_app(AppConfig::export(project_root))?;
    // What the manifest sets, which a scene may lean on: the class words
    // `[ui] classes` declares, for one.
    if let Some(manifest) = text_of(&project_root.join("project.toml")) {
        balaur_core::settings::load(&app.engine, &manifest)?;
    }
    balaur_plugin::load_all(&mut app, extra)?;
    let host =
        balaur_script_bs::BsHost::of(&app.engine).context("no script backend for the project")?;
    f(&app.engine, &host)
}

#[cfg(not(feature = "bs-backend"))]
pub(crate) fn with_host<R>(
    project_root: &std::path::Path,
    extra: ExtraPlugins<'_>,
    f: impl FnOnce(&balaur_core::Engine, &NoScripts) -> Result<R>,
) -> Result<R> {
    let _ = (project_root, extra, f);
    bail!("this build runs no scripts: build it with the `bs` feature")
}

/// The host a build without a script backend would hand a tool; never made.
#[cfg(not(feature = "bs-backend"))]
enum NoScripts {}

#[cfg(not(feature = "bs-backend"))]
impl balaur_script::ScriptCompiler for NoScripts {
    fn extensions(&self) -> &[&str] {
        match *self {}
    }
    fn compile(&self, _: &str, _: &str) -> Result<Vec<u8>> {
        match *self {}
    }
}

/// One problem `balaur check` reports: where it is, and what.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// Project-relative.
    pub file: String,
    /// From 1; 0 for a problem with the whole file.
    pub line: usize,
    pub column: usize,
    /// `"error"` or `"warning"`.
    pub severity: &'static str,
    pub code: Option<&'static str>,
    pub definite_script_trap: bool,
    pub message: String,
}

#[cfg(feature = "compile")]
impl Finding {
    fn error(file: &str, line: usize, column: usize, message: String) -> Self {
        Finding {
            file: file.to_string(),
            line,
            column,
            severity: ERROR,
            code: None,
            definite_script_trap: false,
            message,
        }
    }

    #[cfg_attr(
        not(feature = "bs-backend"),
        allow(dead_code, reason = "only a Balaur Script build lints scripts")
    )]
    fn warning(file: &str, line: usize, column: usize, message: String) -> Self {
        Finding {
            severity: WARNING,
            ..Finding::error(file, line, column, message)
        }
    }
}

/// Every finding in a project: what each scene refuses as the loader builds
/// it, each script a scene attaches, compiled through a booted host, every
/// other script `[application] ignore` keeps, and each name that hears or
/// sends an event nothing announces. No script runs.
///
/// The unit a check compiles is the script a scene names: a file it `use`s
/// is compiled with it, and its errors arrive through that script, as does
/// one that `[application] ignore` leaves out of an export. A file no scene
/// reaches, an addon's or an editor plugin among them, is compiled as the
/// module it is, and answers for itself.
///
/// # Errors
/// If the project will not boot.
#[cfg(feature = "compile")]
pub fn check_project(project_root: &std::path::Path) -> Result<Vec<Finding>> {
    check_project_using(project_root, &mut [])
}

/// [`check_project`], with the caller's own modules registered first.
///
/// # Errors
/// If the project will not boot.
#[cfg(feature = "compile")]
pub fn check_project_using(
    project_root: &std::path::Path,
    extra: ExtraPlugins<'_>,
) -> Result<Vec<Finding>> {
    check_project_with_options(project_root, extra, CheckOptions::default())
}

#[derive(Clone, Copy, Default)]
pub struct CheckOptions {
    pub audit_scripts: bool,
}

/// Check a project, optionally reporting every script lint rule.
///
/// # Errors
/// If the project will not boot.
#[cfg(feature = "compile")]
pub fn check_project_with_options(
    project_root: &std::path::Path,
    extra: ExtraPlugins<'_>,
    options: CheckOptions,
) -> Result<Vec<Finding>> {
    use balaur_script::ScriptCompiler as _;
    with_host(project_root, extra, |engine, host| {
        let manifest = text_of(&project_root.join("project.toml"));
        let ignored = manifest
            .as_deref()
            .map(balaur_core::ignore::from_manifest_every_target)
            .unwrap_or_default();
        let mut found = scene_problems(engine, project_root);
        let rules = script_lint_rules(manifest.as_deref(), options, &mut found);
        let mut linted = std::collections::HashSet::new();
        for rel in scene_scripts(project_root) {
            let Some(source) = text_of(&project_root.join(&rel)) else {
                found.push(Finding::error(
                    &rel,
                    0,
                    0,
                    format!("script {rel} does not exist"),
                ));
                continue;
            };
            found.extend(check_script(host, &rel, &source));
            found.extend(ignored_uses(host, &ignored, &rel, &source));
            // Each file once, however many scripts link it. One from outside
            // the project, a dependency's, is not this project's to reword.
            let used = host.uses(&rel, &source).unwrap_or_default();
            for file in std::iter::once(rel.clone()).chain(used) {
                if linted.insert(file.clone())
                    && let Some(text) = text_of(&project_root.join(&file))
                {
                    found.extend(lint_script(host, &file, &text, &rules));
                }
            }
        }
        // What no scene reached, each file once, and each file those use.
        let mut waiting = project_scripts(host.extensions(), project_root, &ignored);
        while let Some(rel) = waiting.pop() {
            if linted.insert(rel.clone())
                && let Some(source) = text_of(&project_root.join(&rel))
            {
                found.extend(check_module(host, &rel, &source));
                found.extend(lint_script(host, &rel, &source, &rules));
                waiting.extend(host.uses(&rel, &source).unwrap_or_default());
            }
        }
        found.extend(name_findings(engine, host, project_root, &linted));
        Ok(found)
    })
}

#[cfg(feature = "compile")]
fn script_lint_rules(
    manifest: Option<&str>,
    options: CheckOptions,
    found: &mut Vec<Finding>,
) -> Vec<String> {
    #[cfg(feature = "bs-backend")]
    let known = balaur_script_bs::SCRIPT_LINT_RULES;
    #[cfg(not(feature = "bs-backend"))]
    let known: &[&str] = &[];
    let configured = manifest
        .and_then(|text| balaur_core::project::ProjectManifest::parse(text).ok())
        .map_or_else(Vec::new, |manifest| manifest.check.script_lints);
    for rule in &configured {
        if !known.contains(&rule.as_str()) {
            found.push(Finding::error(
                "project.toml",
                0,
                0,
                format!("unknown script lint rule `{rule}`"),
            ));
        }
    }
    if options.audit_scripts {
        known.iter().copied().map(str::to_owned).collect()
    } else {
        configured
    }
}

/// A handler, a listener or a row naming an event nothing announces, an
/// `emit` its script does not declare, and a `pub` item nothing names, over
/// the scripts `checked` and every scene: each a warning on the line that
/// spells the name.
#[cfg(all(feature = "bs-backend", feature = "compile"))]
fn name_findings(
    engine: &balaur_core::Engine,
    host: &balaur_script_bs::BsHost,
    project_root: &std::path::Path,
    checked: &std::collections::HashSet<String>,
) -> Vec<Finding> {
    let checked = checked.iter().cloned().collect();
    let mut found = event_names::findings(engine, host, project_root, &checked);
    found.extend(event_map::build(engine, host, project_root, Some(&checked)).findings);
    found.extend(event_names::unused_exports(
        engine,
        host,
        project_root,
        &checked,
    ));
    found
}

#[cfg(all(not(feature = "bs-backend"), feature = "compile"))]
fn name_findings(
    _: &balaur_core::Engine,
    host: &NoScripts,
    _: &std::path::Path,
    _: &std::collections::HashSet<String>,
) -> Vec<Finding> {
    match *host {}
}

/// What the loader refuses in each scene file of the project, as it would
/// when a run built the scene, by file and line. A prefab's own are met once
/// per scene that instances it and kept once.
#[cfg(feature = "compile")]
fn scene_problems(engine: &balaur_core::Engine, project_root: &std::path::Path) -> Vec<Finding> {
    let mut found: Vec<Finding> = Vec::new();
    for scene in balaur_core::attachments::scene_files(project_root) {
        for one in balaur_core::project::problems(engine, &scene) {
            // A parse error ends in a newline of its own.
            let message = one.message.trim_end().to_string();
            let finding = Finding {
                severity: if one.warning { WARNING } else { ERROR },
                ..Finding::error(&one.file, one.line, one.column, message)
            };
            if !found.contains(&finding) {
                found.push(finding);
            }
        }
    }
    found.sort_by(|a, b| (&a.file, a.line, a.column).cmp(&(&b.file, b.line, b.column)));
    found
}

/// Every script of the project that `ignore` keeps, by its path from the root,
/// last first. A folder holding a manifest is another project's, and `deps/`
/// holds dependencies, which answer for themselves.
#[cfg(feature = "compile")]
fn project_scripts(
    extensions: &[&str],
    project_root: &std::path::Path,
    ignored: &[String],
) -> Vec<String> {
    let fs = balaur_core::files::default_backend();
    let mut out = Vec::new();
    let mut dirs = vec![String::new()];
    while let Some(dir) = dirs.pop() {
        for (name, is_dir) in fs.list(&project_root.join(&dir)) {
            let rel = if dir.is_empty() {
                name.clone()
            } else {
                format!("{dir}/{name}")
            };
            let skipped = name.starts_with('.')
                || rel == balaur_core::dependencies::DIR
                || balaur_core::ignore::ignored(ignored, &rel);
            if skipped {
                continue;
            }
            let path = project_root.join(&rel);
            if is_dir {
                if fs.read(&path.join(balaur_core::project::MANIFEST)).is_err() {
                    dirs.push(rel);
                }
            } else if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| extensions.contains(&e))
            {
                out.push(rel);
            }
        }
    }
    out.sort_by(|a, b| b.cmp(a));
    out
}

/// Each file the script at `rel` links in that `[application] ignore` leaves
/// out of an export: it compiles here, beside the module on disk, and the
/// export refuses it ([`balaur_project::packing::build_with`]).
#[cfg(feature = "compile")]
fn ignored_uses(
    host: &dyn balaur_script::ScriptCompiler,
    ignored: &[String],
    rel: &str,
    source: &str,
) -> Vec<Finding> {
    // A script ignored itself does not ship; one that does not link already
    // has its error.
    if ignored.is_empty() || balaur_core::ignore::ignored(ignored, rel) {
        return Vec::new();
    }
    let files = host.uses(rel, source).unwrap_or_default();
    files
        .iter()
        .filter_map(|file| {
            let pattern = balaur_core::ignore::matching(ignored, file)?;
            let message =
                format!("uses {file}, which an `ignore` leaves out of an export (\"{pattern}\")");
            Some(Finding::error(rel, 0, 0, message))
        })
        .collect()
}

#[cfg(all(feature = "bs-backend", feature = "compile"))]
fn check_script(host: &balaur_script_bs::BsHost, rel: &str, source: &str) -> Vec<Finding> {
    if !balaur_script_bs::BsHost::claims(rel) {
        let message = format!(
            "{rel} is not a `.{}` script, the one kind this engine runs",
            balaur_script_bs::EXTENSION
        );
        return vec![Finding::error(rel, 0, 0, message)];
    }
    host.check_attached(rel, source)
        .into_iter()
        .map(|e| Finding::error(rel, e.pos.line as usize, e.pos.col as usize, e.msg))
        .collect()
}

#[cfg(all(not(feature = "bs-backend"), feature = "compile"))]
fn check_script(host: &NoScripts, _: &str, _: &str) -> Vec<Finding> {
    match *host {}
}

/// The errors of a file no scene attaches, compiled as the module it is.
#[cfg(all(feature = "bs-backend", feature = "compile"))]
fn check_module(host: &balaur_script_bs::BsHost, rel: &str, source: &str) -> Vec<Finding> {
    host.check_alone(rel, source)
        .into_iter()
        .map(|e| Finding::error(rel, e.pos.line as usize, e.pos.col as usize, e.msg))
        .collect()
}

#[cfg(all(not(feature = "bs-backend"), feature = "compile"))]
fn check_module(host: &NoScripts, _: &str, _: &str) -> Vec<Finding> {
    match *host {}
}

#[cfg(all(feature = "bs-backend", feature = "compile"))]
fn lint_script(
    host: &balaur_script_bs::BsHost,
    rel: &str,
    source: &str,
    rules: &[String],
) -> Vec<Finding> {
    let mut found: Vec<_> = host
        .lints(rel, source)
        .into_iter()
        .map(|e| Finding::warning(rel, e.pos.line as usize, e.pos.col as usize, e.msg))
        .collect();
    found.extend(
        host.script_lints(rel, source, rules)
            .into_iter()
            .map(|one| Finding {
                code: Some(one.code),
                definite_script_trap: one.definite,
                ..Finding::warning(
                    rel,
                    one.pos.line as usize,
                    one.pos.col as usize,
                    one.detail(),
                )
            }),
    );
    found
}

#[cfg(all(not(feature = "bs-backend"), feature = "compile"))]
fn lint_script(host: &NoScripts, _: &str, _: &str, _: &[String]) -> Vec<Finding> {
    match *host {}
}

/// Every script path the project's scene files attach, deduplicated and in a
/// stable order. A scene that will not parse is skipped: it is the scene
/// loader's error to report, not the checker's.
///
/// This is what a checker means by a root: the unit the compiler starts from.
/// A file a root `use`s is compiled with it, and its errors arrive through it.
#[must_use]
pub fn scene_scripts(project_root: &std::path::Path) -> Vec<String> {
    balaur_core::attachments::scene_attachments(project_root)
        .into_keys()
        .collect()
}

/// What the device says before the project loads, for a script that reads it
/// in `init`: the first frame that publishes the facts has not run yet. Each
/// entry point calls it; a test does not, so no test reads the machine's look.
pub fn seed_device(app: &App) {
    balaur_core::facts::update_device(&app.engine, |facts| {
        facts.dark_mode = render::dark_mode();
        if let Some(reduced) = render::prefers_reduced_motion() {
            facts.reduced_motion = reduced;
        }
    });
}

#[cfg_attr(
    not(feature = "bs-backend"),
    allow(unused_mut, reason = "only a Balaur Script build names its backend")
)]
pub fn standard_app(mut config: AppConfig) -> Result<App> {
    if config.script_backend.is_none() {
        #[cfg(feature = "bs-backend")]
        {
            config.script_backend = Some(balaur_script_bs::factory());
        }
    }
    let asked = manifest_of(&config).map(|m| m.plugins).unwrap_or_default();
    #[cfg(feature = "extensions")]
    let extensions = config
        .extensions
        .clone()
        .unwrap_or_else(|| config.project_root.join(standalone::EXTENSIONS_DIR));
    // A build with no shader linker draws with what the export linked.
    #[cfg(not(feature = "compile"))]
    if let Some(table) = config
        .pack
        .as_ref()
        .and_then(|pack| pack.assets.get(balaur_render::prelinked::PRELINKED))
    {
        balaur_render::prelinked::install(table)?;
    }
    #[cfg(not(feature = "compile"))]
    if let Some(lut) = config
        .pack
        .as_ref()
        .and_then(|pack| pack.assets.get(balaur_render::tony_lut::TONY_LUT))
    {
        balaur_render::tony_lut::install(lut)?;
    }
    let mut app = App::new(AppConfig {
        builtins: builtins(),
        ..config
    })?;
    balaur_core::settings::define_group(
        &app.engine,
        "log",
        balaur_core::settings::Scope::Project,
        &balaur_core::ComponentDef::parse_schema("settings.log", LOG_SCHEMA),
    );
    app.engine.insert_resource(configs_from(&asked));
    if lacks_key_owner(&asked) {
        app.engine
            .insert_resource(balaur_core::project::LacksKeyOwner);
    }
    balaur_plugin::load_all(&mut app, &mut standard_plugins(&asked)?)?;
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    provide_steam(&app)?;
    drive_ui_focus(&mut app);
    interact::install(&mut app);
    #[cfg(feature = "extensions")]
    load_extensions(&mut app, &asked, &extensions)?;
    refuse_absent(&app, &asked)?;
    deliver_launch_url(&mut app);
    #[cfg(all(feature = "window", target_os = "android"))]
    if let Some(activity) = balaur_render::android_activity() {
        balaur_platform::keep_activity(activity);
    }
    Ok(app)
}

/// `platform.is_available(SERVICE_STEAM)`: the fact `steam::is_loaded`
/// reads, answered here because the platform crate cannot see Steam's.
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
fn provide_steam(app: &App) -> Result<()> {
    balaur_platform::provide(&app.engine, balaur_platform::Service::Steam, |eng| {
        eng.try_resource::<balaur_steam::SteamState>()
            .is_some_and(|state| state.borrow().is_loaded())
    })
}

/// Hand the engine the URL the app was launched with, if there was one.
///
/// The two halves live in different crates on purpose: the window layer is
/// the only thing awake early enough to catch it, and the Apple plugin owns
/// the queue a game reads it from. They meet on the first frame, not here:
/// on iOS, UIKit launches inside the window layer's loop, which starts only
/// after this app is built, and the first frame comes after that launch.
fn deliver_launch_url(app: &mut App) {
    #[cfg(all(feature = "apple", feature = "window"))]
    {
        let mut asked = false;
        app.add_system(balaur_core::Stage::First, move |_, _| {
            if std::mem::replace(&mut asked, true) {
                return;
            }
            balaur_apple::deliver_launch_url(balaur_render::take_launch_url());
        });
    }
    #[cfg(not(all(feature = "apple", feature = "window")))]
    let _ = app;
}

/// What a project asked of `[plugins]`: a name, and what it said about it.
type Selection = BTreeMap<String, balaur_core::PluginChoice>;

/// The tables `[plugins]` handed each plugin, for `Registry::config` to
/// answer from once the plugin is registering.
fn configs_from(asked: &Selection) -> balaur_core::PluginConfigs {
    balaur_core::PluginConfigs(
        asked
            .iter()
            .filter_map(|(name, choice)| Some((name.clone(), choice.config()?.clone())))
            .collect(),
    )
}

/// Every plugin a standard app registers, for `load_all` to order.
///
/// One set rather than two sequences is what lets `apple` say it requires
/// `platform` and be believed.
fn standard_plugins(asked: &Selection) -> Result<Vec<Box<dyn balaur_plugin::Plugin>>> {
    let always: Vec<Box<dyn balaur_plugin::Plugin>> = vec![
        Box::new(AnimationPlugin),
        Box::new(InputPlugin),
        Box::new(PhysicsPlugin),
        Box::new(RenderPlugin),
        Box::new(UiPlugin),
        Box::new(PlatformPlugin),
    ];
    for plugin in &always {
        let name = plugin.name();
        if asked.get(name).is_some_and(|choice| !choice.wanted()) {
            bail!("project.toml turns off `{name}`, which every build has");
        }
    }
    let mut all = always;
    all.extend(optional_modules().into_iter().filter(|module| {
        asked
            .get(module.name())
            .is_none_or(balaur_core::PluginChoice::wanted)
    }));
    Ok(all)
}

/// The optional modules with no scene key of their own, so a build or a
/// project without one still knows every key there is.
pub const KEYLESS_MODULES: [&str; 7] = [
    "apple",
    "browser",
    "google",
    "http",
    "multiplayer",
    "steam",
    "websocket",
];

/// Whether this build or this project leaves out what may own a scene key:
/// sound, a physics world, or an extension it turned off by a name it cannot
/// look inside.
fn lacks_key_owner(asked: &Selection) -> bool {
    !cfg!(all(
        feature = "audio",
        feature = "physics2d",
        feature = "physics3d"
    )) || asked
        .iter()
        .any(|(name, choice)| !choice.wanted() && !KEYLESS_MODULES.contains(&name.as_str()))
}

/// Refuse a project that asked for a plugin nothing registered.
///
/// Only what it asked *for*: a project turning off something this build has
/// not got already has what it wanted, and saying so would be noise.
fn refuse_absent(app: &App, asked: &Selection) -> Result<()> {
    let loaded = balaur_core::plugins::names(&app.engine);
    let missing: Vec<&str> = asked
        .iter()
        .filter(|(_, choice)| choice.asked_for())
        .map(|(name, _)| name.as_str())
        .filter(|name| !loaded.iter().any(|n| n == name))
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    bail!(
        "{} asks for `{}`, which nothing registered: this build has no such plugin (build with --features {}) and no extension provides it",
        balaur_core::project::MANIFEST,
        missing.join("`, `"),
        missing.join(","),
    )
}

/// Let a pad walk a menu, by mapping three actions onto the focus verbs.
///
/// Here rather than in either plugin: `balaur_ui` reads its input from egui,
/// which has keys but no pads, and `balaur_input` knows nothing about
/// widgets. This crate is the one that knows about both, which is what
/// assembling them means.
///
/// The keyboard drives focus too, until the game shows those keys are its own:
/// an action binding one, or a script reading one. Declaring one of these
/// three actions says a menu is wanted, which keeps the keyboard's focus on.
fn drive_ui_focus(app: &mut App) {
    use balaur_ui::{Move, UiFocus};
    app.add_system(
        balaur_core::Stage::First,
        move |eng: &balaur_core::Engine, _| {
            let Some(actions) = eng.try_resource::<balaur_input::InputActions>() else {
                return;
            };
            let keyboard = {
                let actions = actions.borrow();
                [UI_ACCEPT, UI_NEXT, UI_PREVIOUS]
                    .iter()
                    .any(|name| actions.is_declared(name))
                    || !(actions.binds_any_key(&balaur_input::FOCUS_KEYS)
                        || eng
                            .resource::<balaur_input::InputSnapshot>()
                            .borrow()
                            .focus_key_read())
            };
            let layer = eng.resource::<balaur_ui::WidgetLayerConfig>();
            if layer.borrow().keyboard != keyboard {
                layer.borrow_mut().keyboard = keyboard;
            }
            let asked = {
                let actions = actions.borrow();
                // Accept first: a frame that both moved and accepted meant the
                // accept, and one press cannot sensibly do two things.
                if actions.just_pressed(UI_ACCEPT) {
                    Some(Move::Accept)
                } else if actions.just_pressed(UI_NEXT) {
                    Some(Move::Next)
                } else if actions.just_pressed(UI_PREVIOUS) {
                    Some(Move::Previous)
                } else {
                    None
                }
            };
            if let Some(asked) = asked {
                eng.resource::<UiFocus>().borrow_mut().pending = Some(asked);
            }
        },
    );
}

/// Load every extension in `dir`: the project's `extensions/`, or what a
/// packed game ships beside its executable (`AppConfig::extensions`).
///
/// # Errors
/// If a library fails to load, disagrees about the build, or requires
/// something absent.
#[cfg(feature = "extensions")]
fn load_extensions(app: &mut App, asked: &Selection, dir: &std::path::Path) -> Result<()> {
    let modules = balaur_core::plugins::names(&app.engine);
    // Safety: opening a library runs its initialisers, and the fingerprint
    // check inside refuses a build that cannot share this process.
    let mut loaded = unsafe { balaur_plugin::load_extensions_in(dir, &modules) }?;
    for extension in &mut loaded {
        let name = extension.name().to_owned();
        if asked.get(&name).is_some_and(|choice| !choice.wanted()) {
            tracing::info!(extension = %name, "off in project.toml");
            continue;
        }
        balaur_plugin::load(app, extension.plugin_mut())
            .with_context(|| format!("extension `{name}`"))?;
        tracing::info!(extension = %name, "loaded");
    }
    // The libraries have to outlive every plugin they produced.
    app.engine.insert_resource(LoadedExtensions(loaded));
    Ok(())
}

/// Keeps the shared libraries mapped for as long as the app runs. Unloading
/// one while its code is still reachable would leave a dangling vtable.
#[cfg(feature = "extensions")]
struct LoadedExtensions(
    #[allow(dead_code, reason = "held only to keep the libraries mapped")]
    Vec<balaur_plugin::Extension>,
);

/// Run the app with the best available frontend: a kiss3d window when the
/// `window` feature is enabled, the headless fixed-rate loop otherwise.
#[allow(unused_mut)] // `mut` is only needed by the headless fallback path.
pub fn run(mut app: App, title: &str) -> Result<()> {
    keep_log(&app);
    #[cfg(feature = "window")]
    {
        let ran = balaur_render::kiss3d_backend::run_windowed(app, title);
        balaur_core::logbuf::flush_file();
        return ran;
    }
    #[allow(unreachable_code)] // The windowed path above returns when the feature is on.
    {
        let _ = title;
        app.run();
        balaur_core::logbuf::flush_file();
        Ok(())
    }
}

/// The project's `[log]` table: whether a run keeps a log file, and how many.
const LOG_SCHEMA: &str = r#"
to_file = { type = "bool", default = true, order = 1, help = "Write each run's log to logs/run.log in the user data directory, so a crash leaves its last lines behind." }
keep = { type = "int", default = 5, min = 0, max = 50, order = 2, help = "How many earlier runs' logs stay beside it, as run.1.log and on." }
"#;

/// Start this run's log file, unless `[log] file` is off, in the user data
/// directory scripts are answered with. Only a real run opens one: a test
/// boots apps without passing through here. [`run`] calls it; a loop of its
/// own, like the CLI's headless one or a replay, calls it first and
/// `logbuf::flush_file` after it, for the lines logged past the last frame.
/// A replay keeps its log where its recording kept one, so the line naming
/// it reads the same to a script that reads the log.
pub fn keep_log(app: &App) {
    let eng = &app.engine;
    let setting = |key: &str| balaur_core::settings::get(eng, &format!("log/{key}"));
    if !setting("to_file").and_then(|v| v.as_bool()).unwrap_or(true) {
        return;
    }
    let keep = setting("keep")
        .and_then(|v| v.as_integer())
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(5);
    let dir = balaur_core::engine_api::user_data_directory(eng).join("logs");
    match balaur_core::logbuf::open_file(&dir, "run", keep) {
        Ok(path) => tracing::info!(path = %path.display(), "this run's log"),
        Err(why) => tracing::warn!("no log file: {why:#}"),
    }
}

/// Render to a hidden window: a real GPU, no OS window, a fixed frame step.
///
/// The mode an automation client or a visual CI job wants — screenshots that
/// match what a player sees, on a machine with no display. Distinct from
/// headless, which runs no renderer at all and is what keeps tests fast and
/// portable to machines with no adapter.
///
/// # Errors
/// If this build has no renderer (the `window` feature is off), or no GPU
/// adapter is available.
#[allow(unused_variables, unused_mut)] // Both are used only by the windowed build.
pub fn run_offscreen(mut app: App, title: &str, width: u32, height: u32) -> Result<()> {
    keep_log(&app);
    #[cfg(feature = "window")]
    {
        let ran = balaur_render::kiss3d_backend::run_offscreen(app, title, width, height);
        balaur_core::logbuf::flush_file();
        return ran;
    }
    #[allow(unreachable_code)] // The windowed path above returns when the feature is on.
    {
        Err(anyhow::anyhow!(
            "this build has no renderer, so it cannot render offscreen; \
             build balaur_cli with its default features"
        ))
    }
}

/// Dev mode: load a project directory with hot reload enabled and run it.
pub fn boot_project(project_root: &str) -> Result<()> {
    let mut app = standard_app(AppConfig::dev(project_root))?;
    seed_device(&app);
    app.load_project()?;
    let title = app
        .manifest()
        .map_or_else(|| BALAUR.to_string(), |m| m.name.clone());
    run(app, &title)
}

/// A pack booted onto an HTML canvas: the browser's `boot_pack`. Nothing in a
/// page may block, so this is a future the entry point spawns; the loop it
/// runs is the windowed one, drawing on the `<canvas>` named by `canvas_id`.
#[cfg(feature = "window")]
pub async fn boot_pack_on_canvas(bytes: &[u8], canvas_id: &str) -> Result<()> {
    Box::pin(boot_packed_on_canvas(Pack::decode(bytes)?, canvas_id)).await
}

/// [`boot_pack_on_canvas`], for a pack already decoded.
///
/// # Errors
/// As [`boot_pack_on_canvas`].
#[cfg(feature = "window")]
pub async fn boot_packed_on_canvas(pack: Pack, canvas_id: &str) -> Result<()> {
    let mut app = standard_app(AppConfig::packed(pack))?;
    seed_device(&app);
    app.load_project()?;
    keep_log(&app);
    let title = app
        .manifest()
        .map_or_else(|| BALAUR.to_string(), |m| m.name.clone());
    let ran = Box::pin(balaur_render::kiss3d_backend::run_windowed_async(
        app,
        &title,
        Some(canvas_id),
    ))
    .await;
    balaur_core::logbuf::flush_file();
    ran
}

/// The editor, booted on an HTML canvas over a project that is already in
/// memory.
///
/// The editor is a Balaur project like any other, so this is `boot_pack_on_canvas`
/// with two differences: the game it edits is handed to its scripts as
/// `engine.args()[0]`, the way `balaur edit <game>` does on a desktop, and
/// that directory is declared as a second `fs` root so the editor may write
/// into it. Seeding `game_root` is the caller's job — see
/// `balaur_core::files::MemoryFs`.
/// `states` is what `balaur edit --state` takes, for a self-test in a tab.
#[cfg(feature = "window")]
pub async fn boot_editor_on_canvas(
    editor_pack: &[u8],
    editor_root: &str,
    game_root: &str,
    canvas_id: &str,
    states: Option<String>,
    extra: ExtraPlugins<'_>,
) -> Result<()> {
    let pack = Pack::decode(editor_pack)?;
    let mut config = AppConfig::packed(pack);
    // The editor's scripts and scenes come from the pack, but it reads its own
    // themes and layouts through `fs` like any project would, so its root has
    // to be a directory that exists — in a browser, one the caller seeded.
    config.project_root = std::path::PathBuf::from(editor_root);
    config.script_args = vec![game_root.to_string()];
    config.script_args.extend(states);
    let mut app = standard_app(config)?;
    // The editor's own verbs, `export` among them, which the host binary
    // registers rather than the engine: on the web they are what a tab can do
    // rather than what a machine with a linker can.
    balaur_plugin::load_all(&mut app, extra)?;
    // No game root is the start screen: there is no second root until the
    // reader says which project, as on a desktop launched without one.
    if !game_root.is_empty() {
        file_api::add_root(&app.engine, game_root);
        // Forge's sync puts each locked dependency under `deps/<alias>/`.
        balaur_core::dependencies::install(&app.engine, std::path::Path::new(game_root));
    }
    seed_device(&app);
    app.load_project()?;
    Box::pin(balaur_render::kiss3d_backend::run_windowed_async(
        app,
        "balaur editor",
        Some(canvas_id),
    ))
    .await
}

/// Shipping mode: run a decoded pack. The caller lets the bytes it was
/// decoded from go first, so the run holds the pack's files once.
pub fn boot_pack(pack: Pack) -> Result<()> {
    let mut app = standard_app(AppConfig::packed(pack))?;
    seed_device(&app);
    app.load_project()?;
    let title = app
        .manifest()
        .map_or_else(|| BALAUR.to_string(), |m| m.name.clone());
    run(app, &title)
}
