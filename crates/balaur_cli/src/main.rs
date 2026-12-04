//! The `balaur` command line tool: create, run, export, and play projects.

// A browser has no command line: `main` is empty there and everything argv
// drives is compiled but never called. Nor does a build without the editor
// reach what only `edit` and `export` call.
#![cfg_attr(any(target_family = "wasm", not(feature = "editor")), allow(dead_code))]

use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use balaur::{App, AppConfig, Pack};
use clap::{Parser, Subcommand};
use export_cmd::ExportArgs;
#[cfg(not(target_arch = "wasm32"))]
use export_cmd::export_game;

mod api_dump;
#[cfg(not(target_arch = "wasm32"))]
mod image_tools;
// The editor's Export sheet, over the same library the command line drives.
#[cfg(all(not(target_family = "wasm"), feature = "compile"))]
mod check;
mod debugger;
#[cfg(not(target_family = "wasm"))]
mod deps_cmd;
mod engine_pin;
#[cfg(feature = "editor")]
mod export_api;
mod export_cmd;
#[cfg(feature = "editor")]
mod export_shared;
#[cfg(feature = "compile")]
mod fmt;
mod import_api;
// Asking a tab's reader for a file: only a page has a chooser.
#[cfg(all(feature = "import", target_family = "wasm"))]
mod import_web;
mod jobs;
#[cfg(feature = "compile")]
mod lsp;
mod new_project;
// The editor's start screen. A tab compiles it too: the editor's scripts name
// `project::*` whatever they run on, and what a tab cannot do it answers for.
#[cfg(feature = "editor")]
mod project_api;
mod project_tests;
// The start screen in a browser tab: the projects it keeps and the handshake
// that opens one, which is a page reload rather than a second process.
#[cfg(all(target_family = "wasm", feature = "editor"))]
mod project_web;
mod runtimes;
mod update;
mod version;
// IndexedDB behind a tab's files. No window needed: `project_web` forgets
// through it in every wasm build.
#[cfg(target_family = "wasm")]
mod web_store;

#[derive(Parser)]
#[command(name = "balaur", version = version::long(), about = "The Balaur game engine")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

