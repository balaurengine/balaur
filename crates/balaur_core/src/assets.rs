//! Shared game content: what Godot calls a Resource.
//!
//! An asset is data several nodes want to *share* and that is too big to
//! inline in a scene node: an animation clip, later a prefab or a material.
//! `Engine::resource` is already the engine's typemap of singletons, so
//! content takes the other word (`docs/NAMING.md` D1).
//!
//! **One rule: a string is a reference, a table is a definition.** Every
//! asset-typed component property accepts either, and
//! `crate::components` applies that rule once for every asset type that will
//! ever be registered.
//!
//! Three reference forms an author writes, and no more:
//!
//! | Form | Means |
//! |---|---|
//! | `"animations/hero.toml"` | the whole file |
//! | `"animations/hero.toml#run"` | the entry named `run` inside it |
//! | `"#hero_idle"` | an `[[assets]]` block in the same scene file |
//!
//! A fourth, `"#!<hex>"`, is written by nobody: it is what an inline
//! definition is *rewritten to* once the cache has recorded it, and it takes
//! a `#entry` suffix for the same reason a file does: an inline table is as
//! free to be a library of named assets as a file is.
//!
//! `"id:
// <id>"` stands in for a path anywhere one is written, and takes the
//! same `#entry`: `assets/index.toml` maps the id to the path, so the
//! reference survives a rename ([`crate::asset_index`]).
//!
//! Core never learns what an asset *is*: a plugin registers a parser with
//! `App::register_asset_type`, the parser returns an opaque `Rc<dyn Any>`, and
//! the plugin downcasts it: exactly as the typemap does. Sharing is the
//! default (two nodes naming one path get one parsed object); [`duplicate`]
//! opts out with a private copy.

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use anyhow::{Context, Result, anyhow};
use serde::Deserialize;

use crate::collections::DetHashMap;
use crate::engine::Engine;
use crate::project::ProjectRoot;

/// Where a project keeps `id → path`, project-relative. Written by the
/// editor, carried by a pack, read by every `id:
// ` reference.
pub const INDEX_PATH: &str = "assets/index.toml";

/// The prefix of a reference that names an asset by its id rather than its
/// path.
pub const ID_PREFIX: &str = "id://";

/// Parse one asset type's definition table into an object only its plugin
/// understands.
pub type AssetParseFn = Box<dyn Fn(&toml::Value) -> Result<Rc<dyn Any>>>;

/// Refuse a key no level of an asset type's definition takes, for a type with
/// no schema to hold it to.
pub type AssetCheckFn = fn(&toml::Value) -> Result<()>;

/// What a plugin declares about one asset type.
pub struct AssetType {
    pub parse: AssetParseFn,
    /// Project-relative directory where files of this type belong, e.g.
    /// `animations`. Only the type knows this, and a tool promoting an inline
    /// definition to a file needs it; empty means the type declares no home
    /// and cannot be promoted.
    pub directory: String,
    /// What a definition table holds, for the generated reference. Markdown,
    /// one paragraph and a TOML example.
    pub doc: &'static str,
    /// The properties a definition holds, for an asset that is a record of
    /// settings rather than a file format: a definition has its defaults
    /// filled in and its keys checked against it before `parse` sees it, as
    /// a component's table is before `apply`, and an Inspector draws it.
    pub schema: Option<Rc<crate::components::Schema>>,
    /// What holds a definition with no schema to its keys, where one names it
    /// and again before `parse` sees it.
    pub check: Option<AssetCheckFn>,
}

/// Asset parsers, appended during plugin build and read-only afterwards:
/// the same shape as `ComponentRegistry`.
#[derive(Default)]
pub struct AssetTypeRegistry(pub Vec<(String, AssetType)>);

impl AssetTypeRegistry {
    pub fn parser(&self, type_name: &str) -> Option<&AssetParseFn> {
        self.0
            .iter()
            .find(|(n, _)| n == type_name)
            .map(|(_, t)| &t.parse)
    }

    /// Registered type names, in registration order, for error messages.
    pub fn names(&self) -> Vec<&str> {
        self.0.iter().map(|(n, _)| n.as_str()).collect()
    }

    /// The properties a record asset holds; `None` for any other type.
    pub fn schema(&self, type_name: &str) -> Option<Rc<crate::components::Schema>> {
        self.0
            .iter()
            .find(|(n, _)| n == type_name)
            .and_then(|(_, t)| t.schema.clone())
    }

    /// What holds a definition of a type with no schema to its keys.
    pub fn check(&self, type_name: &str) -> Option<AssetCheckFn> {
        self.0
            .iter()
            .find(|(n, _)| n == type_name)
            .and_then(|(_, t)| t.check)
    }
}

