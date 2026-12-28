//! `microphone.*`: what the machine's microphone hears, as a recording, as it
//! happens, or both.
//!
//! `microphone.start` asks the person the first time, opens the microphone
//! and records until `microphone.stop`, a longest length or a silence. The
//! recording is a file, whole at the end or in chunks as it grows, or nothing
//! at all where a game only listens. How it went is the `microphone` event.
//! Nothing asks, opens or lists a microphone before a script calls, and a
//! game asks only with a reason to show in `[microphone] usage`, which is
//! also what `balaur export` reads.
//!
//! The microphone is an observer of the machine, as the output is: a session
//! recorded for replay keeps what the script was told (the events, the level,
//! the pitch, the devices) and never the sound, so a replay's file is as long
//! and holds nothing.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use anyhow::{Result, bail};
use balaur_core::replay::{self, ExternalIo};
use balaur_core::settings::{self, Scope};
use balaur_core::{Engine, Stage};
use balaur_script::Value;
use serde::{Deserialize, Serialize};

mod capture;
#[cfg(feature = "microphone")]
mod encode;
#[cfg(all(feature = "microphone", target_os = "ios"))]
mod ios;
mod options;
#[cfg(all(feature = "microphone", not(target_family = "wasm")))]
mod permission;
mod pitch;
#[cfg(feature = "microphone")]
mod resample;
mod script_api;
#[cfg(all(feature = "microphone", target_family = "wasm"))]
mod web;
#[cfg(feature = "microphone")]
mod worker;
#[cfg(not(feature = "microphone"))]
#[path = "worker_off.rs"]
mod worker;

pub use capture::{Capture, Opened, Permission, Refusal, Take};
#[cfg(all(test, feature = "microphone"))]
pub(crate) use encode::Encoder;
#[cfg(feature = "microphone")]
use encode::OPUS_RATES;
pub use options::{Format, Options};

use crate::vocabulary::settings as path;
use crate::vocabulary::words::{self, microphone as word};
use capture::Hardware;
use worker::{Worker, Written};

/// The rates Opus takes, said the same by a build without it.
#[cfg(not(feature = "microphone"))]
const OPUS_RATES: [u32; 5] = [8_000, 12_000, 16_000, 24_000, 48_000];

/// Heard as `on_microphone(payload, source)`.
pub const MICROPHONE_EVENT: &str = word::MICROPHONE;

/// How long an open microphone may say nothing at all before it counts as
/// lost: a call took it, or its driver never started. A headset takes seconds.
const SILENT_SECONDS: f32 = 5.0;
/// How far back `microphone.samples` reads.
const RECENT_SECONDS: usize = 1;

/// A file's bytes, or the part of it an event carries.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub seconds: f64,
    /// The bytes' length, which a replay reads them back at.
    pub size: usize,
    /// Its media type.
    #[serde(rename = "type")]
    pub media_type: String,
    #[serde(skip)]
    pub bytes: Vec<u8>,
}

impl Clip {
    fn entries(mut self, entries: &mut Vec<(String, Value)>) {
        self.bytes.resize(self.size, 0);
        let bytes = if self.size == 0 {
            Value::Nil
        } else {
            Value::Bytes(self.bytes)
        };
        entries.push((word::SECONDS.into(), Value::Num(self.seconds)));
        entries.push((word::BYTES.into(), bytes));
        entries.push((word::TYPE.into(), Value::Str(self.media_type)));
    }
}

/// What the `microphone` event says, in the order one `microphone.start` says
/// it: `Started`, any `Chunk`s, then one of the others; or that one alone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MicrophoneEvent {
    Started,
    Chunk(Clip),
    Stopped(Clip),
    Denied,
    DeviceLost {
        message: String,
        #[serde(flatten)]
        clip: Clip,
    },
}

impl MicrophoneEvent {
    fn lost(message: impl Into<String>) -> Self {
        Self::DeviceLost {
            message: message.into(),
            clip: Clip::default(),
        }
    }

