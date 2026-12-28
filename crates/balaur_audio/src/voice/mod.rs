//! `voice.*`: the microphone, how loud it is, and a short clip of what it
//! heard.
//!
//! `voice.start` asks the person the first time, opens the microphone and
//! records until `voice.stop` or the clip's longest length; the clip is Ogg
//! Opus, mono. How it went is the `voice` event. Nothing asks, opens or lists
//! a microphone before a script calls, and a game asks only with a reason to
//! show in `[voice] microphone_usage`, which is also what `balaur export`
//! reads.
//!
//! Voice is an observer of the machine, as the output is: a recording keeps
//! what the script was told (the events, the level, the devices) and never
//! the voice, so a replay's clip is as long and holds nothing.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use anyhow::{Result, bail};
use balaur_core::replay::{self, ExternalIo};
use balaur_core::settings::{self, Scope};
use balaur_core::{Engine, Stage};
use balaur_script::Value;
use serde::{Deserialize, Serialize};

mod capture;
#[cfg(all(feature = "voice", not(target_family = "wasm")))]
mod clip;
#[cfg(all(feature = "voice", target_os = "ios"))]
mod ios;
#[cfg(all(feature = "voice", not(target_family = "wasm")))]
mod permission;
mod script_api;

/// A build with no microphone encodes nothing.
#[cfg(not(all(feature = "voice", not(target_family = "wasm"))))]
mod clip {
    pub(super) fn encode(_: Vec<f32>, _: u32) -> Vec<u8> {
        Vec::new()
    }
}

pub use capture::{Capture, Opened, Refusal, Take};
#[cfg(all(test, feature = "voice", not(target_family = "wasm")))]
pub(crate) use clip::encode;

use crate::vocabulary::settings as path;
use crate::vocabulary::words::{self, voice as word};
use capture::Hardware;

/// Heard as `on_voice(payload, source)`.
pub const VOICE_EVENT: &str = word::VOICE;

/// What a clip's bytes are, as `stopped` says it.
const MEDIA_TYPE: &str = "audio/ogg";
/// How long a clip runs when `voice.start` names no `max_seconds`.
const DEFAULT_MAX_SECONDS: f64 = 10.0;
/// The most `max_seconds` takes: a clip is held in memory until it is told.
const MOST_SECONDS: f64 = 60.0;
/// How long an open microphone may say nothing at all before it counts as
/// lost: a call took it, or its driver never started. A headset takes seconds.
const SILENT_SECONDS: f32 = 5.0;

/// What the `voice` event says, in the order one `voice.start` says it:
/// `Started`, then one of the others, or that one alone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VoiceEvent {
    Started,
    Stopped {
        seconds: f64,
        /// The clip's length, which a replay reads the clip back at.
        size: usize,
        #[serde(skip)]
        clip: Vec<u8>,
    },
    Denied,
    DeviceLost {
        message: String,
    },
}

impl VoiceEvent {
    /// The event as `on_voice` receives it.
    fn payload(self) -> Value {
        let mut entries = Vec::new();
        let kind = match self {
            Self::Started => word::STARTED,
            Self::Stopped {
                seconds,
                size,
                mut clip,
            } => {
                clip.resize(size, 0);
                let clip = if size == 0 {
                    Value::Nil
                } else {
                    Value::Bytes(clip)
                };
                entries.push((word::SECONDS.into(), Value::Num(seconds)));
                entries.push((word::BYTES.into(), clip));
                entries.push((word::TYPE.into(), Value::text(MEDIA_TYPE)));
                word::STOPPED
            }
            Self::Denied => word::DENIED,
            Self::DeviceLost { message } => {
                entries.push((word::MESSAGE.into(), Value::Str(message)));
                word::DEVICE_LOST
            }
        };
        entries.insert(0, (word::KIND.into(), Value::text(kind)));
        Value::Map(entries)
    }
}

