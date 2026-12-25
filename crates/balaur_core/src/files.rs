//! Where the engine's files come from.
//!
//! Everything that reads or writes a project's files goes through a
//! [`FileBackend`] held as an engine resource, rather than calling
//! `std::fs` directly. On a desktop the backend is [`DiskFs`] and the calls
//! are the same ones as before; in a browser there is no project directory at
//! all, and [`MemoryFs`] serves a project fetched into memory — which is what
//! lets the editor, a program whose whole job is reading and writing a
//! project, run in a tab.
//!
//! The trait is synchronous because the script API is: `fs::read` returns a
//! value to a script that is mid-frame, and no amount of plumbing makes
//! that await. A browser backend that does not have a file's bytes yet
//! answers [`NotYet`] and names the file with [`arrived`] once it has them,
//! which the next tick treats as the watcher treats a file changed on disk.
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use anyhow::{Context as _, Result, anyhow};

use crate::engine::Engine;

/// The file operations the engine and its scripts need.
///
/// Paths arriving here are absolute and already checked against the roots the
/// host allowed (see `file_api::resolve`), so a backend does no permission
/// work of its own — it only has to answer for the paths it owns.
pub trait FileBackend {
    fn read(&self, path: &Path) -> Result<Vec<u8>>;
    /// Whether this is the machine's own disk, which a pool thread reaches as
    /// [`DiskFs`]: an `_async` file call runs there, and inline otherwise.
    fn is_disk(&self) -> bool {
        false
    }
    /// `bytes` over the file where it stands, which a crash mid-write cuts
    /// short: what [`FileBackend::write`] and [`FileBackend::write_cached`]
    /// write a file of their own with, and a backend's own methods call.
    /// The `in-place-write` house lint refuses it anywhere else.
    fn write_in_place(&self, path: &Path, bytes: &[u8]) -> Result<()>;
    /// Add to the end of a file, making it when it is not there yet. The
    /// default rewrites the whole file; a backend that can do better says so,
    /// because a session recorder appends a line per frame.
    fn append(&self, path: &Path, bytes: &[u8]) -> Result<()> {
        let mut all = self.read(path).unwrap_or_default();
        all.extend_from_slice(bytes);
        self.write_cached(path, &all)
    }
    fn exists(&self, path: &Path) -> bool;
    fn is_dir(&self, path: &Path) -> bool;
    /// Delete a file, or a directory and everything under it. Answers whether
    /// there was anything there.
    fn remove(&self, path: &Path) -> Result<bool>;
    fn mkdir(&self, path: &Path) -> Result<()>;
    fn rename(&self, from: &Path, to: &Path) -> Result<()>;
    /// When the file last changed, in seconds, or `None` for one that is not
    /// there. Only ever compared with another answer from the same backend:
    /// a virtual one counts edits rather than reading a clock.
    fn mtime(&self, path: &Path) -> Option<f64>;
    /// How many bytes a file holds, or `None` for one that is not there and
    /// for a directory. The default reads the file whole; a backend with
    /// the size at hand says so.
    fn size(&self, path: &Path) -> Option<u64> {
        if self.is_dir(path) {
            return None;
        }
        self.read(path).ok().map(|bytes| bytes.len() as u64)
    }
    /// The names directly under `path`, each with whether it is a directory.
    /// Dotfiles are the caller's to filter; this reports what is there.
    fn list(&self, path: &Path) -> Vec<(String, bool)>;
    /// The path with `.` dropped, `..` popped and — on a real filesystem —
    /// every symlink resolved. What `file_api` compares against its roots, so
    /// a backend that can be tricked here can be escaped.
    fn canonicalize(&self, path: &Path) -> PathBuf;
    /// See a written file onto the device, as far as the backend can: the
    /// disk flushes it, a browser asks its store for a durable commit, and
    /// memory has nothing to promise. Best effort, never an error.
    fn sync(&self, _path: &Path) {}
    /// `bytes` written whole: beside the file in one of this write's own,
    /// named as [`crate::whole`] names it, synced and moved over it, then its
    /// folder synced, so a crash, a power cut or a second writer leaves the
    /// old file whole; a write that fails leaves nothing beside it. The disk
    /// does it with [`crate::whole::write`].
    fn write(&self, path: &Path, bytes: &[u8]) -> Result<()> {
        through_own_file(self, path, bytes, true)
    }
    /// `bytes` written whole as [`FileBackend::write`] writes them, but
    /// unsynced: for a cache that checks what it reads, which a power cut may
    /// cost a fetch or a build again. The disk does it with
    /// [`crate::whole::write_cached`].
    fn write_cached(&self, path: &Path, bytes: &[u8]) -> Result<()> {
        through_own_file(self, path, bytes, false)
    }
    /// Each of `files` written whole as [`FileBackend::write`] writes it, in
    /// one step: each folder they go into synced once, after the last, a
    /// rename's rewrites or a fetched folder. The disk does it with
    /// [`crate::whole::Batch`].
    fn write_each(&self, files: Vec<(PathBuf, Vec<u8>)>) -> Result<()> {
        let mut folders = std::collections::BTreeSet::new();
        for (path, bytes) in &files {
            put_beside(self, path, bytes, true)?;
            folders.extend(path.parent().map(Path::to_path_buf));
        }
        for folder in folders {
            self.sync(&folder);
        }
        Ok(())
    }
}