    /// The event as `on_microphone` receives it.
    fn payload(self) -> Value {
        let mut entries = Vec::new();
        let kind = match self {
            Self::Started => word::STARTED,
            Self::Chunk(clip) => {
                clip.entries(&mut entries);
                word::CHUNK
            }
            Self::Stopped(clip) => {
                clip.entries(&mut entries);
                word::STOPPED
            }
            Self::Denied => word::DENIED,
            Self::DeviceLost { message, clip } => {
                entries.push((word::MESSAGE.into(), Value::Str(message)));
                clip.entries(&mut entries);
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
        options: Options,
    },
    /// The platform's open, off the frame.
    Opening {
        opened: Receiver<Result<Opened, Refusal>>,
        take: Arc<Take>,
        options: Options,
        /// `microphone.stop` came first: close it once it is open.
        stopped: bool,
    },
    Recording(Box<Recording>),
    /// The close and the file's end, off the frame.
    Closing {
        worker: Box<Worker>,
        options: Options,
        /// How much of the sound went out in chunks.
        told: f64,
        /// What to say it ended for, when nobody asked it to.
        lost: Option<String>,
        /// `microphone.start` was called meanwhile, asking this.
        again: Option<Options>,
    },
}

struct Recording {
    /// Held for its stream: dropping it closes the microphone.
    opened: Opened,
    take: Arc<Take>,
    worker: Box<Worker>,
    options: Options,
    started: bool,
    told: f64,
    heard: usize,
    silent: f32,
    /// The game was in front since it opened. The system's question sits
    /// over the game, which may come back a frame after the answer.
    in_front: bool,
    /// Once there was a sound, how many frames were quiet since the last.
    quiet: Option<usize>,
}

/// What a script read of the microphone this tick, as a recording keeps it.
#[derive(Clone, Default, Serialize, Deserialize)]
struct Answers {
    level: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sample_rate: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pitch_hz: Option<f32>,
    /// Whether `pitch_hz` was worked out this tick.
    #[serde(skip)]
    pitched: bool,
    /// How many samples there were to read, never the samples.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    samples: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    permission: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    devices: Option<Vec<String>>,
}

pub struct MicrophoneState {
    io: ExternalIo<MicrophoneEvent>,
    step: Step,
    paused: bool,
    /// The microphone to open by name; empty is the system's own.
    device: String,
    answers: Answers,
    /// The newest sound, one channel, `RECENT_SECONDS` of it at most.
    recent: Vec<f32>,
    capture: Arc<dyn Capture>,
}

impl MicrophoneState {
    /// Another microphone behind the seam: what a test records from.
    pub fn set_capture(&mut self, capture: Arc<dyn Capture>) {
        self.capture = capture;
    }

    /// Whether a microphone is open or on its way.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        !matches!(self.step, Step::Idle)
    }

    fn say(&self, eng: &Engine, event: MicrophoneEvent) {
        self.io.start(eng, |report| replay::report(report, event));
    }

    /// The rate `recent` is at, and 0 with no microphone open.
    fn rate(&self) -> u32 {
        match &self.step {
            Step::Recording(recording) => recording.take.rate(),
            _ => 0,
        }
    }
}

pub(crate) fn declare(reg: &mut balaur_plugin::Registry<'_>) -> Result<()> {
    settings::define_group(
        reg.engine(),
        words::general::MICROPHONE,
        Scope::Project,
        &balaur_core::ComponentDef::parse_schema(
            "settings.microphone",
            r#"
usage = { type = "string", default = "", order = 1, help = "Why the game wants the microphone, as the system's question shows it. A game that calls `microphone::start` needs one; it also puts the microphone in the exported app's permissions." }
"#,
        ),
    );
    reg.insert_resource(MicrophoneState {
        io: ExternalIo::default(),
        step: Step::Idle,
        paused: false,
        device: String::new(),
        answers: Answers::default(),
        recent: Vec::new(),
        capture: Arc::new(Hardware),
    });
    balaur_core::events::declare(
        reg.engine(),
        &[(
            MICROPHONE_EVENT,
            "what the microphone did",
            "The microphone a `microphone::start` asked for answered. `kind` is `started` once it hears; `chunk` for each part of a recording asked for in parts; then one of `stopped`, with the recording; `denied`, when the person or the system said no; or `device_lost`, with a `message` and what was recorded until then. A recording is its `bytes` (nil when nothing was heard or kept, or when the chunks had it all), their media `type` and its `seconds`.",
        )],
    );
    balaur_core::rest::add_probe(reg.engine(), words::general::MICROPHONE, |eng| {
        eng.try_resource::<MicrophoneState>()
            .is_some_and(|state| !matches!(state.borrow().step, Step::Idle | Step::Asking { .. }))
    });
    reg.add_system(Stage::First, microphone_system);
    reg.add_replay_source(words::replay::MICROPHONE, recorded, restore);
    // The header carries what `init` read, before the first recorded tick.
    reg.add_replay_setup(words::replay::MICROPHONE, recorded, restore);
    let mut m = reg.script_module(words::general::MICROPHONE)?;
    script_api::install_microphone_api(&mut m);
    Ok(())
}

/// `microphone.start`: ask, open and record. A call while the microphone is
/// already on its way changes nothing.
///
/// # Errors
/// When the project says no `[microphone] usage`, and for options no
/// recording can have.
pub fn start(eng: &Engine, options: Options) -> Result<()> {
    options.check()?;
    let usage = settings::get(eng, path::MICROPHONE_USAGE);
    let said = usage.as_ref().and_then(toml::Value::as_str);
    if said.is_none_or(|text| text.trim().is_empty()) {
        bail!(
            "microphone::start needs `[microphone] usage` in project.toml: why the game wants the microphone, as the system asks it"
        );
    }
    if replay::suppressed(eng) {
        return Ok(());
    }
    let held = replay::held_back(eng, "the microphone");
    let windowless = crate::device::is_withheld(eng);
    let state = eng.resource::<MicrophoneState>();
    let mut state = state.borrow_mut();
    if let Step::Closing { again, .. } = &mut state.step {
        *again = Some(options);
        state.paused = false;
        return Ok(());
    }
    if state.is_busy() {
        return Ok(());
    }
    if held {
        state.say(eng, MicrophoneEvent::Denied);
    } else if windowless {
        let why = "a run with no window opens no microphone";
        state.say(eng, MicrophoneEvent::lost(why));
    } else {
        state.paused = false;
        ask(&mut state, options);
    }
    Ok(())
}

fn ask(state: &mut MicrophoneState, options: Options) {
    // One answer, read by the frame it lands in; a `microphone.stop` drops it.
    let (reply, answer) = channel();
    state.capture.ask(reply);
    state.step = Step::Asking { answer, options };
}

/// `microphone.stop`: close the microphone, and hand the recording over once
/// it is whole.
pub fn stop(eng: &Engine) {
    end(eng, true);
}

/// `microphone.cancel`: close the microphone and keep nothing.
pub fn cancel(eng: &Engine) {
    end(eng, false);
}

fn end(eng: &Engine, kept: bool) {
    if replay::suppressed(eng) {
        return;
    }
    let state = eng.resource::<MicrophoneState>();
    let mut state = state.borrow_mut();
    match &mut state.step {
        Step::Idle => {}
        Step::Closing { again, .. } => *again = None,
        Step::Asking { .. } => {
            state.step = Step::Idle;
            state.say(eng, MicrophoneEvent::Stopped(Clip::default()));
        }
        Step::Opening { stopped, .. } => *stopped = true,
        Step::Recording(_) => close(&mut state, None, kept),
    }
}

/// `microphone.pause` and `microphone.resume`: the microphone stays open, and
/// what it hears is left out.
pub fn set_paused(eng: &Engine, paused: bool) {
    if replay::suppressed(eng) {
        return;
    }
    let state = eng.resource::<MicrophoneState>();
    let mut state = state.borrow_mut();
    if !state.is_busy() {
        return;
    }
    state.paused = paused;
    if let Step::Recording(recording) = &state.step {
        recording.take.set_paused(paused);
    }
}

/// `microphone.level`: the loudest the microphone heard since the last frame.
pub fn level(eng: &Engine) -> f32 {
    eng.resource::<MicrophoneState>().borrow().answers.level
}

/// `microphone.sample_rate`: what `microphone.samples` are at.
pub fn sample_rate(eng: &Engine) -> u32 {
    let state = eng.resource::<MicrophoneState>();
    let mut state = state.borrow_mut();
    if !replay::is_playing(eng) {
        state.answers.sample_rate = Some(state.rate());
    }
    state.answers.sample_rate.unwrap_or_default()
}

/// `microphone.samples`: the newest `count` of what was heard, oldest first,
/// one channel. Silence as long in a replay.
pub fn samples(eng: &Engine, count: usize) -> Vec<f32> {
    let state = eng.resource::<MicrophoneState>();
    let mut state = state.borrow_mut();
    if replay::is_playing(eng) {
        let held = state.answers.samples.unwrap_or_default();
        return vec![0.0; count.min(held)];
    }
    state.answers.samples = Some(state.recent.len());
    let from = state.recent.len().saturating_sub(count);
    state.recent[from..].to_vec()
}

/// `microphone.pitch_hz`: the note in the newest sound, worked out once a
/// tick.
pub fn pitch_hz(eng: &Engine) -> Option<f32> {
    let state = eng.resource::<MicrophoneState>();
    let mut state = state.borrow_mut();
    if state.answers.pitched || replay::is_playing(eng) {
        return state.answers.pitch_hz;
    }
    let rate = state.rate();
    let from = state.recent.len().saturating_sub(pitch::window(rate));
    state.answers.pitch_hz = pitch::of(&state.recent[from..], rate);
    state.answers.pitched = true;
    state.answers.pitch_hz
}

/// `microphone.permission`: what the system says without asking the person.
pub fn permission(eng: &Engine) -> String {
    let state = eng.resource::<MicrophoneState>();
    if let Some(permission) = &state.borrow().answers.permission {
        return permission.clone();
    }
    if replay::is_playing(eng) {
        return word::UNASKED.into();
    }
    let permission = match state.borrow().capture.permission() {
        Permission::Granted => word::GRANTED,
        Permission::Denied => word::DENIED,
        Permission::Unasked => word::UNASKED,
    };
    state.borrow_mut().answers.permission = Some(permission.into());
    replay::amend_setup(eng, words::replay::MICROPHONE, recorded(eng));
    permission.into()
}

/// `microphone.set_device`: which one the next `microphone.start` opens.
pub fn set_device(eng: &Engine, name: &str) {
    eng.resource::<MicrophoneState>().borrow_mut().device = name.to_string();
}

/// `microphone.devices`, asked of the machine once a tick.
pub fn devices(eng: &Engine) -> Vec<String> {
    let state = eng.resource::<MicrophoneState>();
    if let Some(devices) = &state.borrow().answers.devices {
        return devices.clone();
    }
    if replay::is_playing(eng) {
        return Vec::new();
    }
    let devices = state.borrow().capture.devices();
    state.borrow_mut().answers.devices = Some(devices.clone());
    replay::amend_setup(eng, words::replay::MICROPHONE, recorded(eng));
    devices
}

/// Close the microphone and end its file.
fn close(state: &mut MicrophoneState, lost: Option<String>, kept: bool) {
    let step = std::mem::take(&mut state.step);
    let Step::Recording(recording) = step else {
        state.step = step;
        return;
    };
    let Recording {
        opened,
        mut worker,
        options,
        told,
        ..
    } = *recording;
    if kept {
        worker.end(opened);
    } else {
        worker.forget(opened);
    }
    state.recent.clear();
    state.step = Step::Closing {
        worker,
        options,
        told,
        lost,
        again: None,
    };
}

/// Step the microphone along, then say what happened.
fn microphone_system(eng: &Engine, dt: f32) {
    let state = eng.resource::<MicrophoneState>();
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
        balaur_core::events::emit(eng, MICROPHONE_EVENT, event.payload());
    }
}

