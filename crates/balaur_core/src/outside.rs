//! What a script reads from outside the run: the user data directory, the
//! environment, the machine (`engine::device`) and how long its boot took
//! (`engine::boot_phases`). A recording keeps each answer, in its header for the frame it
//! opened in and in the frame that read it after, and a replay answers with
//! the recorded one, wherever and on whatever machine it runs.

use crate::Engine;
use crate::replay;

/// The replay source and setup the answers travel under.
pub(crate) const OUTSIDE: &str = "outside";
const DATA_HOME: &str = "data_home";
const ENVIRONMENT: &str = "environment/";
pub(crate) const DEVICE: &str = "device";
pub(crate) const BOOT_PHASES: &str = "boot_phases";

/// Every answer read while recording, or restored from a recording, by key;
/// and the ones the open recording's next frame has not carried yet.
#[derive(Default)]
pub(crate) struct Answers {
    held: serde_json::Map<String, serde_json::Value>,
    fresh: serde_json::Map<String, serde_json::Value>,
}

/// `engine::user_data_directory()`: a replay's recorded answer, else `read`'s.
pub(crate) fn data_directory(eng: &Engine, read: impl FnOnce() -> String) -> String {
    let value = answer(eng, DATA_HOME, || serde_json::Value::String(read()));
    value.as_str().map(str::to_string).unwrap_or_default()
}

/// `engine::environment(name)`, on the same terms.
pub(crate) fn environment(
    eng: &Engine,
    name: &str,
    read: impl FnOnce() -> Option<String>,
) -> Option<String> {
    let key = format!("{ENVIRONMENT}{name}");
    let value = answer(eng, &key, || {
        read().map_or(serde_json::Value::Null, Into::into)
    });
    value.as_str().map(str::to_string)
}

/// `engine::device()`, on the same terms: a replay on another machine reads
/// the recorded one's.
pub(crate) fn device(
    eng: &Engine,
    read: impl FnOnce() -> balaur_script::Value,
) -> balaur_script::Value {
    table(eng, DEVICE, read)
}

/// `engine::boot_phases()`, on the same terms: a replay's boot took its own
/// time, and reads the recorded boot's.
pub(crate) fn boot_phases(
    eng: &Engine,
    read: impl FnOnce() -> balaur_script::Value,
) -> balaur_script::Value {
    table(eng, BOOT_PHASES, read)
}

// A script value kept as its JSON: a value JSON cannot hold reads as nil.
fn table(
    eng: &Engine,
    key: &str,
    read: impl FnOnce() -> balaur_script::Value,
) -> balaur_script::Value {
    let value = answer(eng, key, || {
        crate::file_api::to_json(&read()).unwrap_or(serde_json::Value::Null)
    });
    crate::file_api::from_json(&value).unwrap_or(balaur_script::Value::Nil)
}

fn answer(eng: &Engine, key: &str, read: impl FnOnce() -> serde_json::Value) -> serde_json::Value {
    let Some(answers) = eng.try_resource::<Answers>() else {
        return read();
    };
    if replay::is_playing(eng)
        && let Some(recorded) = answers.borrow().held.get(key)
    {
        return recorded.clone();
    }
    let value = read();
    let recording = eng
        .try_resource::<replay::Recording>()
        .is_some_and(|recording| recording.borrow().0.is_some());
    if recording && answers.borrow().held.get(key) != Some(&value) {
        let mut answers = answers.borrow_mut();
        answers.held.insert(key.to_string(), value.clone());
        answers.fresh.insert(key.to_string(), value.clone());
    }
    // The frame a recording opens in is not recorded, and `init` reads there.
    if recording && replay::opened_this_tick(eng) {
        replay::amend_setup(eng, OUTSIDE, capture_all(eng));
    }
    value
}

/// What this frame read for the first time, for its recorded frame.
pub(crate) fn capture_fresh(eng: &Engine) -> serde_json::Value {
    let fresh = std::mem::take(&mut eng.resource::<Answers>().borrow_mut().fresh);
    serde_json::Value::Object(fresh)
}

/// Every answer so far, for a recording's header.
pub(crate) fn capture_all(eng: &Engine) -> serde_json::Value {
    serde_json::Value::Object(eng.resource::<Answers>().borrow().held.clone())
}

/// Put recorded answers back, over what earlier frames restored.
pub(crate) fn restore(eng: &Engine, value: &serde_json::Value) {
    if let Some(recorded) = value.as_object().cloned() {
        eng.resource::<Answers>().borrow_mut().held.extend(recorded);
    }
}
