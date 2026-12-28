//! The microphone, from a stand-in: what a script is told, and the clip.

use std::path::Path;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use balaur_audio::AudioPlugin;
use balaur_audio::voice::{self, Capture, Opened, Refusal, Take, VOICE_EVENT, VoiceState};
use balaur_core::replay::{self, Session};
use balaur_core::{App, AppConfig, events, fixed_dt, rest};
use balaur_script::Value;

const RATE: u32 = 48_000;

/// A microphone described rather than opened, shared with the test.
#[derive(Default)]
struct Desk {
    /// Who asked, until the test answers for the person.
    asked: Mutex<Vec<Sender<bool>>>,
    /// The open microphone, for the test to speak into.
    open: Mutex<Option<Arc<Take>>>,
    opens: Mutex<Vec<String>>,
    refuses: Mutex<Option<Refusal>>,
}

/// Held while the microphone is open.
struct Held(Arc<Desk>);

impl Drop for Held {
    fn drop(&mut self) {
        *self.0.open.lock().unwrap() = None;
    }
}

struct Handle(Arc<Desk>);

impl Capture for Handle {
    fn ask(&self, reply: Sender<bool>) {
        self.0.asked.lock().unwrap().push(reply);
    }

    fn open(&self, device: &str, take: &Arc<Take>) -> Result<Opened, Refusal> {
        self.0.opens.lock().unwrap().push(device.to_string());
        if let Some(refusal) = self.0.refuses.lock().unwrap().take() {
            return Err(refusal);
        }
        take.begin(RATE);
        *self.0.open.lock().unwrap() = Some(take.clone());
        Ok(Box::new(Held(self.0.clone())))
    }

    fn devices(&self) -> Vec<String> {
        vec!["Desk".into()]
    }
}

/// A tone `seconds` long, loud enough to be speech.
fn tone(seconds: f64) -> impl Iterator<Item = f32> {
    let count = (seconds * f64::from(RATE)) as u32;
    (0..count).map(|at| {
        let turn = 440.0 * f64::from(at) / f64::from(RATE);
        (0.5 * libm::sin(turn * std::f64::consts::TAU)) as f32
    })
}

struct Room {
    app: App,
    desk: Arc<Desk>,
    said: Vec<Value>,
    dir: tempfile::TempDir,
}

const PROJECT: &str = "[application]\nname = \"room\"\nmain_scene = \"main.toml\"\n\n[voice]\nmicrophone_usage = \"To hear you.\"\n";

fn project(dir: &Path, manifest: &str) {
    std::fs::write(dir.join("project.toml"), manifest).unwrap();
    std::fs::write(dir.join("main.toml"), "").unwrap();
}

fn app_in(dir: &Path, desk: &Arc<Desk>) -> App {
    let mut app = App::new(AppConfig::bare(dir.to_path_buf())).unwrap();
    balaur_plugin::load(&mut app, &mut AudioPlugin).unwrap();
    app.load_project().unwrap();
    app.engine
        .resource::<VoiceState>()
        .borrow_mut()
        .set_capture(Arc::new(Handle(desk.clone())));
    app
}

impl Room {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        project(dir.path(), PROJECT);
        let desk = Arc::new(Desk::default());
        let app = app_in(dir.path(), &desk);
        Self {
            app,
            desk,
            said: Vec::new(),
            dir,
        }
    }

    fn tick(&mut self) {
        self.app.tick(fixed_dt());
        self.note();
    }

    /// Keep what the last frame told whoever listens.
    fn note(&mut self) {
        self.said
            .extend(events::delivered(&self.app.engine, VOICE_EVENT));
    }

    /// Answer for the person.
    fn answer(&self, allowed: bool) {
        for reply in self.desk.asked.lock().unwrap().drain(..) {
            let _ = reply.send(allowed);
        }
    }

    fn speak(&self, seconds: f64) {
        let open = self.desk.open.lock().unwrap();
        open.as_ref()
            .expect("the microphone is open")
            .hear(tone(seconds));
    }

    /// Tick until `done`: what leaves the frame lands on a later one.
    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        for _ in 0..2000 {
            if done(self) {
                return;
            }
            self.tick();
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("never {what}: {:?}", self.kinds());
    }

    fn is_open(&self) -> bool {
        self.desk.open.lock().unwrap().is_some()
    }

    /// Start, answer yes and wait for the microphone.
    fn listening(&mut self, max_seconds: Option<f64>) {
        voice::start(&self.app.engine, max_seconds).unwrap();
        self.until("asked", |room| !room.desk.asked.lock().unwrap().is_empty());
        self.answer(true);
        self.until("open", Self::is_open);
    }

    /// Speak, and wait for the game to hear it.
    fn heard(&mut self, seconds: f64) {
        self.speak(seconds);
        self.until("heard", |room| {
            room.kinds().last().is_some_and(|kind| kind == "started")
        });
    }

    fn kinds(&self) -> Vec<String> {
        self.said.iter().map(|said| text(said, "kind")).collect()
    }

    fn settled(&mut self, count: usize) {
        self.until("told", |room| room.said.len() >= count);
        for _ in 0..3 {
            self.tick();
        }
    }

    fn last(&self) -> Value {
        self.said.last().cloned().unwrap()
    }
}