/// The properties a record asset of `type_name` holds; `None` for a type
/// that is not a record, or that nothing registered.
pub fn schema(eng: &Engine, type_name: &str) -> Option<Rc<crate::components::Schema>> {
    eng.try_resource::<AssetTypeRegistry>()
        .and_then(|registry| registry.borrow().schema(type_name))
}

/// Where files of `type_name` belong, or empty when it declares no directory.
pub fn directory(eng: &Engine, type_name: &str) -> String {
    eng.try_resource::<AssetTypeRegistry>()
        .map_or_else(String::new, |registry| {
            registry
                .borrow()
                .0
                .iter()
                .find(|(n, _)| n == type_name)
                .map_or_else(String::new, |(_, t)| t.directory.clone())
        })
}

/// One `[[assets]]` block in a scene document: Godot's `[sub_resource]`.
#[derive(Deserialize, Clone)]
pub struct SceneAsset {
    /// What `#id` refers to, scoped to the scene declaring it.
    pub id: String,
    /// The asset type name some plugin registered.
    #[serde(rename = "type")]
    pub type_name: String,
    #[serde(flatten)]
    pub body: toml::map::Map<String, toml::Value>,
}

/// A resolved reference: what the cache is keyed by.
///
/// Resolution is what turns the three textual forms into one of these, so the
/// cache never sees two spellings of one asset.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum AssetRef {
    /// A whole file, project-relative.
    File(String),
    /// A named entry inside a file.
    Entry(String, String),
    /// An `[[assets]]` block, in the scene identified by its source digest.
    Scoped(u64, String),
    /// A definition table written inline on a component property, keyed by a
    /// digest of its content so re-applying the same table is idempotent.
    Inline(u64),
    /// A named entry inside an inline definition: the same relationship
    /// [`Self::Entry`] has to [`Self::File`]. An inline table is as free to be
    /// a library of named assets as a file is, and an editor writing one needs
    /// its entries addressable to name a clip.
    InlineEntry(u64, String),
}

impl std::fmt::Display for AssetRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::File(path) => write!(f, "{path}"),
            Self::Entry(path, entry) => write!(f, "{path}#{entry}"),
            Self::Scoped(_, id) => write!(f, "#{id}"),
            Self::Inline(digest) => write!(f, "#!{digest:016x}"),
            Self::InlineEntry(digest, entry) => write!(f, "#!{digest:016x}#{entry}"),
        }
    }
}

/// A definition and the type name that decides which parser reads it.
#[derive(Clone)]
pub(crate) struct Definition {
    /// From the document's or the block's `type` key. Absent means nothing
    /// said, which is an error at parse time rather than at resolution.
    type_name: Option<String>,
    /// Shared, so a cache hit hands it out without copying the table.
    pub(crate) body: Rc<toml::Value>,
}

/// The asset cache: one parsed object per resolved reference, so two nodes
/// naming one path share it. Owned by this module; every writer comes through
/// the functions below.
#[derive(Default)]
pub struct AssetState {
    definitions: DetHashMap<AssetRef, Definition>,
    parsed: DetHashMap<AssetRef, Rc<dyn Any>>,
    /// `[[assets]]` blocks by scene source digest, then by id.
    scopes: DetHashMap<u64, DetHashMap<String, Definition>>,
    /// The scene currently being instantiated, if any.
    current_scope: Option<u64>,
    /// Bumped by every [`reload`]. A plugin holding a parsed asset compares
    /// this against what it last saw to know its copy is stale: an `Rc` it
    /// already cloned cannot be pulled out from under it, which is what keeps
    /// a mid-frame reload safe, and is also why a counter is needed to notice.
    generation: u64,
}

/// How many times an asset has been forgotten this run.
///
/// A subsystem caching a parsed asset re-resolves when this changes. Cheap
/// enough to read every frame; it changes only on a `reload`.
pub fn generation(eng: &Engine) -> u64 {
    state(eng).map_or(0, |cache| cache.borrow().generation)
}

/// Declare everything derived from project files stale, without forgetting
/// any asset.
///
/// For a file an asset is built *from* rather than parsed from: a shader a
/// material links, say. Nothing caches the file itself, so there is nothing
/// to drop; what has to move is the counter the deriving plugin watches.
pub fn invalidate(eng: &Engine) {
    if let Ok(cache) = state(eng) {
        let mut cache = cache.borrow_mut();
        cache.generation = cache.generation.wrapping_add(1);
    }
}

