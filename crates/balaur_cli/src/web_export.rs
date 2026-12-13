//! `export.*` in a browser: the exports a tab can finish by itself.
//!
//! Producing a pack is file work: every script compiled and checked, scenes
//! and manifest gathered, no linker involved, so it runs here exactly as it
//! does on a desktop. So does a web bundle, which is that pack zipped beside
//! the glue, the module and a shell page this tab already fetched to be
//! running at all. Every other target fuses a pack onto a native runtime
//! template, and a browser cannot link, so they are not offered: the sheet
//! shows what a tab can do, and `balaur export --target` on a machine is
//! still how the rest is built.
//!
//! What an export produces is not written into the project. It is handed to
//! the page as bytes to download, so a twenty-megabyte bundle never lands in
//! someone's browser storage and never ends up inside the next export.

use std::cell::RefCell;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, anyhow};
use balaur::{Engine, Stage};
use balaur_script::{Effect, Module, Value};

use crate::export_shared::{ExportCore, ExportEvent, PREVIEW_DOC};
use crate::jobs::pump;

use crate::vocabulary::keys;
use crate::vocabulary::words;
/// The file a web bundle keeps its pack under, as the shell page loads it.
use balaur::standalone::BUNDLED_PACK;

thread_local! {
    /// What the last export produced, waiting for the page to take it. One
    /// slot: a second export replaces what the first left.
    static PRODUCED: RefCell<Option<(String, Vec<u8>)>> = const { RefCell::new(None) };

    /// How many exports are in flight, so the sheet can refuse a second click.
    static RUNNING: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The project being edited plus what only a tab has: where the runtimes it
/// would ship are served from.
struct ExportState {
    core: ExportCore,
    runtimes: String,
}

impl AsMut<ExportCore> for ExportState {
    fn as_mut(&mut self) -> &mut ExportCore {
        &mut self.core
    }
}

/// The editor's export verb in a browser, registered by the web entry point.
pub(crate) struct WebExportPlugin {
    project: PathBuf,
    runtimes: String,
}

impl WebExportPlugin {
    /// `runtimes` is where each web runtime is served from, a directory apiece
    /// named for it: `<runtimes>/web-2d/balaur_bg.wasm`.
    pub(crate) fn new(project: PathBuf, runtimes: String) -> Self {
        Self { project, runtimes }
    }
}

impl balaur_plugin::Plugin for WebExportPlugin {
    fn name(&self) -> &'static str {
        words::export_api::EXPORT
    }

    fn declare(&mut self, reg: &mut balaur_plugin::Registry<'_>) -> Result<()> {
        reg.insert_resource(ExportState {
            core: ExportCore::new(self.project.clone()),
            runtimes: self.runtimes.clone(),
        });
        reg.add_system(Stage::First, pump::<ExportState, ExportEvent>);
        let mut m = reg.script_module(words::export_api::EXPORT)?.editor_only();
        install_export_api(&mut m);
        Ok(())
    }
}

fn install_export_api(m: &mut Module<Engine>) {
    m.module_doc(
        "Exports the project being edited, from a browser. `targets` is what a tab can build alone: a pack and a web bundle.",
    );
    m.records(&[
        (
            "Target",
            "{ name: string, runtime: string, bundle: bool, installed: bool, fetchable: bool, note: string }",
            "A target the project can be exported for, and what building it needs.",
        ),
        (
            "Preview",
            "{ source: string, before: int, after: int, width: int, height: int, drawn_width: int, drawn_height: int, gpu_bytes: int }",
            "What one file becomes in a target's pack.",
        ),
        (
            "StartOptions",
            "{ download: bool?, sign: string?, output: string? }",
            "How `start` exports: `download` fetches a missing template, `sign` names an identity, `output` overrides where it lands.",
        ),
    ]);
    m.describe(&[
        (words::functions::TARGETS, &[], "() -> [Target]", "Every target this tab can build, each `{ name, runtime, bundle, installed, fetchable, note }`."),
        (words::functions::START, &[], "(target: string, options: StartOptions?) -> bool", "Export the edited project for one target. The bytes go to the page to download rather than into the project. Answers false while a recording plays."),
        (words::functions::OUTPUT, &[], "(target: string) -> string", "The file name an export for this target produces."),
        (words::functions::RUNNING_COUNT, &[], "() -> int", "How many exports are in flight."),
        (words::functions::PREVIEW, &[], "(path: string, target: string) -> Preview?", PREVIEW_DOC),
    ]);
    m.function(words::functions::TARGETS, |eng: &Engine, ()| {
        let project = eng.resource::<ExportState>().borrow().core.project.clone();
        Ok(targets(&project))
    })
    .effect(Effect::Reads);
    m.function(
        words::functions::START,
        |eng: &Engine, (target, opts): (&str, Option<Value>)| {
            let _ = opts;
            Ok(start(eng, target))
        },
    )
    .effect(Effect::External);
    m.function(words::functions::OUTPUT, |eng: &Engine, target: &str| {
        let state = eng.resource::<ExportState>();
        let project = state.borrow().core.project.clone();
        let name = name_of(&project);
        Ok(Value::Str(match target {
            words::targets::WEB => format!("{name}-web.zip"),
            _ => format!("{name}.bpak"),
        }))
    })
    .effect(Effect::Reads);
    m.function(words::functions::RUNNING_COUNT, |_: &Engine, ()| {
        Ok(i64::try_from(RUNNING.with(std::cell::Cell::get)).unwrap_or(i64::MAX))
    })
    .effect(Effect::Reads);
    m.function(
        words::functions::PREVIEW,
        |eng: &Engine, (path, target): (&str, &str)| {
            let project = eng.resource::<ExportState>().borrow().core.project.clone();
            Ok(crate::export_shared::preview(&project, path, target))
        },
    )
    .effect(Effect::Reads);
}

