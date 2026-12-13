//! The editor's browser entry points: the start screen, a project opened in
//! a tab, and the projects the tab keeps. A game template has none of them.
use std::path::Path;

use wasm_bindgen::prelude::*;

use crate::vocabulary::keys;
use crate::web::{err, fetch_bytes};

/// Where a project fetched into memory lives. A browser has no directory to
/// open, so the editor is handed a path that exists only in [`MemoryFs`] —
/// the same shape `balaur edit <game>` hands it on a desktop.
const PROJECT_ROOT: &str = "/project";

/// Where the editor's own project is unpacked. It reads its themes through
/// `fs`, so it needs a directory of its own even though its scripts and
/// scenes come from the pack.
const EDITOR_ROOT: &str = "/editor";

/// Open the editor on no project at all: the start screen, where a reader
/// says which of the projects this browser keeps to open.
///
/// Resolves when the screen picks one, which it does by quitting: the page
/// then reads [`crate::project_web::next_project`] and boots the editor
/// again through [`open_project`].
#[wasm_bindgen]
#[allow(
    unreachable_pub,
    reason = "exported to the page by wasm-bindgen, not to another crate"
)]
pub async fn start_manager(canvas_id: String, editor_pack_url: String) -> Result<(), JsValue> {
    let editor = fetch_bytes(&editor_pack_url).await?;
    let editor_pack = balaur::Pack::decode(&editor).map_err(err)?;
    // The screen writes nothing that outlives the tab, so the editor's own
    // root is memory rather than a store: what it edits comes later.
    let fs = balaur::files::MemoryFs::new();
    fs.seed(
        Path::new(EDITOR_ROOT),
        editor_pack.try_entries().map_err(err)?,
    );
    balaur::files::set_default(std::rc::Rc::new(fs));
    crate::project_web::set_kept(&crate::web_store::list().await?);
    balaur::boot_editor_on_canvas(
        &editor,
        EDITOR_ROOT,
        "",
        &canvas_id,
        page_states(),
        &mut editor_plugins(&editor_pack_url),
    )
    .await
    .map_err(err)
}

/// Open the editor on `project_pack_url`, drawing on the canvas with id
/// `canvas_id`.
///
/// The pack's URL names the project, so this is [`open_project`] with an id a
/// page need not have chosen: what an earlier visit kept under that URL comes
/// back, and the pack seeds it the first time.
#[wasm_bindgen]
#[allow(
    unreachable_pub,
    reason = "exported to the page by wasm-bindgen, not to another crate"
)]
pub async fn start_editor(
    canvas_id: String,
    editor_pack_url: String,
    project_pack_url: String,
) -> Result<(), JsValue> {
    let id = format!("pack:{project_pack_url}");
    open_project(canvas_id, editor_pack_url, id, Some(project_pack_url)).await
}

/// Open the editor on the project kept under `project_id`.
///
/// The project's files live in IndexedDB and are seeded into memory before
/// the editor boots; every save is mirrored back, so a refresh reopens the
/// work. `seed_pack_url` is fetched only when nothing is kept under that id
/// yet, which is how a bundled example becomes a project of one's own.
#[wasm_bindgen]
#[allow(
    unreachable_pub,
    reason = "exported to the page by wasm-bindgen, not to another crate"
)]
pub async fn open_project(
    canvas_id: String,
    editor_pack_url: String,
    project_id: String,
    seed_pack_url: Option<String>,
) -> Result<(), JsValue> {
    let editor = fetch_bytes(&editor_pack_url).await?;
    let editor_pack = balaur::Pack::decode(&editor).map_err(err)?;
    let fs = crate::web_store::ProjectFs::open(&project_id, Path::new(PROJECT_ROOT)).await?;
    fs.install();
    if fs.is_empty() {
        let url = seed_pack_url.ok_or_else(|| {
            JsValue::from_str("nothing is kept under that project id, and no pack to start it from")
        })?;
        let seed = balaur::Pack::decode(&fetch_bytes(&url).await?).map_err(err)?;
        fs.name(
            manifest_name(&seed.manifest)
                .as_deref()
                .unwrap_or(&project_id),
        );
        fs.seed_at(Path::new(PROJECT_ROOT), seed.try_entries().map_err(err)?);
    }
    fs.seed_at(
        Path::new(EDITOR_ROOT),
        editor_pack.try_entries().map_err(err)?,
    );
    fs.arrive(EARLY.with(|early| std::mem::take(&mut *early.borrow_mut())));
    balaur::files::set_default(fs);
    // What the start screen lists, read here because the store is
    // asynchronous and the verb the screen calls is not.
    crate::project_web::set_kept(&crate::web_store::list().await?);
    balaur::boot_editor_on_canvas(
        &editor,
        EDITOR_ROOT,
        PROJECT_ROOT,
        &canvas_id,
        page_states(),
        &mut editor_plugins(&editor_pack_url),
    )
    .await
    .map_err(err)
}