// Each subcommand's arguments are built only when that subcommand runs.
#[derive(Subcommand)]
#[command(defer = true)]
enum Command {
    /// Create a new project directory with a starter scene and script.
    New {
        path: PathBuf,
        /// A starting point from the editor's library, rather than the one
        /// node an empty project has. `--template list` names them.
        #[arg(long)]
        template: Option<String>,
        /// The page a template with one is sized to, in pixels, and the
        /// window the project opens at: `page` frames a picture of this size.
        #[arg(long, value_name = "WIDTHxHEIGHT")]
        size: Option<String>,
    },
    /// Name the Balaur build a project is made with (`[application] engine`):
    /// this one, or `--engine`. The Forge builds the project on it.
    Pin {
        #[arg(default_value = ".")]
        path: PathBuf,
        /// A build's id rather than this one's: `v0.2.0-alpha.1`, `nightly-577592f`.
        #[arg(long)]
        engine: Option<String>,
    },
    /// Add another project as a dependency: `owner/name` on Forge, fetched
    /// into `deps/<alias>/` and pinned in `project.lock`, or a project folder
    /// on this machine, used as it is.
    Add {
        /// `owner/name` of a project on Forge, or a project folder.
        source: String,
        /// The folder name and `use` path, `deps/<alias>/`; the project's
        /// name in lowercase words joined by `_` unless given.
        #[arg(long = "as")]
        alias: Option<String>,
        /// Follow this branch rather than the project's default one.
        #[arg(long, conflicts_with = "tag")]
        branch: Option<String>,
        /// Pin this tag.
        #[arg(long)]
        tag: Option<String>,
        /// The project to add it to.
        #[arg(long, default_value = ".")]
        project: PathBuf,
    },
    /// Fill `deps/` from `project.lock`, locking any dependency it does not
    /// name yet. A dependency whose files do not match the lock is refused.
    Fetch {
        #[arg(default_value = ".")]
        path: PathBuf,
        /// Move each dependency to the newest commit of its branch or tag,
        /// and name the game's references the new files no longer have.
        #[arg(long)]
        update: bool,
        /// Only this dependency.
        #[arg(long)]
        only: Option<String>,
    },
    /// Run a project in dev mode: scripts hot reload automatically on save.
    Run {
        #[arg(default_value = ".")]
        path: PathBuf,
        /// Open this scene (project-relative) instead of the project's
        /// `main_scene`: a test harness's own scene around the game's.
        #[arg(long, value_name = "SCENE")]
        scene: Option<String>,
        /// Run without a window even when built with rendering support.
        #[arg(long)]
        headless: bool,
        /// Stop after N frames (useful for smoke tests and CI).
        #[arg(long)]
        frames: Option<u64>,
        /// Render to a hidden window: real GPU, no OS window. What an
        /// automation client or a visual CI job wants. Capture frames with
        /// `render.screenshot(path)` from the game or tool itself.
        #[arg(long)]
        offscreen: bool,
        /// Step the simulation at a fixed 60 Hz instead of at the measured
        /// frame time: the mode a replay or a networked peer reproduces.
        #[arg(long)]
        fixed_tick: bool,
        /// Follow the project's files in a run with no window, `--headless`,
        /// `--offscreen` or a build without one, which otherwise reloads
        /// nothing: a test's run is not edited under it. A window follows them.
        #[arg(long)]
        watch: bool,
        /// Run as if a finger reached the screen: the `touch` tag, the touch
        /// target floor, and a long press where a hover was.
        #[arg(long)]
        touch: bool,
        /// Save a PNG of the run, on the frame before `--frames` ends it. The
        /// game's own screen, with nothing of the editor over it.
        #[arg(long, value_name = "PATH", requires = "frames")]
        shot: Option<PathBuf>,
        /// The offscreen framebuffer as `WIDTHxHEIGHT` in physical pixels, in
        /// place of the project's `[window]` size: a poster or a showcase
        /// shot framed as the picture wants rather than as the game's screen
        /// is. Only an `--offscreen` run reads it.
        #[arg(long, value_name = "WIDTHxHEIGHT")]
        size: Option<String>,
        /// Preview the game as a device: `iphone`, `android`, `ipad` or
        /// `mac`. The window takes its size, unless `--size` says another
        /// (wider than tall is the device held sideways), what its screen
        /// covers is the safe area, and its notch, bars or window buttons
        /// are drawn over the game.
        #[arg(long, value_name = "NAME")]
        device: Option<String>,
        /// Aim the current 3D camera at everything the scene draws, every
        /// frame: a picture of a model or a material nobody placed a camera for.
        #[arg(long)]
        frame: bool,
        /// Write one `<tick> <digest>` line per frame. Two runs whose traces
        /// differ diverged at the first differing line.
        #[arg(long, value_name = "PATH")]
        trace_digest: Option<PathBuf>,
        /// Print what the boot and each frame stage cost when the run ends:
        /// the phases on the way to the first frame, then mean, worst and
        /// share of a 60 Hz frame. What a budget is set against.
        #[arg(long)]
        timings: bool,
        /// Write the same summary as JSON to this file when the run ends,
        /// with every gauge (the nodes, the memory): what a tool holding a
        /// budget reads. Logs the run's timings whether or not `--timings` prints them.
        #[arg(long, value_name = "PATH")]
        timings_json: Option<PathBuf>,
        /// Record the run — every tick's input and digest — to a file
        /// `balaur replay` can play back.
        #[arg(long, value_name = "PATH")]
        record: Option<PathBuf>,
        /// Serve the Debug Adapter Protocol on this port, so an editor can
        /// set breakpoints and step the game. Port 0 takes any free port and
        /// reports it.
        #[arg(long, value_name = "PORT")]
        debug: Option<u16>,
        /// Hold the boot until a debugger has attached and configured. The
        /// only way a breakpoint in `init` can fire, since scripts start
        /// before the frame loop does.
        #[arg(long, requires = "debug")]
        debug_wait: bool,
        /// Arguments for the project's own scripts, everything after `--`;
        /// they read them back with `engine::args()`.
        #[arg(last = true)]
        args: Vec<String>,
    },
    /// Export the project as an export pack: every script checked, scenes and
    /// manifest bundled.
    ///
    /// With `--target` or `--runtime` the export pack is carried inside a runtime
    /// binary instead, producing a game the player can just run.
    Export(ExportArgs),
    /// Serve diagnostics over the Language Server Protocol on stdin/stdout,
    /// for an editor outside Balaur. The same checks `balaur check` runs.
    Lsp {
        #[arg(default_value = ".")]
        path: PathBuf,
    },
    /// Run a project's own tests: every `tests/**/*.bs` is attached to a
    /// fresh node in a headless copy of the project and ticked; a logged
    /// error or a script that traps fails it.
    Test {
        #[arg(default_value = ".")]
        path: PathBuf,
        /// Frames each test runs for, so a test may await timers and replies.
        #[arg(long, default_value_t = 120)]
        frames: u64,
        /// Only tests whose path contains this.
        #[arg(long)]
        filter: Option<String>,
    },
    /// Check a project without running it: every script a scene attaches is
    /// compiled, and every finding is printed with its file and line.
    Check {
        #[arg(default_value = ".")]
        path: PathBuf,
        /// Fail on a warning too. `[check] strict = true` in `project.toml`
        /// says the same thing for every run.
        #[arg(long)]
        strict: bool,
        /// Report every script failure lint without counting it against --strict.
        #[arg(long)]
        audit_scripts: bool,
        /// Run all script lints, fail on proven traps or findings above this JSON baseline.
        #[arg(long, conflicts_with = "audit_scripts")]
        script_lint_baseline: Option<PathBuf>,
    },
    /// Format every script in a project, or the files given: indents, spaces
    /// and blank lines, the author's line breaks and comments kept.
    Fmt {
        /// The project, or the `.bs` files to format.
        #[arg(default_value = ".")]
        paths: Vec<PathBuf>,
        /// Report which files would change, and write nothing.
        #[arg(long)]
        check: bool,
    },
    /// Update this install — the binary, the bundled editor and its runtime
    /// template — to the newest build on this one's channel.
    Update(UpdateOpts),
    /// Open a project in the balaur editor (the editor itself is a balaur
    /// project; see the `editor/` directory).
    Edit(EditOpts),
    /// Play back a recording made with `run --record`.
    ///
    /// The recording carries its project and every tick's input, so this
    /// needs nothing else. With `--verify` it also re-checks each tick's
    /// digest and stops at the first that disagrees — which is the tick the
    /// simulation stopped being reproducible.
    Replay {
        file: PathBuf,
        /// Compare each tick against the recorded digest.
        #[arg(long)]
        verify: bool,
        /// Print every digest slice at this tick and exit. Run it on both
        /// machines' recordings and diff to see exactly what parted.
        #[arg(long, value_name = "TICK")]
        entries_at: Option<u64>,
    },
    /// Run an export pack (no sources, no compiler, no watcher).
    Play {
        pack: PathBuf,
        /// Stop after N frames (useful for smoke tests and CI).
        #[arg(long)]
        frames: Option<u64>,
    },
    /// Print the script API as JSON: every module, function and constant a
    /// script can reach. Read from a booted engine, not from the source, so
    /// derived constants are included and nothing can drift.
    Api,
    /// Bring a model or a sprite into a project. A `.glb` becomes the file
    /// under `models/`, its node hierarchy as a scene with `bone3d` on every
    /// joint, and its animations as a clip library; an `.aseprite` becomes
    /// an atlas under `art/`, a `sprite_sheet` under `sheets/` with every
    /// frame, tag and slice, and one clip per tag under `animations/` — all
    /// plain TOML the editor edits.
    Import {
        /// The file to import: a self-contained `.glb`, or an `.aseprite`.
        file: PathBuf,
        /// The project to write into.
        #[arg(long, default_value = ".")]
        project: PathBuf,
        /// A layer of an `.aseprite` to composite, repeatable; none means
        /// the layers visible in the editor.
        #[arg(long = "layer")]
        layers: Vec<String>,
    },
    /// Write a smaller copy of a project's images, as the variant one target
    /// answers to: `wall.png` gains `wall.web.png`, and an export for that
    /// target folds it onto the name the scene already uses, recording the
    /// size the original was drawn at so a sprite over it stays that size.
    /// Pixel art, sampled nearest, is left alone.
    Shrink {
        /// The project whose images to shrink.
        #[arg(default_value = ".")]
        path: PathBuf,
        /// The target the copy is for: `web`, `mobile`, `android`, `ios`.
        #[arg(long, default_value = "web")]
        tag: String,
        /// The fraction of the original to scale to.
        #[arg(long, default_value_t = 0.5)]
        scale: f32,
    },
    /// Pack loose frames onto one page: `art/<name>.webp`, a `sprite_sheet`
    /// under `sheets/` with every frame, a tag per run of numbered frames
    /// (`walk_01`, `walk_02`) or single picture, and a clip per run under
    /// `animations/`. A folder is read in numbered order.
    Atlas {
        /// Folders of frames, or the frames themselves.
        #[arg(required = true)]
        inputs: Vec<PathBuf>,
        /// What the page, the sheet and the clips are called.
        #[arg(long)]
        name: String,
        /// The project to write into.
        #[arg(long, default_value = ".")]
        project: PathBuf,
        /// Frames a second a clip plays at.
        #[arg(long, default_value_t = 12.0)]
        fps: f32,
    },
}

