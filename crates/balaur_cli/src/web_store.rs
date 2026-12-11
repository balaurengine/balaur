//! Files kept in the browser, in IndexedDB.
//!
//! A tab has no directory. [`MemoryFs`] is the filesystem the engine reads
//! through, and everything written under one root — the project the editor
//! is editing, or a running game's user directory — is mirrored into
//! IndexedDB behind it, so the next visit starts where this one stopped.
//!
//! The contract is the desktop's. `std::fs::write` returns once the kernel
//! has the bytes, and the disk gets them when the kernel writes back; here a
//! write returns once memory has them, and the transaction that commits them
//! is *issued* before control leaves the task that wrote — a microtask
//! gathers one tick's writes into one transaction — so the browser commits
//! them whether or not the page runs again. An append is the exception: a
//! file growing a line at a time is mirrored every few seconds, when the page
//! is hidden, or with the next transaction. What the desktop calls `fsync`
//! is [`FileBackend::sync`]: everything pending is issued at once, asking for
//! a durable commit, which Chromium and Firefox honour and Safari treats as
//! ordinary.
//!
//! Memory is the truth, and IndexedDB is how the next tab is seeded. A tab
//! opens with every file's path, size and stamp, and the bytes of what opening
//! a project reads: its documents, scripts, fonts and sounds. Any other file
//! answers its first read with [`NotYet`] and is fetched from IndexedDB, then
//! named with [`balaur::files::arrived`], so a big project's pictures and data
//! are in memory only once something reads them.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

use crate::vocabulary::keys;
use crate::vocabulary::words;
use anyhow::Result;
use balaur::files::{FileBackend, MemoryFs, NotYet, lexical};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{IdbDatabase, IdbObjectStore, IdbRequest, IdbTransaction, IdbTransactionMode};

/// The database everything on this origin lives in.
const DB_NAME: &str = "balaur-projects";
const DB_VERSION: u32 = 1;

/// One record per file, keyed `<id>\0<root-relative path>`, holding
/// `{ b: bytes, m: mtime }`.
const FILES: &str = "files";

/// One record per id: `{ name, modified }`.
const META: &str = "meta";

/// A directory with nothing in it has no file to imply it, so it is kept
/// under a key ending in this and holding no bytes.
const DIR_MARK: char = '/';

/// How long an appended file waits to be mirrored, in milliseconds. A log
/// written every frame would otherwise put its whole file every frame.
const APPEND_EVERY_MS: i32 = 5000;

thread_local! {
    /// The store this tab writes through, for the page's own calls, which
    /// arrive with no handle of their own.
    static LIVE: RefCell<Option<Rc<ProjectFs>>> = const { RefCell::new(None) };
}

/// What happened to a path since the last transaction was issued.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Change {
    Wrote,
    Removed,
    /// Written by [`ProjectFs::arrive`]: kept like a write, but no edit.
    Arrived,
}

/// Files in memory under one root, mirrored into IndexedDB as they change.
pub(crate) struct ProjectFs {
    inner: MemoryFs,
    /// Absent where the browser refuses IndexedDB, in a private window or
    /// with storage switched off. The engine runs; nothing is kept.
    db: Option<IdbDatabase>,
    /// Every key of this store starts with this, so one origin holds many.
    prefix: String,
    /// The root that is mirrored; keys are stored relative to it.
    root: PathBuf,
    /// The same, as the prefix `MemoryFs` stores its keys under.
    mounted: String,
    /// So a callback scheduled from a `&self` method can find the store
    /// again without going through the tab-wide slot.
    me: Weak<ProjectFs>,
    pending: RefCell<BTreeMap<String, Change>>,
    /// Keys appended to since the last transaction, mirrored on a timer.
    appended: RefCell<BTreeSet<String>>,
    /// A name to record with the next transaction, given when a project is
    /// made from a pack rather than imported.
    pending_name: RefCell<Option<String>>,
    /// Paths a transaction has taken and not yet committed. Counted apart
    /// from `pending` so what is in flight still reads as unsaved.
    in_flight: Cell<usize>,
    /// Whether a microtask is already queued to issue what is pending.
    queued: Cell<bool>,
    /// Whether a timer is already set to issue what was appended.
    timed: Cell<bool>,
    /// Whether the next transaction asks for a durable commit.
    strict: Cell<bool>,
    /// Files the store holds whose bytes memory does not yet, by path, with
    /// their size. Memory holds each as an empty file with its stamp, so a
    /// listing finds it.
    absent: RefCell<HashMap<PathBuf, u64>>,
    /// Those already asked of IndexedDB.
    asked: RefCell<HashSet<PathBuf>>,
}

/// One record of a store, as an open keeps it.
enum Stored {
    /// The marker that keeps an empty directory.
    Dir(String),
    /// A file whose bytes are read now.
    Whole(String, Vec<u8>, f64),
    /// A file read when something first reads it: its size and stamp.
    Later(String, u64, f64),
}

/// Whether opening a project reads `rel`, so a tab holds it from the start:
/// its scenes, settings and scripts, and the fonts and sounds that are read
/// once and never again.
pub(crate) fn whole(rel: &str) -> bool {
    let extension = Path::new(rel)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let read_once = [balaur::import::kinds::AUDIO, balaur::import::kinds::FONT];
    words::web_store::WHOLE_EXTENSIONS.contains(&extension.as_str())
        || balaur::import::kind_of(rel).is_some_and(|kind| read_once.contains(&kind))
}