/// The editor's own verbs. `export` is told where the runtimes a web bundle
/// ships are served from: a directory apiece beside the editor's own pack,
/// which is how a page serves the set. `import` is here so a drop answers the same way it does on
/// a desktop, with the error a tab has to give. `project` is the start
/// screen's: the editor's scripts name it on every platform, and the page
/// rather than the screen is what opens a project in a tab. `debugger` and
/// `script` are the tools a game's runtime leaves out.
/// `?state=` on the page: the start-up states `balaur edit --state` takes, so
/// a self-test runs in a tab as it does on a desktop.
fn page_states() -> Option<String> {
    let query = web_sys::window()?.location().search().ok()?;
    let value = query
        .trim_start_matches('?')
        .split('&')
        .find_map(|pair| pair.strip_prefix("state="))?;
    js_sys::decode_uri_component(value).ok().map(String::from)
}

fn editor_plugins(editor_pack_url: &str) -> [Box<dyn balaur_plugin::Plugin>; 4] {
    [
        Box::new(crate::web_export::WebExportPlugin::new(
            std::path::PathBuf::from(PROJECT_ROOT),
            directory_of(editor_pack_url),
        )),
        Box::new(crate::import_api::ImportPlugin::new(
            std::path::PathBuf::from(PROJECT_ROOT),
        )),
        Box::new(crate::project_api::ProjectPlugin::new()),
        Box::new(balaur::ToolsPlugin::new(Some(std::path::PathBuf::from(
            EDITOR_ROOT,
        )))),
    ]
}

/// The directory part of a URL: everything before the last slash, with any
/// query dropped.
fn directory_of(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    match path.rfind('/') {
        Some(at) => path[..at].to_string(),
        None => String::new(),
    }
}

/// The open project zipped, as `[name, bytes]`, for someone to take their
/// work out of the browser it is kept in.
#[wasm_bindgen]
#[allow(
    unreachable_pub,
    reason = "exported to the page by wasm-bindgen, not to another crate"
)]
pub async fn download_project() -> Result<js_sys::Array, JsValue> {
    let fs = crate::web_store::ProjectFs::live()
        .ok_or_else(|| JsValue::from_str("no project is open"))?;
    let (name, bytes) = crate::web_export::archive(Path::new(PROJECT_ROOT), &fs)
        .await
        .map_err(err)?;
    Ok(js_sys::Array::of2(
        &JsValue::from_str(&name),
        &js_sys::Uint8Array::from(bytes.as_slice()).into(),
    ))
}

/// Where the files a page hands the editor are written, a folder a hand.
/// Outside the project, so nothing is kept of them but what a drop copies in.
const HANDED_ROOT: &str = "/handed";