/// One frame of the microphone. `away` is the app in the background, where
/// the system takes the microphone from it.
fn advance(eng: &Engine, state: &mut MicrophoneState, away: bool, dt: f32) {
    match &mut state.step {
        Step::Idle => {}
        Step::Asking { answer, options } => match answer.try_recv() {
            Ok(true) => {
                let options = options.clone();
                open(state, options);
            }
            // A prompt that went away without an answer is a no.
            Ok(false) | Err(TryRecvError::Disconnected) => refuse(eng, state, Refusal::Denied),
            Err(TryRecvError::Empty) => {}
        },
        Step::Opening { opened, .. } => match opened.try_recv() {
            Ok(Ok(opened)) => opened_now(state, opened),
            Ok(Err(refusal)) => refuse(eng, state, refusal),
            Err(TryRecvError::Disconnected) => {
                let refusal = Refusal::Lost("the microphone did not open".into());
                refuse(eng, state, refusal);
            }
            Err(TryRecvError::Empty) => {}
        },
        Step::Recording(_) => listen(eng, state, away, dt),
        Step::Closing { .. } => finish(eng, state),
    }
}

fn refuse(eng: &Engine, state: &mut MicrophoneState, refusal: Refusal) {
    state.step = Step::Idle;
    state.say(
        eng,
        match refusal {
            Refusal::Denied => MicrophoneEvent::Denied,
            Refusal::Lost(message) => MicrophoneEvent::lost(message),
        },
    );
}