impl ProjectFs {
    /// Open `id`'s store and seed a filesystem at `root` with what it holds.
    pub(crate) async fn open(id: &str, root: &Path) -> Result<Rc<Self>, JsValue> {
        let db = match open_db().await {
            Ok(db) => Some(db),
            Err(why) => {
                tracing::warn!("this browser keeps no files: {why:?}");
                None
            }
        };
        let stored = match &db {
            Some(db) => read_tree(db, &prefix_of(id)).await?,
            None => Vec::new(),
        };
        let fs = Rc::new_cyclic(|me| Self {
            inner: MemoryFs::with_clock(|| js_sys::Date::now() / 1000.0),
            db,
            prefix: prefix_of(id),
            root: root.to_path_buf(),
            mounted: mounted_at(root),
            me: me.clone(),
            pending: RefCell::new(BTreeMap::new()),
            appended: RefCell::new(BTreeSet::new()),
            pending_name: RefCell::new(None),
            in_flight: Cell::new(0),
            queued: Cell::new(false),
            timed: Cell::new(false),
            strict: Cell::new(false),
            absent: RefCell::new(HashMap::new()),
            asked: RefCell::new(HashSet::new()),
        });
        for entry in stored {
            match entry {
                Stored::Dir(dir) => {
                    let _ = fs.inner.mkdir(&root.join(dir));
                }
                Stored::Whole(rel, bytes, mtime) => {
                    fs.inner.restore(&root.join(&rel), &bytes, mtime);
                }
                Stored::Later(rel, size, mtime) => {
                    let path = lexical(&root.join(&rel));
                    fs.inner.restore(&path, &[], mtime);
                    fs.absent.borrow_mut().insert(path, size);
                }
            }
        }
        Ok(fs)
    }

    /// The files at or under `path` whose bytes are not here.
    fn absent_under(&self, path: &Path) -> Vec<PathBuf> {
        let path = lexical(path);
        self.absent
            .borrow()
            .keys()
            .filter(|absent| absent.starts_with(&path))
            .cloned()
            .collect()
    }

