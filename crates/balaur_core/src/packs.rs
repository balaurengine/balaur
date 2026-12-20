//! Named export packs: the assets an export cut out of the default pack, each
//! pack opened at the start, behind the running game, or when it is asked for.
//!
//! The default pack lists them in [`PACKS`]. Who boots the game says where the
//! files are ([`OpenFn`]): beside the default pack on a device, over the
//! network on a page. A pack that comes in is recorded like any arrival, and a
//! replay adds it on the tick the recording did.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Context, Result, anyhow, ensure};
use balaur_script::Value;
use serde::{Deserialize, Serialize};

mod api;
pub(crate) use api::install_packs_api;

use crate::Pack;
use crate::engine::Engine;
use crate::pack::PackBytes;
use crate::replay::ExternalIo;
use crate::vocabulary::{keys, words};

/// Where the default pack lists the named ones.
pub const PACKS: &str = ".balaur/packs.toml";

/// The file of the pack `name`, beside the default pack `default` names: off
/// the `*.bpak` a page or a script lists games by.
#[must_use]
pub fn file_of(default: &str, name: &str) -> String {
    format!("{default}.{name}")
}

/// Whether `name` can end a file's name on every target.
#[must_use]
pub fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-'))
}

/// When a game gets a named pack.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Load {
    /// Before the first scene.
    #[default]
    Start,
    /// Asked for at the start, and waited for by what needs it.
    Background,
    /// When a script or a switch to a scene asks.
    Request,
}

/// One `[export.packs.<name>]`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PackConfig {
    /// Globs over the assets that go in it, whoever names them.
    pub files: Vec<String>,
    /// Globs over the scenes whose assets go in it, where nothing else names
    /// them.
    pub scenes: Vec<String>,
    pub load: Load,
    /// Whether it is sealed; `[export] seal` where it does not say.
    pub seal: Option<bool>,
}

/// One named pack, as the default pack lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedPack {
    pub name: String,
    /// Its file, beside the default pack.
    pub file: String,
    pub load: Load,
    /// Whether it is sealed with the project key.
    pub sealed: bool,
    /// [`Pack::digest`] of it, which the runtime checks as it opens it.
    pub digest: String,
    /// Globs and paths over what it holds, for the error a read of one gives
    /// before the pack is there.
    #[serde(default)]
    pub holds: Vec<String>,
    /// The scenes a switch to waits for it.
    #[serde(default)]
    pub scenes: BTreeSet<String>,
}

/// [`PACKS`], read and written.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedPacks {
    #[serde(default)]
    pub packs: Vec<NamedPack>,
}

impl NamedPacks {
    /// The packs `default` lists; none for a game that is one file.
    ///
    /// # Errors
    /// If the list does not read, or a file it names is not a plain name.
    pub fn of(default: &Pack) -> Result<Self> {
        let Some(bytes) = default.assets.get(PACKS) else {
            return Ok(Self::default());
        };
        let list: Self = toml::from_str(std::str::from_utf8(bytes)?)
            .with_context(|| format!("reading {PACKS}"))?;
        for pack in &list.packs {
            ensure!(
                !pack.file.contains(['/', '\\', ':']) && pack.file != "..",
                "the pack '{}' names the file '{}', which is not beside the default one",
                pack.name,
                pack.file
            );
        }
        Ok(list)
    }

    /// The bytes [`PACKS`] holds, which [`Self::of`] reads.
    ///
    /// # Errors
    /// If the list does not write as TOML.
    pub fn written(&self) -> Result<Vec<u8>> {
        Ok(toml::to_string(self)
            .with_context(|| format!("writing {PACKS}"))?
            .into_bytes())
    }
}

/// Opens a named pack's file and tells the [`Delivery`] what came of it, now
/// or later.
pub type OpenFn = Rc<dyn Fn(&str, Delivery)>;