mod traces;
mod vocabulary;
#[cfg(all(target_arch = "wasm32", feature = "window"))]
mod web;
#[cfg(all(target_arch = "wasm32", feature = "window", feature = "editor"))]
mod web_editor;
#[cfg(all(target_arch = "wasm32", feature = "window", feature = "editor"))]
mod web_export;
#[cfg(not(target_arch = "wasm32"))]
use traces::replay_session;
use traces::{end_timings, log_timings, record_to, trace_digest_to};

// Rayon's pool, built from Web Workers because `std::thread` spawns none on
// this target. The page awaits `initThreadPool` before `start`; only the
// shared-memory template has it, and rapier's solver is what uses it.
use crate::vocabulary::keys;
use crate::vocabulary::words;
#[cfg(all(target_family = "wasm", target_feature = "atomics"))]
#[allow(
    unreachable_pub,
    reason = "exported to the page by wasm-bindgen, not to another crate"
)]
pub use wasm_bindgen_rayon::init_thread_pool;

const ENGINE: &str = "engine";
const QUIT: &str = "quit";

/// In a browser there is no command line: the page calls `web::start` with
/// a canvas and a pack instead, and wasm-bindgen runs this empty `main` on
/// load. Everything the CLI would do from argv is native-only below.
#[cfg(target_arch = "wasm32")]
fn main() {}