/// What the sheet draws one row from. Both are ready the moment the tab is:
/// nothing to install, because the pack is built here and the runtime a
/// bundle ships is served beside this page.
fn targets(project: &Path) -> Value {
    let web = balaur_export::runtime_of(
        project,
        words::targets::WEB,
        &balaur_export::SmallestRuntime::default(),
    )
    .unwrap_or_else(|_| words::targets::WEB.into());
    let rows = [
        (
            words::targets::PACK,
            words::targets::PACK.to_string(),
            false,
            "a .bpak the engine plays anywhere",
        ),
        (
            words::targets::WEB,
            web,
            true,
            "a zip to unpack on any static host",
        ),
    ]
    .into_iter()
    .map(|(name, runtime, bundle, note)| {
        Value::Map(vec![
            (keys::NAME.into(), Value::Str(name.into())),
            ("runtime".into(), Value::Str(runtime)),
            ("bundle".into(), Value::Bool(bundle)),
            (keys::INSTALLED.into(), Value::Bool(true)),
            ("fetchable".into(), Value::Bool(false)),
            (keys::NOTE.into(), Value::Str(note.into())),
        ])
    })
    .collect();
    Value::List(rows)
}

/// Begin one export, unless a recording is playing.
fn start(eng: &Engine, target: &str) -> bool {
    let state = eng.resource::<ExportState>();
    let (project, runtimes) = {
        let state = state.borrow();
        (state.core.project.clone(), state.runtimes.clone())
    };
    let target = target.to_string();
    state.borrow().core.io.start(eng, |report| {
        let report = report.clone();
        RUNNING.with(|running| running.set(running.get() + 1));
        wasm_bindgen_futures::spawn_local(async move {
            balaur_core::replay::report(
                &report,
                ExportEvent::Started {
                    target: target.clone(),
                },
            );
            let event = match run(&project, &target, &runtimes).await {
                Ok(name) => {
                    ExportEvent::Done {
                        target,
                        // The page downloads it under this name; there is no
                        // directory in a tab for it to have landed in.
                        path: name,
                    }
                }
                Err(why) => ExportEvent::Failed {
                    target,
                    message: format!("{why:#}"),
                },
            };
            balaur_core::replay::report(&report, event);
            RUNNING.with(|running| running.set(running.get().saturating_sub(1)));
        });
    })
}

/// One export, leaving its bytes for the page to take.
async fn run(project: &Path, target: &str, runtimes: &str) -> Result<String> {
    // An export reads every file, and a tab holds one only once it is read.
    if let Some(fs) = crate::web_store::ProjectFs::live() {
        fs.load_all()
            .await
            .map_err(|why| anyhow!(described(&why)))?;
    }
    let (name, bytes) = match target {
        words::targets::PACK => {
            let pack = build(project)?;
            let key = balaur_export::seal::project_key(project, None)?;
            (
                format!("{}.bpak", name_of(project)),
                balaur_export::seal::encode(&pack, key.as_ref())?,
            )
        }
        words::targets::WEB => bundle(project, runtimes).await?,
        other => {
            return Err(anyhow!(
                "'{other}' fuses the pack onto a native runtime, and a browser \
                 cannot link; export a pack or a web bundle here, and run \
                 `balaur export --target {other}` on a machine for the rest"
            ));
        }
    };
    PRODUCED.with(|slot| *slot.borrow_mut() = Some((name.clone(), bytes)));
    Ok(name)
}

/// The pack, its scripts compiled as on every other target: the game
/// template a bundle may be served with has no compiler.
fn build(project: &Path) -> Result<balaur::Pack> {
    balaur::build_pack_using(project, false, &mut [])
}

/// The pack a web bundle carries: the scripts and files the `web` target
/// answers to, its `[override.web.application] ignore` among them.
fn build_for_web(project: &Path) -> Result<balaur::Pack> {
    let manifest = balaur::files::default_backend()
        .read(&project.join("project.toml"))
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_default();
    let declared = toml::from_str(&manifest)
        .map_or_else(|_| Vec::new(), |doc| balaur::tags::declared_in(&doc));
    let variants = balaur::packing::Variants {
        tags: balaur::tags::Tags::for_target(words::targets::WEB),
        declared,
    };
    balaur::build_pack_for(project, false, &mut [], false, Some(&variants))
}