    /// Ask IndexedDB for a file whose bytes are not here, once; when they
    /// come, memory takes them and the engine is told, unless it was written
    /// or removed meanwhile.
    fn fetch(&self, path: &Path) {
        let path = lexical(path);
        let (Some(db), Some(key)) = (self.db.clone(), self.key(&path)) else {
            return;
        };
        if !self.asked.borrow_mut().insert(path.clone()) {
            return;
        }
        let me = self.me.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let got = read_one(&db, &key).await;
            let Some(fs) = me.upgrade() else {
                return;
            };
            fs.asked.borrow_mut().remove(&path);
            match got {
                Ok(Some((bytes, mtime))) => {
                    if fs.absent.borrow_mut().remove(&path).is_some() {
                        fs.inner.restore(&path, &bytes, mtime);
                        balaur::files::arrived([path.to_string_lossy().into_owned()]);
                    }
                }
                Ok(None) => tracing::warn!("{}: this browser no longer holds it", path.display()),
                Err(why) => tracing::warn!(
                    "{}: this browser did not give it back: {why:?}",
                    path.display()
                ),
            }
        });
    }

    /// Read every file whose bytes are not here, for what needs the whole
    /// project at once: an export, a download.
    pub(crate) async fn load_all(&self) -> Result<(), JsValue> {
        let Some(db) = self.db.clone() else {
            return Ok(());
        };
        // copy: the borrow cannot be held across the awaits below.
        let wanted: Vec<PathBuf> = self.absent.borrow().keys().cloned().collect();
        let mut came = Vec::new();
        for path in wanted {
            let Some(key) = self.key(&path) else {
                continue;
            };
            if let Some((bytes, mtime)) = read_one(&db, &key).await?
                && self.absent.borrow_mut().remove(&path).is_some()
            {
                self.inner.restore(&path, &bytes, mtime);
                came.push(path.to_string_lossy().into_owned());
            }
        }
        balaur::files::arrived(came);
        Ok(())
    }

    /// Every file under the root, root-relative, with its bytes, or `None`
    /// for one not read yet, which is as the store was given it.
    pub(crate) fn tree(&self) -> Vec<(String, Option<Vec<u8>>)> {
        let absent = self.absent.borrow();
        self.inner
            .snapshot()
            .into_iter()
            .filter_map(|(key, bytes)| {
                let rel = key.strip_prefix(&self.mounted)?.to_string();
                let later = absent.contains_key(&lexical(&self.root.join(&rel)));
                Some((rel, (!later).then_some(bytes)))
            })
            .collect()
    }

    /// Whether the store held a project. One without a manifest is one the
    /// editor cannot open, so that is the test.
    pub(crate) fn is_empty(&self) -> bool {
        !self.inner.exists(&self.root.join("project.toml"))
    }

    /// Seed `root` from a pack's entries.
    ///
    /// Only what lands under the mirrored root is kept: the editor's own
    /// project is mounted beside the one it edits and is fetched fresh every
    /// boot rather than kept in someone's browser.
    pub(crate) fn seed_at(
        &self,
        root: &Path,
        entries: impl IntoIterator<Item = (String, Vec<u8>)>,
    ) {
        for (rel, bytes) in entries {
            let path = root.join(rel.trim_start_matches('/'));
            if self.inner.write(&path, &bytes).is_ok() {
                self.mark(&path, Change::Wrote);
            }
        }
    }

    /// Give the store's record a name, with the next transaction.
    pub(crate) fn name(&self, name: &str) {
        *self.pending_name.borrow_mut() = Some(name.to_string());
        self.queue();
    }

    /// Hold this store as the tab's, and see that what is pending when the
    /// page is hidden or left is issued at once rather than with the next
    /// tick, which may never come.
    pub(crate) fn install(self: &Rc<Self>) {
        LIVE.with(|live| *live.borrow_mut() = Some(Rc::clone(self)));
        let Some(window) = web_sys::window() else {
            return;
        };
        let leaving = Closure::<dyn Fn()>::new(|| {
            if let Some(fs) = ProjectFs::live() {
                fs.issue();
            }
        });
        for event in ["pagehide", "visibilitychange"] {
            let _ =
                window.add_event_listener_with_callback(event, leaving.as_ref().unchecked_ref());
        }
        // One store per tab, so the listener lives as long as the page.
        leaving.forget();
    }

    /// The store this tab writes through, if one is installed.
    pub(crate) fn live() -> Option<Rc<Self>> {
        LIVE.with(|live| live.borrow().as_ref().map(Rc::clone))
    }

    /// How many paths are written but not yet committed. What a page asks
    /// before letting someone close the tab.
    pub(crate) fn unsaved(&self) -> usize {
        edits(&self.pending.borrow()) + self.appended.borrow().len() + self.in_flight.get()
    }

    /// Files of the project that reach the page after it opened, `(rel,
    /// bytes)`: kept as any write is, but no edit, so neither counted unsaved
    /// nor announced as kept. One an open would not read whole goes to
    /// IndexedDB only, and memory takes it when something reads it, as for an
    /// open. Never over a file already there, which is the editor's own by
    /// now. Answers the paths written, as `fs` reads them.
    pub(crate) fn arrive(
        &self,
        entries: impl IntoIterator<Item = (String, Vec<u8>)>,
    ) -> Vec<String> {
        let mut written = Vec::new();
        let mut later = Vec::new();
        for (rel, bytes) in entries {
            let path = lexical(&self.root.join(rel.trim_start_matches('/')));
            let Some(key) = self.key(&path) else {
                continue;
            };
            if self.inner.exists(&path) {
                continue;
            }
            if self.db.is_some() && !whole(&rel) {
                let mtime = js_sys::Date::now() / 1000.0;
                self.inner.restore(&path, &[], mtime);
                self.absent
                    .borrow_mut()
                    .insert(path.clone(), bytes.len() as u64);
                later.push((key, bytes, mtime));
            } else if self.inner.write(&path, &bytes).is_ok() {
                self.pending
                    .borrow_mut()
                    .entry(key)
                    .or_insert(Change::Arrived);
            } else {
                continue;
            }
            written.push(path.to_string_lossy().replace('\\', "/"));
        }
        self.keep_later(&later);
        self.queue();
        written
    }

    /// Put arrived files straight into IndexedDB, issued now so a read of one
    /// asked after this waits on the transaction that holds it.
    fn keep_later(&self, later: &[(String, Vec<u8>, f64)]) {
        let Some(db) = self.db.as_ref().filter(|_| !later.is_empty()) else {
            return;
        };
        let issued = transaction(db, false).and_then(|transaction| {
            let files = transaction.object_store(FILES)?;
            for (key, bytes, mtime) in later {
                let record = record_of(&js_sys::Uint8Array::from(bytes.as_slice()), *mtime)?;
                files.put_with_key(&record, &JsValue::from_str(key))?;
            }
            Ok(transaction)
        });
        let on_abort = Closure::once_into_js(move |_: web_sys::Event| {
            tracing::warn!("the files that came after the open were not kept in this browser");
        });
        match issued {
            Ok(transaction) => transaction.set_onabort(Some(on_abort.unchecked_ref())),
            Err(why) => {
                tracing::warn!("indexedDB refused the files that came after the open: {why:?}");
            }
        }
    }

    /// Every file under the root as it stands, root-relative, handed to
    /// `each` one at a time. One not read yet comes from IndexedDB for the
    /// call and is not kept, so a download holds its archive, not the project.
    pub(crate) async fn each_file(
        &self,
        mut each: impl FnMut(&str, &[u8]) -> Result<()>,
    ) -> Result<(), JsValue> {
        for (rel, bytes) in self.tree() {
            let bytes = if let Some(bytes) = bytes {
                bytes
            } else {
                let (Some(db), Some(key)) = (&self.db, self.key(&self.root.join(&rel))) else {
                    continue;
                };
                let Some((bytes, _)) = read_one(db, &key).await? else {
                    continue;
                };
                bytes
            };
            each(&rel, &bytes).map_err(|why| JsValue::from_str(&format!("{why:#}")))?;
        }
        Ok(())
    }

    /// Issue what is pending and resolve once the browser has committed it.
    /// What the page calls before it lets someone leave.
    pub(crate) async fn flush(&self) -> Result<(), JsValue> {
        match self.issue() {
            Some(transaction) => settled(&transaction).await,
            None => Ok(()),
        }
    }

    /// The key `path` is mirrored under, or `None` for one outside the root
    /// or for the root itself, which is no file.
    fn key(&self, path: &Path) -> Option<String> {
        let rel = relative(&self.root, path)?;
        (!rel.is_empty()).then(|| format!("{}{rel}", self.prefix))
    }

    /// Note that `path` changed, and see that a transaction is coming.
    fn mark(&self, path: &Path, change: Change) {
        let Some(key) = self.key(path) else {
            return;
        };
        self.appended.borrow_mut().remove(&key);
        self.pending.borrow_mut().insert(key, change);
        self.queue();
    }

    /// Note that `path` grew. One already pending goes with that write;
    /// otherwise it waits for the timer.
    fn mark_appended(&self, path: &Path) {
        let Some(key) = self.key(path) else {
            return;
        };
        if let Some(change) = self.pending.borrow_mut().get_mut(&key) {
            *change = Change::Wrote;
            return;
        }
        self.appended.borrow_mut().insert(key);
        if self.db.is_none() || self.timed.replace(true) {
            return;
        }
        let me = self.me.clone();
        let task = Closure::once_into_js(move || {
            if let Some(fs) = me.upgrade() {
                fs.timed.set(false);
                fs.issue();
            }
        });
        let set = web_sys::window().map(|window| {
            window.set_timeout_with_callback_and_timeout_and_arguments_0(
                task.unchecked_ref(),
                APPEND_EVERY_MS,
            )
        });
        if !matches!(set, Some(Ok(_))) {
            self.timed.set(false);
        }
    }

    /// Note the marker that keeps an empty directory.
    fn mark_dir(&self, path: &Path, change: Change) {
        let Some(key) = self.key(path) else {
            return;
        };
        self.pending
            .borrow_mut()
            .insert(format!("{key}{DIR_MARK}"), change);
        self.queue();
    }

    /// Note `path` and, when it is a directory, everything under it.
    fn mark_tree(&self, path: &Path, change: Change) {
        if !self.inner.is_dir(path) {
            self.mark(path, change);
            return;
        }
        self.mark_dir(path, change);
        for child in walk(&self.inner, path) {
            self.mark(&child, change);
        }
    }

    /// See that what is pending is issued before this task ends. A microtask
    /// runs after the current callback and before the browser does anything
    /// else, so one tick's writes become one transaction and none of them
    /// wait on a timer.
    fn queue(&self) {
        if self.db.is_none() || self.queued.replace(true) {
            return;
        }
        let me = self.me.clone();
        let task = Closure::once_into_js(move || {
            if let Some(fs) = me.upgrade() {
                fs.issue();
            }
        });
        match web_sys::window() {
            Some(window) => window.queue_microtask(task.unchecked_ref()),
            None => self.queued.set(false),
        }
    }

    /// Open one transaction over everything pending and issue every request,
    /// synchronously. Commit is the browser's from here; the callbacks only
    /// keep the count honest and put a failed batch back.
    fn issue(&self) -> Option<IdbTransaction> {
        self.queued.set(false);
        let db = self.db.as_ref()?;
        let grown = std::mem::take(&mut *self.appended.borrow_mut());
        let mut batch = std::mem::take(&mut *self.pending.borrow_mut());
        for key in grown {
            batch.entry(key).or_insert(Change::Wrote);
        }
        let name = self.pending_name.borrow_mut().take();
        if batch.is_empty() && name.is_none() {
            return None;
        }
        let strict = self.strict.replace(false);
        let transaction = match transaction(db, strict) {
            Ok(transaction) => transaction,
            Err(why) => {
                tracing::warn!("indexedDB refused a transaction: {why:?}");
                self.put_back(batch, name);
                return None;
            }
        };
        if let Err(why) = self.request_all(&transaction, &batch, name.as_deref()) {
            tracing::warn!("indexedDB refused a write: {why:?}");
            self.put_back(batch, name);
            return None;
        }
        let count = edits(&batch);
        self.in_flight.set(self.in_flight.get() + count);
        let kept = self.paths_of(&batch);
        let me = self.me.clone();
        let on_done = Closure::once_into_js(move |_: web_sys::Event| {
            if let Some(fs) = me.upgrade() {
                fs.in_flight.set(fs.in_flight.get().saturating_sub(count));
            }
            announce_kept(&kept);
        });
        let me = self.me.clone();
        let on_err = Closure::once_into_js(move |_: web_sys::Event| {
            let Some(fs) = me.upgrade() else {
                return;
            };
            fs.in_flight.set(fs.in_flight.get().saturating_sub(count));
            tracing::warn!("keeping files in the browser failed; trying again");
            fs.put_back(batch, name);
        });
        // A transaction that fails aborts, whatever failed in it, so `abort`
        // alone puts the batch back: a failed request raises `error` first,
        // and a callback on both ran twice.
        transaction.set_oncomplete(Some(on_done.unchecked_ref()));
        transaction.set_onabort(Some(on_err.unchecked_ref()));
        Some(transaction)
    }

    /// The root-relative paths of a batch's files, the directory markers left
    /// out: what `balaur-project-kept` tells the page changed.
    fn paths_of(&self, batch: &BTreeMap<String, Change>) -> Vec<String> {
        batch
            .iter()
            .filter(|(_, change)| **change != Change::Arrived)
            .filter_map(|(key, _)| key.strip_prefix(&self.prefix))
            .filter(|rel| !rel.is_empty() && !rel.ends_with(DIR_MARK))
            .map(str::to_string)
            .collect()
    }

    /// One file under the root as it stands, root-relative; `None` for one
    /// that is not there, or not read yet, which no write has touched.
    pub(crate) fn file(&self, rel: &str) -> Option<Vec<u8>> {
        let path = self.root.join(rel.trim_start_matches('/'));
        if self.inner.is_dir(&path) {
            return None;
        }
        self.read(&path).ok()
    }

    /// Every put and delete of one batch, and the record that dates it.
    fn request_all(
        &self,
        transaction: &IdbTransaction,
        batch: &BTreeMap<String, Change>,
        name: Option<&str>,
    ) -> Result<(), JsValue> {
        let files = transaction.object_store(FILES)?;
        for (key, change) in batch {
            match change {
                Change::Removed => {
                    files.delete(&JsValue::from_str(key))?;
                }
                Change::Wrote | Change::Arrived => {
                    files.put_with_key(&self.record_for(key)?, &JsValue::from_str(key))?;
                }
            }
        }
        touch(&transaction.object_store(META)?, self.id(), name)
    }

    /// Return a batch the browser refused to what is pending, without
    /// overwriting anything written since, and try again.
    fn put_back(&self, batch: BTreeMap<String, Change>, name: Option<String>) {
        {
            let mut pending = self.pending.borrow_mut();
            for (key, change) in batch {
                pending.entry(key).or_insert(change);
            }
        }
        if let Some(name) = name {
            self.pending_name.borrow_mut().get_or_insert(name);
        }
        self.queue();
    }

    /// What a key's record holds: the file's bytes and stamp, or nothing for
    /// the marker that stands in for an empty directory.
    fn record_for(&self, key: &str) -> Result<JsValue, JsValue> {
        let rel = key.strip_prefix(&self.prefix).unwrap_or_default();
        if rel.is_empty() || rel.ends_with(DIR_MARK) {
            return Ok(js_sys::Uint8Array::new_with_length(0).into());
        }
        let path = self.root.join(rel);
        let bytes = self.inner.read(&path).unwrap_or_default();
        let mtime = self.inner.mtime(&path).unwrap_or(0.0);
        record(&bytes, mtime)
    }

    /// The id this store keeps, which its prefix was built from.
    fn id(&self) -> &str {
        self.prefix.trim_end_matches('\0')
    }
}

