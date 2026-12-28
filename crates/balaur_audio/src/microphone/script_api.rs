//! `microphone.*`: the script bindings.

use anyhow::{Result, bail};
use balaur_core::Engine;
use balaur_core::handler::opt;
use balaur_script::{Effect, Module, Value};

use super::options::{Format, Options};
use crate::vocabulary::words::microphone as word;

const CANCEL: &str = "cancel";
const DEVICES: &str = "devices";
const LEVEL: &str = "level";
const PAUSE: &str = "pause";
const PERMISSION: &str = "permission";
const PITCH_HZ: &str = "pitch_hz";
const RESUME: &str = "resume";
const SAMPLE_RATE: &str = "sample_rate";
const SAMPLES: &str = "samples";
const SET_DEVICE: &str = "set_device";
const START: &str = "start";
const STOP: &str = "stop";

/// `microphone.*`. Declared against the neutral seam, so it works on any
/// backend.
pub(super) fn install_microphone_api(m: &mut Module<Engine>) {
    m.module_doc(
        "The microphone: `start` opens it and records until `stop`, a longest length or a silence, and `level`, `pitch_hz` and `samples` say what it hears meanwhile. A recording is Ogg Opus or WAV, whole at the end or in chunks as it grows, or nothing at all for a game that only listens. What happens is the `microphone` event, `events::listen(node, \"microphone\")`, whose `kind` is an `EVENT_*` constant: `started`, a `chunk` for each part, then `stopped`, `denied` or `device_lost`. The person is asked the first time `start` runs, with `[microphone] usage` as the reason. A session recorded for replay keeps what the script was told and never the sound.",
    );
    balaur_core::handler::install_event_kinds(
        m,
        &[
            word::STARTED,
            word::CHUNK,
            word::STOPPED,
            word::DENIED,
            word::DEVICE_LOST,
        ],
    );
    for (family, words) in [
        ("FORMAT", [word::OPUS, word::WAV, word::NONE]),
        ("PERMISSION", [word::GRANTED, word::DENIED, word::UNASKED]),
    ] {
        for word in words {
            let name = format!("{family}_{}", word.to_uppercase());
            m.constant(&name, Value::text(word));
        }
    }
    m.records(&[(
        "StartOptions",
        "{ format: string?, max_seconds: float?, silence_seconds: float?, silence_level: float?, chunk_seconds: float?, channels: int?, sample_rate_hz: int?, bits_per_second: int? }",
        "How a recording goes. `format` is a `FORMAT_*` constant: `opus` unless said, `wav` for sixteen-bit samples, `none` to only listen. It ends at `stop`, after `max_seconds`, or after `silence_seconds` quieter than `silence_level` (0.02 unless said) once there was a sound. `chunk_seconds` hands it over in parts about that long, which joined are the file. `channels` is 1 unless 2 is asked for, `sample_rate_hz` the microphone's own unless said (Opus takes 8000, 12000, 16000, 24000 and 48000), and `bits_per_second` Opus's size, 32000 unless said: plenty for speech, while music wants 96000 or more.",
    )]);
    install_recording_api(m);
    install_listening_api(m);
}

fn install_recording_api(m: &mut Module<Engine>) {
    m.describe(&[
        (START, &[], "(options: microphone::StartOptions?)", "Open the microphone and record. The first call asks the person; `started` comes once it hears. Every call ends in one `stopped`, `denied` or `device_lost`. Nothing happens while one is already open. An error without `[microphone] usage`."),
        (STOP, &[], "()", "Close the microphone. `stopped` follows with the recording: its `bytes`, their media `type` and its `seconds`. `bytes` is nil when it heard nothing, when nothing is kept, and when the chunks had it all."),
        (CANCEL, &[], "()", "Close the microphone and forget the recording. `stopped` follows with no `bytes`."),
        (PAUSE, &[], "()", "Leave out what the microphone hears until `resume`. It stays open, and `level` reads 0."),
        (RESUME, &[], "()", "Go on with a recording `pause` held."),
    ]);
    m.function(START, |eng: &Engine, options: Option<Value>| {
        super::start(eng, options_of(options.as_ref())?)
    })
    .effect(Effect::External);
    m.function(STOP, |eng: &Engine, ()| {
        super::stop(eng);
        Ok(())
    })
    .effect(Effect::External);
    m.function(CANCEL, |eng: &Engine, ()| {
        super::cancel(eng);
        Ok(())
    })
    .effect(Effect::External);
    m.function(PAUSE, |eng: &Engine, ()| {
        super::set_paused(eng, true);
        Ok(())
    })
    .effect(Effect::External);
    m.function(RESUME, |eng: &Engine, ()| {
        super::set_paused(eng, false);
        Ok(())
    })
    .effect(Effect::External);
}