/// A web bundle: the pack, the shell page, and the glue and module of the
/// runtime `[export] runtime` names, zipped as one directory to drop on a
/// static host.
async fn bundle(project: &Path, runtimes: &str) -> Result<(String, Vec<u8>)> {
    let mut pack = build_for_web(project)?;
    let runtime = balaur_export::runtime_of(
        project,
        words::targets::WEB,
        &balaur_export::SmallestRuntime::default(),
    )?;
    balaur_export::fits(project, &pack, &runtime)?;
    let served = beside(runtimes, &runtime);
    let name = name_of(project);
    let (shell, icons) =
        balaur_export::web_page(project, &balaur_export::web_shell(project)?, &name)?;
    let glue = crate::web::fetch_bytes(&beside(&served, "balaur.js"))
        .await
        .map_err(|why| anyhow!("fetching the web glue: {}", described(&why)))?;
    let module = crate::web::fetch_bytes(&beside(&served, "balaur_bg.wasm"))
        .await
        .map_err(|why| anyhow!("fetching the web module: {}", described(&why)))?;
    let key = balaur_export::seal::project_key(project, Some(words::targets::WEB))?;
    if let Some(key) = &key {
        balaur_export::seal::check_template(&module, key, &runtime)?;
    }
    let config = balaur_export::seal::web_config(project)?;
    let (head, tail) = balaur_export::seal::web_pieces(&mut pack, &config.later, key.as_ref())?;
    let mut files = vec![
        ("index.html".to_string(), shell.into_bytes()),
        (BUNDLED_PACK.to_string(), head),
        ("balaur.js".to_string(), glue),
        ("balaur_bg.wasm".to_string(), module),
    ];
    if let Some(tail) = tail {
        files.push((balaur::standalone::BUNDLED_TAIL.into(), tail));
    }
    files.extend(icons);
    Ok((format!("{name}-web.zip"), zip(&files)?))
}

/// One deflated archive, dated from nothing, so the same project exports the
/// same bytes twice.
fn zip(files: &[(String, Vec<u8>)]) -> Result<Vec<u8>> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, bytes) in files {
        add(&mut writer, name, bytes)?;
    }
    Ok(writer.finish()?.into_inner())
}

/// One file into an archive, deflated and dated from nothing.
fn add(
    writer: &mut zip::ZipWriter<std::io::Cursor<Vec<u8>>>,
    name: &str,
    bytes: &[u8],
) -> Result<()> {
    let options: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .last_modified_time(zip::DateTime::default());
    writer
        .start_file(name, options)
        .with_context(|| format!("adding {name} to the archive"))?;
    writer.write_all(bytes)?;
    Ok(())
}

/// A URL beside the one the editor's own files came from.
fn beside(dir: &str, file: &str) -> String {
    format!("{}/{file}", dir.trim_end_matches('/'))
}

/// What a page threw, as something to put in a message.
fn described(why: &wasm_bindgen::JsValue) -> String {
    why.as_string()
        .unwrap_or_else(|| "the request failed".to_string())
}

/// The project's name from its manifest, as a file name: a browser has no
/// directory whose name could have served instead.
fn name_of(project: &Path) -> String {
    let fs = balaur::files::default_backend();
    let manifest = fs
        .read(&project.join("project.toml"))
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        // `toml::Table`, not `toml::Value`: `Value`'s `FromStr` reads a value,
        // and `[application]` ends it.
        .and_then(|text| text.parse::<toml::Table>().ok());
    let name = manifest
        .as_ref()
        .and_then(|value| value.get(keys::APPLICATION)?.get(keys::NAME)?.as_str())
        .unwrap_or(words::web_export::GAME);
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let trimmed = cleaned.trim_matches('-').to_ascii_lowercase();
    if trimmed.is_empty() {
        words::web_export::GAME.to_string()
    } else {
        trimmed
    }
}

/// The project as it stands, zipped for someone to take away. What makes a
/// folder opened in a tab a folder again, and the answer to keeping work that
/// outlives a browser someone might clear.
///
/// # Errors
/// If a file cannot be added to the archive.
pub(crate) async fn archive(
    project: &Path,
    fs: &crate::web_store::ProjectFs,
) -> Result<(String, Vec<u8>)> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    fs.each_file(|name, bytes| add(&mut writer, name, bytes))
        .await
        .map_err(|why| anyhow!(described(&why)))?;
    Ok((
        format!("{}.zip", name_of(project)),
        writer.finish()?.into_inner(),
    ))
}

/// What the last export produced, taken rather than read: the page downloads
/// it once, and holding twenty megabytes after that is waste.
pub(crate) fn take() -> Option<(String, Vec<u8>)> {
    PRODUCED.with(|slot| slot.borrow_mut().take())
}