/// Files that changed on disk, as the watcher names them: each one's parse and
/// every entry cut from it or kept under it are forgotten, and a strings file
/// forgets the catalogues. The generation moves when one is a file the engine
/// derives something from, so that is derived again; a file only a script
/// reads is the script's to read again. An empty list is more than the
/// watcher could name, so everything goes.
pub fn changed_on_disk(eng: &Engine, paths: &[String]) {
    use crate::vocabulary::words::{file_types, modules};
    let catalogue = |path: &str| path.split('/').any(|part| part == modules::STRINGS);
    if paths.is_empty() || paths.iter().any(|path| catalogue(path)) {
        let _ = crate::strings::reload(eng);
    }
    let index = |path: &str| path == INDEX_PATH || path.ends_with(&format!("/{INDEX_PATH}"));
    if paths.iter().any(|path| index(path)) {
        let _ = reload(eng, INDEX_PATH);
    }
    let derived = |path: &str| {
        let extension = std::path::Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default();
        crate::import::kind_of(path).is_some()
            || [file_types::BIN, file_types::TOML, file_types::WESL].contains(&extension)
    };
    let moved = paths.is_empty() || paths.iter().any(|path| derived(path));
    let normal: Vec<String> = paths
        .iter()
        .filter_map(|path| crate::project::path_of(eng, path).ok())
        .map(std::borrow::Cow::into_owned)
        .collect();
    if let Ok(cache) = state(eng) {
        let mut cache = cache.borrow_mut();
        if paths.is_empty() {
            cache.definitions.clear();
            cache.parsed.clear();
        }
        let before = cache.generation;
        for path in normal {
            if let Ok(AssetRef::File(file)) = cache.resolve(&path) {
                cache.forget_under(&file);
            }
        }
        if moved && cache.generation == before {
            cache.generation = cache.generation.wrapping_add(1);
        }
    }
}

impl AssetState {
    /// One textual reference as a cache key.
    ///
    /// The error names the reference, because a scene author reading it has
    /// only the string to go on.
    pub fn resolve(&self, reference: &str) -> Result<AssetRef> {
        let text = reference.trim();
        if text.is_empty() {
            return Err(anyhow!("an asset reference cannot be empty"));
        }
        if let Some(rest) = text.strip_prefix("#!") {
            let (hex, entry) = match rest.split_once('#') {
                Some((hex, entry)) => (hex, (!entry.is_empty()).then_some(entry)),
                None => (rest, None),
            };
            let digest = u64::from_str_radix(hex, 16).map_err(|_| {
                anyhow!("asset reference '{reference}' is not a known inline asset")
            })?;
            return Ok(match entry {
                Some(entry) => AssetRef::InlineEntry(digest, entry.to_string()),
                None => AssetRef::Inline(digest),
            });
        }
        if let Some(id) = text.strip_prefix('#') {
            return self.resolve_scoped(reference, id);
        }
        match text.split_once('#') {
            Some((path, entry))
                if !path.is_empty() && !entry.is_empty() && !entry.contains('#') =>
            {
                Ok(AssetRef::Entry(path.to_string(), entry.to_string()))
            }
            Some(_) => Err(anyhow!(
                "asset reference '{reference}' is malformed: write \"file.toml\", \
                 \"file.toml#entry\" or \"#scene_asset_id\""
            )),
            None => Ok(AssetRef::File(text.to_string())),
        }
    }

    /// Forget every file and entry at `path` or under it, for a rename that
    /// moved the source out from under the cache.
    pub(crate) fn forget_under(&mut self, path: &str) {
        let moved = |k: &AssetRef| match k {
            AssetRef::File(p) | AssetRef::Entry(p, _) => {
                p == path
                    || p.strip_prefix(path)
                        .is_some_and(|rest| rest.starts_with('/'))
            }
            _ => false,
        };
        let before = self.definitions.len() + self.parsed.len();
        self.definitions.retain(|k, _| !moved(k));
        self.parsed.retain(|k, _| !moved(k));
        if self.definitions.len() + self.parsed.len() != before {
            self.generation = self.generation.wrapping_add(1);
        }
    }

    fn resolve_scoped(&self, reference: &str, id: &str) -> Result<AssetRef> {
        if id.is_empty() {
            return Err(anyhow!("asset reference '{reference}' names no id"));
        }
        // While a scene is being instantiated its own blocks win. Outside
        // instantiation, a script or a tool asking afterwards, the most
        // recently entered scene is the one meant.
        if let Some(scene) = self.current_scope
            && self.scopes.get(&scene).is_some_and(|s| s.contains_key(id))
        {
            return Ok(AssetRef::Scoped(scene, id.to_string()));
        }
        self.scopes
            .iter()
            .rev()
            .find(|(_, entries)| entries.contains_key(id))
            .map(|(scene, _)| AssetRef::Scoped(*scene, id.to_string()))
            .ok_or_else(|| {
                anyhow!(
                    "asset reference '{reference}' names no [[assets]] block in any loaded scene"
                )
            })
    }
}