fn install_listening_api(m: &mut Module<Engine>) {
    m.describe(&[
        (LEVEL, &[], "() -> float", "The loudest the microphone heard since the last frame, 0 to 1, as the wave's height: speech close by is 0.1 to 0.5. 0 with none open."),
        (PITCH_HZ, &[], "() -> float?", "The note being sung, hummed or played, 60 to 1600 hertz: 440 is the A above middle C. Nil for quiet, noise and a voice with no tone."),
        (SAMPLES, &[], "(count: int) -> [float]", "The newest `count` samples heard, oldest first, -1 to 1, one channel, a second of them at most: what a waveform is drawn from. A replay reads zeros, so a rule goes by `level` or `pitch_hz`."),
        (SAMPLE_RATE, &[], "() -> int", "How many of `samples` are a second: the microphone's own rate. 0 with none open."),
        (PERMISSION, &[], "() -> string", "Whether the game may record, as a `PERMISSION_*` constant, asking nobody. `unasked` also stands for a system that does not say: Android before a yes, and a page's first call."),
        (DEVICES, &[], "() -> [string]", "Every microphone's name, as `set_device` takes it. Empty when the system lists none, and an iPhone's own is one name. A page lists them once the person said yes."),
        (SET_DEVICE, &[], "(name: string)", "The microphone the next `start` opens, by a name `devices` lists. Empty, or one that is not connected, is the system's own."),
    ]);
    m.function(LEVEL, |eng: &Engine, ()| Ok(super::level(eng)))
        .effect(Effect::Reads);
    m.function(PITCH_HZ, |eng: &Engine, ()| {
        Ok(super::pitch_hz(eng).map_or(Value::Nil, |hz| Value::Num(f64::from(hz))))
    })
    .effect(Effect::Reads);
    m.function(SAMPLES, |eng: &Engine, count: i64| {
        let count = usize::try_from(count).unwrap_or_default();
        let samples = super::samples(eng, count).into_iter();
        Ok(Value::List(
            samples
                .map(|sample| Value::Num(f64::from(sample)))
                .collect(),
        ))
    })
    .effect(Effect::Reads);
    m.function(SAMPLE_RATE, |eng: &Engine, ()| {
        Ok(i64::from(super::sample_rate(eng)))
    })
    .effect(Effect::Reads);
    m.function(PERMISSION, |eng: &Engine, ()| {
        Ok(Value::Str(super::permission(eng)))
    })
    .effect(Effect::Reads);
    m.function(DEVICES, |eng: &Engine, ()| {
        Ok(Value::List(
            super::devices(eng).into_iter().map(Value::text).collect(),
        ))
    })
    .effect(Effect::Reads);
    m.function(SET_DEVICE, |eng: &Engine, name: &str| {
        super::set_device(eng, name);
        Ok(())
    })
    .effect(Effect::External);
}

/// `microphone::StartOptions` read, what it leaves out as it is by default.
fn options_of(said: Option<&Value>) -> Result<Options> {
    let mut options = Options::default();
    if let Some(value) = given(said, word::FORMAT) {
        let Value::Str(named) = value else {
            bail!("`{}` is a FORMAT_* constant", word::FORMAT);
        };
        options.format = Format::named(named)?;
    }
    options.max_seconds = number(said, word::MAX_SECONDS)?;
    options.chunk_seconds = number(said, word::CHUNK_SECONDS)?;
    options.silence_seconds = number(said, word::SILENCE_SECONDS)?;
    if let Some(level) = number(said, word::SILENCE_LEVEL)? {
        options.silence_level = level as f32;
    }
    if let Some(channels) = whole(said, word::CHANNELS)? {
        options.channels = u16::try_from(channels).unwrap_or(u16::MAX);
    }
    options.sample_rate_hz = whole(said, word::SAMPLE_RATE_HZ)?;
    if let Some(bits) = whole(said, word::BITS_PER_SECOND)? {
        options.bits_per_second = bits;
    }
    Ok(options)
}

fn given<'a>(said: Option<&'a Value>, key: &str) -> Option<&'a Value> {
    opt(said, key).filter(|value| !matches!(value, Value::Nil))
}

fn number(said: Option<&Value>, key: &str) -> Result<Option<f64>> {
    match given(said, key) {
        None => Ok(None),
        Some(Value::Int(whole)) => Ok(Some(*whole as f64)),
        Some(Value::Num(number)) => Ok(Some(*number)),
        Some(other) => bail!("`{key}` is a number, not a {}", other.type_name()),
    }
}

/// A whole number, one past what a `u32` holds as its most: every check on it
/// is a range far below that.
fn whole(said: Option<&Value>, key: &str) -> Result<Option<u32>> {
    match given(said, key) {
        None => Ok(None),
        Some(Value::Int(whole)) if *whole >= 0 => {
            Ok(Some(u32::try_from(*whole).unwrap_or(u32::MAX)))
        }
        Some(Value::Int(whole)) => bail!("`{key}` is 0 or more, not {whole}"),
        Some(other) => bail!("`{key}` is a whole number, not a {}", other.type_name()),
    }
}