/// Every write goes to memory first and is issued to the mirror before the
/// task ends; a read never waits on the mirror, which is what lets a
/// synchronous script API keep files.
impl FileBackend for ProjectFs {
    fn read(&self, path: &Path) -> Result<Vec<u8>> {
        if self.absent.borrow().contains_key(&lexical(path)) {
            self.fetch(path);
            return Err(NotYet(path.to_path_buf()).into());
        }
        self.inner.read(path)
    }

    /// The store mirrors each write as one commit, whole as it is made; a
    /// synced one is issued at once and durably.
    fn write(&self, path: &Path, bytes: &[u8]) -> Result<()> {
        self.write_in_place(path, bytes)?; // whole: one commit
        self.sync(path);
        Ok(())
    }

    fn write_cached(&self, path: &Path, bytes: &[u8]) -> Result<()> {
        self.write_in_place(path, bytes) // whole: one commit
    }

    /// One durable commit for them all.
    fn write_each(&self, files: Vec<(PathBuf, Vec<u8>)>) -> Result<()> {
        // What was written commits durably though a later write fails.
        let written = files
            .iter()
            .try_for_each(|(path, bytes)| self.write_cached(path, bytes));
        if let Some((last, _)) = files.last() {
            self.sync(last);
        }
        written
    }