/// Where the one microphone is.
#[derive(Default)]
enum Step {
    #[default]
    Idle,
    /// The person is being asked.
    Asking {
        answer: Receiver<bool>,
        max_seconds: f64,
    },
    /// The platform's open, off the frame.
    Opening {
        opened: Receiver<Result<Opened, Refusal>>,
        take: Arc<Take>,
        /// `voice.stop` came first: close it once it is open.
        stopped: bool,
    },
    Recording {
        /// Held for its stream: dropping it closes the microphone.
        opened: Opened,
        take: Arc<Take>,
        told: bool,
        heard: usize,
        silent: f32,
        /// The game was in front since it opened. The system's question sits
        /// over the game, which may come back a frame after the answer.
        in_front: bool,
    },
    /// The close and the encode, off the frame. `lost` is what to say
    /// instead of the clip.
    Closing {
        closed: Receiver<(Vec<u8>, f64)>,
        lost: Option<String>,
        /// `voice.start` was called meanwhile, with this `max_seconds`.
        again: Option<f64>,
    },
}

/// What a script read of the microphone this tick, as a recording keeps it.
#[derive(Clone, Default, Serialize, Deserialize)]
struct Answers {
    level: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    devices: Option<Vec<String>>,
}

pub struct VoiceState {
    io: ExternalIo<VoiceEvent>,
    step: Step,
    /// The microphone to open by name; empty is the system's own.
    device: String,
    answers: Answers,
    capture: Arc<dyn Capture>,
}

impl VoiceState {
    /// Another microphone behind the seam: what a test records from.
    pub fn set_capture(&mut self, capture: Arc<dyn Capture>) {
        self.capture = capture;
    }

    /// Whether a microphone is open or on its way.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        !matches!(self.step, Step::Idle)
    }

    fn say(&self, eng: &Engine, event: VoiceEvent) {
        self.io.start(eng, |report| replay::report(report, event));
    }
}

pub(crate) fn declare(reg: &mut balaur_plugin::Registry<'_>) -> Result<()> {
    settings::define_group(
        reg.engine(),
        words::general::VOICE,
        Scope::Project,
        &balaur_core::ComponentDef::parse_schema(
            "settings.voice",
            r#"
microphone_usage = { type = "string", default = "", order = 1, help = "Why the game wants the microphone, as the system's question shows it. A game that calls `voice::start` needs one; it also puts the microphone in the exported app's permissions." }
"#,
        ),
    );
    reg.insert_resource(VoiceState {
        io: ExternalIo::default(),
        step: Step::Idle,
        device: String::new(),
        answers: Answers::default(),
        capture: Arc::new(Hardware),
    });
    balaur_core::events::declare(
        reg.engine(),
        &[(
            VOICE_EVENT,
            "what the microphone did",
            "The microphone a `voice::start` asked for answered. `kind` is `started` once it hears; then one of `stopped`, with the clip's `bytes` (nil when nothing was heard), its `type` and `seconds`; `denied`, when the person or the system said no; or `device_lost`, with a `message`.",
        )],
    );
    balaur_core::rest::add_probe(reg.engine(), words::general::VOICE, |eng| {
        eng.try_resource::<VoiceState>()
            .is_some_and(|state| !matches!(state.borrow().step, Step::Idle | Step::Asking { .. }))
    });
    reg.add_system(Stage::First, voice_system);
    reg.add_replay_source(words::replay::VOICE, recorded, restore);
    // The header carries what `init` read, before the first recorded tick.
    reg.add_replay_setup(words::replay::VOICE, recorded, restore);
    let mut m = reg.script_module(words::general::VOICE)?;
    script_api::install_voice_api(&mut m);
    Ok(())
}

/// `voice.start`: ask, open and record. A call while the microphone is
/// already on its way changes nothing.
///
/// # Errors
/// When the project says no `[voice] microphone_usage`.
pub fn start(eng: &Engine, max_seconds: Option<f64>) -> Result<()> {
    let usage = settings::get(eng, path::MICROPHONE_USAGE);
    let said = usage.as_ref().and_then(toml::Value::as_str);
    if said.is_none_or(|text| text.trim().is_empty()) {
        bail!(
            "voice::start needs `[voice] microphone_usage` in project.toml: why the game wants the microphone, as the system asks it"
        );
    }
    if replay::suppressed(eng) {
        return Ok(());
    }
    let max_seconds = max_seconds
        .filter(|asked| asked.is_finite() && *asked > 0.0)
        .unwrap_or(DEFAULT_MAX_SECONDS)
        .min(MOST_SECONDS);
    let held = replay::held_back(eng, "the microphone");
    let windowless = crate::device::is_withheld(eng);
    let state = eng.resource::<VoiceState>();
    let mut state = state.borrow_mut();
    if let Step::Closing { again, .. } = &mut state.step {
        *again = Some(max_seconds);
        return Ok(());
    }
    if state.is_busy() {
        return Ok(());
    }
    if held {
        state.say(eng, VoiceEvent::Denied);
    } else if windowless {
        state.say(
            eng,
            VoiceEvent::DeviceLost {
                message: "a run with no window opens no microphone".into(),
            },
        );
    } else {
        ask(&mut state, max_seconds);
    }
    Ok(())
}