/// `bytes` written whole through `fs`, beside the file in one of this
/// write's own and moved over it; `synced`, the bytes and the folder are
/// seen onto the device first and after.
fn through_own_file<B: FileBackend + ?Sized>(
    fs: &B,
    path: &Path,
    bytes: &[u8],
    synced: bool,
) -> Result<()> {
    put_beside(fs, path, bytes, synced)?;
    if let Some(parent) = path.parent().filter(|_| synced) {
        fs.sync(parent);
    }
    Ok(())
}

/// `bytes` written beside `path` in a file of this write's own, synced where
/// `synced` asks, and moved over it; removed when that fails.
fn put_beside<B: FileBackend + ?Sized>(
    fs: &B,
    path: &Path,
    bytes: &[u8],
    synced: bool,
) -> Result<()> {
    let part = crate::whole::partial_of(path);
    fs.write_in_place(&part, bytes)
        .with_context(|| format!("writing {}", part.display()))
        .and_then(|()| {
            // A rename alone survives a crash; the bytes survive a power cut only once synced.
            if synced {
                fs.sync(&part);
            }
            fs.rename(&part, path)
                .with_context(|| format!("replacing {}", path.display()))
        })
        .inspect_err(|_| {
            let _ = fs.remove(&part);
        })
}

/// The backend in use, as an engine resource. Absent means the thread's
/// default, which is [`DiskFs`] unless a host replaced it.
pub struct Files(pub Rc<dyn FileBackend>);

thread_local! {
    /// What an app with no backend of its own gets.
    ///
    /// A thread-local rather than a field on `AppConfig` because the choice is
    /// the host's and is made once, before any app exists — a browser tab has
    /// one filesystem and everything in it uses that one. Native hosts never
    /// set it, so every existing call keeps reaching the disk.
    static DEFAULT: RefCell<Option<Rc<dyn FileBackend>>> = const { RefCell::new(None) };
}

/// Install the backend every app on this thread uses unless it holds its own.
/// Call it before booting; changing it under a running app changes nothing
/// already resolved.
pub fn set_default(fs: Rc<dyn FileBackend>) {
    DEFAULT.with(|d| *d.borrow_mut() = Some(fs));
}

#[must_use]
pub fn default_backend() -> Rc<dyn FileBackend> {
    DEFAULT
        .with(|d| d.borrow().as_ref().map(Rc::clone))
        .unwrap_or_else(|| Rc::new(DiskFs))
}