    fn write_in_place(&self, path: &Path, bytes: &[u8]) -> Result<()> {
        self.inner.write_in_place(path, bytes)?; // whole: the store's own
        self.absent.borrow_mut().remove(&lexical(path));
        self.mark(path, Change::Wrote);
        Ok(())
    }

    /// One whose bytes are not here grows once they are: appended to the
    /// empty stand-in, the rest of the file would be lost.
    fn append(&self, path: &Path, bytes: &[u8]) -> Result<()> {
        if self.absent.borrow().contains_key(&lexical(path)) {
            self.fetch(path);
            return Err(NotYet(path.to_path_buf()).into());
        }
        self.inner.append(path, bytes)?;
        self.mark_appended(path);
        Ok(())
    }

    fn exists(&self, path: &Path) -> bool {
        self.inner.exists(path)
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.inner.is_dir(path)
    }

    fn remove(&self, path: &Path) -> Result<bool> {
        self.mark_tree(path, Change::Removed);
        let gone = self.absent_under(path);
        let mut absent = self.absent.borrow_mut();
        for path in &gone {
            absent.remove(path);
        }
        drop(absent);
        self.inner.remove(path)
    }

    fn mkdir(&self, path: &Path) -> Result<()> {
        self.inner.mkdir(path)?;
        self.mark_dir(path, Change::Wrote);
        Ok(())
    }

    /// A file whose bytes are not here moves once they are: the store would
    /// write its empty stand-in under the new name.
    fn rename(&self, from: &Path, to: &Path) -> Result<()> {
        let absent = self.absent_under(from);
        if !absent.is_empty() {
            for path in &absent {
                self.fetch(path);
            }
            return Err(NotYet(from.to_path_buf()).into());
        }
        self.mark_tree(from, Change::Removed);
        self.inner.rename(from, to)?;
        if self.inner.is_dir(to) {
            self.mark_dir(to, Change::Wrote);
            for child in walk(&self.inner, to) {
                self.mark(&child, Change::Wrote);
            }
        } else {
            self.mark(to, Change::Wrote);
        }
        Ok(())
    }

    fn mtime(&self, path: &Path) -> Option<f64> {
        self.inner.mtime(path)
    }