fn state(eng: &Engine) -> Result<Rc<RefCell<AssetState>>> {
    eng.try_resource::<AssetState>()
        .ok_or_else(|| anyhow!("the asset cache is missing; this app was not built by App::new"))
}

/// The cache itself, for the tools that edit what it was read from.
pub(crate) fn state_of(eng: &Engine) -> Result<Rc<RefCell<AssetState>>> {
    state(eng)
}

/// One textual reference as a cache key, against the engine's asset state.
///
/// An `id:
// ` reference becomes the path the index names first, so the
/// cache holds one entry for an asset however it was spelled.
pub fn resolve(eng: &Engine, reference: &str) -> Result<AssetRef> {
    let reference = crate::project::path_of(eng, reference.trim())?;
    let resolved = state(eng)?.borrow().resolve(&reference)?;
    Ok(resolved)
}

/// The raw definition a reference resolves to.
///
/// No parser is involved, so this works for an asset type no plugin has
/// registered: which is what the `assets` script module hands to scripts.
pub fn definition(eng: &Engine, reference: &str) -> Result<toml::Value> {
    // copy: the caller owns what it gets, and the cache keeps its own.
    Ok(Rc::unwrap_or_clone(written(eng, reference)?.body))
}

/// The definition a reference resolves to, with the type it declares.
pub(crate) fn written(eng: &Engine, reference: &str) -> Result<Definition> {
    let key = resolve(eng, reference)?;
    cached_definition(eng, &key, reference)
}

/// The parsed asset behind a reference, shared with every other holder.
pub fn load(eng: &Engine, reference: &str) -> Result<Rc<dyn Any>> {
    let key = resolve(eng, reference)?;
    let state = state(eng)?;
    let hit = state.borrow().parsed.get(&key).map(Rc::clone);
    if let Some(asset) = hit {
        return Ok(asset);
    }
    let asset = parse(eng, &key, reference)?;
    state.borrow_mut().parsed.insert(key, Rc::clone(&asset));
    Ok(asset)
}

/// [`load`], downcast to what the type's parser produces.
pub fn load_typed<T: 'static>(eng: &Engine, reference: &str) -> Result<Rc<T>> {
    load(eng, reference)?.downcast::<T>().map_err(|_| {
        anyhow!(
            "asset '{reference}' is not a {}",
            std::any::type_name::<T>()
        )
    })
}

/// The record asset a component's row names, typed: the file or the inline
/// definition it names, or the type at its defaults where the row is empty.
///
/// A table a script handed over is recorded here as the component path
/// records one, so a row reads the same however it was written; the empty
/// row is the empty definition, which the schema fills in.
pub fn record<T: 'static>(
    eng: &Engine,
    row: Option<&toml::Value>,
    type_name: &str,
) -> Result<Rc<T>> {
    let reference = match row {
        Some(toml::Value::String(named)) if !named.trim().is_empty() => named.clone(),
        Some(table @ toml::Value::Table(_)) => define_inline(eng, type_name, table)?.to_string(),
        _ => define_inline(eng, type_name, &toml::Value::Table(toml::map::Map::new()))?.to_string(),
    };
    load_typed(eng, &reference)
}

/// The type a font definition declares.
pub const FONT_ASSET_TYPE: &str = "font";

/// The `texture` asset type: an image a material or a sprite draws.
pub const TEXTURE_ASSET_TYPE: &str = "texture";

/// The type a text style definition declares.
pub const TEXT_STYLE_ASSET_TYPE: &str = "text_style";

/// The key naming the file a texture or a font reads.
pub const SOURCE: &str = "source";

/// The key a definition declares its type in.
pub const TYPE: &str = "type";

/// Refuse a key of one level of a definition that `closed` does not name, for
/// an [`AssetCheckFn`]. A value that is no table has no keys to refuse.
///
/// # Errors
/// Naming the key, what it was written on and the keys that level takes.
pub fn refuse_keys(level: &toml::Value, what: &str, closed: &[&str]) -> Result<()> {
    let Some(table) = level.as_table() else {
        return Ok(());
    };
    match table.keys().find(|key| !closed.contains(&key.as_str())) {
        Some(unknown) => Err(anyhow!(
            "`{unknown}` is not a key of {what}, which takes {}",
            closed.join(", ")
        )),
        None => Ok(()),
    }
}

/// The asset a file of another format is of itself, as its definition: an
/// image is a texture and a face a font, so a property of either type takes
/// a plain path. `None` for a file that is a definition document.
#[must_use]
pub fn file_definition(path: &str) -> Option<(&'static str, toml::Value)> {
    let type_name = match crate::import::kind_of(path)? {
        crate::import::kinds::TEXTURE => TEXTURE_ASSET_TYPE,
        crate::import::kinds::FONT => FONT_ASSET_TYPE,
        _ => return None,
    };
    let mut table = toml::Table::new();
    table.insert(TYPE.into(), toml::Value::String(type_name.into()));
    table.insert(SOURCE.into(), toml::Value::String(path.to_string()));
    Some((type_name, toml::Value::Table(table)))
}

