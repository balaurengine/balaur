//! Whether the device has a network, by the OS's own word: `device::network()`
//! and the `network_changed` event when it changes.
//!
//! Each OS says it through a callback, never asked on a timer: Network
//! framework's path monitor on Apple (`balaur_apple`), the connectivity
//! service's default-network callback on Android (`Connectivity.java`), the
//! page's `online` and `offline` events in a browser (`web.rs`), Windows'
//! connectivity hint and Linux's route socket (`desktop_network.rs`, not yet
//! run on either). Elsewhere it stays `unknown`. A watcher's word is an arrival under request 0 on the
//! platform's channel, so it is recorded and a replay hears it again.
//!
//! A test names `"device.network": "online"` or `"offline"` in its stand-ins:
//! the OS's word is then not heard, and `device::stand_in_network` moves it.

use balaur_core::Engine;
use balaur_script::{Effect, Module, Value};

use crate::{PlatformEvent, PlatformState};

/// What the device says from no node when its network came or went, with
/// `{ online }`.
pub const NETWORK_CHANGED: &str = "network_changed";

/// The `kind` of a watcher's arrival, and the call a stand-in names.
pub const NETWORK: &str = "network";

pub const ONLINE: &str = "online";
pub const OFFLINE: &str = "offline";
pub const UNKNOWN: &str = "unknown";

const STAND_IN_NETWORK: &str = "stand_in_network";
/// What marks an arrival as a stand-in's, which a test's run hears alone.
const STAND_IN: &str = "stand_in";

/// What a watcher hands the channel when the OS says the network is `online`
/// or not.
#[must_use]
pub fn arrival(online: bool) -> PlatformEvent {
    PlatformEvent::Answer {
        request: 0,
        answer: serde_json::json!({ crate::KIND: NETWORK, ONLINE: online }),
    }
}

/// The word `answer` brings, when it is a network arrival this run hears:
/// with a stand-in named, only the stand-in's.
pub(crate) fn heard(eng: &Engine, answer: &serde_json::Value) -> Option<bool> {
    if answer.get(crate::KIND).and_then(serde_json::Value::as_str) != Some(NETWORK) {
        return None;
    }
    let from_stand_in = answer.get(STAND_IN).is_some();
    if from_stand_in != stand_in_named(eng) {
        return None;
    }
    answer.get(ONLINE).and_then(serde_json::Value::as_bool)
}

fn stand_in_named(eng: &Engine) -> bool {
    crate::stand_in(eng, crate::device::DEVICE, NETWORK).is_some()
}

/// What the stand-ins say at boot: `Some` when they name the network.
pub(crate) fn stand_in_at_boot(eng: &Engine) -> Option<bool> {
    let named = crate::stand_in(eng, crate::device::DEVICE, NETWORK)??;
    Some(named.as_str() != Some(OFFLINE))
}

pub(crate) fn word(online: Option<bool>) -> &'static str {
    match online {
        Some(true) => ONLINE,
        Some(false) => OFFLINE,
        None => UNKNOWN,
    }
}

pub(crate) fn changed_value(online: bool) -> Value {
    Value::Map(vec![(ONLINE.to_string(), Value::Bool(online))])
}

pub(crate) fn install(m: &mut Module<Engine>) {
    for word in [ONLINE, OFFLINE, UNKNOWN] {
        m.constant(
            &format!("NETWORK_{}", word.to_ascii_uppercase()),
            Value::Str(word.into()),
        );
    }
    m.describe(&[
        (
            NETWORK,
            &[],
            "() -> string",
            "Whether the device has a network, as the OS last said: `online`, `offline`, or `unknown` before it said or where no watcher runs. `network_changed` says each change, with `{ online }`. The OS's word, not the server's: a network can be up and lead nowhere, which a request's `cause` tells.",
        ),
        (
            STAND_IN_NETWORK,
            &[],
            "(online: bool)",
            "Move the network a test's stand-ins named (`\"device.network\"`), as the OS would: `network_changed` follows. Refused in a run whose stand-ins do not name it.",
        ),
    ]);
    m.function(NETWORK, |eng: &Engine, ()| {
        Ok(Value::Str(word(online(eng)).into()))
    })
    .effect(Effect::Reads);
    m.function(STAND_IN_NETWORK, |eng: &Engine, online: bool| {
        stand_in(eng, online)
    })
    .effect(Effect::Changes);
}

/// Whether the device has a network, as the OS last said; `None` before it
/// said, or where no watcher runs.
#[must_use]
pub fn online(eng: &Engine) -> Option<bool> {
    eng.try_resource::<PlatformState>()?.borrow().network
}

/// Move the network a test's stand-ins named, as the OS would.
///
/// # Errors
/// When the run's stand-ins do not name `device.network`.
pub fn stand_in(eng: &Engine, online: bool) -> anyhow::Result<()> {
    if !stand_in_named(eng) {
        anyhow::bail!("device::stand_in_network needs \"device.network\" in the stand-ins");
    }
    let event = PlatformEvent::Answer {
        request: 0,
        answer: serde_json::json!({ crate::KIND: NETWORK, ONLINE: online, STAND_IN: true }),
    };
    let state = eng.resource::<PlatformState>();
    state
        .borrow()
        .io
        .start(eng, |report| balaur_core::replay::report(report, event));
    Ok(())
}