fn ask(state: &mut VoiceState, max_seconds: f64) {
    // One answer, read by the frame it lands in; a `voice.stop` drops it.
    let (reply, answer) = channel();
    state.capture.ask(reply);
    state.step = Step::Asking {
        answer,
        max_seconds,
    };
}

/// `voice.stop`: close the microphone, and hand the clip over once it is
/// encoded.
pub fn stop(eng: &Engine) {
    if replay::suppressed(eng) {
        return;
    }
    let state = eng.resource::<VoiceState>();
    let mut state = state.borrow_mut();
    match &mut state.step {
        Step::Idle => {}
        Step::Closing { again, .. } => *again = None,
        Step::Asking { .. } => {
            state.step = Step::Idle;
            state.say(eng, nothing_heard());
        }
        Step::Opening { stopped, .. } => *stopped = true,
        Step::Recording { .. } => close(&mut state, None),
    }
}

fn nothing_heard() -> VoiceEvent {
    VoiceEvent::Stopped {
        seconds: 0.0,
        size: 0,
        clip: Vec::new(),
    }
}

/// `voice.level`: the loudest the microphone heard since the last frame.
pub fn level(eng: &Engine) -> f32 {
    eng.resource::<VoiceState>().borrow().answers.level
}

/// `voice.set_device`: which microphone the next `voice.start` opens.
pub fn set_device(eng: &Engine, name: &str) {
    eng.resource::<VoiceState>().borrow_mut().device = name.to_string();
}

/// `voice.devices`, asked of the machine once a tick.
pub fn devices(eng: &Engine) -> Vec<String> {
    let state = eng.resource::<VoiceState>();
    if let Some(devices) = &state.borrow().answers.devices {
        return devices.clone();
    }
    if replay::is_playing(eng) {
        return Vec::new();
    }
    let devices = state.borrow().capture.devices();
    state.borrow_mut().answers.devices = Some(devices.clone());
    replay::amend_setup(eng, words::replay::VOICE, recorded(eng));
    devices
}

/// Close the microphone and encode what it heard, off the frame: closing a
/// device waits for its driver.
fn close(state: &mut VoiceState, lost: Option<String>) {
    let Step::Recording { opened, take, .. } = std::mem::take(&mut state.step) else {
        return;
    };
    let wanted = lost.is_none();
    let closed = balaur_core::task::compute(move || {
        drop(opened);
        if !wanted {
            return (Vec::new(), 0.0);
        }
        let (samples, rate) = take.finish();
        let seconds = samples.len() as f64 / f64::from(rate.max(1));
        (clip::encode(samples, rate), seconds)
    });
    state.step = Step::Closing {
        closed,
        lost,
        again: None,
    };
}

/// Step the microphone along, then say what happened.
fn voice_system(eng: &Engine, dt: f32) {
    let state = eng.resource::<VoiceState>();
    if !replay::suppressed(eng) {
        let away = balaur_core::facts::device(eng).suspended;
        let mut state = state.borrow_mut();
        state.answers = Answers::default();
        advance(eng, &mut state, away, dt);
    } else if replay::is_playing(eng) && state.borrow().is_busy() {
        // The recording says what happens from here on.
        state.borrow_mut().step = Step::Idle;
    }
    let recording = replay::is_recording(eng);
    let events = state.borrow_mut().io.drain(recording);
    for event in events {
        balaur_core::events::emit(eng, VOICE_EVENT, event.payload());
    }
}