thread_local! {
    /// Paths written by something other than the engine since a script host
    /// last took them.
    static HEARD: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Files written where `fs` reads them by something that is not the engine,
/// said as a burst a file watcher heard: what the asset cache holds of them
/// is forgotten, and a script hears them in `files_changed`. Each path as
/// `fs` reads it. How a page tells the editor in a browser, which has no
/// watcher, that a project's files arrived after it opened.
pub fn hear(paths: impl IntoIterator<Item = String>) {
    HEARD.with(|heard| heard.borrow_mut().extend(paths));
    crate::wake::wake();
}

/// The paths [`hear`] was told since the last call, taken.
#[must_use]
pub fn take_heard() -> Vec<String> {
    HEARD.with(|heard| std::mem::take(&mut *heard.borrow_mut()))
}

/// The backend this engine reads and writes through: its own if one was
/// installed, otherwise the thread's default.
pub fn backend(eng: &Engine) -> Rc<dyn FileBackend> {
    eng.try_resource::<Files>()
        .map_or_else(default_backend, |f| f.borrow().0.clone())
}

/// Give one engine a backend of its own.
pub fn set_backend(eng: &Engine, fs: Rc<dyn FileBackend>) {
    eng.insert_resource(Files(fs));
}

/// A read a backend cannot answer yet: the file is there and its bytes are on
/// their way. [`arrived`] names it when they come, so a reader that reads
/// again on the asset generation says nothing of this one.
#[derive(Debug)]
pub struct NotYet(pub PathBuf);

impl std::fmt::Display for NotYet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} is still loading", self.0.display())
    }
}

impl std::error::Error for NotYet {}

/// Whether `err` is a [`NotYet`], anywhere in its chain.
#[must_use]
pub fn is_not_yet(err: &anyhow::Error) -> bool {
    err.chain().any(<dyn std::error::Error>::is::<NotYet>)
}

thread_local! {
    /// Files a backend has the bytes of now, for the next tick to announce.
    static ARRIVED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Name files whose bytes a backend has now, after it answered [`NotYet`]
/// for them, and wake the engine to read them again.
pub fn arrived(paths: impl IntoIterator<Item = String>) {
    ARRIVED.with(|held| held.borrow_mut().extend(paths));
    crate::wake::wake();
}

/// At the start of a tick: files that arrived are forgotten as files changed
/// on disk are, and named in `files_changed`, so what read them reads again.
pub(crate) fn arrive_system(eng: &Engine, _dt: f32) {
    let paths = ARRIVED.with(|held| std::mem::take(&mut *held.borrow_mut()));
    // Empty means everything to `changed_on_disk`, which no arrival is.
    if paths.is_empty() {
        return;
    }
    crate::assets::changed_on_disk(eng, &paths);
    let named = paths.into_iter().map(balaur_script::Value::Str).collect();
    crate::events::emit(
        eng,
        crate::events::FILES_CHANGED,
        balaur_script::Value::List(named),
    );
}

/// Whether a path starts at a root rather than at the project.
///
/// Not `is_absolute`: that is gated on `unix` or `wasi`, so on the web build's
/// `wasm32-unknown-unknown` every path reads as relative — the editor mounts
/// the project it edits at `/project` and names its files from there.
#[must_use]
pub fn rooted(path: &Path) -> bool {
    path.is_absolute() || path.has_root()
}

/// `.` dropped and `..` popped, without touching a filesystem.
pub fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// The real filesystem.
pub struct DiskFs;

impl FileBackend for DiskFs {
    fn read(&self, path: &Path) -> Result<Vec<u8>> {
        std::fs::read(path).with_context(|| format!("reading '{}'", path.display()))
    }

    fn is_disk(&self) -> bool {
        true
    }

    fn write_in_place(&self, path: &Path, bytes: &[u8]) -> Result<()> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, bytes).with_context(|| format!("writing '{}'", path.display()))
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> Result<()> {
        crate::whole::write(path, bytes)
            .with_context(|| format!("writing '{}' whole", path.display()))
    }

    fn write_cached(&self, path: &Path, bytes: &[u8]) -> Result<()> {
        crate::whole::write_cached(path, bytes)
            .with_context(|| format!("writing '{}' whole", path.display()))
    }

    fn write_each(&self, files: Vec<(PathBuf, Vec<u8>)>) -> Result<()> {
        let mut batch = crate::whole::Batch::new();
        for (path, bytes) in &files {
            batch
                .write(path, bytes)
                .with_context(|| format!("writing '{}' whole", path.display()))?;
        }
        batch.finish().context("syncing what was written")?;
        Ok(())
    }

    /// A real append, and flushed: a recorder writes a line per frame, and a
    /// run that crashes keeps every frame it had written.
    fn append(&self, path: &Path, bytes: &[u8]) -> Result<()> {
        use std::io::Write as _;
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .with_context(|| format!("appending to '{}'", path.display()))?;
        file.write_all(bytes)?;
        file.flush()?;
        Ok(())
    }

    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn remove(&self, path: &Path) -> Result<bool> {
        if !path.exists() {
            return Ok(false);
        }
        if path.is_dir() {
            std::fs::remove_dir_all(path)?;
        } else {
            std::fs::remove_file(path)?;
        }
        Ok(true)
    }

    fn mkdir(&self, path: &Path) -> Result<()> {
        std::fs::create_dir_all(path)?;
        Ok(())
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<()> {
        if let Some(parent) = to.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::rename(from, to)?;
        Ok(())
    }

    fn mtime(&self, path: &Path) -> Option<f64> {
        std::fs::metadata(path)
            .ok()?
            .modified()
            .ok()?
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|d| d.as_secs_f64())
    }

    fn size(&self, path: &Path) -> Option<u64> {
        std::fs::metadata(path)
            .ok()
            .filter(std::fs::Metadata::is_file)
            .map(|m| m.len())
    }

    fn sync(&self, path: &Path) {
        if let Ok(file) = std::fs::File::open(path) {
            let _ = file.sync_all();
        }
    }

    fn list(&self, path: &Path) -> Vec<(String, bool)> {
        let mut out = Vec::new();
        if let Ok(entries) = std::fs::read_dir(path) {
            for entry in entries.flatten() {
                out.push((
                    entry.file_name().to_string_lossy().into_owned(),
                    entry.path().is_dir(),
                ));
            }
        }
        out
    }

    /// Symlinks resolved in the part of the path that exists, so a link out of
    /// a permitted root is caught before the root check.
    fn canonicalize(&self, path: &Path) -> PathBuf {
        let lex = lexical(path);
        let mut at = lex.as_path();
        let mut tail: Vec<std::ffi::OsString> = Vec::new();
        loop {
            // The folder the process is in, written `.`, is lexically empty.
            let here = at.as_os_str().is_empty();
            if let Ok(real) = if here { Path::new(".") } else { at }.canonicalize() {
                let mut out = real;
                for part in tail.iter().rev() {
                    out.push(part);
                }
                return out;
            }
            match (at.parent(), at.file_name()) {
                (Some(parent), Some(name)) => {
                    tail.push(name.to_os_string());
                    at = parent;
                }
                _ => return lex,
            }
        }
    }
}

