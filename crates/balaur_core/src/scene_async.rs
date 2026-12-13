//! `scene.instantiate_text_async`, `scene.instantiate_file_async` and
//! `scene.repeat_async`: a scene built without freezing the frame that asked.
//!
//! The instantiates read and parse the document on the compute pool and
//! builds it on the first tick the parse is done by. `repeat_async` builds the
//! instances its host lacks, hidden, a slice a tick, then answers what
//! `repeat` answers. A recording keeps which parses landed and how many
//! instances each tick built, so a replay builds the same nodes on the same
//! ticks; a rollback session, which keeps no recording, does all of it on the
//! next tick on every peer.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};

use anyhow::{Result, anyhow, bail};
use balaur_script::Value;
use hecs::Entity;
use serde::{Deserialize, Serialize};

use crate::engine::Engine;
use crate::engine_api::{optional_node, text};
use crate::project::SceneRead;

/// The replay source each tick's landings and slices are kept under.
pub(crate) const SOURCE: &str = "scene_async";

/// The share of a tick a slice of `repeat_async` builds for: the rest of the
/// frame still has to run and draw.
const SLICE_SHARE: f64 = 0.5;

/// A document read and parsed: its table, its text, and the root its paths
/// name, `None` for the project's own.
type Parsed = Result<(toml::Value, String, Option<PathBuf>), String>;

enum Work {
    Parse {
        answer: Receiver<Parsed>,
        base: Entity,
        attach: bool,
    },
    Repeat {
        host: Entity,
        items: Value,
    },
}

struct Job {
    token: u64,
    work: Work,
}

/// What one tick did, as a recording keeps it.
#[derive(Default, Clone, Serialize, Deserialize)]
struct Ticked {
    /// The parses that landed.
    landed: Vec<u64>,
    /// How many instances each repeat built.
    built: Vec<(u64, usize)>,
}

#[derive(Default)]
pub(crate) struct SceneAsync {
    jobs: Vec<Job>,
    ticked: Ticked,
    replayed: Ticked,
}

fn start(eng: &Engine, work: Work) -> Value {
    let token = eng.next_token();
    eng.resource::<SceneAsync>()
        .borrow_mut()
        .jobs
        .push(Job { token, work });
    crate::handler::id_value(token)
}

/// `scene.instantiate_text_async(text, parent, opts)`: as `instantiate_text`,
/// its token answering nil once built, or an error map.
pub(crate) fn instantiate_text_async(eng: &Engine, args: &[Value]) -> Result<Value> {
    let source = text(args, 0)?.to_owned();
    let base = optional_node(args, 1)?.unwrap_or_else(|| eng.root());
    let (attach, foreign) = crate::engine_api::instantiate_options(args)?;
    let answer = crate::task::compute(move || parse(source, foreign));
    Ok(start(
        eng,
        Work::Parse {
            answer,
            base,
            attach,
        },
    ))
}

/// `scene.instantiate_file_async(path, parent, opts)`: as `instantiate_file`,
/// the file read on the worker too where the files are the disk.
pub(crate) fn instantiate_file_async(eng: &Engine, args: &[Value]) -> Result<Value> {
    let base = optional_node(args, 1)?.unwrap_or_else(|| eng.root());
    let (attach, foreign) = crate::engine_api::instantiate_options(args)?;
    if foreign.is_some() {
        bail!("a scene file's paths are named from where it lies, so it takes no `root`");
    }
    let answer = match crate::project::scene_reads(eng, text(args, 0)?)? {
        SceneRead::Held(source, root) => crate::task::compute(move || parse(source, root)),
        SceneRead::Tries(tries) if crate::files::backend(eng).is_disk() => {
            crate::task::compute(move || {
                let (source, root) = tries
                    .read(&crate::files::DiskFs)
                    .map_err(|why| format!("{why:#}"))?;
                parse(source, root)
            })
        }
        SceneRead::Tries(tries) => {
            let read = tries.read(&*crate::files::backend(eng));
            crate::task::compute(move || {
                let (source, root) = read.map_err(|why| format!("{why:#}"))?;
                parse(source, root)
            })
        }
    };
    Ok(start(
        eng,
        Work::Parse {
            answer,
            base,
            attach,
        },
    ))
}

fn parse(source: String, foreign: Option<PathBuf>) -> Parsed {
    let value =
        toml::from_str::<toml::Value>(&source).map_err(|why| format!("parsing scene: {why}"))?;
    Ok((value, source, foreign))
}

/// `scene.repeat_async(host, items)`: as `repeat`, its token answering the
/// nodes once every instance is built, or an error map.
pub(crate) fn repeat_async(eng: &Engine, args: &[Value]) -> Result<Value> {
    let host = optional_node(args, 0)?
        .ok_or_else(|| anyhow!("repeat needs the node the items go under"))?;
    let items = args.get(1).cloned().unwrap_or(Value::Nil);
    // A list `repeat` would refuse is refused in the call, as `repeat` does.
    crate::scene_repeat::build_ahead(eng, host, &items, &mut |_| false)?;
    Ok(start(eng, Work::Repeat { host, items }))
}