/// The packs' files beside the default one, in `dir`, each mapped.
#[cfg(not(target_family = "wasm"))]
#[must_use]
pub fn beside(dir: std::path::PathBuf) -> OpenFn {
    Rc::new(move |file, delivery| {
        delivery.done(crate::standalone::map_pack(&dir.join(file)));
    })
}

/// What an opened file brought, held until the tick that takes it.
type Slots = Arc<Mutex<BTreeMap<String, Result<PackBytes, String>>>>;

/// Where an [`OpenFn`] reports. Dropped without a word, the pack stays asked
/// for.
#[derive(Clone)]
pub struct Delivery {
    name: String,
    /// `None` in a replay, where the recording says what arrived when.
    report: Option<Sender<PackEvent>>,
    slots: Slots,
}

impl Delivery {
    /// `received` of the file's `total` bytes are in.
    pub fn progress(&self, received: u64, total: Option<u64>) {
        self.tell(PackEvent::Progress {
            name: self.name.clone(),
            received,
            total,
        });
    }

    /// The whole file, or why there is none.
    pub fn done(self, bytes: Result<PackBytes>) {
        let bytes = bytes.map_err(|why| format!("{why:#}"));
        let event = match &bytes {
            Ok(_) => PackEvent::Arrived {
                name: self.name.clone(),
            },
            Err(error) => PackEvent::Failed {
                name: self.name.clone(),
                error: error.clone(),
            },
        };
        self.slots
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(self.name.clone(), bytes);
        self.tell(event);
    }

    fn tell(&self, event: PackEvent) {
        if let Some(report) = &self.report {
            // The run it would have told is over.
            let _ = report.send(event);
        }
        crate::wake::wake();
    }
}

/// What a recording keeps of a pack coming in. The bytes are the game's own,
/// so a replay reads them where it finds the game.
#[derive(Clone, Debug, Serialize, Deserialize)]
enum PackEvent {
    Progress {
        name: String,
        received: u64,
        total: Option<u64>,
    },
    Arrived {
        name: String,
    },
    Failed {
        name: String,
        error: String,
    },
}

/// How far a named pack is.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Stage {
    Absent,
    Asked,
    Here,
    /// This tick's failure, for the switches that waited; absent after it.
    Failed(String),
}

struct Entry {
    pack: NamedPack,
    stage: Stage,
    received: u64,
    total: Option<u64>,
    /// The calls waiting on it.
    tokens: Vec<u64>,
}

/// The run's named packs.
#[derive(Default)]
pub struct PacksState {
    entries: Vec<Entry>,
    open: Option<OpenFn>,
    io: ExternalIo<PackEvent>,
    slots: Slots,
    /// What a replay's recording has in and this run is still reading.
    owed: Vec<String>,
    /// In a run from the sources, the names `project.toml` declares: every
    /// file is there already.
    declared: Option<BTreeSet<String>>,
}

impl PacksState {
    fn at(&self, name: &str) -> Option<usize> {
        self.entries.iter().position(|e| e.pack.name == name)
    }

    /// The bytes `name`'s file brought, if they are in.
    fn take(&self, name: &str) -> Option<Result<PackBytes, String>> {
        self.slots
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(name)
    }
}

/// Take the list off the default pack and open what the start needs.
///
/// # Errors
/// If the list does not read, or a pack the start needs does not open.
pub(crate) fn install(eng: &Engine, list: Option<NamedPacks>, open: Option<OpenFn>) -> Result<()> {
    let Some(list) = list else {
        eng.insert_resource(PacksState::default());
        return Ok(());
    };
    let at_start: Vec<(String, Load)> = list
        .packs
        .iter()
        .filter(|pack| pack.load != Load::Request)
        // copy: the state takes the list.
        .map(|pack| (pack.name.clone(), pack.load))
        .collect();
    eng.insert_resource(PacksState {
        entries: list
            .packs
            .into_iter()
            .map(|pack| Entry {
                pack,
                stage: Stage::Absent,
                received: 0,
                total: None,
                tokens: Vec::new(),
            })
            .collect(),
        open,
        // Not a run from the sources, whatever the pack lists.
        declared: Some(BTreeSet::new()),
        ..PacksState::default()
    });
    note_absent(eng);
    for (name, load) in at_start {
        ask(eng, &name);
        let brought = eng.resource::<PacksState>().borrow().take(&name);
        match (brought, load) {
            (Some(bytes), _) => settle(eng, &name, bytes),
            (None, Load::Start) => {
                return Err(anyhow!("the pack '{name}' was not there at the start"));
            }
            (None, _) => {}
        }
        let Some(Stage::Failed(failed)) = stage(eng, &name) else {
            continue;
        };
        ensure!(
            load != Load::Start,
            "the pack '{name}', which the start needs: {failed}"
        );
    }
    // What was settled here is not the first tick's news too.
    take_events(eng, false);
    Ok(())
}