/// A private copy: parsed fresh, never cached, never shared. Godot's
/// `duplicate()`.
pub fn duplicate(eng: &Engine, reference: &str) -> Result<Rc<dyn Any>> {
    let key = resolve(eng, reference)?;
    parse(eng, &key, reference)
}

/// A private copy of the definition, read past the cache.
pub fn duplicate_definition(eng: &Engine, reference: &str) -> Result<toml::Value> {
    let key = resolve(eng, reference)?;
    Ok(Rc::unwrap_or_clone(
        read_definition(eng, &key, reference)?.body,
    ))
}

/// Whether a reference resolves to something that is actually there.
pub fn exists(eng: &Engine, reference: &str) -> bool {
    match resolve(eng, reference) {
        Ok(key) => cached_definition(eng, &key, reference).is_ok(),
        Err(_) => false,
    }
}

/// Forget a reference, so the next load re-reads its source.
///
/// Reloading a file also forgets every `file#entry` cut from it, since they
/// all came out of the text that just changed.
pub fn reload(eng: &Engine, reference: &str) -> Result<()> {
    // The index is not an asset: nothing parses it into the cache, but every
    // `id:
    // ` read through it, so a save moves the counter they watch.
    if reference == INDEX_PATH {
        if let Some(files) = eng.try_resource::<crate::project::ProjectFiles>() {
            files.borrow().reload_index();
        }
        invalidate(eng);
        return Ok(());
    }
    let key = resolve(eng, reference)?;
    let cache = state(eng)?;
    let mut state = cache.borrow_mut();
    let before = state.definitions.len() + state.parsed.len();
    // An inline definition has no source to re-read: the cache entry is the
    // only copy of it, so only the parse is dropped.
    if !matches!(key, AssetRef::Inline(_)) {
        state.definitions.shift_remove(&key);
    }
    state.parsed.shift_remove(&key);
    match &key {
        AssetRef::File(path) => {
            let of_file = |k: &AssetRef| matches!(k, AssetRef::Entry(p, _) if p == path);
            state.definitions.retain(|k, _| !of_file(k));
            state.parsed.retain(|k, _| !of_file(k));
        }
        AssetRef::Inline(digest) => {
            let of_table = |k: &AssetRef| matches!(k, AssetRef::InlineEntry(d, _) if d == digest);
            state.definitions.retain(|k, _| !of_table(k));
            state.parsed.retain(|k, _| !of_table(k));
        }
        _ => {}
    }
    // Only a reload that actually dropped something is worth telling anyone
    // about: the file watcher calls this for every `.toml` saved in the
    // project, most of which no asset was ever cut from.
    if state.definitions.len() + state.parsed.len() != before {
        state.generation = state.generation.wrapping_add(1);
    }
    Ok(())
}

/// Write a definition back to its file, then forget it so the next load reads
/// what was written.
///
/// Only a file reference can be saved: an `#id` block belongs to a scene
/// document and an inline definition has no file of its own, so both are
/// refused by name rather than silently writing somewhere surprising. A
/// packed run has no source tree to write to and is refused the same way.
pub fn save(eng: &Engine, reference: &str, definition: &toml::Value) -> Result<()> {
    let path = match resolve(eng, reference)? {
        AssetRef::File(path) => path,
        AssetRef::Entry(..) => {
            return Err(anyhow!(
                "'{reference}' names one entry inside a file; save the whole document instead"
            ));
        }
        AssetRef::Scoped(..) | AssetRef::Inline(_) | AssetRef::InlineEntry(..) => {
            return Err(anyhow!(
                "'{reference}' is not a file, so there is nothing to save it to"
            ));
        }
    };
    let root = eng
        .try_resource::<ProjectRoot>()
        .ok_or_else(|| anyhow!("no project directory, so '{reference}' cannot be written"))?;
    let full = root.borrow().0.join(&path);
    crate::dependencies::refuse_write(eng, &full)?;
    // What the read made absolute goes back the way the owning project spells
    // it: an absolute path written into a game does not survive another machine.
    let mut definition = definition.clone();
    if let Some(owner) = crate::document_paths::owner_of(eng, &full) {
        crate::document_paths::relative_in(eng, &owner, &mut definition);
    }
    let backend = crate::files::backend(eng);
    // A file a person wrote keeps its comments and its order: only the keys
    // that changed are written, over the text that was there.
    let existing = backend
        .read(&full)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok());
    let text = match (existing, definition.as_table()) {
        (Some(existing), Some(table)) => crate::file_api::rewritten(&existing, table)
            .with_context(|| format!("encoding '{reference}'"))?,
        _ => toml::to_string_pretty(&definition)
            .with_context(|| format!("encoding '{reference}'"))?,
    };
    backend
        .write(&full, text.as_bytes())
        .with_context(|| format!("writing {}", full.display()))?;
    reload(eng, reference)
}

