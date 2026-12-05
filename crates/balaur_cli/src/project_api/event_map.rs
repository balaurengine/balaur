//! `event_map.*`: who sends each of a project's events and who hears it, as
//! `balaur events --json` reads it, from a second process so the frame never
//! waits on a compile of every script.
//!
//! The read reports through [`crate::jobs`], so the editor hears the map as an
//! event and never asks whether it is ready.

use std::path::PathBuf;

use anyhow::Result;
use balaur::{Engine, Stage};
use balaur_script::{Effect, Module, Value};
use serde::{Deserialize, Serialize};

use crate::jobs::{Reported, Reporting, pump};
use crate::vocabulary::keys;
use crate::vocabulary::words;

const EVENT_MAP: &str = "event_map";
const READ: &str = "read";
const MAP: &str = "map";

/// How a read went, crossing from the thread into a tick. The map stays the
/// JSON text the second process printed, so a recording replays it as read.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) enum MapEvent {
    Read { project: String, json: String },
    Failed { project: String, message: String },
}

impl Reported for MapEvent {
    const EVENT: &'static str = "event_map_event";

    fn value(&self) -> Value {
        let (kind, project, extra) = match self {
            Self::Read { project, json } => {
                let map = serde_json::from_str(json)
                    .ok()
                    .and_then(|v| balaur_core::file_api::from_json(&v).ok());
                match map {
                    Some(map) => (READ, project, (MAP, map)),
                    None => (
                        words::export_shared::FAILED,
                        project,
                        (keys::MESSAGE, Value::text("the map was not JSON")),
                    ),
                }
            }
            Self::Failed { project, message } => (
                words::export_shared::FAILED,
                project,
                (keys::MESSAGE, Value::Str(message.clone())),
            ),
        };
        Value::Map(vec![
            (keys::KIND.into(), Value::Str(kind.into())),
            (keys::PROJECT.into(), Value::Str(project.clone())),
            (extra.0.into(), extra.1),
        ])
    }
}

pub(crate) struct MapState(Reporting<MapEvent>);

impl AsMut<Reporting<MapEvent>> for MapState {
    fn as_mut(&mut self) -> &mut Reporting<MapEvent> {
        &mut self.0
    }
}

/// The `event_map` module and the pump that delivers its reads.
pub(super) fn declare(reg: &mut balaur_plugin::Registry<'_>) -> Result<()> {
    reg.insert_resource(MapState(Reporting::new(PathBuf::new())));
    reg.add_system(Stage::First, pump::<MapState, MapEvent>);
    let mut m = reg.script_module(EVENT_MAP)?.editor_only();
    install(&mut m);
    Ok(())
}

fn install(m: &mut Module<Engine>) {
    m.module_doc(
        "Who sends each of a project's events and who hears it, read from its files by a second process running `balaur events --json`.",
    );
    m.describe(&[(
        READ,
        &[],
        "(project: string) -> bool",
        "Read the event map of the project at `project`. The `event_map_event` event reports it, `{ kind: \"read\", project, map }` with `map` as `balaur events --json` prints it, or `{ kind: \"failed\", project, message }`. False where no second process can run, as in a browser tab.",
    )]);
    m.function(READ, |eng: &Engine, (project,): (String,)| {
        Ok(Value::Bool(read(eng, project)))
    })
    .effect(Effect::External);
}

#[cfg(not(target_family = "wasm"))]
fn read(eng: &Engine, project: String) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let mut command = std::process::Command::new(exe);
    command.arg("events").arg(&project).arg("--json");
    let state = eng.resource::<MapState>();
    let state = state.borrow();
    state.0.io.start(eng, |report| {
        let report = report.clone();
        std::thread::spawn(move || {
            let event = match command.output() {
                Ok(done) if done.status.success() => MapEvent::Read {
                    project,
                    json: String::from_utf8_lossy(&done.stdout).into_owned(),
                },
                Ok(done) => MapEvent::Failed {
                    project,
                    message: super::picture::last_line(&done.stderr)
                        .unwrap_or_else(|| format!("the read ended with {}", done.status)),
                },
                Err(e) => MapEvent::Failed {
                    project,
                    message: format!("could not start the read: {e}"),
                },
            };
            balaur_core::replay::report(&report, event);
        });
    })
}

/// A tab cannot start a second process.
#[cfg(target_family = "wasm")]
fn read(_: &Engine, _: String) -> bool {
    false
}
