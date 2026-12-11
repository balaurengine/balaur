//! How a plugin sends a result back to a script, and how it reads the options
//! table that names one.
//!
//! Every subsystem doing work off the frame faces the same two problems: what
//! to call when the work lands, and how to read the table the script passed
//! in. Both answers are small and both are identical everywhere, so they live
//! here rather than once per protocol crate.
//!
//! A handler is a method *name* on a node: a script hands the engine no
//! function, so anything that reports later is named and looked up then.

use anyhow::{Result, anyhow};
use balaur_script::{Module, NodeId, Value};

use crate::Engine;
use crate::vocabulary::keys;
use crate::vocabulary::words;

/// Where one piece of finished work reports: a method on one node's script,
/// dispatched through `ScriptHost::call_on`.
#[derive(Clone, Debug)]
pub struct Handler {
    pub node: NodeId,
    pub method: String,
}

/// The handler a binding's node-and-options arguments name, or `None` for a
/// nil node — fire and forget.
///
/// `key` is the option a script uses to override the method, `default_method`
/// what it is called when the script says nothing.
///
/// # Errors
/// When the node argument is neither a node nor nil, or the named override is
/// not a string.
pub fn handler_of(
    node: &Value,
    opts: Option<&Value>,
    key: &str,
    default_method: &str,
) -> Result<Option<Handler>> {
    let node = match node {
        Value::Node(id) => NodeId(*id),
        Value::Nil => return Ok(None),
        other => return Err(anyhow!("argument 0 should be a node or nil, got {other:?}")),
    };
    let method = match opt(opts, key) {
        Some(Value::Str(name)) => name.clone(),
        Some(other) => return Err(anyhow!("`{key}` should be a method name, got {other:?}")),
        None => default_method.to_string(),
    };
    Ok(Some(Handler { node, method }))
}

/// One key out of a script options table, or `None` if the table, the key or
/// its type is missing.
#[must_use]
pub fn opt<'a>(opts: Option<&'a Value>, key: &str) -> Option<&'a Value> {
    match opts? {
        Value::Map(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
        _ => None,
    }
}

/// The `headers` list of an options value, each row a `{ name, value }`, as
/// string pairs. A name may repeat.
///
/// # Errors
/// When `headers` is not a list, or a row is not two strings.
pub fn headers_of(opts: Option<&Value>) -> Result<Vec<(String, String)>> {
    match opt(opts, "headers") {
        Some(Value::List(rows)) => rows
            .iter()
            .map(|row| {
                let text = |key| match opt(Some(row), key) {
                    // copy: the request owns its headers.
                    Some(Value::Str(s)) => Ok(s.clone()),
                    other => Err(anyhow!(
                        "a header's `{key}` should be a string, got {other:?}"
                    )),
                };
                Ok((text(words::scene_toml::NAME)?, text(keys::VALUE)?))
            })
            .collect(),
        Some(Value::Nil) | None => Ok(Vec::new()),
        Some(other) => Err(anyhow!("headers should be a list, got {other:?}")),
    }
}

/// A size in whole pixels out of a script options table, 1 to `most`, or
/// `None` where the table leaves `key` out or nil.
///
/// # Errors
/// When the value is no whole number, or outside 1 to `most`.
pub fn side_pixels(opts: Option<&Value>, key: &str, most: u32) -> Result<Option<u32>> {
    match opt(opts, key) {
        None | Some(Value::Nil) => Ok(None),
        Some(Value::Int(side)) => u32::try_from(*side)
            .ok()
            .filter(|side| (1..=most).contains(side))
            .map(Some)
            .ok_or_else(|| anyhow!("`{key}` is 1 to {most}, got {side}")),
        Some(other) => Err(anyhow!(
            "`{key}` is a whole number of pixels, got {other:?}"
        )),
    }
}

/// The bytes a script handed over, moved out where they already are bytes:
/// [`bytes_of`] for a value the caller owns.
///
/// # Errors
/// As [`bytes_of`].
pub fn into_bytes(value: Value) -> Result<Vec<u8>> {
    match value {
        Value::Bytes(bytes) => Ok(bytes),
        other => bytes_of(&other),
    }
}