/// The definition an inline reference (`#!<digest>`) names, as it was
/// written on the property: what a save writes back in its place. `None` for
/// any other reference, and for an entry inside an inline definition, which
/// has no table of its own to write.
pub fn inline_body(eng: &Engine, reference: &str) -> Option<toml::Value> {
    let cache = state(eng).ok()?;
    let cache = cache.borrow();
    let key = cache.resolve(reference).ok()?;
    if !matches!(key, AssetRef::Inline(_)) {
        return None;
    }
    cache
        .definitions
        .get(&key)
        // copy: a save writes it back, and the cache keeps its own.
        .map(|definition| toml::Value::clone(&definition.body))
}

/// Record a definition table written inline on a component property.
///
/// Keyed by a digest of the content, so applying the same component twice
/// produces one entry rather than a new one every frame.
pub fn define_inline(eng: &Engine, type_name: &str, body: &toml::Value) -> Result<AssetRef> {
    let mut hash = digest_bytes(FNV_OFFSET, type_name.as_bytes());
    hash = digest_value(hash, body);
    let key = AssetRef::Inline(hash);
    let state = state(eng)?;
    if state.borrow().definitions.contains_key(&key) {
        return Ok(key);
    }
    let definition = Definition {
        type_name: (!type_name.is_empty()).then(|| type_name.to_string()),
        // copy: the first sight of this table, which the cache then owns.
        body: Rc::new(body.clone()),
    };
    definition.refuse_unknown_keys(eng, type_name)?;
    state
        .borrow_mut()
        .definitions
        .insert(key.clone(), definition);
    Ok(key)
}

/// Make a scene's `[[assets]]` blocks the scope `#id` resolves against, and
/// return the previous scope for [`leave_scene_scope`] to restore.
///
/// Scoping is by the scene source's digest, so re-instantiating the same
/// scene reuses one scope rather than growing a new one each time.
pub fn enter_scene_scope(eng: &Engine, source: &str, blocks: &[SceneAsset]) -> Result<Option<u64>> {
    let Some(state) = eng.try_resource::<AssetState>() else {
        if blocks.is_empty() {
            return Ok(None);
        }
        return Err(anyhow!(
            "the scene declares [[assets]] but the asset cache is missing"
        ));
    };
    // A document a script handed over as a table has no text: its blocks
    // name the scope instead.
    let scene = if source.is_empty() {
        blocks.iter().fold(FNV_OFFSET, |at, block| {
            let at = digest_bytes(at, block.id.as_bytes());
            digest_bytes(at, block.body.to_string().as_bytes())
        })
    } else {
        digest_bytes(FNV_OFFSET, source.as_bytes())
    };
    // A scope is never written once entered, so the same scene's blocks are already it.
    if state.borrow().scopes.contains_key(&scene) {
        return Ok(state.borrow_mut().current_scope.replace(scene));
    }
    let mut entries: DetHashMap<String, Definition> = DetHashMap::default();
    for block in blocks {
        if block.id.is_empty() {
            return Err(anyhow!("an [[assets]] block has no id"));
        }
        let definition = Definition {
            type_name: Some(block.type_name.clone()),
            // copy: the scope outlives the document that lent the blocks.
            body: Rc::new(toml::Value::Table(block.body.clone())),
        };
        if entries.insert(block.id.clone(), definition).is_some() {
            return Err(anyhow!("two [[assets]] blocks share the id '{}'", block.id));
        }
    }
    let mut state = state.borrow_mut();
    state.scopes.insert(scene, entries);
    Ok(state.current_scope.replace(scene))
}

/// Restore what [`enter_scene_scope`] returned. The blocks stay registered;
/// only which scene `#id` means goes back.
pub fn leave_scene_scope(eng: &Engine, previous: Option<u64>) {
    if let Some(state) = eng.try_resource::<AssetState>() {
        state.borrow_mut().current_scope = previous;
    }
}