fn open(state: &mut MicrophoneState, options: Options) {
    let take = Arc::new(Take::new(&options));
    take.set_paused(state.paused);
    // One answer, as `ask`'s.
    let (reply, opened) = channel();
    state.capture.open(&state.device, &take, reply);
    state.step = Step::Opening {
        opened,
        take,
        options,
        stopped: false,
    };
}

fn opened_now(state: &mut MicrophoneState, opened: Opened) {
    let Step::Opening {
        take,
        options,
        stopped,
        ..
    } = std::mem::take(&mut state.step)
    else {
        return;
    };
    take.set_paused(state.paused);
    state.step = Step::Recording(Box::new(Recording {
        opened,
        worker: Box::new(Worker::new(take.clone(), options.clone())),
        take,
        options,
        started: false,
        told: 0.0,
        heard: 0,
        silent: 0.0,
        in_front: false,
        quiet: None,
    }));
    if stopped {
        close(state, None, true);
    }
}

fn listen(eng: &Engine, state: &mut MicrophoneState, away: bool, dt: f32) {
    let Step::Recording(recording) = &mut state.step else {
        return;
    };
    let mut said = Vec::new();
    let take = &recording.take;
    let now = take.heard();
    if now > 0 && !recording.started {
        recording.started = true;
        said.push(MicrophoneEvent::Started);
    }
    recording.silent = if now == recording.heard {
        recording.silent + dt
    } else {
        0.0
    };
    recording.heard = now;
    recording.in_front |= !away;
    let level = take.level();
    // Read before the samples: what fills it after is the next frame's.
    let full = take.is_full();
    let mut samples = Vec::new();
    take.drain(&mut samples);
    let quiet = recording.goes_quiet(&samples);
    remember(&mut state.recent, &samples, recording);
    if !samples.is_empty() {
        recording.worker.sound(samples);
    }
    while let Some(Written::Chunk(part)) = recording.worker.next() {
        recording.told += part.seconds;
        said.push(MicrophoneEvent::Chunk(clip(part, &recording.options)));
    }
    let lost = recording.take.lost().or_else(|| {
        if away && recording.in_front {
            Some("the game went to the background".into())
        } else {
            (recording.silent > SILENT_SECONDS).then(|| "the microphone went silent".into())
        }
    });
    state.answers.level = level;
    for event in said {
        state.say(eng, event);
    }
    if full || quiet || lost.is_some() {
        // A recording that ran as long as it was asked to is whole, whatever
        // came after.
        close(state, lost.filter(|_| !full && !quiet), true);
    }
}