fn entry(payload: &Value, key: &str) -> Value {
    let Value::Map(entries) = payload else {
        panic!("a payload is a map: {payload:?}");
    };
    let found = entries.iter().find(|(named, _)| named == key);
    found.map_or(Value::Nil, |(_, value)| value.clone())
}

fn text(payload: &Value, key: &str) -> String {
    match entry(payload, key) {
        Value::Str(text) => text,
        other => panic!("`{key}` is {other:?}"),
    }
}

fn bytes(payload: &Value) -> Vec<u8> {
    match entry(payload, "bytes") {
        Value::Bytes(bytes) => bytes,
        other => panic!("`bytes` is {other:?}"),
    }
}

#[test]
fn nothing_asks_for_the_microphone_before_a_script_starts_it() {
    let mut room = Room::new();
    for _ in 0..10 {
        room.tick();
    }
    assert!(room.desk.asked.lock().unwrap().is_empty());
    assert!(room.desk.opens.lock().unwrap().is_empty());
}

#[test]
fn a_start_without_a_reason_to_show_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    project(
        dir.path(),
        "[application]\nname = \"room\"\nmain_scene = \"main.toml\"\n",
    );
    let desk = Arc::new(Desk::default());
    let app = app_in(dir.path(), &desk);
    let refused = voice::start(&app.engine, None).unwrap_err().to_string();
    assert!(refused.contains("[voice] microphone_usage"), "{refused}");
    assert!(desk.asked.lock().unwrap().is_empty());
}

#[test]
fn what_was_said_comes_back_as_an_opus_clip() {
    let mut room = Room::new();
    room.listening(None);
    room.heard(1.5);
    assert_eq!(room.kinds(), ["started"]);

    voice::stop(&room.app.engine);
    room.settled(2);
    assert_eq!(room.kinds(), ["started", "stopped"]);
    assert!(!room.is_open(), "the microphone is closed");

    let stopped = room.last();
    let clip = bytes(&stopped);
    assert_eq!(text(&stopped, "type"), "audio/ogg");
    assert_eq!(entry(&stopped, "seconds"), Value::Num(1.5));
    assert!(clip.starts_with(b"OggS"));
    assert!(clip.len() < 12_000, "{} bytes for 1.5 s", clip.len());
}

#[test]
fn the_level_follows_the_voice_and_falls_to_nothing_when_it_stops() {
    let mut room = Room::new();
    room.listening(None);
    assert!(voice::level(&room.app.engine) < f32::EPSILON);
    room.heard(0.1);
    assert!((voice::level(&room.app.engine) - 0.5).abs() < 0.01);
    // A frame between two of the device's buffers hears nothing new.
    room.tick();
    assert!((voice::level(&room.app.engine) - 0.5).abs() < 0.01);

    voice::stop(&room.app.engine);
    room.settled(2);
    assert!(voice::level(&room.app.engine) < f32::EPSILON);
}

#[test]
fn a_clip_stops_by_itself_at_its_longest() {
    let mut room = Room::new();
    room.listening(Some(0.5));
    room.speak(2.0);
    room.settled(2);
    assert_eq!(room.kinds(), ["started", "stopped"]);
    assert_eq!(entry(&room.last(), "seconds"), Value::Num(0.5));
}

#[test]
fn a_person_who_says_no_is_told_once_and_nothing_opens() {
    let mut room = Room::new();
    voice::start(&room.app.engine, None).unwrap();
    voice::start(&room.app.engine, None).unwrap();
    assert_eq!(room.desk.asked.lock().unwrap().len(), 1, "asked once");
    room.answer(false);
    room.settled(1);
    assert_eq!(room.kinds(), ["denied"]);
    assert!(room.desk.opens.lock().unwrap().is_empty());
}

#[test]
fn a_stop_while_the_person_is_asked_ends_with_no_clip() {
    let mut room = Room::new();
    voice::start(&room.app.engine, None).unwrap();
    voice::stop(&room.app.engine);
    room.answer(true);
    room.settled(1);
    assert_eq!(room.kinds(), ["stopped"]);
    assert_eq!(entry(&room.last(), "bytes"), Value::Nil);
    assert!(room.desk.opens.lock().unwrap().is_empty());
}

