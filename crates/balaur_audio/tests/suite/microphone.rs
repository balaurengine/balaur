//! The microphone, from a stand-in: what a script is told, and the clip.

use std::path::Path;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use balaur_audio::AudioPlugin;
use balaur_audio::microphone::{
    self, Capture, Format, MICROPHONE_EVENT, MicrophoneState, Opened, Options, Permission, Refusal,
    Take,
};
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
    fn permission(&self) -> Permission {
        Permission::Unasked
    }

    fn ask(&self, reply: Sender<bool>) {
        self.0.asked.lock().unwrap().push(reply);
    }

    fn open(&self, device: &str, take: &Arc<Take>, reply: Sender<Result<Opened, Refusal>>) {
        self.0.opens.lock().unwrap().push(device.to_string());
        if let Some(refusal) = self.0.refuses.lock().unwrap().take() {
            let _ = reply.send(Err(refusal));
            return;
        }
        take.begin(RATE);
        *self.0.open.lock().unwrap() = Some(take.clone());
        let _ = reply.send(Ok(Box::new(Held(self.0.clone()))));
    }

    fn devices(&self) -> Vec<String> {
        vec!["Desk".into()]
    }
}

/// A tone `seconds` long at `hz`, as loud as `loud`, from both sides.
fn tone(seconds: f64, hz: f64, loud: f64) -> impl Iterator<Item = [f32; 2]> {
    let count = (seconds * f64::from(RATE)).round() as u32;
    (0..count).map(move |at| {
        let turn = hz * f64::from(at) / f64::from(RATE);
        [(loud * libm::sin(turn * std::f64::consts::TAU)) as f32; 2]
    })
}

struct Room {
    app: App,
    desk: Arc<Desk>,
    said: Vec<Value>,
    dir: tempfile::TempDir,
}

const PROJECT: &str = "[application]\nname = \"room\"\nmain_scene = \"main.toml\"\n\n[microphone]\nusage = \"To hear you.\"\n";

fn project(dir: &Path, manifest: &str) {
    std::fs::write(dir.join("project.toml"), manifest).unwrap();
    std::fs::write(dir.join("main.toml"), "").unwrap();
}