/// The level `RUST_LOG` asks for; info when it says nothing.
#[cfg(not(target_arch = "wasm32"))]
fn log_level() -> tracing::level_filters::LevelFilter {
    match std::env::var("RUST_LOG").ok().as_deref() {
        Some(words::log_levels::DEBUG) => tracing::level_filters::LevelFilter::DEBUG,
        Some(words::log_levels::TRACE) => tracing::level_filters::LevelFilter::TRACE,
        Some(words::log_levels::WARN) => tracing::level_filters::LevelFilter::WARN,
        Some(words::log_levels::ERROR) => tracing::level_filters::LevelFilter::ERROR,
        _ => tracing::level_filters::LevelFilter::INFO,
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<()> {
    balaur::timings::mark_start();
    // A test run keeps its saves, logs and editor preferences out of the user's own.
    if let Some(dir) = std::env::var_os("BALAUR_DATA_DIR") {
        balaur::engine_api::set_platform_data_dir(dir.into());
    }
    // The capturing logger tees to stderr and to the in-engine ring buffer
    // that powers `log.since` (the editor's Output dock).
    balaur::logbuf::capture(log_level());
    // A standalone build is a game: the pack is appended to this very executable,
    // so boot it and never look at argv. A plain build finds nothing here and
    // carries on as the CLI.
    if let Some(pack) = balaur::standalone::own_pack()? {
        return boot_own_pack(&pack);
    }
    dispatch(Cli::parse_from(argv()).command)
}

/// The edited game's `[input]`, handed to the input plugin.
///
/// A manifest that cannot be read, or that declares no input, leaves the
/// editor's own bindings in place; the editor still opens.
#[cfg(not(target_arch = "wasm32"))]
fn declare_game_input(app: &balaur::App, game: &Path) {
    let Ok(text) = std::fs::read_to_string(game.join("project.toml")) else {
        return;
    };
    let Ok(manifest) = text.parse::<toml::Value>() else {
        return;
    };
    let Some(input) = manifest.get("input") else {
        return;
    };
    if let Err(why) = balaur::input::actions::declare_manifest(&app.engine, input) {
        tracing::warn!("the game's [input] was not read: {why}");
    }
}

/// The pack appended to this executable, booted as the game it is.
#[cfg(not(target_arch = "wasm32"))]
fn boot_own_pack(pack: &[u8]) -> Result<()> {
    // A shipped game has no command line to ask for a frame budget, and a
    // smoke test that never exits is not a smoke test. This is the seam CI
    // uses to prove an exported game actually boots and runs.
    let Some(frames) = frame_budget() else {
        return balaur::boot_pack(pack);
    };
    let mut app = balaur::standard_app(AppConfig::packed(Pack::decode(pack)?))?;
    app.load_project()?;
    for _ in 0..frames {
        app.tick(balaur::fixed_dt());
    }
    Ok(())
}

/// `balaur import`, or the same refusal when the importers are not built in.
#[cfg(all(not(target_arch = "wasm32"), feature = "import"))]
fn import(file: &Path, project: &Path, layers: &[String]) -> Result<()> {
    balaur_import::import_and_report(file, project, layers)
}

#[cfg(all(not(target_arch = "wasm32"), not(feature = "import")))]
fn import(file: &Path, project: &Path, layers: &[String]) -> Result<()> {
    let _ = (file, project, layers);
    anyhow::bail!("this build has no importers: build with the `import` feature")
}

/// Each subcommand, to the one function that runs it.
#[cfg(not(target_arch = "wasm32"))]
#[allow(
    clippy::too_many_lines,
    reason = "one arm a subcommand, each a call to the function that runs it"
)]
fn dispatch(command: Command) -> Result<()> {
    match command {
        Command::Api => api_dump::dump_api(),
        images @ (Command::Shrink { .. } | Command::Atlas { .. }) => image_tools::run(images),
        Command::Import {
            file,
            project,
            layers,
        } => import(&file, &project, &layers),
        Command::New {
            path,
            template,
            size,
        } => {
            let page = size.as_deref().map(new_project::size_of).transpose()?;
            new_project::create(&path, template.as_deref(), page)
        }
        Command::Pin { path, engine } => engine_pin::pin(&path, engine.as_deref()),
        Command::Add {
            source,
            alias,
            branch,
            tag,
            project,
        } => deps_cmd::add(
            &project,
            &source,
            alias.as_deref(),
            branch.as_deref(),
            tag.as_deref(),
        ),
        Command::Fetch { path, update, only } => deps_cmd::fetch(&path, update, only.as_deref()),
        Command::Run {
            path,
            scene,
            headless,
            frames,
            offscreen,
            fixed_tick,
            watch,
            touch,
            shot,
            size,
            device,
            frame,
            trace_digest,
            timings,
            timings_json,
            record,
            debug,
            debug_wait,
            args,
        } => run_project(&RunOpts {
            path,
            scene,
            display: Display::of(headless, offscreen),
            frames,
            shot,
            size,
            device,
            frame,
            fixed_tick,
            watch,
            touch,
            trace_digest,
            timings,
            timings_json,
            record,
            debug,
            debug_wait,
            args,
        }),
        Command::Replay {
            file,
            verify,
            entries_at,
        } => replay_session(&file, verify, entries_at),
        Command::Edit(opts) => edit_project(&opts),
        Command::Export(args) => export_game(&args),
        #[cfg(feature = "compile")]
        Command::Check {
            path,
            strict,
            audit_scripts,
            script_lint_baseline,
        } => check::project(
            &path,
            strict,
            audit_scripts,
            script_lint_baseline.as_deref(),
        ),
        Command::Test {
            path,
            frames,
            filter,
        } => project_tests::test_project(&path, frames, filter.as_deref()),
        #[cfg(feature = "compile")]
        Command::Lsp { path } => lsp::run(&path),
        #[cfg(feature = "compile")]
        Command::Fmt { paths, check } => fmt::run(&paths, check),
        #[cfg(not(feature = "compile"))]
        Command::Check { .. } | Command::Lsp { .. } | Command::Fmt { .. } => {
            anyhow::bail!("this build has no script compiler: build with the `compile` feature")
        }
        Command::Update(opts) => update::run(&opts),
        Command::Play { pack, frames } => play_pack(&pack, frames),
    }
}