/// Advance every job: build what landed, and a slice of each repeat.
pub(crate) fn scene_async_system(eng: &Engine, _: f32) {
    let Some(state) = eng.try_resource::<SceneAsync>() else {
        return;
    };
    let (jobs, replayed) = {
        let mut state = state.borrow_mut();
        state.ticked = Ticked::default();
        (
            std::mem::take(&mut state.jobs),
            std::mem::take(&mut state.replayed),
        )
    };
    if jobs.is_empty() {
        return;
    }
    let playing = crate::replay::is_playing(eng);
    let lockstep = crate::rollback::clock(eng).settled != u64::MAX;
    let mut ticked = Ticked::default();
    let mut waiting = Vec::new();
    for job in jobs {
        let token = job.token;
        let answer = match &job.work {
            Work::Parse {
                answer,
                base,
                attach,
            } => {
                let recorded = replayed.landed.contains(&token);
                let Some(parsed) = landing(answer, playing, recorded, lockstep) else {
                    waiting.push(job);
                    continue;
                };
                ticked.landed.push(token);
                built_parsed(eng, parsed, *base, *attach)
            }
            Work::Repeat { host, items } => {
                let recorded = replayed
                    .built
                    .iter()
                    .find(|(of, _)| *of == token)
                    .map_or(0, |(_, count)| *count);
                match repeat_slice(eng, *host, items, playing, lockstep, recorded) {
                    Ok((built, done)) => {
                        if built > 0 {
                            ticked.built.push((token, built));
                        }
                        if !done {
                            waiting.push(job);
                            continue;
                        }
                        let node = Value::Node(crate::node_id_of(*host).0);
                        crate::scene_repeat::scene_repeat(eng, &[node, items.clone()])
                            .unwrap_or_else(|why| crate::handler::failed(format!("{why:#}")))
                    }
                    Err(why) => crate::handler::failed(format!("{why:#}")),
                }
            }
        };
        crate::timers::wake_next_step(eng, token, answer);
    }
    let mut state = state.borrow_mut();
    // A job started during this pass sits behind the ones still waiting.
    waiting.append(&mut state.jobs);
    state.jobs = waiting;
    state.ticked = ticked;
}

/// A parse's result if it lands this tick: in a replay on the tick the
/// recording did, in a rollback session on the first tick after the call.
fn landing(
    answer: &Receiver<Parsed>,
    playing: bool,
    recorded: bool,
    lockstep: bool,
) -> Option<Parsed> {
    const LOST: &str = "the parse was lost";
    if playing && !recorded {
        return None;
    }
    if playing || lockstep {
        return Some(answer.recv().unwrap_or_else(|_| Err(LOST.into())));
    }
    match answer.try_recv() {
        Ok(parsed) => Some(parsed),
        Err(TryRecvError::Empty) => None,
        Err(TryRecvError::Disconnected) => Some(Err(LOST.into())),
    }
}

fn built_parsed(eng: &Engine, parsed: Parsed, base: Entity, attach: bool) -> Value {
    if !eng.world().contains(base) {
        return crate::handler::failed("the parent was freed before the scene was built");
    }
    let before = crate::scene::child_count(&eng.world(), base);
    let built = parsed
        .map_err(|why| anyhow!(why))
        .and_then(|(value, source, foreign)| {
            crate::project::instantiate_parsed(
                eng,
                value,
                &source,
                base,
                attach,
                foreign.as_deref(),
            )
        });
    crate::scene::announce_added_since(eng, base, before);
    built.map_or_else(
        |why| crate::handler::failed(format!("{why:#}")),
        |()| Value::Nil,
    )
}

/// One tick's slice of a repeat: as many builds as the recording says in a
/// replay, all of them in a rollback session, else as many as fit in
/// [`SLICE_SHARE`] of a tick, at least one.
fn repeat_slice(
    eng: &Engine,
    host: Entity,
    items: &Value,
    playing: bool,
    lockstep: bool,
    recorded: usize,
) -> Result<(usize, bool)> {
    if !eng.world().contains(host) {
        return Err(anyhow!("the host was freed before its items were built"));
    }
    if playing {
        return crate::scene_repeat::build_ahead(eng, host, items, &mut |built| built < recorded);
    }
    if lockstep {
        return crate::scene_repeat::build_ahead(eng, host, items, &mut |_| true);
    }
    let budget = std::time::Duration::from_secs_f64(SLICE_SHARE / f64::from(crate::tick_hz()));
    #[allow(
        clippy::disallowed_methods,
        reason = "the slice is recorded, so a replay builds what this run did"
    )]
    let began = crate::time::Instant::now();
    crate::scene_repeat::build_ahead(eng, host, items, &mut |built| {
        built == 0 || began.elapsed() < budget
    })
}

/// Whether a job is still to answer: what keeps a resting loop stepping.
pub(crate) fn pending(eng: &Engine) -> bool {
    eng.try_resource::<SceneAsync>()
        .is_some_and(|state| !state.borrow().jobs.is_empty())
}

/// What this tick built, for the recording.
pub(crate) fn capture(eng: &Engine) -> serde_json::Value {
    eng.try_resource::<SceneAsync>()
        .map(|state| serde_json::to_value(&state.borrow().ticked).unwrap_or_default())
        .unwrap_or_default()
}

/// A recorded tick's landings and slices, for the next pass to repeat.
pub(crate) fn restore(eng: &Engine, value: &serde_json::Value) {
    if let (Some(state), Ok(ticked)) =
        (eng.try_resource::<SceneAsync>(), Ticked::deserialize(value))
    {
        state.borrow_mut().replayed = ticked;
    }
}