fn stage(eng: &Engine, name: &str) -> Option<Stage> {
    let state = eng.try_resource::<PacksState>()?;
    let state = state.borrow();
    // copy: the caller acts on it with the state let go.
    state.at(name).map(|at| state.entries[at].stage.clone())
}

/// Open `name`'s file, unless it is here or on its way.
fn ask(eng: &Engine, name: &str) {
    let resource = eng.resource::<PacksState>();
    let (open, file, delivery) = {
        let mut state = resource.borrow_mut();
        let Some(at) = state.at(name) else {
            return;
        };
        if matches!(state.entries[at].stage, Stage::Asked | Stage::Here) {
            return;
        }
        state.entries[at].stage = Stage::Asked;
        state.entries[at].received = 0;
        let mut report = None;
        // copy: the worker keeps its end of the channel.
        state.io.start(eng, |sender| report = Some(sender.clone()));
        let delivery = Delivery {
            name: name.to_string(),
            report,
            slots: state.slots.clone(),
        };
        (
            state.open.clone(),
            state.entries[at].pack.file.clone(),
            delivery,
        )
    };
    match open {
        Some(open) => open(&file, delivery),
        None => delivery.done(Err(anyhow!(
            "nothing says where '{file}' is: boot the game with `AppConfig::with_packs`"
        ))),
    }
}

/// Serve what `name`'s file brought, or say why not, and answer who waits.
fn settle(eng: &Engine, name: &str, brought: Result<PackBytes, String>) {
    let resource = eng.resource::<PacksState>();
    let digest = {
        let state = resource.borrow();
        match state.at(name) {
            // copy: the pack is decoded with the state let go.
            Some(at) if state.entries[at].stage == Stage::Asked => {
                state.entries[at].pack.digest.clone()
            }
            _ => return,
        }
    };
    let opened =
        brought.and_then(|bytes| opened(name, &digest, &bytes).map_err(|why| format!("{why:#}")));
    let (reached, answer, size) = match opened {
        Ok((files, size)) => {
            if let Some(served) = eng.try_resource::<crate::project::ProjectFiles>() {
                served.borrow_mut().arrive(files);
            }
            tracing::info!("the pack '{name}' is in");
            (Stage::Here, answered(name), Some(size))
        }
        Err(why) => {
            tracing::error!("the pack '{name}': {why}");
            (
                Stage::Failed(why.clone()),
                crate::handler::failed(why),
                None,
            )
        }
    };
    let tokens = {
        let mut state = resource.borrow_mut();
        let Some(at) = state.at(name) else {
            return;
        };
        let entry = &mut state.entries[at];
        entry.stage = reached;
        if let Some(size) = size {
            entry.received = size;
            entry.total = Some(size);
        }
        std::mem::take(&mut entry.tokens)
    };
    note_absent(eng);
    crate::handler::wake_all(
        eng,
        tokens
            .into_iter()
            // copy: every waiter gets the answer.
            .map(|token| (token, answer.clone()))
            .collect(),
    );
}

type Files = BTreeMap<String, crate::pack::PackedFile>;