/// `balaur play`: an export pack, windowed, or headless for a frame budget.
fn play_pack(pack: &Path, frames: Option<u64>) -> Result<()> {
    let bytes = std::fs::read(pack).with_context(|| format!("reading {}", pack.display()))?;
    let head = Pack::decode(&bytes)?;
    // A pack in pieces has its tail beside it, on hand from the first frame.
    if let Some(tail) = balaur::pack_tail::Tail::of(&head) {
        let path = pack.with_file_name(&tail.file);
        let bytes = std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
        balaur::pack_tail::deliver(Pack::decode(&bytes)?);
    }
    let mut config = AppConfig::packed(head);
    // Beside the pack: this executable is the CLI, not the game.
    config.extensions = Some(pack.with_file_name(balaur::standalone::EXTENSIONS_DIR));
    let mut app = balaur::standard_app(config)?;
    balaur::seed_device(&app);
    app.load_project()?;
    if let Some(frames) = frames {
        for _ in 0..frames {
            app.tick(balaur::fixed_dt());
        }
        return Ok(());
    }
    let title = app
        .manifest()
        .map_or_else(|| words::general::BALAUR.to_string(), |m| m.name.clone());
    balaur::run(app, &title)
}

/// A frame budget as a quit-after-N system, so it works the same in every
/// loop: windowed, offscreen, or headless. `shot` is asked for a frame before
/// the quit, so the backend has one more frame to render and write it.
fn add_frame_budget(app: &mut App, frames: u64, shot: Option<PathBuf>) {
    let mut count = 0u64;
    app.add_system(balaur::Stage::Last, move |eng, _| {
        count += 1;
        if let Some(path) = shot.as_ref().filter(|_| count + 1 == frames) {
            balaur::render::request_screenshot(eng, path.clone());
        }
        if count >= frames {
            eng.request_quit();
        } else {
            // A budget is frames to draw: under `[window] low_processor`
            // nothing else asks for them, and the run would never end.
            balaur_core::wake::wake();
        }
    });
}

/// Frames a standalone game should run before quitting, from `BALAUR_FRAMES`.
fn frame_budget() -> Option<u64> {
    std::env::var("BALAUR_FRAMES").ok()?.parse().ok()
}

/// Where a run puts its frames. `--headless` and `--offscreen` are one choice
/// with three answers, not two independent flags: offscreen wins when both are
/// given, because it is the one that still needs a GPU.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Display {
    Windowed,
    Headless,
    Offscreen,
}

impl Display {
    fn of(headless: bool, offscreen: bool) -> Self {
        match (offscreen, headless) {
            (true, _) => Self::Offscreen,
            (false, true) => Self::Headless,
            (false, false) => Self::Windowed,
        }
    }
}

#[allow(
    clippy::struct_excessive_bools,
    reason = "each is one command-line flag, and they are not exclusive"
)]
struct RunOpts {
    path: PathBuf,
    scene: Option<String>,
    display: Display,
    frames: Option<u64>,
    /// Where to write a picture of the run, taken on the frame before it ends.
    shot: Option<PathBuf>,
    /// An offscreen run's framebuffer, `WIDTHxHEIGHT`, over the project's window size.
    size: Option<String>,
    /// The device the run previews the game as, `--device`.
    device: Option<String>,
    frame: bool,
    fixed_tick: bool,
    /// A run with no window follows its files only when asked.
    watch: bool,
    touch: bool,
    trace_digest: Option<PathBuf>,
    timings: bool,
    timings_json: Option<PathBuf>,
    record: Option<PathBuf>,
    debug: Option<u16>,
    debug_wait: bool,
    args: Vec<String>,
}

/// What `update` was asked for. A build follows the channel its own version
/// names (docs/RELEASING.md); everything here is a way of saying otherwise.
#[derive(clap::Args)]
pub(crate) struct UpdateOpts {
    /// Release channel to follow: alpha, beta, rc, stable or nightly.
    #[arg(long)]
    channel: Option<String>,
    /// One exact release, by its version tag, rather than whatever a
    /// channel holds now.
    #[arg(long, conflicts_with = "channel")]
    version: Option<String>,
    /// Only report whether an update exists.
    #[arg(long)]
    check: bool,
    /// Install the published build even when it is older than this one.
    #[arg(long)]
    allow_downgrade: bool,
}