#[test]
fn a_microphone_that_goes_away_or_will_not_open_is_device_lost() {
    let mut room = Room::new();
    room.listening(None);
    room.heard(0.2);
    let open = room.desk.open.lock().unwrap().clone().unwrap();
    open.lose("unplugged".into());
    drop(open);
    room.settled(2);
    assert_eq!(room.kinds(), ["started", "device_lost"]);
    assert_eq!(text(&room.last(), "message"), "unplugged");
    assert!(!room.is_open());

    *room.desk.refuses.lock().unwrap() = Some(Refusal::Lost("none".into()));
    voice::start(&room.app.engine, None).unwrap();
    room.answer(true);
    room.settled(3);
    assert_eq!(room.kinds()[2], "device_lost");
}

#[test]
fn a_microphone_that_never_says_a_thing_is_given_up_on() {
    let mut room = Room::new();
    room.listening(None);
    room.until("lost", |room| !room.said.is_empty());
    assert_eq!(room.kinds(), ["device_lost"]);
}

#[test]
fn a_start_right_after_a_stop_records_again() {
    let mut room = Room::new();
    room.listening(None);
    room.heard(0.2);
    voice::stop(&room.app.engine);
    room.listening(None);
    room.heard(0.3);
    voice::stop(&room.app.engine);
    room.settled(4);
    assert_eq!(room.kinds(), ["started", "stopped", "started", "stopped"]);
    assert_eq!(entry(&room.last(), "seconds"), Value::Num(0.3));
}

#[test]
fn a_chosen_microphone_is_the_one_opened() {
    let mut room = Room::new();
    assert_eq!(voice::devices(&room.app.engine), ["Desk"]);
    voice::set_device(&room.app.engine, "Desk");
    room.listening(None);
    assert_eq!(*room.desk.opens.lock().unwrap(), ["Desk"]);
}

#[test]
fn a_run_with_no_window_opens_no_microphone() {
    let mut room = Room::new();
    balaur_audio::without_device(&room.app.engine);
    voice::start(&room.app.engine, None).unwrap();
    room.settled(1);
    assert_eq!(room.kinds(), ["device_lost"]);
    assert!(room.desk.asked.lock().unwrap().is_empty());
}

#[test]
fn a_monkey_is_refused_the_microphone() {
    let mut room = Room::new();
    replay::hold_back(&room.app.engine);
    voice::start(&room.app.engine, None).unwrap();
    room.settled(1);
    assert_eq!(room.kinds(), ["denied"]);
    assert!(room.desk.asked.lock().unwrap().is_empty());
}

#[test]
fn an_open_microphone_keeps_a_sleeping_loop_awake() {
    let pends = |room: &Room| rest::pending_names(&room.app.engine).contains(&"voice");
    let mut room = Room::new();
    voice::start(&room.app.engine, None).unwrap();
    room.tick();
    assert!(!pends(&room), "the person's answer wakes it");
    room.answer(true);
    room.until("open", Room::is_open);
    room.heard(0.1);
    assert!(pends(&room));
    voice::stop(&room.app.engine);
    room.settled(2);
    assert!(!pends(&room));
}

// A replay is told the same things on the same ticks and handed a clip of
// the same length, while no microphone is asked for and no voice is kept.
#[test]
fn a_replay_is_told_the_same_and_holds_no_voice() {
    let mut room = Room::new();
    let path = room.dir.path().join("s.blr");
    replay::start_recording(&room.app.engine, &path, ".", "", true).unwrap();
    room.listening(None);
    room.heard(0.5);
    voice::stop(&room.app.engine);
    room.settled(2);
    replay::stop_recording(&room.app.engine, "stop").unwrap();
    let clip = bytes(&room.last());
    let kept = std::fs::read(&path).unwrap();
    assert!(!kept.windows(8).any(|at| at == b"OpusHead"));

    let mut again = Room::new();
    replay::begin(&again.app.engine, Session::read(&path).unwrap());
    replay::play(&again.app.engine);
    assert!(replay::is_playing(&again.app.engine));
    while replay::is_running(&again.app.engine) {
        again.app.advance(fixed_dt());
        again.note();
    }
    assert_eq!(again.kinds(), room.kinds());
    let replayed = bytes(&again.last());
    assert_eq!(replayed.len(), clip.len());
    assert!(replayed.iter().all(|byte| *byte == 0));
    assert!(again.desk.asked.lock().unwrap().is_empty());
}