/// A project held in memory: the browser's filesystem.
///
/// Seeded from a pack — or from nothing, for a project that starts empty —
/// and written to as the editor works. Nothing here outlives the tab by
/// itself; keeping a project is the page's job, and [`MemoryFs::snapshot`] is
/// what it saves.
#[derive(Default)]
pub struct MemoryFs {
    inner: RefCell<Inner>,
    /// Where a stamp comes from. Absent, writes are counted, which keeps two
    /// answers ordered; a browser supplies its clock so a stamp reads as the
    /// seconds a desktop's does.
    clock: Option<Box<dyn Fn() -> f64>>,
}

#[derive(Default)]
struct Inner {
    files: BTreeMap<String, Vec<u8>>,
    /// When each file was last written, by the clock above.
    stamps: BTreeMap<String, f64>,
    /// Directories that exist with nothing in them. A directory holding files
    /// needs no entry: it is implied by their keys.
    dirs: BTreeSet<String>,
    /// How many times anything was written. What a stamp is without a clock,
    /// and what a page polls for unsaved work.
    clock: f64,
}

impl Inner {
    /// Note a write to `key`, stamped by `now` or by the count.
    fn touch(&mut self, key: String, now: Option<f64>) {
        self.clock += 1.0;
        self.stamps.insert(key, now.unwrap_or(self.clock));
    }
}