    fn size(&self, path: &Path) -> Option<u64> {
        if let Some(size) = self.absent.borrow().get(&lexical(path)) {
            return Some(*size);
        }
        self.inner.size(path)
    }

    fn list(&self, path: &Path) -> Vec<(String, bool)> {
        self.inner.list(path)
    }

    fn canonicalize(&self, path: &Path) -> PathBuf {
        self.inner.canonicalize(path)
    }

    /// The browser's `fsync`: what is pending, appends included, is issued
    /// now and asks for a durable commit. Now, because a panicking module is
    /// stopped before any microtask could run.
    fn sync(&self, _path: &Path) {
        self.strict.set(true);
        self.issue();
    }
}

/// How many of a batch's changes are edits: what arrived is the page's.
fn edits(batch: &BTreeMap<String, Change>) -> usize {
    batch
        .values()
        .filter(|change| **change != Change::Arrived)
        .count()
}

/// Every file under `dir`, as absolute paths.
fn walk(fs: &MemoryFs, dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(next) = stack.pop() {
        for (name, is_dir) in fs.list(&next) {
            let child = next.join(name);
            if is_dir {
                stack.push(child);
            } else {
                out.push(child);
            }
        }
    }
    out
}

/// A store's key prefix. The separator cannot occur in a path, so one
/// store's range never runs into the next one's.
fn prefix_of(id: &str) -> String {
    format!("{id}\0")
}

/// The root as the forward-slashed prefix a memory filesystem stores its keys
/// under, trailing separator included.
fn mounted_at(root: &Path) -> String {
    let text = lexical(root).to_string_lossy().replace('\\', "/");
    format!("{}/", text.trim_end_matches('/'))
}

/// `path` relative to `root`, forward-slashed, or `None` for one outside it.
fn relative(root: &Path, path: &Path) -> Option<String> {
    Some(
        lexical(path)
            .strip_prefix(lexical(root))
            .ok()?
            .to_string_lossy()
            .replace('\\', "/"),
    )
}

/// One file's record: its bytes and when they were written.
fn record(bytes: &[u8], mtime: f64) -> Result<JsValue, JsValue> {
    record_of(&js_sys::Uint8Array::from(bytes), mtime)
}

/// The same, of bytes the browser already holds.
fn record_of(bytes: &js_sys::Uint8Array, mtime: f64) -> Result<JsValue, JsValue> {
    let out = js_sys::Object::new();
    js_sys::Reflect::set(&out, &words::web_store::BYTES.into(), bytes)?;
    js_sys::Reflect::set(&out, &words::web_store::STAMP.into(), &mtime.into())?;
    Ok(out.into())
}

/// A record's bytes, still the browser's, and its stamp.
fn record_parts(value: &JsValue) -> (js_sys::Uint8Array, f64) {
    let bytes = js_sys::Reflect::get(value, &words::web_store::BYTES.into()).map_or_else(
        |_| js_sys::Uint8Array::new_with_length(0),
        |b| js_sys::Uint8Array::new(&b),
    );
    let mtime = js_sys::Reflect::get(value, &words::web_store::STAMP.into())
        .ok()
        .and_then(|m| m.as_f64())
        .unwrap_or_else(|| js_sys::Date::now() / 1000.0);
    (bytes, mtime)
}

/// A read-write transaction over both stores, durable when asked.
///
/// The durable form is called as a page would call it: web-sys keeps
/// `durability` behind its unstable cfg, and a browser without the option
/// ignores the third argument, which leaves the ordinary transaction.
fn transaction(db: &IdbDatabase, strict: bool) -> Result<IdbTransaction, JsValue> {
    let names = js_sys::Array::of2(&FILES.into(), &META.into());
    if !strict {
        return db.transaction_with_str_sequence_and_mode(&names, IdbTransactionMode::Readwrite);
    }
    let options = js_sys::Object::new();
    js_sys::Reflect::set(&options, &"durability".into(), &"strict".into())?;
    let method =
        js_sys::Reflect::get(db.as_ref(), &"transaction".into())?.dyn_into::<js_sys::Function>()?;
    method
        .call3(db.as_ref(), &names, &"readwrite".into(), &options)?
        .dyn_into::<IdbTransaction>()
        .map_err(|_| JsValue::from_str("transaction() answered with no transaction"))
}

/// Open the database, creating its stores the first time.
async fn open_db() -> Result<IdbDatabase, JsValue> {
    let factory = web_sys::window()
        .and_then(|w| w.indexed_db().ok().flatten())
        .ok_or_else(|| JsValue::from_str("this browser has no IndexedDB"))?;
    let request = factory.open_with_u32(DB_NAME, DB_VERSION)?;
    let upgrade = Closure::once_into_js(move |event: web_sys::Event| {
        let Some(db) = event
            .target()
            .and_then(|t| t.dyn_into::<web_sys::IdbOpenDbRequest>().ok())
            .and_then(|r| r.result().ok())
            .and_then(|r| r.dyn_into::<IdbDatabase>().ok())
        else {
            return;
        };
        let existing = db.object_store_names();
        for store in [FILES, META] {
            if !existing.contains(store) {
                let _ = db.create_object_store(store);
            }
        }
    });
    request.set_onupgradeneeded(Some(upgrade.unchecked_ref()));
    finished(request.as_ref())
        .await?
        .dyn_into::<IdbDatabase>()
        .map_err(|_| JsValue::from_str("indexedDB opened something that is not a database"))
}