/// What `edit` was asked for. One bag rather than eight arguments, and the
/// flags clap parses rather than a second spelling of them.
#[derive(clap::Args)]
struct EditOpts {
    /// The game project to edit.
    #[arg(default_value = ".")]
    path: PathBuf,
    /// The editor project to run (defaults to the bundled one, also
    /// overridable with BALAUR_EDITOR).
    #[arg(long)]
    editor: Option<PathBuf>,
    /// Stop after N frames (smoke tests).
    #[arg(long)]
    frames: Option<u64>,
    /// Save a PNG of the editor on the frame before `--frames` ends it, once
    /// every start-up state has had the run to settle.
    #[arg(long, value_name = "PATH", requires = "frames")]
    shot: Option<PathBuf>,
    /// Render the editor to a hidden window: real GPU, no OS window.
    /// What a visual CI job wants, and the only way to capture the
    /// editor without one popping up.
    #[arg(long)]
    offscreen: bool,
    /// Start-up state for the editor scripts (workspace id, "palette",
    /// "light", "play"), mirroring the design prototype's startWorkspace.
    #[arg(long)]
    state: Option<String>,
    /// The offscreen framebuffer, as `WIDTHxHEIGHT` in physical pixels.
    /// What renders the shell at a phone's or a tablet's size, so the
    /// layout every screen class gets is a picture CI can compare.
    #[arg(long, value_name = "WIDTHxHEIGHT")]
    size: Option<String>,
    /// Run as if a finger reached the screen: the `touch` tag, the touch
    /// target floor, and a long press where a hover was. What proves the
    /// touch half without a phone.
    #[arg(long)]
    touch: bool,
    /// Print what the boot and each frame cost when the editor closes. The
    /// editor's own shell is most of a frame, so this is how a slow one is
    /// read, and the boot table is where a slow start is.
    #[arg(long)]
    timings: bool,
}

fn run_project(opts: &RunOpts) -> Result<()> {
    let RunOpts {
        path,
        scene,
        display,
        frames,
        shot,
        size,
        device,
        frame,
        fixed_tick,
        watch,
        touch,
        trace_digest,
        timings: _,
        timings_json,
        record,
        debug,
        debug_wait,
        args,
    } = opts;
    let (display, frames) = (*display, *frames);
    // Parsed before the engine boots, so a typo fails in a millisecond.
    let (size, device) = asked_screen(size.as_deref(), device.as_deref())?;
    engine_pin::say_if_other(path);
    let mut config = AppConfig::dev(path.to_string_lossy().as_ref());
    config.script_args.clone_from(args);
    // A run that opens a window is one somebody edits under; a test's is not.
    config.watch = *watch || (display == Display::Windowed && cfg!(feature = "window"));
    let mut app = balaur::timings::boot(ENGINE, || balaur::standard_app(config))?;
    // Before the project loads, so a client that waits can have breakpoints
    // in place by the time `init` runs.
    let _debugger = debugger::start_debugger(&mut app, *debug, *debug_wait)?;
    // Before the recording starts, so its header names the scene a replay opens.
    if let Some(scene) = scene {
        app.set_main_scene(scene.clone());
    }
    // Before the project loads, for the same reason a replay sets its mode
    // there: a script's `init` already takes await tokens and draws from the
    // RNG, and the header has to hold the values it started from.
    if let Some(out) = record {
        record_to(&app, out, path)?;
    }
    balaur::seed_device(&app);
    if *touch {
        pretend_touchscreen(&app);
    }
    balaur::timings::boot(keys::PROJECT, || app.load_project())?;
    preview_device(&app, device, size);
    if *fixed_tick {
        app.set_fixed_dt(Some(balaur::fixed_dt()));
    }
    if let Some(trace) = trace_digest {
        if !*fixed_tick {
            tracing::warn!(
                "--trace-digest without --fixed-tick: the trace follows wall-clock frame times and will not match another machine's"
            );
        }
        trace_digest_to(&mut app, trace)?;
    }
    let title = app
        .manifest()
        .map_or_else(|| words::general::BALAUR.to_string(), |m| m.name.clone());
    // Registered last, so the frame it folds in is the whole frame.
    let timings = (opts.timings || timings_json.is_some()).then(|| log_timings(&mut app));
    let engine = app.engine.clone();
    if display == Display::Headless {
        balaur::keep_log(&app);
        match frames {
            Some(frames) => {
                for _ in 0..frames {
                    if engine.quit_requested() {
                        break;
                    }
                    app.tick(balaur::fixed_dt());
                }
            }
            None => app.run(),
        }
        balaur_core::replay::stop_recording(&engine, QUIT);
        balaur::logbuf::flush_file();
        if let Some(log) = &timings {
            end_timings(log, opts.timings, timings_json.as_deref())?;
        }
        exit_with(engine.exit_code());
        return Ok(());
    }
    if let Some(frames) = frames {
        add_frame_budget(&mut app, frames, shot.clone());
    }
    if *frame {
        app.add_system(balaur::Stage::Last, |eng, _| {
            balaur::render::frame_scene(eng);
        });
    }
    let ran = if display == Display::Offscreen {
        // The game's own window size, so a shot is framed as a player sees it:
        // a portrait phone game rendered 16:9 is a picture of the wrong game.
        // `--size` is for the shot that is not the game's screen: a poster.
        let window = balaur_core::project::WindowSettings::of(&app.engine);
        let (width, height) = size.unwrap_or((window.width, window.height));
        balaur::run_offscreen(app, &title, width, height)
    } else {
        balaur::run(app, &title)
    };
    balaur_core::replay::stop_recording(&engine, QUIT);
    if let Some(log) = &timings {
        end_timings(log, opts.timings, timings_json.as_deref())?;
    }
    ran?;
    exit_with(engine.exit_code());
    Ok(())
}