impl Recording {
    /// Whether `samples` complete the silence the recording ends at.
    fn goes_quiet(&mut self, samples: &[f32]) -> bool {
        let Some(seconds) = self.options.silence_seconds else {
            return false;
        };
        let channels = usize::from(self.options.channels);
        let loud = |sample: &f32| sample.abs() >= self.options.silence_level;
        match samples.iter().rposition(loud) {
            Some(last) => self.quiet = Some((samples.len() - 1 - last) / channels),
            None => {
                if let Some(quiet) = &mut self.quiet {
                    *quiet += samples.len() / channels;
                }
            }
        }
        let most = (seconds * f64::from(self.take.rate())) as usize;
        self.quiet.is_some_and(|quiet| quiet >= most)
    }
}

/// Keep the newest second of `samples`, mixed to one channel.
fn remember(recent: &mut Vec<f32>, samples: &[f32], recording: &Recording) {
    if recording.options.channels == 1 {
        recent.extend_from_slice(samples);
    } else {
        let frames = samples.as_chunks::<2>().0.iter();
        recent.extend(frames.map(|[left, right]| f32::midpoint(*left, *right)));
    }
    let most = recording.take.rate() as usize * RECENT_SECONDS;
    recent.drain(..recent.len().saturating_sub(most));
}