/// The key a path is stored under: lexically normalised, forward slashes, no
/// trailing separator. A virtual filesystem has no working directory, so a
/// relative path is stored as given rather than resolved against one.
fn key(path: &Path) -> String {
    let text = lexical(path).to_string_lossy().replace('\\', "/");
    let trimmed = text.trim_end_matches('/');
    if trimmed.is_empty() {
        "/".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Every key that is `dir`'s child, and whether the child is a directory.
fn children(inner: &Inner, dir: &str) -> Vec<(String, bool)> {
    let prefix = if dir == "/" {
        "/".to_string()
    } else {
        format!("{dir}/")
    };
    let mut out: BTreeMap<String, bool> = BTreeMap::new();
    let names = inner.files.keys().chain(inner.dirs.iter());
    for full in names {
        let Some(rest) = full.strip_prefix(&prefix) else {
            continue;
        };
        if rest.is_empty() {
            continue;
        }
        if let Some((name, _)) = rest.split_once('/') {
            out.insert(name.to_string(), true);
        } else {
            // A key that is also a prefix of another is a directory; the
            // `dirs` set holds the empty ones, which are never files.
            let is_dir = inner.dirs.contains(full) && !inner.files.contains_key(full);
            out.entry(rest.to_string()).or_insert(is_dir);
        }
    }
    out.into_iter().collect()
}

impl MemoryFs {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A filesystem whose stamps come from `clock`, in seconds.
    #[must_use]
    pub fn with_clock(clock: impl Fn() -> f64 + 'static) -> Self {
        Self {
            inner: RefCell::default(),
            clock: Some(Box::new(clock)),
        }
    }

    fn now(&self) -> Option<f64> {
        self.clock.as_ref().map(|clock| clock())
    }

    /// Seed `root/<key>` for every entry of a map keyed the way a pack is:
    /// project-relative, forward slashes.
    pub fn seed(&self, root: &Path, entries: impl IntoIterator<Item = (String, Vec<u8>)>) {
        let base = key(root);
        let now = self.now();
        let mut inner = self.inner.borrow_mut();
        for (rel, bytes) in entries {
            let rel = rel.trim_start_matches('/');
            let full = format!("{base}/{rel}");
            inner.files.insert(full.clone(), bytes);
            inner.touch(full, now);
        }
    }

    /// Put a file back with the stamp it had, for a store that kept both.
    pub fn restore(&self, path: &Path, bytes: &[u8], mtime: f64) {
        let full = key(path);
        let mut inner = self.inner.borrow_mut();
        inner.files.insert(full.clone(), bytes.to_vec());
        inner.stamps.insert(full, mtime);
        inner.clock += 1.0;
    }

    /// Every file, keyed as it is stored. What a page saves to keep a project.
    #[must_use]
    pub fn snapshot(&self) -> BTreeMap<String, Vec<u8>> {
        self.inner.borrow().files.clone()
    }

    /// How many times this filesystem has been written to. A page watching for
    /// unsaved work polls it rather than diffing a snapshot.
    #[must_use]
    pub fn revision(&self) -> f64 {
        self.inner.borrow().clock
    }
}

impl FileBackend for MemoryFs {
    /// Memory holds a write whole the moment it is made.
    fn write(&self, path: &Path, bytes: &[u8]) -> Result<()> {
        self.write_in_place(path, bytes)
    }

    fn write_cached(&self, path: &Path, bytes: &[u8]) -> Result<()> {
        self.write_in_place(path, bytes)
    }

    fn write_each(&self, files: Vec<(PathBuf, Vec<u8>)>) -> Result<()> {
        files
            .iter()
            .try_for_each(|(path, bytes)| self.write_in_place(path, bytes))
    }

    fn read(&self, path: &Path) -> Result<Vec<u8>> {
        self.inner
            .borrow()
            .files
            .get(&key(path))
            .cloned()
            .ok_or_else(|| anyhow!("no file '{}'", path.display()))
    }

    fn write_in_place(&self, path: &Path, bytes: &[u8]) -> Result<()> {
        let now = self.now();
        let mut inner = self.inner.borrow_mut();
        let full = key(path);
        inner.files.insert(full.clone(), bytes.to_vec());
        inner.touch(full, now);
        Ok(())
    }

    fn append(&self, path: &Path, bytes: &[u8]) -> Result<()> {
        let now = self.now();
        let mut inner = self.inner.borrow_mut();
        let full = key(path);
        inner
            .files
            .entry(full.clone())
            .or_default()
            .extend_from_slice(bytes);
        inner.touch(full, now);
        Ok(())
    }

    fn exists(&self, path: &Path) -> bool {
        let k = key(path);
        let inner = self.inner.borrow();
        inner.files.contains_key(&k) || inner.dirs.contains(&k) || !children(&inner, &k).is_empty()
    }

    fn is_dir(&self, path: &Path) -> bool {
        let k = key(path);
        let inner = self.inner.borrow();
        inner.dirs.contains(&k) || !children(&inner, &k).is_empty()
    }

    fn remove(&self, path: &Path) -> Result<bool> {
        let k = key(path);
        let mut inner = self.inner.borrow_mut();
        let prefix = format!("{k}/");
        let doomed: Vec<String> = inner
            .files
            .keys()
            .filter(|f| **f == k || f.starts_with(&prefix))
            .cloned()
            .collect();
        let had_dir = inner.dirs.remove(&k);
        if doomed.is_empty() && !had_dir {
            return Ok(false);
        }
        for f in doomed {
            inner.files.remove(&f);
            inner.stamps.remove(&f);
        }
        inner.dirs.retain(|d| !d.starts_with(&prefix));
        inner.clock += 1.0;
        Ok(true)
    }

    fn mkdir(&self, path: &Path) -> Result<()> {
        let mut inner = self.inner.borrow_mut();
        inner.dirs.insert(key(path));
        inner.clock += 1.0;
        Ok(())
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<()> {
        let (from_key, to_key) = (key(from), key(to));
        let mut inner = self.inner.borrow_mut();
        let prefix = format!("{from_key}/");
        let moving: Vec<String> = inner
            .files
            .keys()
            .filter(|f| **f == from_key || f.starts_with(&prefix))
            .cloned()
            .collect();
        if moving.is_empty() {
            return Err(anyhow!("no file '{}'", from.display()));
        }
        // A move keeps the stamp, as a rename on a disk does.
        for old in moving {
            let Some(bytes) = inner.files.remove(&old) else {
                continue;
            };
            let stamp = inner.stamps.remove(&old);
            let new = if old == from_key {
                to_key.clone()
            } else {
                format!("{to_key}/{}", &old[prefix.len()..])
            };
            if let Some(stamp) = stamp {
                inner.stamps.insert(new.clone(), stamp);
            }
            inner.files.insert(new, bytes);
        }
        inner.clock += 1.0;
        Ok(())
    }

    fn mtime(&self, path: &Path) -> Option<f64> {
        self.inner.borrow().stamps.get(&key(path)).copied()
    }

    fn list(&self, path: &Path) -> Vec<(String, bool)> {
        children(&self.inner.borrow(), &key(path))
    }

    /// Lexical only: there is no filesystem to ask and no symlink to follow.
    fn canonicalize(&self, path: &Path) -> PathBuf {
        lexical(path)
    }
}

/// The folders of one walk over a tree, each real one entered once.
///
/// A link to a folder of the tree itself is left out, since the walk meets
/// that folder in its own place, and one to a folder outside is followed the
/// first time alone. Links to one shared cache cost one reading of it, and a
/// link to a folder above it ends.
pub struct Folders<'a> {
    fs: &'a dyn FileBackend,
    root: PathBuf,
    outside: BTreeSet<PathBuf>,
}

impl<'a> Folders<'a> {
    #[must_use]
    pub fn new(fs: &'a dyn FileBackend, root: &Path) -> Self {
        Self {
            fs,
            root: fs.canonicalize(root),
            outside: BTreeSet::new(),
        }
    }

    /// Whether the walk goes into the folder at `path`.
    pub fn enters(&mut self, path: &Path) -> bool {
        let real = self.fs.canonicalize(path);
        if !real.starts_with(&self.root) {
            return self.outside.insert(real);
        }
        // Its parent's own place and its name: anywhere else is a link.
        match (path.parent(), path.file_name()) {
            (Some(parent), Some(name)) => self.fs.canonicalize(parent).join(name) == real,
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seeded() -> MemoryFs {
        let fs = MemoryFs::new();
        fs.seed(
            Path::new("/p"),
            [
                ("project.toml".to_string(), b"name = 'x'".to_vec()),
                ("scenes/main.toml".to_string(), b"[[nodes]]".to_vec()),
                (
                    "scripts/a.bs".to_string(),
                    b"pub struct A { node: Node }".to_vec(),
                ),
            ],
        );
        fs
    }

    #[test]
    fn reads_what_it_was_seeded_with() {
        let fs = seeded();
        assert_eq!(
            fs.read(Path::new("/p/project.toml")).unwrap(),
            b"name = 'x'"
        );
        assert!(fs.exists(Path::new("/p/scenes/main.toml")));
        assert!(fs.read(Path::new("/p/nope.toml")).is_err());
    }

    #[test]
    fn a_write_is_read_back_and_moves_the_clock() {
        let fs = seeded();
        let before = fs.mtime(Path::new("/p/project.toml")).unwrap();
        fs.write(Path::new("/p/scenes/main.toml"), b"[[nodes]]\nname='B'")
            .unwrap();
        assert_eq!(
            fs.read(Path::new("/p/scenes/main.toml")).unwrap(),
            b"[[nodes]]\nname='B'"
        );
        assert!(fs.mtime(Path::new("/p/scenes/main.toml")).unwrap() > before);
    }

    // A shared stamp would re-fingerprint every script when one is touched.
    #[test]
    fn writing_one_file_leaves_the_others_stamps_alone() {
        let fs = seeded();
        let untouched = fs.mtime(Path::new("/p/project.toml")).unwrap();
        fs.write(
            Path::new("/p/scripts/a.bs"),
            b"pub struct A { node: Node, n: int }",
        )
        .unwrap();
        // The stamp is not recomputed, it is left alone, so the two are the
        // same bits and not merely near each other.
        #[allow(clippy::float_cmp, reason = "an untouched stamp is the same stamp")]
        let kept = fs.mtime(Path::new("/p/project.toml")).unwrap() == untouched;
        assert!(kept, "writing one file restamped another");
        assert!(fs.mtime(Path::new("/p/scripts/a.bs")).unwrap() > untouched);
        assert!(fs.mtime(Path::new("/p/none.toml")).is_none());
    }

    #[test]
    fn a_host_clock_stamps_in_its_own_seconds_and_a_move_keeps_the_stamp() {
        let fs = MemoryFs::with_clock(|| 1_700_000_000.5);
        fs.write(Path::new("/p/a.toml"), b"x").unwrap();
        assert_eq!(fs.mtime(Path::new("/p/a.toml")), Some(1_700_000_000.5));
        fs.restore(Path::new("/p/old.toml"), b"y", 42.0);
        assert_eq!(fs.mtime(Path::new("/p/old.toml")), Some(42.0));
        fs.rename(Path::new("/p/old.toml"), Path::new("/p/moved.toml"))
            .unwrap();
        assert_eq!(fs.mtime(Path::new("/p/moved.toml")), Some(42.0));
        assert!(fs.mtime(Path::new("/p/old.toml")).is_none());
    }

    #[test]
    fn a_write_makes_its_directories() {
        let fs = seeded();
        fs.write(Path::new("/p/animations/walk.toml"), b"type='x'")
            .unwrap();
        assert!(fs.is_dir(Path::new("/p/animations")));
        assert_eq!(
            fs.list(Path::new("/p/animations")),
            vec![("walk.toml".to_string(), false)]
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn the_folder_the_process_is_in_has_a_real_path() {
        let here = std::env::current_dir().unwrap().canonicalize().unwrap();
        assert_eq!(DiskFs.canonicalize(Path::new(".")), here);
        assert_eq!(
            DiskFs.canonicalize(Path::new("not_here")),
            here.join("not_here")
        );
    }

    #[test]
    fn listing_names_files_and_directories() {
        let fs = seeded();
        assert_eq!(
            fs.list(Path::new("/p")),
            vec![
                ("project.toml".to_string(), false),
                ("scenes".to_string(), true),
                ("scripts".to_string(), true),
            ]
        );
    }

    #[test]
    fn removing_a_directory_takes_what_is_under_it() {
        let fs = seeded();
        assert!(fs.remove(Path::new("/p/scenes")).unwrap());
        assert!(!fs.exists(Path::new("/p/scenes/main.toml")));
        assert!(!fs.remove(Path::new("/p/scenes")).unwrap());
    }

    #[test]
    fn renaming_moves_a_subtree() {
        let fs = seeded();
        fs.rename(Path::new("/p/scripts"), Path::new("/p/src"))
            .unwrap();
        assert!(fs.read(Path::new("/p/src/a.bs")).is_ok());
        assert!(!fs.exists(Path::new("/p/scripts/a.bs")));
    }

    #[test]
    fn dot_dot_is_popped_before_the_key() {
        let fs = seeded();
        assert!(fs.read(Path::new("/p/scenes/../project.toml")).is_ok());
        assert_eq!(lexical(Path::new("/a/b/../c/./d")), PathBuf::from("/a/c/d"));
    }
}