/// Every file stored under `prefix`, one record at a time, so the bytes of a
/// file read later are let go as soon as its size is known.
async fn read_tree(db: &IdbDatabase, prefix: &str) -> Result<Vec<Stored>, JsValue> {
    let request = read_only(db, FILES)?.open_cursor_with_range(range_of(prefix)?.as_ref())?;
    let out = Rc::new(RefCell::new(Vec::new()));
    let promise = js_sys::Promise::new(&mut |resolve, reject| {
        let collected = Rc::clone(&out);
        let at = request.clone();
        let prefix = prefix.to_string();
        // Called once per record and once more at the end, so it lives as
        // long as the walk: forgotten, one closure per open.
        let on_ok = Closure::<dyn FnMut(web_sys::Event)>::new(move |_: web_sys::Event| {
            let cursor = at
                .result()
                .ok()
                .and_then(|c| c.dyn_into::<web_sys::IdbCursorWithValue>().ok());
            let Some(cursor) = cursor else {
                let _ = resolve.call0(&JsValue::NULL);
                return;
            };
            let rel = cursor
                .key()
                .ok()
                .and_then(|key| key.as_string())
                .and_then(|key| key.strip_prefix(&prefix).map(str::to_string));
            if let Some(rel) = rel {
                collected
                    .borrow_mut()
                    .push(stored(rel, &cursor.value().unwrap_or(JsValue::UNDEFINED)));
            }
            let _ = cursor.continue_();
        });
        request.set_onsuccess(Some(on_ok.as_ref().unchecked_ref()));
        on_ok.forget();
        let failed = request.clone();
        let on_err = Closure::once_into_js(move |_: web_sys::Event| {
            let _ = reject.call1(&JsValue::NULL, &fault(failed.error().ok().flatten()));
        });
        request.set_onerror(Some(on_err.unchecked_ref()));
    });
    JsFuture::from(promise).await?;
    Ok(std::mem::take(&mut *out.borrow_mut()))
}

/// One record as an open keeps it: whole for a file opening reads, else its
/// size and stamp alone.
fn stored(rel: String, value: &JsValue) -> Stored {
    if rel.ends_with(DIR_MARK) {
        return Stored::Dir(rel.trim_end_matches(DIR_MARK).to_string());
    }
    let (bytes, mtime) = record_parts(value);
    if whole(&rel) {
        Stored::Whole(rel, bytes.to_vec(), mtime)
    } else {
        Stored::Later(rel, u64::from(bytes.length()), mtime)
    }
}

/// One file's bytes and stamp by its key, or `None` for a key not stored.
async fn read_one(db: &IdbDatabase, key: &str) -> Result<Option<(Vec<u8>, f64)>, JsValue> {
    let value = finished(&read_only(db, FILES)?.get(&JsValue::from_str(key))?).await?;
    if value.is_undefined() {
        return Ok(None);
    }
    let (bytes, mtime) = record_parts(&value);
    Ok(Some((bytes.to_vec(), mtime)))
}

/// Write `entries` under `id`, replacing what it held, for a store that is
/// not open: what a folder someone chose becomes before the editor boots on
/// it.
///
/// The bytes are the page's own arrays, put as they are: a big project never
/// passes through the module's memory, which never shrinks once grown.
pub(crate) async fn import(
    id: &str,
    name: &str,
    entries: impl IntoIterator<Item = (String, js_sys::Uint8Array)>,
) -> Result<(), JsValue> {
    let db = open_db().await?;
    remove_files(&db, id).await?;
    let prefix = prefix_of(id);
    let now = js_sys::Date::now() / 1000.0;
    let transaction = transaction(&db, false)?;
    let files = transaction.object_store(FILES)?;
    for (rel, bytes) in entries {
        let key = format!("{prefix}{}", rel.trim_start_matches('/'));
        files.put_with_key(&record_of(&bytes, now)?, &JsValue::from_str(&key))?;
    }
    touch(&transaction.object_store(META)?, id, Some(name))?;
    settled(&transaction).await
}

/// Tell the page that files are kept: a `balaur-project-kept` event on the
/// window whose `detail` is the root-relative paths written or removed. A
/// page that syncs the project elsewhere (a server, a repository) listens for
/// this rather than asking on a timer; the engine knows nothing of where.
fn announce_kept(paths: &[String]) {
    if paths.is_empty() {
        return;
    }
    let Some(window) = web_sys::window() else {
        return;
    };
    let detail = js_sys::Array::new();
    for path in paths {
        detail.push(&JsValue::from_str(path));
    }
    let init = web_sys::CustomEventInit::new();
    init.set_detail(&detail);
    if let Ok(event) = web_sys::CustomEvent::new_with_event_init_dict("balaur-project-kept", &init)
    {
        let _ = window.dispatch_event(&event);
    }
}

/// Every store on this origin, newest first, as `{ id, name, modified }`.
pub(crate) async fn list() -> Result<js_sys::Array, JsValue> {
    let db = open_db().await?;
    let meta = read_only(&db, META)?;
    let wanted_keys = meta.get_all_keys()?;
    let wanted_values = meta.get_all()?;
    let keys = js_sys::Array::from(&finished(&wanted_keys).await?);
    let values = js_sys::Array::from(&finished(&wanted_values).await?);
    let mut rows = Vec::with_capacity(keys.length() as usize);
    for index in 0..keys.length() {
        let entry = js_sys::Object::new();
        js_sys::Reflect::set(&entry, &keys::ID.into(), &keys.get(index))?;
        let source = values.get(index);
        for field in [keys::NAME, words::web_store::MODIFIED] {
            let value = js_sys::Reflect::get(&source, &field.into()).unwrap_or(JsValue::UNDEFINED);
            js_sys::Reflect::set(&entry, &field.into(), &value)?;
        }
        rows.push((number(&entry, words::web_store::MODIFIED), entry));
    }
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    let out = js_sys::Array::new();
    for (_, entry) in rows {
        out.push(&entry);
    }
    Ok(out)
}