fn clip(part: worker::Part, options: &Options) -> Clip {
    Clip {
        seconds: part.seconds,
        size: part.bytes.len(),
        media_type: options.format.media_type().into(),
        bytes: part.bytes,
    }
}

fn finish(eng: &Engine, state: &mut MicrophoneState) {
    let Step::Closing {
        worker,
        options,
        told,
        ..
    } = &mut state.step
    else {
        return;
    };
    let mut said = Vec::new();
    let whole = loop {
        match worker.next() {
            None => break None,
            Some(Written::Chunk(part)) => {
                *told += part.seconds;
                said.push(MicrophoneEvent::Chunk(clip(part, options)));
            }
            Some(Written::Done(part)) => break Some(clip(part, options)),
        }
    };
    let (told, in_parts) = (*told, options.chunk_seconds.is_some());
    for event in said {
        state.say(eng, event);
    }
    let Some(mut whole) = whole else {
        return;
    };
    let Step::Closing { lost, again, .. } = std::mem::take(&mut state.step) else {
        return;
    };
    // The end of a file that goes out in chunks is its last chunk.
    if in_parts && whole.size > 0 {
        let last = Clip {
            seconds: (whole.seconds - told).max(0.0),
            media_type: whole.media_type.clone(),
            size: std::mem::take(&mut whole.size),
            bytes: std::mem::take(&mut whole.bytes),
        };
        state.say(eng, MicrophoneEvent::Chunk(last));
    }
    state.say(
        eng,
        match lost {
            Some(message) => MicrophoneEvent::DeviceLost {
                message,
                clip: whole,
            },
            None => MicrophoneEvent::Stopped(whole),
        },
    );
    if let Some(options) = again {
        ask(state, options);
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
    let state = eng.resource::<MicrophoneState>();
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
            let state = eng.resource::<MicrophoneState>();
            let mut state = state.borrow_mut();
            state.answers = said.answers;
            state.io.restore(&said.events);
        }
        Err(e) => tracing::error!(error = %e, "replaying the microphone"),
    }
}