/// One frame of the microphone. `away` is the app in the background, where
/// the system takes the microphone from it.
fn advance(eng: &Engine, state: &mut VoiceState, away: bool, dt: f32) {
    match &mut state.step {
        Step::Idle => {}
        Step::Asking {
            answer,
            max_seconds,
        } => {
            let max_seconds = *max_seconds;
            match answer.try_recv() {
                Ok(true) => open(state, max_seconds),
                // A prompt that went away without an answer is a no.
                Ok(false) | Err(TryRecvError::Disconnected) => refuse(eng, state, Refusal::Denied),
                Err(TryRecvError::Empty) => {}
            }
        }
        Step::Opening { opened, .. } => match opened.try_recv() {
            Ok(Ok(opened)) => opened_now(state, opened),
            Ok(Err(refusal)) => refuse(eng, state, refusal),
            Err(TryRecvError::Disconnected) => {
                refuse(
                    eng,
                    state,
                    Refusal::Lost("the microphone did not open".into()),
                );
            }
            Err(TryRecvError::Empty) => {}
        },
        Step::Recording { .. } => listen(eng, state, away, dt),
        Step::Closing { closed, .. } => match closed.try_recv() {
            Ok(clip) => closed_now(eng, state, clip),
            Err(TryRecvError::Disconnected) => closed_now(eng, state, (Vec::new(), 0.0)),
            Err(TryRecvError::Empty) => {}
        },
    }
}

fn refuse(eng: &Engine, state: &mut VoiceState, refusal: Refusal) {
    state.step = Step::Idle;
    state.say(
        eng,
        match refusal {
            Refusal::Denied => VoiceEvent::Denied,
            Refusal::Lost(message) => VoiceEvent::DeviceLost { message },
        },
    );
}

fn open(state: &mut VoiceState, max_seconds: f64) {
    let take = Arc::new(Take::new(max_seconds));
    let (capture, device) = (state.capture.clone(), state.device.clone());
    let filled = take.clone();
    state.step = Step::Opening {
        opened: balaur_core::task::compute(move || capture.open(&device, &filled)),
        take,
        stopped: false,
    };
}

fn opened_now(state: &mut VoiceState, opened: Opened) {
    let Step::Opening { take, stopped, .. } = std::mem::take(&mut state.step) else {
        return;
    };
    state.step = Step::Recording {
        opened,
        take,
        told: false,
        heard: 0,
        silent: 0.0,
        in_front: false,
    };
    if stopped {
        close(state, None);
    }
}

fn listen(eng: &Engine, state: &mut VoiceState, away: bool, dt: f32) {
    let Step::Recording {
        take,
        told,
        heard,
        silent,
        in_front,
        ..
    } = &mut state.step
    else {
        return;
    };
    let now = take.heard();
    let started = now > 0 && !*told;
    *told = *told || started;
    *silent = if now == *heard { *silent + dt } else { 0.0 };
    *heard = now;
    *in_front = *in_front || !away;
    let level = take.level();
    let full = take.is_full();
    let lost = take.lost().or_else(|| {
        if away && *in_front {
            Some("the game went to the background".into())
        } else {
            (*silent > SILENT_SECONDS).then(|| "the microphone went silent".into())
        }
    });
    state.answers.level = level;
    if started {
        state.say(eng, VoiceEvent::Started);
    }
    if full || lost.is_some() {
        // A clip as long as it was asked to be is whole, whatever came after.
        close(state, lost.filter(|_| !full));
    }
}

fn closed_now(eng: &Engine, state: &mut VoiceState, (clip, seconds): (Vec<u8>, f64)) {
    let Step::Closing { lost, again, .. } = std::mem::take(&mut state.step) else {
        return;
    };
    state.say(
        eng,
        match lost {
            Some(message) => VoiceEvent::DeviceLost { message },
            None => VoiceEvent::Stopped {
                seconds,
                size: clip.len(),
                clip,
            },
        },
    );
    if let Some(max_seconds) = again {
        ask(state, max_seconds);
    }
}

/// What the tick told a script of the microphone.
#[derive(Serialize, Deserialize)]
struct Recorded {
    events: serde_json::Value,
    #[serde(flatten)]
    answers: Answers,
}

fn recorded(eng: &Engine) -> serde_json::Value {
    let state = eng.resource::<VoiceState>();
    let state = state.borrow();
    let said = Recorded {
        events: state.io.capture(),
        // copy: the recording owns what it writes.
        answers: state.answers.clone(),
    };
    serde_json::to_value(said).unwrap_or_default()
}

fn restore(eng: &Engine, value: &serde_json::Value) {
    match Recorded::deserialize(value) {
        Ok(said) => {
            let state = eng.resource::<VoiceState>();
            let mut state = state.borrow_mut();
            state.answers = said.answers;
            state.io.restore(&said.events);
        }
        Err(e) => tracing::error!(error = %e, "replaying the microphone"),
    }
}