impl Definition {
    /// Refuse a key its type does not take, where the definition was named: a
    /// parse waits for the first draw, and a text or a camera only warns then,
    /// so a typo would apply as nothing. `expected` answers for a definition
    /// that declares no type.
    pub(crate) fn refuse_unknown_keys(&self, eng: &Engine, expected: &str) -> Result<()> {
        let type_name = self.type_name.as_deref().unwrap_or(expected);
        let Some(registry) = eng.try_resource::<AssetTypeRegistry>() else {
            return Ok(());
        };
        let registry = registry.borrow();
        if let Some(check) = registry.check(type_name) {
            check(&self.body)?;
        }
        match (registry.schema(type_name), self.body.as_table()) {
            (Some(schema), Some(table)) => refuse_undeclared(&schema, type_name, table),
            _ => Ok(()),
        }
    }
}

/// The definition for a key, reading its source the first time only.
fn cached_definition(eng: &Engine, key: &AssetRef, reference: &str) -> Result<Definition> {
    let state = state(eng)?;
    // copy: the cache keeps its own.
    let hit = state.borrow().definitions.get(key).cloned();
    if let Some(definition) = hit {
        return Ok(definition);
    }
    let definition = read_definition(eng, key, reference)?;
    state
        .borrow_mut()
        .definitions
        .insert(key.clone(), definition.clone());
    Ok(definition)
}

fn read_definition(eng: &Engine, key: &AssetRef, reference: &str) -> Result<Definition> {
    match key {
        // An image is a texture of itself and a face a font, so a property of
        // either takes a plain path; the file is read to prove it is there,
        // not parsed.
        AssetRef::File(path) if file_definition(path).is_some() => {
            let Some((type_name, body)) = file_definition(path) else {
                return Err(anyhow!("asset reference '{reference}' names no asset"));
            };
            let files = eng.try_resource::<crate::project::ProjectFiles>();
            if let Some(files) = files
                && files.borrow().mtime(path).is_none()
                && files.borrow().read(path).is_err()
            {
                return Err(anyhow!(
                    "asset reference '{reference}': no {type_name} at '{path}'"
                ));
            }
            Ok(Definition {
                type_name: Some(type_name.to_string()),
                body: Rc::new(body),
            })
        }
        AssetRef::File(path) => {
            let document = read_document(eng, path)?;
            Ok(Definition {
                type_name: declared_type(&document),
                body: Rc::new(document),
            })
        }
        AssetRef::Entry(path, entry) => {
            let document = read_document(eng, path)?;
            let body = entry_of(&document, entry).ok_or_else(|| {
                anyhow!("asset reference '{reference}': '{path}' has no entry named '{entry}'")
            })?;
            Ok(Definition {
                type_name: declared_type(body).or_else(|| declared_type(&document)),
                body: Rc::new(body.clone()),
            })
        }
        AssetRef::Scoped(scene, id) => state(eng)?
            .borrow()
            .scopes
            .get(scene)
            .and_then(|entries| entries.get(id))
            .cloned()
            .ok_or_else(|| anyhow!("asset reference '{reference}' is no longer in scope")),
        // An inline definition was written on a component property, so the
        // cache entry is its source: there is nothing else to read it from.
        AssetRef::Inline(_) => state(eng)?
            .borrow()
            .definitions
            .get(key)
            .cloned()
            .ok_or_else(|| anyhow!("asset reference '{reference}' is not a known inline asset")),
        AssetRef::InlineEntry(digest, entry) => {
            let document = read_definition(eng, &AssetRef::Inline(*digest), reference)?;
            let body = entry_of(&document.body, entry).ok_or_else(|| {
                anyhow!(
                    "asset reference '{reference}': that inline asset has no entry named '{entry}'"
                )
            })?;
            Ok(Definition {
                type_name: declared_type(body).or(document.type_name),
                body: Rc::new(body.clone()),
            })
        }
    }
}

fn declared_type(value: &toml::Value) -> Option<String> {
    value
        .get(TYPE)
        .and_then(toml::Value::as_str)
        .map(str::to_string)
}

/// The entry `path#entry` names.
///
/// Either a top-level table of that name, or one nested a single level down:
/// which is how a library file groups its entries (`[clips.run]` is `#run`)
/// without core having to know the group's name.
fn entry_of<'a>(document: &'a toml::Value, entry: &str) -> Option<&'a toml::Value> {
    if let Some(found) = document.get(entry).filter(|v| v.is_table()) {
        return Some(found);
    }
    document
        .as_table()?
        .values()
        .find_map(|group| group.get(entry).filter(|v| v.is_table()))
}

/// The asset file's text: from the pack in a packed run and from disk
/// otherwise, which is `project::scene_text`: an asset document and a scene
/// file resolve the same way and always have.
fn read_document(eng: &Engine, path: &str) -> Result<toml::Value> {
    let (source, foreign) = crate::project::scene_from_file(eng, path)?;
    let mut document: toml::Value =
        toml::from_str(&source).with_context(|| format!("parsing asset file '{path}'"))?;
    // `Keep`, unlike a scene: [`save`] writes this document back, and an
    // `id://` resolved here would be saved as a path, losing the id.
    if let Some(root) = foreign {
        crate::document_paths::absolute_in(
            eng,
            &root,
            &mut document,
            crate::document_paths::Ids::Keep,
        );
    }
    Ok(document)
}