fn app_in(dir: &Path, desk: &Arc<Desk>) -> App {
    let mut app = App::new(AppConfig::bare(dir.to_path_buf())).unwrap();
    balaur_plugin::load(&mut app, &mut AudioPlugin).unwrap();
    app.load_project().unwrap();
    app.engine
        .resource::<MicrophoneState>()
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
            .extend(events::delivered(&self.app.engine, MICROPHONE_EVENT));
    }

    /// Answer for the person.
    fn answer(&self, allowed: bool) {
        for reply in self.desk.asked.lock().unwrap().drain(..) {
            let _ = reply.send(allowed);
        }
    }

    /// The microphone hears a loud tone, as loud as speech close by.
    fn speak(&self, seconds: f64) {
        self.sound(tone(seconds, 440.0, 0.5));
    }

    fn sound(&self, heard: impl Iterator<Item = [f32; 2]>) {
        let open = self.desk.open.lock().unwrap();
        open.as_ref().expect("the microphone is open").hear(heard);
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
    fn listening(&mut self, options: Options) {
        microphone::start(&self.app.engine, options).unwrap();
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

    /// Every chunk joined, and how long they say they are.
    fn chunks(&self) -> (Vec<u8>, f64) {
        let chunks = self
            .said
            .iter()
            .filter(|said| text(said, "kind") == "chunk");
        chunks.fold((Vec::new(), 0.0), |(mut all, seconds), chunk| {
            all.extend(bytes(chunk));
            let Value::Num(more) = entry(chunk, "seconds") else {
                panic!("a chunk says its length");
            };
            (all, seconds + more)
        })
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
    let refused = microphone::start(&app.engine, Options::default())
        .unwrap_err()
        .to_string();
    assert!(refused.contains("[microphone] usage"), "{refused}");
    assert!(desk.asked.lock().unwrap().is_empty());
}

#[test]
fn what_was_said_comes_back_as_an_opus_clip() {
    let mut room = Room::new();
    room.listening(Options::default());
    room.heard(1.5);
    assert_eq!(room.kinds(), ["started"]);

    microphone::stop(&room.app.engine);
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
    room.listening(Options::default());
    assert!(microphone::level(&room.app.engine) < f32::EPSILON);
    room.heard(0.1);
    assert!((microphone::level(&room.app.engine) - 0.5).abs() < 0.01);
    // A frame between two of the device's buffers hears nothing new.
    room.tick();
    assert!((microphone::level(&room.app.engine) - 0.5).abs() < 0.01);

    microphone::stop(&room.app.engine);
    room.settled(2);
    assert!(microphone::level(&room.app.engine) < f32::EPSILON);
}

#[test]
fn a_clip_stops_by_itself_at_its_longest() {
    let mut room = Room::new();
    room.listening(Options {
        max_seconds: Some(0.5),
        ..Options::default()
    });
    room.speak(2.0);
    room.settled(2);
    assert_eq!(room.kinds(), ["started", "stopped"]);
    assert_eq!(entry(&room.last(), "seconds"), Value::Num(0.5));
}

#[test]
fn a_person_who_says_no_is_told_once_and_nothing_opens() {
    let mut room = Room::new();
    microphone::start(&room.app.engine, Options::default()).unwrap();
    microphone::start(&room.app.engine, Options::default()).unwrap();
    assert_eq!(room.desk.asked.lock().unwrap().len(), 1, "asked once");
    room.answer(false);
    room.settled(1);
    assert_eq!(room.kinds(), ["denied"]);
    assert!(room.desk.opens.lock().unwrap().is_empty());
}

#[test]
fn a_stop_while_the_person_is_asked_ends_with_no_clip() {
    let mut room = Room::new();
    microphone::start(&room.app.engine, Options::default()).unwrap();
    microphone::stop(&room.app.engine);
    room.answer(true);
    room.settled(1);
    assert_eq!(room.kinds(), ["stopped"]);
    assert_eq!(entry(&room.last(), "bytes"), Value::Nil);
    assert!(room.desk.opens.lock().unwrap().is_empty());
}

#[test]
fn a_microphone_that_goes_away_or_will_not_open_is_device_lost() {
    let mut room = Room::new();
    room.listening(Options::default());
    room.heard(0.2);
    let open = room.desk.open.lock().unwrap().clone().unwrap();
    open.lose("unplugged".into());
    drop(open);
    room.settled(2);
    assert_eq!(room.kinds(), ["started", "device_lost"]);
    assert_eq!(text(&room.last(), "message"), "unplugged");
    // What was said until then is not lost with it.
    assert_eq!(entry(&room.last(), "seconds"), Value::Num(0.2));
    assert!(bytes(&room.last()).starts_with(b"OggS"));
    assert!(!room.is_open());

    *room.desk.refuses.lock().unwrap() = Some(Refusal::Lost("none".into()));
    microphone::start(&room.app.engine, Options::default()).unwrap();
    room.answer(true);
    room.settled(3);
    assert_eq!(room.kinds()[2], "device_lost");
}

#[test]
fn a_microphone_that_never_says_a_thing_is_given_up_on() {
    let mut room = Room::new();
    room.listening(Options::default());
    room.until("lost", |room| !room.said.is_empty());
    assert_eq!(room.kinds(), ["device_lost"]);
}

#[test]
fn a_start_right_after_a_stop_records_again() {
    let mut room = Room::new();
    room.listening(Options::default());
    room.heard(0.2);
    microphone::stop(&room.app.engine);
    room.listening(Options::default());
    room.heard(0.3);
    microphone::stop(&room.app.engine);
    room.settled(4);
    assert_eq!(room.kinds(), ["started", "stopped", "started", "stopped"]);
    assert_eq!(entry(&room.last(), "seconds"), Value::Num(0.3));
}

#[test]
fn a_chosen_microphone_is_the_one_opened() {
    let mut room = Room::new();
    assert_eq!(microphone::devices(&room.app.engine), ["Desk"]);
    microphone::set_device(&room.app.engine, "Desk");
    room.listening(Options::default());
    assert_eq!(*room.desk.opens.lock().unwrap(), ["Desk"]);
}

#[test]
fn a_run_with_no_window_opens_no_microphone() {
    let mut room = Room::new();
    balaur_audio::without_device(&room.app.engine);
    microphone::start(&room.app.engine, Options::default()).unwrap();
    room.settled(1);
    assert_eq!(room.kinds(), ["device_lost"]);
    assert!(room.desk.asked.lock().unwrap().is_empty());
}

#[test]
fn a_monkey_is_refused_the_microphone() {
    let mut room = Room::new();
    replay::hold_back(&room.app.engine);
    microphone::start(&room.app.engine, Options::default()).unwrap();
    room.settled(1);
    assert_eq!(room.kinds(), ["denied"]);
    assert!(room.desk.asked.lock().unwrap().is_empty());
}

#[test]
fn an_open_microphone_keeps_a_sleeping_loop_awake() {
    let pends = |room: &Room| rest::pending_names(&room.app.engine).contains(&"microphone");
    let mut room = Room::new();
    microphone::start(&room.app.engine, Options::default()).unwrap();
    room.tick();
    assert!(!pends(&room), "the person's answer wakes it");
    room.answer(true);
    room.until("open", Room::is_open);
    room.heard(0.1);
    assert!(pends(&room));
    microphone::stop(&room.app.engine);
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
    room.listening(Options::default());
    room.heard(0.5);
    microphone::stop(&room.app.engine);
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

/// What a WAV file's header says: channels, rate, and bytes of samples.
fn wav(file: &[u8]) -> (u16, u32, u32) {
    assert!(file.starts_with(b"RIFF") && file[8..].starts_with(b"WAVEfmt "));
    let long = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap());
    let channels = u16::from_le_bytes(file[22..24].try_into().unwrap());
    (channels, long(24), long(40))
}

/// How long an Opus file plays: the clock on its last page, less what its
/// header says to skip. Every page has to follow the one before.
fn opus_seconds(file: &[u8]) -> f64 {
    let pages: Vec<usize> = (0..file.len() - 4)
        .filter(|at| file[*at..].starts_with(b"OggS"))
        .collect();
    for (number, at) in pages.iter().enumerate() {
        let said = u32::from_le_bytes(file[at + 18..at + 22].try_into().unwrap());
        assert_eq!(said as usize, number, "a page is missing");
    }
    let last = *pages.last().unwrap();
    assert_eq!(file[last + 5] & 4, 4, "the last page ends the file");
    let clock = u64::from_le_bytes(file[last + 6..last + 14].try_into().unwrap());
    let head = file.windows(8).position(|at| at == b"OpusHead").unwrap();
    let skipped = u16::from_le_bytes(file[head + 10..head + 12].try_into().unwrap());
    (clock - u64::from(skipped)) as f64 / 48_000.0
}

#[test]
fn a_recording_runs_until_it_is_stopped() {
    let mut room = Room::new();
    room.listening(Options {
        format: Format::Wav,
        ..Options::default()
    });
    for _ in 0..100 {
        room.speak(1.0);
        room.tick();
    }
    assert_eq!(room.kinds(), ["started"]);
    microphone::stop(&room.app.engine);
    room.settled(2);
    assert_eq!(entry(&room.last(), "seconds"), Value::Num(100.0));
}

#[test]
fn a_wav_is_at_the_rate_and_channels_it_was_asked_for() {
    let mut room = Room::new();
    room.listening(Options {
        format: Format::Wav,
        channels: 2,
        sample_rate_hz: Some(16_000),
        ..Options::default()
    });
    room.heard(0.5);
    microphone::stop(&room.app.engine);
    room.settled(2);
    let file = bytes(&room.last());
    assert_eq!(text(&room.last(), "type"), "audio/wav");
    assert_eq!(wav(&file), (2, 16_000, 32_000));
    assert_eq!(file.len(), 32_044);
}

#[test]
fn chunks_joined_are_the_file() {
    for format in [Format::Opus, Format::Wav] {
        let mut room = Room::new();
        room.listening(Options {
            format,
            chunk_seconds: Some(0.5),
            ..Options::default()
        });
        for _ in 0..22 {
            room.speak(0.1);
            room.tick();
        }
        let early = |room: &Room| room.kinds().iter().filter(|kind| *kind == "chunk").count();
        room.until("chunked", |room| early(room) == 4);
        microphone::stop(&room.app.engine);
        room.until("stopped", |room| room.kinds().last().unwrap() == "stopped");
        assert_eq!(early(&room), 5, "{format:?}: the rest is the last one");
        assert_eq!(entry(&room.last(), "bytes"), Value::Nil);
        let (file, seconds) = room.chunks();
        assert!((seconds - 2.2).abs() < 0.001, "{format:?}: {seconds}");
        if format == Format::Wav {
            assert_eq!(file.len(), 44 + 2 * 105_600);
        } else {
            assert!((opus_seconds(&file) - 2.2).abs() < 0.001);
        }
    }
}

#[test]
fn listening_alone_keeps_nothing() {
    let mut room = Room::new();
    room.listening(Options {
        format: Format::None,
        ..Options::default()
    });
    room.heard(0.5);
    assert!(microphone::level(&room.app.engine) > 0.4);
    microphone::stop(&room.app.engine);
    room.settled(2);
    assert_eq!(entry(&room.last(), "bytes"), Value::Nil);
    assert_eq!(entry(&room.last(), "seconds"), Value::Num(0.5));
}

#[test]
fn what_is_heard_while_paused_is_left_out() {
    let mut room = Room::new();
    room.listening(Options::default());
    room.heard(0.5);
    microphone::set_paused(&room.app.engine, true);
    room.speak(3.0);
    room.tick();
    assert!(microphone::level(&room.app.engine) < f32::EPSILON);
    microphone::set_paused(&room.app.engine, false);
    room.speak(0.25);
    room.tick();
    microphone::stop(&room.app.engine);
    room.settled(2);
    assert_eq!(entry(&room.last(), "seconds"), Value::Num(0.75));
}

#[test]
fn a_cancelled_recording_is_forgotten() {
    let mut room = Room::new();
    room.listening(Options::default());
    room.heard(0.5);
    microphone::cancel(&room.app.engine);
    room.settled(2);
    assert_eq!(room.kinds(), ["started", "stopped"]);
    assert_eq!(entry(&room.last(), "bytes"), Value::Nil);
    assert!(!room.is_open());
}

#[test]
fn a_silence_ends_it_once_there_was_a_sound() {
    let mut room = Room::new();
    room.listening(Options {
        silence_seconds: Some(0.5),
        ..Options::default()
    });
    // A quiet room, before a word is said.
    room.sound(tone(3.0, 100.0, 0.005));
    room.tick();
    room.speak(0.5);
    room.sound(tone(0.4, 100.0, 0.005));
    room.tick();
    // A pause between words is shorter.
    room.speak(0.5);
    room.tick();
    assert_eq!(room.kinds(), ["started"]);
    room.sound(tone(0.5, 100.0, 0.005));
    room.settled(2);
    assert_eq!(room.kinds(), ["started", "stopped"]);
    let Value::Num(seconds) = entry(&room.last(), "seconds") else {
        panic!("a recording has a length");
    };
    assert!((seconds - 4.9).abs() < 0.001, "{seconds}");
}

#[test]
fn the_newest_samples_and_their_note_are_there_to_read() {
    let mut room = Room::new();
    assert_eq!(microphone::sample_rate(&room.app.engine), 0);
    assert_eq!(microphone::pitch_hz(&room.app.engine), None);
    room.listening(Options::default());
    room.sound(tone(1.5, 330.0, 0.3));
    room.until("heard", |room| !room.said.is_empty());
    let eng = &room.app.engine;
    assert_eq!(microphone::sample_rate(eng), RATE);
    assert_eq!(microphone::samples(eng, 512).len(), 512);
    // A second is all that is kept.
    assert_eq!(microphone::samples(eng, 1_000_000).len(), RATE as usize);
    let note = microphone::pitch_hz(eng).expect("a tone is a note");
    assert!((note - 330.0).abs() < 1.0, "{note}");
}

#[test]
fn options_no_recording_can_have_are_refused_by_name() {
    let room = Room::new();
    for (options, named) in [
        (
            Options {
                max_seconds: Some(0.0),
                ..Options::default()
            },
            "max_seconds",
        ),
        (
            Options {
                channels: 3,
                ..Options::default()
            },
            "channels",
        ),
        (
            Options {
                sample_rate_hz: Some(44_100),
                ..Options::default()
            },
            "sample_rate_hz",
        ),
        (
            Options {
                bits_per_second: 1,
                ..Options::default()
            },
            "bits_per_second",
        ),
        (
            Options {
                chunk_seconds: Some(0.01),
                ..Options::default()
            },
            "chunk_seconds",
        ),
    ] {
        let refused = microphone::start(&room.app.engine, options).unwrap_err();
        assert!(refused.to_string().contains(named), "{refused}");
    }
    assert!(room.desk.asked.lock().unwrap().is_empty());
}

#[test]
fn the_permission_is_read_without_asking() {
    let room = Room::new();
    assert_eq!(microphone::permission(&room.app.engine), "unasked");
    assert!(room.desk.asked.lock().unwrap().is_empty());
}