/// Files the page was given — dropped on it, pasted, or picked with its file
/// picker — handed to the editor as `[name, bytes]` pairs: each is written
/// under a folder of its own and said as dropped on the next frame, so it is
/// placed as a file dropped on a desktop's window is.
#[wasm_bindgen]
#[allow(
    unreachable_pub,
    reason = "exported to the page by wasm-bindgen, not to another crate"
)]
pub fn hand_files(files: &js_sys::Array) -> Result<(), JsValue> {
    thread_local! {
        static HANDS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    }
    let hand = HANDS.with(|count| {
        count.set(count.get() + 1);
        count.get()
    });
    let fs = balaur::files::default_backend();
    let mut paths = Vec::new();
    for pair in files.iter() {
        let pair = js_sys::Array::from(&pair);
        let name = pair
            .get(0)
            .as_string()
            .ok_or_else(|| JsValue::from_str("a handed file needs a name"))?;
        // The name alone: a page's name for a file is not a path to write to.
        let name = name
            .rsplit(['/', '\\'])
            .next()
            .filter(|name| !name.is_empty() && *name != "." && *name != "..")
            .ok_or_else(|| JsValue::from_str("a handed file's name is empty"))?;
        let bytes = js_sys::Uint8Array::new(&pair.get(1)).to_vec();
        let path = format!("{HANDED_ROOT}/{hand}/{name}");
        fs.write(Path::new(&path), &bytes).map_err(err)?;
        paths.push(path);
    }
    balaur::input::hand_files(paths);
    Ok(())
}

/// One file of the open project, project-relative, or nothing for a path
/// that is not there. What a page reads after `balaur-project-kept` names it.
#[wasm_bindgen]
#[allow(
    unreachable_pub,
    reason = "exported to the page by wasm-bindgen, not to another crate"
)]
pub fn project_file(path: &str) -> Option<js_sys::Uint8Array> {
    let fs = crate::web_store::ProjectFs::live()?;
    fs.file(path)
        .map(|bytes| js_sys::Uint8Array::from(bytes.as_slice()))
}

/// Every file of the open project as `[path, bytes]` pairs, project-relative.
/// The bytes are null for a file nothing has read yet, which is as the page
/// gave it: a tab holds a big project's pictures and data only once read.
#[wasm_bindgen]
#[allow(
    unreachable_pub,
    reason = "exported to the page by wasm-bindgen, not to another crate"
)]
pub fn project_tree() -> Result<js_sys::Array, JsValue> {
    let fs = crate::web_store::ProjectFs::live()
        .ok_or_else(|| JsValue::from_str("no project is open"))?;
    let out = js_sys::Array::new();
    for (path, bytes) in fs.tree() {
        let bytes = bytes.map_or(JsValue::NULL, |bytes| {
            js_sys::Uint8Array::from(bytes.as_slice()).into()
        });
        out.push(&js_sys::Array::of2(&JsValue::from_str(&path), &bytes));
    }
    Ok(out)
}

/// What the last export produced, as `[name, bytes]`, or nothing when there
/// is none waiting. Taken: the page downloads it once.
#[wasm_bindgen]
#[allow(
    unreachable_pub,
    reason = "exported to the page by wasm-bindgen, not to another crate"
)]
pub fn take_export() -> Option<js_sys::Array> {
    let (name, bytes) = crate::web_export::take()?;
    Some(js_sys::Array::of2(
        &JsValue::from_str(&name),
        &js_sys::Uint8Array::from(bytes.as_slice()).into(),
    ))
}

/// Every project kept in this browser, newest first, as `{ id, name,
/// modified }`. What a page lists before anything is booted.
#[wasm_bindgen]
#[allow(
    unreachable_pub,
    reason = "exported to the page by wasm-bindgen, not to another crate"
)]
pub async fn list_projects() -> Result<js_sys::Array, JsValue> {
    crate::web_store::list().await
}

/// Forget a project and everything in it.
#[wasm_bindgen]
#[allow(
    unreachable_pub,
    reason = "exported to the page by wasm-bindgen, not to another crate"
)]
pub async fn delete_project(project_id: String) -> Result<(), JsValue> {
    crate::web_store::delete(&project_id).await
}

/// Keep a pack as a project of its own, replacing whatever that id held.
#[wasm_bindgen]
#[allow(
    unreachable_pub,
    reason = "exported to the page by wasm-bindgen, not to another crate"
)]
pub async fn import_project_pack(
    project_id: String,
    name: String,
    pack_url: String,
) -> Result<(), JsValue> {
    let pack = balaur::Pack::decode(&fetch_bytes(&pack_url).await?).map_err(err)?;
    let entries = pack
        .try_entries()
        .map_err(err)?
        .into_iter()
        .map(|(path, bytes)| (path, js_sys::Uint8Array::from(bytes.as_slice())));
    crate::web_store::import(&project_id, &name, entries).await
}

