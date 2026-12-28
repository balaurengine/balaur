//! `voice.*`: the script bindings.

use anyhow::bail;
use balaur_core::Engine;
use balaur_core::handler::opt;
use balaur_script::{Effect, Module, Value};

use crate::vocabulary::words::voice as word;

const DEVICES: &str = "devices";
const LEVEL: &str = "level";
const SET_DEVICE: &str = "set_device";
const START: &str = "start";
const STOP: &str = "stop";

/// `voice.*`. Declared against the neutral seam, so it works on any backend.
pub(super) fn install_voice_api(m: &mut Module<Engine>) {
    m.module_doc(
        "The microphone: `start` records a short clip of speech, `level` says how loud it is while it does, and `stop` ends it. What happens is the `voice` event, `events::listen(node, \"voice\")`, whose `kind` is an `EVENT_*` constant: `started`, then `stopped` with the clip, `denied` or `device_lost`. The person is asked the first time `start` runs, with `[voice] microphone_usage` as the reason. A page opens no microphone yet, and answers `device_lost`.",
    );
    balaur_core::handler::install_event_kinds(
        m,
        &[
            word::STARTED,
            word::STOPPED,
            word::DENIED,
            word::DEVICE_LOST,
        ],
    );
    m.records(&[(
        "StartOptions",
        "{ max_seconds: float? }",
        "How long the clip may run before it stops by itself: 10 seconds unless `max_seconds` says otherwise, 60 at most.",
    )]);
    m.describe(&[
        (START, &[], "(options: voice::StartOptions?)", "Open the microphone and record. The first call asks the person; `started` comes once it hears. Every call ends in one `stopped`, `denied` or `device_lost`. Nothing happens while one is already open. An error without `[voice] microphone_usage`."),
        (STOP, &[], "()", "Close the microphone. `stopped` follows with the clip as Ogg Opus, one channel, some 4 KB a second: `bytes`, `type` (`audio/ogg`) and `seconds`. `bytes` is nil when it heard nothing, as when the person was still being asked. A recording of the session keeps the clip's length and never the voice."),
        (LEVEL, &[], "() -> float", "The loudest the microphone heard since the last frame, 0 to 1, as the wave's height: speech close by is 0.1 to 0.5. 0 with none open."),
        (DEVICES, &[], "() -> [string]", "Every microphone's name, as `set_device` takes it. Empty when the system lists none, and an iPhone's own is one name."),
        (SET_DEVICE, &[], "(name: string)", "The microphone the next `start` opens, by a name `devices` lists. Empty, or one that is not connected, is the system's own."),
    ]);
    m.function(START, |eng: &Engine, options: Option<Value>| {
        let max_seconds = match opt(options.as_ref(), word::MAX_SECONDS) {
            None | Some(Value::Nil) => None,
            Some(value) => match number(value) {
                Some(seconds) => Some(seconds),
                None => bail!(
                    "`max_seconds` is a number of seconds, not a {}",
                    value.type_name()
                ),
            },
        };
        super::start(eng, max_seconds)
    })
    .effect(Effect::External);
    m.function(STOP, |eng: &Engine, ()| {
        super::stop(eng);
        Ok(())
    })
    .effect(Effect::External);
    m.function(LEVEL, |eng: &Engine, ()| Ok(super::level(eng)))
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

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Int(whole) => Some(*whole as f64),
        Value::Num(number) => Some(*number),
        _ => None,
    }
}
