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
//! `device::set_network` holds the network on or off whatever the OS says
//! (`balaur_core::network`), and every engine socket obeys the hold.

use balaur_core::Engine;
use balaur_script::{Effect, Module, Value};

use crate::{PlatformEvent, PlatformState};

/// What the device says from no node when its network came or went, with
/// `{ online }`.
pub const NETWORK_CHANGED: &str = "network_changed";

/// The `kind` of a watcher's arrival.
pub const NETWORK: &str = "network";

pub const ONLINE: &str = "online";
pub const OFFLINE: &str = "offline";
pub const UNKNOWN: &str = "unknown";

const SET_NETWORK: &str = "set_network";

/// What a watcher hands the channel when the OS says the network is `online`
/// or not.
#[must_use]
pub fn arrival(online: bool) -> PlatformEvent {
    PlatformEvent::Answer {
        request: 0,
        answer: serde_json::json!({ crate::KIND: NETWORK, ONLINE: online }),
    }
}

/// The word a network arrival brings.
pub(crate) fn heard(answer: &serde_json::Value) -> Option<bool> {
    if answer.get(crate::KIND).and_then(serde_json::Value::as_str) != Some(NETWORK) {
        return None;
    }
    answer.get(ONLINE).and_then(serde_json::Value::as_bool)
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
            "Whether the device has a network: `online`, `offline`, or `unknown` before the OS said or where no watcher runs. A hold `set_network` made answers instead of the OS. `network_changed` says each change, with `{ online }`. The OS's word, not the server's: a network can be up and lead nowhere, which a request's `cause` tells.",
        ),
        (
            SET_NETWORK,
            &[],
            "(state: string?)",
            "Hold the network `device::NETWORK_ONLINE` or `device::NETWORK_OFFLINE` whatever the OS says, or follow the OS again with nil. Held offline, every engine socket is off: `http::request`, `websocket::connect` and a multiplayer link fail with the `offline` cause, and those open end as a dropped link does. `network()` and `network_changed` follow the hold. For a test, or a game's own offline setting.",
        ),
    ]);
    m.function(NETWORK, |eng: &Engine, ()| {
        Ok(Value::Str(word(online(eng)).into()))
    })
    .effect(Effect::Reads);
    m.function(SET_NETWORK, |eng: &Engine, state: Option<Value>| {
        let held = match &state {
            None | Some(Value::Nil) => None,
            Some(Value::Str(word)) if word.as_str() == ONLINE => Some(true),
            Some(Value::Str(word)) if word.as_str() == OFFLINE => Some(false),
            Some(other) => anyhow::bail!(
                "set_network takes device::NETWORK_ONLINE, device::NETWORK_OFFLINE or nil, not {other:?}"
            ),
        };
        set(eng, held);
        Ok(Value::Nil)
    })
    .effect(Effect::Changes);
}

/// Whether the device has a network: the hold where there is one, else the
/// OS's last word; `None` before it said, or where no watcher runs.
#[must_use]
pub fn online(eng: &Engine) -> Option<bool> {
    balaur_core::network::held(eng).or_else(|| os_word(eng))
}

fn os_word(eng: &Engine) -> Option<bool> {
    eng.try_resource::<PlatformState>()?.borrow().network
}

/// Hold the network on or off, or follow the OS again with `None`:
/// `network_changed` says it when what [`online`] answers moves.
pub fn set(eng: &Engine, held: Option<bool>) {
    let before = online(eng);
    if !balaur_core::network::hold(eng, held) {
        return;
    }
    if let Some(now) = online(eng)
        && before != Some(now)
    {
        balaur_core::events::emit(eng, NETWORK_CHANGED, changed_value(now));
    }
}