/// Refuses a file of another export, which would serve assets this game's
/// scenes were not written for.
fn opened(name: &str, digest: &str, bytes: &PackBytes) -> Result<(Files, u64)> {
    let mut pack = Pack::decode_in_place(bytes)?;
    ensure!(
        pack.digest() == digest,
        "its file is not from the export '{name}' belongs to"
    );
    let size = (**bytes).as_ref().len() as u64;
    Ok((pack.take_files(), size))
}

/// Tell the files which packs are not there, for the error a read gives.
fn note_absent(eng: &Engine) {
    let Some(served) = eng.try_resource::<crate::project::ProjectFiles>() else {
        return;
    };
    let state = eng.resource::<PacksState>();
    let absent = state
        .borrow()
        .entries
        .iter()
        .filter(|entry| entry.stage != Stage::Here)
        // copy: the files keep them past this borrow.
        .map(|entry| (entry.pack.name.clone(), entry.pack.holds.clone()))
        .collect();
    served.borrow_mut().set_absent(absent);
}

/// Whether what a switch needs is there.
pub(crate) enum Need {
    Ready,
    Waiting,
    Failed(String),
}

/// Ask for every pack `scene` needs, and say how that stands.
pub(crate) fn need(eng: &Engine, scene: &str) -> Need {
    let mut waiting = false;
    for name in missing(eng, scene) {
        if let Some(Stage::Failed(why)) = stage(eng, &name) {
            return Need::Failed(format!("the pack '{name}': {why}"));
        }
        ask(eng, &name);
        waiting = true;
    }
    if waiting { Need::Waiting } else { Need::Ready }
}

/// The packs `scene` needs that are not in.
fn missing(eng: &Engine, scene: &str) -> Vec<String> {
    let Some(state) = eng.try_resource::<PacksState>() else {
        return Vec::new();
    };
    let state = state.borrow();
    state
        .entries
        .iter()
        .filter(|entry| entry.stage != Stage::Here && entry.pack.scenes.contains(scene))
        // copy: asking for one borrows the state again.
        .map(|entry| entry.pack.name.clone())
        .collect()
}

/// How a scene to warm stands: warmed now, once its packs are in, or never,
/// since warming asks for none.
pub(crate) enum Warmth {
    Now,
    Later,
    Never,
}

pub(crate) fn warmth(eng: &Engine, scene: &str) -> Warmth {
    let missing = missing(eng, scene);
    if missing.is_empty() {
        return Warmth::Now;
    }
    if missing
        .iter()
        .all(|name| stage(eng, name) == Some(Stage::Asked))
    {
        Warmth::Later
    } else {
        Warmth::Never
    }
}

/// At the start of a tick: the packs that came in join the game's files, and
/// what waited on them goes on.
pub(crate) fn arrive_system(eng: &Engine, _dt: f32) {
    let resource = eng.resource::<PacksState>();
    {
        let mut state = resource.borrow_mut();
        for entry in &mut state.entries {
            if matches!(entry.stage, Stage::Failed(_)) {
                entry.stage = Stage::Absent;
            }
        }
    }
    let owed = std::mem::take(&mut resource.borrow_mut().owed);
    for name in owed {
        arrived(eng, name);
    }
    take_events(eng, crate::replay::is_recording(eng));
}

/// `name`'s file is in: serve it, or in a replay ahead of this run's own
/// reading, once that is done.
fn arrived(eng: &Engine, name: String) {
    let resource = eng.resource::<PacksState>();
    let brought = resource.borrow().take(&name);
    match brought {
        Some(brought) => settle(eng, &name, brought),
        None if stage(eng, &name) == Some(Stage::Asked) => {
            resource.borrow_mut().owed.push(name);
        }
        None => {}
    }
}

/// Act on every report that is in.
fn take_events(eng: &Engine, recording: bool) {
    let resource = eng.resource::<PacksState>();
    let events = resource.borrow_mut().io.drain(recording);
    for event in events {
        match event {
            PackEvent::Progress {
                name,
                received,
                total,
            } => {
                let mut state = resource.borrow_mut();
                if let Some(at) = state.at(&name) {
                    state.entries[at].received = received;
                    state.entries[at].total = total;
                }
            }
            PackEvent::Arrived { name } => arrived(eng, name),
            PackEvent::Failed { name, error } => {
                resource.borrow().take(&name);
                settle(eng, &name, Err(error));
            }
        }
    }
}