/// End the process with the code a script quit with, once the run is over.
fn exit_with(code: i32) {
    if code != 0 {
        std::process::exit(code);
    }
}

/// The editor's offscreen framebuffer: 16:9, which is what every screen a
/// showcase image or clip is watched on happens to be, and what a video site
/// expects uploaded to it. A *game* renders offscreen at its own
/// `window/width` and `window/height` instead.
const OFFSCREEN_SIZE: (u32, u32) = (1920, 1080);

/// Answer as a screen a finger reaches, on a machine with no such screen.
///
/// The fact and the tag together, because they are read by different halves:
/// a widget asks the fact for its touch floor, and a setting asks the tag for
/// `[override.touch]`. Set once the project is loaded and before the first
/// tick, which is where the recording takes its header from.
fn pretend_touchscreen(app: &balaur_core::App) {
    let mut facts = balaur_core::facts::platform(&app.engine);
    facts.touchscreen = true;
    app.engine
        .resource::<balaur_core::facts::Facts>()
        .borrow_mut()
        .0 = Some(facts);
    app.engine
        .resource::<balaur_core::tags::Tags>()
        .borrow_mut()
        .set_input_class(true);
}

/// A device the run previews the game as.
type Previewed = &'static balaur_core::devices::Device;

/// The framebuffer `--size` asks for, and the device `--device` does.
type AskedScreen = (Option<(u32, u32)>, Option<Previewed>);

/// What `--size` and `--device` ask for: the framebuffer, and the device the
/// run previews the game as, or what `--device` could have named.
fn asked_screen(size: Option<&str>, device: Option<&str>) -> Result<AskedScreen> {
    let size = size.map(|text| offscreen_size(Some(text))).transpose()?;
    let device = device
        .map(|name| {
            balaur_core::devices::Device::named(name).ok_or_else(|| {
                anyhow::anyhow!(
                    "--device {name}: not a device; one of {}",
                    balaur_core::devices::Device::names()
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })
        })
        .transpose()?;
    Ok((size, device))
}

/// Run as `device`, where one was asked for: the window its size, unless
/// `--size` asked for another, and the facts and the drawing
/// that follow the preview. After the project loads, whose `[window]` size it
/// stands in for.
fn preview_device(app: &balaur_core::App, device: Option<Previewed>, size: Option<(u32, u32)>) {
    let Some(device) = device else {
        return;
    };
    balaur_core::devices::preview(&app.engine, device);
    let (width, height) = size.unwrap_or_else(|| (device.size[0] as u32, device.size[1] as u32));
    for (key, length) in [("window/width", width), ("window/height", height)] {
        balaur_core::settings::set(&app.engine, key, toml::Value::Integer(length.into()));
    }
}

/// `WIDTHxHEIGHT` as the framebuffer to render offscreen into, or the
/// default where nothing asked. A size the shell cannot draw in is the
/// caller's to choose: the point of the flag is to see what it does.
fn offscreen_size(asked: Option<&str>) -> Result<(u32, u32)> {
    asked.map_or(Ok(OFFSCREEN_SIZE), new_project::size_of)
}

/// A canonical path the rest of the engine can join to with `/`.
///
/// Windows' canonical form is a `\\?\` UNC path, which turns *off* path
/// normalisation: the editor builds `<root>/project.toml` by hand and every
/// such join then fails to open.
fn joinable(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) => PathBuf::from(rest),
        None => path.to_path_buf(),
    }
}

#[cfg(not(feature = "editor"))]
fn edit_project(_: &EditOpts) -> Result<()> {
    anyhow::bail!("this build has no editor: build with the `editor` feature")
}