/// Keep a directory someone chose as a project: `files` is one
/// `[path, bytes]` pair per file, project-relative.
#[wasm_bindgen]
#[allow(
    unreachable_pub,
    reason = "exported to the page by wasm-bindgen, not to another crate"
)]
pub async fn import_project_files(
    project_id: String,
    name: String,
    files: js_sys::Array,
) -> Result<(), JsValue> {
    let entries = files.iter().filter_map(|item| {
        let pair = js_sys::Array::from(&item);
        let path = pair.get(0).as_string()?;
        Some((path, js_sys::Uint8Array::new(&pair.get(1))))
    });
    crate::web_store::import(&project_id, &name, entries).await
}

thread_local! {
    /// Files handed to [`add_project_files`] before [`open_project`] had
    /// opened the store they go into.
    static EARLY: std::cell::RefCell<Vec<(String, Vec<u8>)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Files of the open project that reach the page after it opened it, one
/// `[path, bytes]` pair each, project-relative: how a page that fetches a
/// large project a part at a time hands over the rest once the editor is up.
/// Each lands as a file a watcher heard written: in the project, kept in this
/// browser, and said to the editor in `files_changed`, so its lists, its
/// asset cache and its open scene take it. No edit, so nothing unsaved and
/// no `balaur-project-kept`. A path the project already holds is the
/// editor's and stays as it is. Handed before [`open_project`] has opened
/// the project, they wait for it.
#[wasm_bindgen]
#[allow(
    unreachable_pub,
    reason = "exported to the page by wasm-bindgen, not to another crate"
)]
pub fn add_project_files(files: &js_sys::Array) {
    let entries = pairs(files);
    match crate::web_store::ProjectFs::live() {
        Some(fs) => balaur::files::hear(fs.arrive(entries)),
        None => EARLY.with(|early| early.borrow_mut().extend(entries)),
    }
}

/// Whether opening a project reads `path` whole: its scenes, settings,
/// scripts, fonts and sounds. What a page that streams a project hands
/// before [`open_project`]; the rest can follow with [`add_project_files`].
#[wasm_bindgen]
#[allow(
    unreachable_pub,
    reason = "exported to the page by wasm-bindgen, not to another crate"
)]
#[must_use]
pub fn read_at_open(path: &str) -> bool {
    crate::web_store::whole(path)
}

/// A page's `[path, bytes]` pairs; one with no path is skipped.
fn pairs(files: &js_sys::Array) -> Vec<(String, Vec<u8>)> {
    let mut entries = Vec::with_capacity(files.length() as usize);
    for item in files.iter() {
        let pair = js_sys::Array::from(&item);
        let Some(path) = pair.get(0).as_string() else {
            continue;
        };
        entries.push((path, js_sys::Uint8Array::new(&pair.get(1)).to_vec()));
    }
    entries
}

/// How many files are edited but not yet kept. What a page reads before it
/// lets someone close the tab.
#[wasm_bindgen]
#[allow(
    unreachable_pub,
    reason = "exported to the page by wasm-bindgen, not to another crate"
)]
pub fn unsaved_count() -> u32 {
    crate::web_store::ProjectFs::live()
        .map_or(0, |fs| u32::try_from(fs.unsaved()).unwrap_or(u32::MAX))
}

/// Mirror everything outstanding now, rather than when the timer comes round.
#[wasm_bindgen]
#[allow(
    unreachable_pub,
    reason = "exported to the page by wasm-bindgen, not to another crate"
)]
pub async fn save_project() -> Result<(), JsValue> {
    let Some(fs) = crate::web_store::ProjectFs::live() else {
        return Ok(());
    };
    fs.flush().await
}

/// The name a manifest gives its project, for the record a store keeps.
fn manifest_name(manifest: &str) -> Option<String> {
    // `toml::Table`, not `toml::Value`: `Value`'s `FromStr` reads a value, and
    // a manifest's first `[table]` header ends it.
    manifest
        .parse::<toml::Table>()
        .ok()?
        .get(keys::APPLICATION)?
        .get(keys::NAME)?
        .as_str()
        .filter(|name| !name.is_empty())
        .map(str::to_string)
}