fn parse(eng: &Engine, key: &AssetRef, reference: &str) -> Result<Rc<dyn Any>> {
    let definition = cached_definition(eng, key, reference)?;
    let type_name = definition.type_name.ok_or_else(|| {
        anyhow!("asset '{reference}' declares no `type`, so no parser can be chosen for it")
    })?;
    let registry = eng
        .try_resource::<AssetTypeRegistry>()
        .ok_or_else(|| anyhow!("the asset type registry is missing"))?;
    // Filled in before the registry is borrowed for the parser: a record's
    // own asset rows resolve through the cache, which may parse.
    let schema = registry.borrow().schema(&type_name);
    let body = match schema {
        Some(schema) => record_body(eng, &schema, &type_name, &definition.body)
            .with_context(|| format!("parsing asset '{reference}'"))?,
        None => Rc::unwrap_or_clone(definition.body),
    };
    let registry = registry.borrow();
    let parser = registry.parser(&type_name).ok_or_else(|| {
        anyhow!(
            "asset '{reference}' is of type '{type_name}', which no plugin registered (known: {})",
            registry.names().join(", ")
        )
    })?;
    let _parsing = Parsing::of(reference);
    if let Some(check) = registry.check(&type_name) {
        check(&body).with_context(|| format!("parsing asset '{reference}'"))?;
    }
    parser(&body).with_context(|| format!("parsing asset '{reference}'"))
}

thread_local! {
    static PARSING: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The asset being parsed on this thread, while its parser runs.
struct Parsing;

impl Parsing {
    fn of(reference: &str) -> Self {
        PARSING.with_borrow_mut(|held| held.push(reference.to_string()));
        Self
    }
}

impl Drop for Parsing {
    fn drop(&mut self) {
        PARSING.with_borrow_mut(|held| {
            held.pop();
        });
    }
}

/// The asset whose parser is running on this thread, for a parser that
/// warns about a value to name the file it is in; none outside a parse.
#[must_use]
pub fn parsing() -> Option<String> {
    PARSING.with_borrow(|held| held.last().cloned())
}

/// A record asset's definition as its parser takes it: every property it
/// leaves out at its default, its own asset rows resolved, and a key its
/// schema does not declare refused by name.
fn record_body(
    eng: &Engine,
    schema: &crate::components::Schema,
    type_name: &str,
    body: &toml::Value,
) -> Result<toml::Value> {
    let mut own = body.as_table().cloned().unwrap_or_default();
    refuse_undeclared(schema, type_name, &own)?;
    own.remove(TYPE);
    crate::components::properties(eng, schema, Some(&toml::Value::Table(own)))
}

fn refuse_undeclared(
    schema: &crate::components::Schema,
    type_name: &str,
    table: &toml::Table,
) -> Result<()> {
    let undeclared = |key: &&String| *key != TYPE && schema.get(key.as_str()).is_none();
    match table.keys().find(undeclared) {
        Some(unknown) => Err(anyhow!(
            "`{unknown}` is not a property of a {type_name}, which has {}",
            schema.order().join(", ")
        )),
        None => Ok(()),
    }
}

pub(crate) const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// FNV-1a. Not cryptographic: it keys a cache, and it has to give the same
/// number on every platform, which is why it is written out here rather than
/// taken from a std hasher whose output is explicitly unspecified.
pub(crate) fn digest_bytes(mut hash: u64, bytes: &[u8]) -> u64 {
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

/// A digest of a TOML value's structure, so an inline definition keys itself.
/// Structural rather than re-encoded, because `toml::to_string` refuses some
/// value orders that parse perfectly well.
fn digest_value(hash: u64, value: &toml::Value) -> u64 {
    let hash = digest_bytes(hash, value.type_str().as_bytes());
    match value {
        toml::Value::String(s) => digest_bytes(hash, s.as_bytes()),
        toml::Value::Integer(i) => digest_bytes(hash, &i.to_le_bytes()),
        toml::Value::Float(f) => digest_bytes(hash, &f.to_bits().to_le_bytes()),
        toml::Value::Boolean(b) => digest_bytes(hash, &[u8::from(*b)]),
        toml::Value::Datetime(d) => digest_bytes(hash, d.to_string().as_bytes()),
        toml::Value::Array(items) => items.iter().fold(hash, digest_value),
        toml::Value::Table(table) => table.iter().fold(hash, |acc, (key, item)| {
            digest_value(digest_bytes(acc, key.as_bytes()), item)
        }),
    }
}