/// What a recording keeps of this tick's packs, and how a replay gives it back.
pub(crate) fn add_replay_source(app: &mut crate::App) {
    app.add_replay_source(
        words::PACKS,
        |eng| eng.resource::<PacksState>().borrow().io.capture(),
        |eng, value| eng.resource::<PacksState>().borrow().io.restore(value),
    );
}

/// The `kind` `packs::load` answers with once a pack's files can be read.
pub const LOADED: &str = "loaded";

fn answered(name: &str) -> Value {
    Value::Map(vec![
        (words::KIND.into(), Value::text(LOADED)),
        (keys::NAME.into(), Value::text(name)),
    ])
}

/// Whether this run is from the sources, where every file is there; an error
/// for a name no pack has.
fn from_sources(eng: &Engine, name: &str) -> Result<bool> {
    let resource = eng.resource::<PacksState>();
    if resource.borrow().declared.is_none() {
        let declared = declared(eng);
        resource.borrow_mut().declared = Some(declared);
    }
    let state = resource.borrow();
    if state.at(name).is_some() {
        return Ok(false);
    }
    let declared = state.declared.iter().flatten();
    if declared.clone().any(|known| known == name) {
        return Ok(true);
    }
    let known: Vec<&str> = state
        .entries
        .iter()
        .map(|entry| entry.pack.name.as_str())
        .chain(declared.map(String::as_str))
        .collect();
    Err(anyhow!(
        "no pack '{name}': `[export.packs]` has {}",
        if known.is_empty() {
            "none".to_string()
        } else {
            known.join(", ")
        }
    ))
}

/// The names under `[export.packs]`, as this run resolves the manifest.
fn declared(eng: &Engine) -> BTreeSet<String> {
    let Some(source) = eng.try_resource::<crate::project::ManifestSource>() else {
        return BTreeSet::new();
    };
    let tags = eng.resource::<crate::tags::Tags>();
    crate::settings::resolve(&source.borrow().0, &tags.borrow())
        .ok()
        .and_then(|manifest| {
            let packs = manifest.get(keys::EXPORT)?.get(words::PACKS)?.as_table()?;
            // copy: the manifest's own text goes with it.
            Some(packs.keys().cloned().collect())
        })
        .unwrap_or_default()
}

/// Ask for a pack, under a token that answers once its files can be read.
///
/// # Errors
/// For a name no pack has.
pub fn load(eng: &Engine, name: &str) -> Result<u64> {
    let here = from_sources(eng, name)? || stage(eng, name) == Some(Stage::Here);
    let token = eng.next_token();
    if here {
        crate::timers::wake_next_step(eng, token, answered(name));
        return Ok(token);
    }
    {
        let resource = eng.resource::<PacksState>();
        let mut state = resource.borrow_mut();
        if let Some(at) = state.at(name) {
            state.entries[at].tokens.push(token);
        }
    }
    ask(eng, name);
    Ok(token)
}

/// Whether a pack's files can be read.
///
/// # Errors
/// For a name no pack has.
pub fn loaded(eng: &Engine, name: &str) -> Result<bool> {
    Ok(from_sources(eng, name)? || stage(eng, name) == Some(Stage::Here))
}

/// How many of a pack's bytes are in, and how many there are once that is
/// known. A run from the sources has no pack to weigh: none of none.
///
/// # Errors
/// For a name no pack has.
pub fn progress(eng: &Engine, name: &str) -> Result<(u64, Option<u64>)> {
    if from_sources(eng, name)? {
        return Ok((0, Some(0)));
    }
    let state = eng.resource::<PacksState>();
    let state = state.borrow();
    Ok(state.at(name).map_or((0, None), |at| {
        (state.entries[at].received, state.entries[at].total)
    }))
}