/// Forget a store: its files and the record that named it.
pub(crate) async fn delete(id: &str) -> Result<(), JsValue> {
    let db = open_db().await?;
    remove_files(&db, id).await?;
    let transaction = db.transaction_with_str_and_mode(META, IdbTransactionMode::Readwrite)?;
    transaction
        .object_store(META)?
        .delete(&JsValue::from_str(id))?;
    settled(&transaction).await
}

/// Drop every file record of one store, leaving its metadata alone.
async fn remove_files(db: &IdbDatabase, id: &str) -> Result<(), JsValue> {
    let transaction = db.transaction_with_str_and_mode(FILES, IdbTransactionMode::Readwrite)?;
    transaction
        .object_store(FILES)?
        .delete(range_of(&prefix_of(id))?.as_ref())?;
    settled(&transaction).await
}

/// Date a store's record, and name it when a name is given, without losing
/// whatever else it says.
fn touch(meta: &IdbObjectStore, id: &str, name: Option<&str>) -> Result<(), JsValue> {
    let key = JsValue::from_str(id);
    let request = meta.get(&key)?;
    let store = meta.clone();
    let read = request.clone();
    let name = name.map(str::to_string);
    let done = Closure::once_into_js(move |_: web_sys::Event| {
        let existing = read.result().unwrap_or(JsValue::UNDEFINED);
        let record = if existing.is_object() {
            js_sys::Object::from(existing)
        } else {
            js_sys::Object::new()
        };
        if let Some(name) = name {
            let _ = js_sys::Reflect::set(&record, &keys::NAME.into(), &name.into());
        }
        let _ = js_sys::Reflect::set(
            &record,
            &words::web_store::MODIFIED.into(),
            &js_sys::Date::now().into(),
        );
        let _ = store.put_with_key(&record, &key);
    });
    request.set_onsuccess(Some(done.unchecked_ref()));
    Ok(())
}

/// A field of a JS record as a number, or zero when it is not one.
fn number(value: &JsValue, field: &str) -> f64 {
    js_sys::Reflect::get(value, &field.into())
        .ok()
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0)
}

/// Every key starting with `prefix`. The high sentinel sorts after every
/// character a path may hold, so the range is exactly one store.
fn range_of(prefix: &str) -> Result<web_sys::IdbKeyRange, JsValue> {
    web_sys::IdbKeyRange::bound(
        &JsValue::from_str(prefix),
        &JsValue::from_str(&format!("{prefix}\u{ffff}")),
    )
}

/// One store, for reading.
fn read_only(db: &IdbDatabase, name: &str) -> Result<IdbObjectStore, JsValue> {
    db.transaction_with_str(name)?.object_store(name)
}

/// Await one request, resolving to whatever it read or wrote.
async fn finished(request: &IdbRequest) -> Result<JsValue, JsValue> {
    let promise = js_sys::Promise::new(&mut |resolve, reject| {
        let ok = request.clone();
        let on_ok = Closure::once_into_js(move |_: web_sys::Event| {
            let _ = resolve.call1(&JsValue::NULL, &ok.result().unwrap_or(JsValue::UNDEFINED));
        });
        let failed = request.clone();
        let on_err = Closure::once_into_js(move |_: web_sys::Event| {
            let _ = reject.call1(&JsValue::NULL, &fault(failed.error().ok().flatten()));
        });
        request.set_onsuccess(Some(on_ok.unchecked_ref()));
        request.set_onerror(Some(on_err.unchecked_ref()));
    });
    JsFuture::from(promise).await
}

/// Await a whole transaction, which is what makes a batch one write.
///
/// Through listeners, never `oncomplete`/`onabort`: [`ProjectFs::issue`]
/// holds those for its count and the `balaur-project-kept` event, and a
/// flush that took them over left the event unsent and the count stuck, so
/// a page never heard what `save_project` kept and always read it unsaved.
/// A failed transaction aborts, so `abort` is the failure, one no request
/// raised included (a full disk at commit).
async fn settled(transaction: &IdbTransaction) -> Result<(), JsValue> {
    let promise = js_sys::Promise::new(&mut |resolve, reject| {
        let on_done = Closure::once_into_js(move |_: web_sys::Event| {
            let _ = resolve.call0(&JsValue::NULL);
        });
        let failed = transaction.clone();
        let on_err = Closure::once_into_js(move |_: web_sys::Event| {
            let _ = reject.call1(&JsValue::NULL, &fault(failed.error()));
        });
        let _ = transaction.add_event_listener_with_callback("complete", on_done.unchecked_ref());
        let _ = transaction.add_event_listener_with_callback("abort", on_err.unchecked_ref());
    });
    JsFuture::from(promise).await.map(|_| ())
}

/// A DOM exception as something with a message, whatever the browser gave.
fn fault(error: Option<web_sys::DomException>) -> JsValue {
    error.map_or_else(
        || JsValue::from_str("indexedDB refused the request"),
        Into::into,
    )
}