/// The bytes a script's `[int]` holds, each one 0 to 255.
///
/// # Errors
/// When `value` is not a list of ints, or one is past a byte.
pub fn bytes_of(value: &Value) -> Result<Vec<u8>> {
    let items = match value {
        Value::Bytes(bytes) => return Ok(bytes.clone()),
        Value::List(items) => items,
        other => {
            return Err(anyhow!(
                "bytes are a list of ints, got {}",
                other.type_name()
            ));
        }
    };
    items
        .iter()
        .map(|item| match item {
            Value::Int(byte) => {
                u8::try_from(*byte).map_err(|_| anyhow!("{byte} is not a byte: 0 to 255"))
            }
            other => Err(anyhow!("bytes hold ints, not a {}", other.type_name())),
        })
        .collect()
}

/// Wake whatever awaits each finished call's token, with its value. Called
/// with the world unborrowed, since what wakes is script code and may do
/// anything to it.
pub fn wake_all(eng: &Engine, finished: Vec<(u64, Value)>) {
    let Some(host) = eng.script_host() else {
        return;
    };
    for (token, value) in finished {
        host.wake(token, &value);
    }
}

/// An engine id as the script sees it. Ids are `u64` and scripts count in
/// `i64`, so this is the one place the narrowing is decided.
#[must_use]
pub fn id_value(id: u64) -> Value {
    Value::Int(i64::try_from(id).unwrap_or(i64::MAX))
}

/// The `kind` an event map carries when the work failed, the same in every
/// protocol: what a script compares against `EVENT_ERROR`.
pub const ERROR: &str = "error";

/// What an `_async` twin's token answers when the work failed where the sync
/// call would have ended the script: `{ kind: "error", error: why }`.
#[must_use]
pub fn failed(why: impl std::fmt::Display) -> Value {
    Value::Map(vec![
        (words::KIND.into(), Value::Str(ERROR.into())),
        (ERROR.into(), Value::Str(why.to_string())),
    ])
}

/// A module's event kinds as `EVENT_<KIND>` constants, so a script compares
/// `e["kind"] == websocket::EVENT_OPEN` rather than spelling the word.
pub fn install_event_kinds<E>(m: &mut Module<E>, kinds: &[&str]) {
    for kind in kinds {
        m.constant(
            &format!("EVENT_{}", kind.to_uppercase()),
            Value::Str((*kind).to_string()),
        );
    }
}

/// The key a failure's cause sits under, beside its `error` text.
pub const CAUSE: &str = "cause";

/// Why a request or a connection failed, as its `cause` names it: a script
/// tells a device with no network from a server that does not answer without
/// reading the error's text.
pub mod cause {
    /// The device has no network to send it on.
    pub const OFFLINE: &str = "offline";
    /// The server's name did not resolve.
    pub const DNS: &str = "dns";
    /// The server's address answered and refused, or could not be reached.
    pub const REFUSED: &str = "refused";
    /// Resolving or connecting took past the deadline.
    pub const CONNECT_TIMEOUT: &str = "connect_timeout";
    /// Connected, and the answer took past the deadline.
    pub const TIMEOUT: &str = "timeout";
    /// The secure handshake failed.
    pub const TLS: &str = "tls";
    /// The connection was cut once open.
    pub const RESET: &str = "reset";
    /// None of these.
    pub const OTHER: &str = "other";
    pub const ALL: &[&str] = &[
        OFFLINE,
        DNS,
        REFUSED,
        CONNECT_TIMEOUT,
        TIMEOUT,
        TLS,
        RESET,
        OTHER,
    ];
}

/// The cause an I/O error names.
#[must_use]
pub fn cause_of_io(e: &std::io::Error) -> &'static str {
    use std::io::ErrorKind as K;
    match e.kind() {
        K::NetworkUnreachable | K::NetworkDown | K::NotConnected => cause::OFFLINE,
        K::ConnectionRefused | K::HostUnreachable | K::AddrNotAvailable => cause::REFUSED,
        K::ConnectionReset | K::ConnectionAborted | K::BrokenPipe | K::UnexpectedEof => {
            cause::RESET
        }
        K::TimedOut => cause::TIMEOUT,
        // getaddrinfo's failure has no kind of its own, only std's text.
        _ if e.to_string().contains("failed to lookup address") => cause::DNS,
        _ => cause::OTHER,
    }
}

/// A module's causes as `CAUSE_<CAUSE>` constants.
pub fn install_causes<E>(m: &mut Module<E>) {
    for word in cause::ALL {
        m.constant(
            &format!("CAUSE_{}", word.to_uppercase()),
            Value::Str((*word).to_string()),
        );
    }
}