#[cfg(feature = "editor")]
fn edit_project(opts: &EditOpts) -> Result<()> {
    let EditOpts {
        path,
        editor,
        frames,
        shot,
        offscreen,
        state,
        size,
        touch,
        timings,
    } = opts;
    // A folder with no manifest is not an error: it is somebody who ran the
    // editor without saying which project, and the start screen is the answer.
    let opened = path.join("project.toml").is_file();
    let game = if opened {
        joinable(
            &path
                .canonicalize()
                .with_context(|| format!("project not found: {}", path.display()))?,
        )
    } else {
        PathBuf::new()
    };
    let editor_root =
        editor_project(editor.clone()).context("no editor project found; pass --editor <dir>")?;
    let _ = EDITOR_IN_USE.set(
        editor_root
            .canonicalize()
            .unwrap_or_else(|_| editor_root.clone()),
    );
    let mut config = AppConfig::dev(editor_root.to_string_lossy().as_ref());
    config.script_args = vec![game.to_string_lossy().into_owned()];
    // The start screen is a start-up state like any other, so a caller that
    // named one of its own still gets it.
    let opening = if opened {
        state.clone()
    } else {
        Some(
            state
                .as_ref()
                .map_or_else(|| "manager".to_string(), |asked| format!("manager,{asked}")),
        )
    };
    if let Some(state) = opening {
        config.script_args.push(state);
    }
    let mut app = balaur::timings::boot(ENGINE, || balaur::standard_app(config))?;
    // Registered here rather than in the engine: these are the CLI's library,
    // and the editor is the only app with a button for them.
    #[cfg(not(target_family = "wasm"))]
    balaur::timings::boot("plugins", || {
        balaur_plugin::load_all(&mut app, &mut own_modules(&game, Some(editor_root.clone())))
    })?;
    // The editor's project is the editor; the game it edits is another root,
    // and every path it reads back is an absolute one inside it. With no
    // project there is no second root until one is opened.
    if opened {
        balaur::file_api::add_root(&app.engine, &game);
        // Each of the game's dependencies is a root of its own inside it.
        balaur::dependencies::install(&app.engine, &game);
    }
    // Before the project loads: the editor's scripts read the platform at
    // init, and a fact that lands after that is a frame of the wrong shell.
    balaur::seed_device(&app);
    if *touch {
        pretend_touchscreen(&app);
    }
    balaur::timings::boot(keys::PROJECT, || app.load_project())?;
    // The engine read the *editor's* `[input]`, so hand it the game's: without
    // this every action a played game asks for reads zero.
    #[cfg(not(target_arch = "wasm32"))]
    if opened {
        declare_game_input(&app, &game);
    }
    if let Some(frames) = *frames {
        add_frame_budget(&mut app, frames, shot.clone());
    }
    // With no window nothing runs the UI pass: a pass on no screen does, so a
    // headless editor is the one a window shows.
    #[cfg(not(feature = "window"))]
    if !*offscreen {
        let (wide, tall) = offscreen_size(size.as_deref())?;
        balaur::ui::pass_without_window(&mut app, wide as f32, tall as f32);
    }
    // Registered last, so the frame it folds in is the whole frame.
    let log = timings.then(|| log_timings(&mut app));
    let ran = if *offscreen {
        let (wide, tall) = offscreen_size(size.as_deref())?;
        balaur::run_offscreen(app, "balaur editor", wide, tall)
    } else {
        balaur::run(app, "balaur editor")
    };
    if let Some(log) = &log {
        traces::print_timings(log);
    }
    ran
}

/// The editor this run edits with, which opening another project keeps: a
/// new process left to find its own may take another, an installed build's.
pub(crate) static EDITOR_IN_USE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// The project this binary runs as the editor: `--editor`, `BALAUR_EDITOR`,
/// the one beside a downloaded build, else the one beside the engine sources.
pub(crate) fn editor_project(asked: Option<PathBuf>) -> Option<PathBuf> {
    asked
        .or_else(|| std::env::var("BALAUR_EDITOR").ok().map(PathBuf::from))
        .or_else(|| {
            // A downloaded build: the editor project ships beside the binary.
            // This has to come before the source-tree guess, whose baked-in
            // path belongs to whatever machine did the build.
            let exe = std::env::current_exe().ok()?;
            balaur::standalone::data_roots(exe.parent()?)
                .into_iter()
                .find_map(|root| root.join("editor").canonicalize().ok())
                .map(|p| joinable(&p))
        })
        .or_else(|| {
            // The editor that ships next to the engine sources.
            let candidate = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../editor");
            candidate.canonicalize().ok().map(|p| joinable(&p))
        })
}

/// What this binary adds to a project it edits, compiles, checks or probes:
/// `export`, `import`, `project` with `forge` and the half of `dependency`
/// that writes, `debugger` and `script`, each the editor's. Only a script of
/// `editor`, the [`editor_project`], or one under a game's or an addon's
/// `editor/` folder may call them, and a game's runtime does not carry them.
///
/// One list rather than one per path. A module registered on some paths and
/// not others is a project the editor cannot open, and the failure lands on
/// the missing item — `bundle web` reporting "Missing item" — rather than on
/// the path that forgot it.
#[cfg(not(target_family = "wasm"))]
#[cfg_attr(
    not(feature = "editor"),
    allow(
        clippy::needless_pass_by_value,
        reason = "only an editor build hands the editor's root on"
    )
)]
pub(crate) fn own_modules(
    project: &std::path::Path,
    editor: Option<PathBuf>,
) -> Vec<Box<dyn balaur_plugin::Plugin>> {
    #[cfg(not(feature = "editor"))]
    let _ = editor;
    vec![
        #[cfg(feature = "editor")]
        Box::new(export_api::ExportPlugin::new(project.to_path_buf())),
        Box::new(import_api::ImportPlugin::new(project.to_path_buf())),
        #[cfg(feature = "editor")]
        Box::new(project_api::ProjectPlugin::new()),
        #[cfg(feature = "editor")]
        Box::new(balaur::ToolsPlugin::new(editor)),
    ]
}

/// The command line, plus the arguments a double-clicked bundle cannot give
/// itself: Finder starts an app with none and a working directory of `/`, so
/// `Balaur.app` would open on clap's help and quit.
fn argv() -> Vec<std::ffi::OsString> {
    let mut args: Vec<std::ffi::OsString> = std::env::args_os()
        // Finder hands a bundle its process serial number on older systems.
        .filter(|arg| !arg.to_string_lossy().starts_with("-psn_"))
        .collect();
    if args.len() > 1 {
        return args;
    }
    // No project named: `edit` with no path, which opens the start screen.
    // A bundle never opens last time's project by itself — Finder starts it
    // with no arguments, and the screen is where a reader says which one.
    args.push("edit".into());
    args
}

#[cfg(test)]
mod tests {
    use super::joinable;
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
            .unwrap()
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
}
