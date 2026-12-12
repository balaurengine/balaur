//! The batteries a script reaches for daily, as engine ops: assets, the
//! log, the random stream, what the platform is, the wall clock, hashes and
//! a node query. Facts are recorded, so a replay answers as the original run
//! did.
#![allow(
    clippy::unnecessary_wraps,
    reason = "every op has the one signature an `OPS` table takes"
)]

use anyhow::{Result, anyhow};
use balaur_script::Value;

use crate::engine::Engine;
use crate::engine_api::{integer, number, text};
use crate::rng::Pcg32;
use crate::vocabulary::keys;
use crate::vocabulary::words;

pub(crate) fn assets_load(eng: &Engine, args: &[Value]) -> Result<Value> {
    let written = crate::assets::written(eng, text(args, 0)?)?;
    crate::node_api::from_toml(&written.body)
}

pub(crate) fn assets_exists(eng: &Engine, args: &[Value]) -> Result<Value> {
    Ok(Value::Bool(crate::assets::exists(eng, text(args, 0)?)))
}

/// Forget a reference, so the next load re-reads its source. What the editor
/// calls after writing an asset file.
pub(crate) fn assets_reload(eng: &Engine, args: &[Value]) -> Result<Value> {
    crate::assets::reload(eng, text(args, 0)?)?;
    Ok(Value::Nil)
}

pub(crate) fn assets_invalidate(eng: &Engine, _args: &[Value]) -> Result<Value> {
    crate::assets::invalidate(eng);
    Ok(Value::Nil)
}

/// Write a definition table back to the file a reference names, and forget the
/// cached copy so the next load reads what was written.
pub(crate) fn assets_save(eng: &Engine, args: &[Value]) -> Result<Value> {
    let definition = crate::node_api::to_toml(
        args.get(1)
            .ok_or_else(|| anyhow!("assets.save needs the table to write"))?,
    )?;
    crate::assets::save(eng, text(args, 0)?, &definition)?;
    Ok(Value::Nil)
}

/// Move a file or directory and rewrite every reference to it in the
/// project's `.toml` files; answers the files rewritten.
pub(crate) fn assets_rename(eng: &Engine, args: &[Value]) -> Result<Value> {
    let rewritten = crate::asset_index::rename(eng, text(args, 0)?, text(args, 1)?)?;
    Ok(Value::List(
        rewritten.into_iter().map(Value::text).collect(),
    ))
}

/// Where files of an asset type belong, as its plugin declared it.
///
/// The editor promotes an inline definition to a file and has to put it
/// somewhere; only the type knows where. Empty when the type is unknown or
/// declared no directory, which a caller reads as "cannot promote".
pub(crate) fn assets_directory(eng: &Engine, args: &[Value]) -> Result<Value> {
    Ok(Value::Str(crate::assets::directory(eng, text(args, 0)?)))
}

/// Every registered asset type, in registration order: its name, where its
/// files belong, and whether it is a record a schema describes.
pub(crate) fn assets_types(eng: &Engine, _args: &[Value]) -> Result<Value> {
    let Some(registry) = eng.try_resource::<crate::assets::AssetTypeRegistry>() else {
        return Ok(Value::List(Vec::new()));
    };
    let registry = registry.borrow();
    Ok(Value::List(
        registry
            .0
            .iter()
            .map(|(name, kind)| {
                Value::Map(vec![
                    (keys::NAME.into(), Value::text(name)),
                    (
                        words::functions::DIRECTORY.into(),
                        Value::text(&kind.directory),
                    ),
                    (keys::RECORD.into(), Value::Bool(kind.schema.is_some())),
                ])
            })
            .collect(),
    ))
}

/// Which importer kind a file belongs to by its extension: `texture`,
/// `audio`, `font` or `model`, or empty for a file none claims.
pub(crate) fn assets_kind_of(_: &Engine, args: &[Value]) -> Result<Value> {
    Ok(Value::text(
        crate::import::kind_of(text(args, 0)?).unwrap_or_default(),
    ))
}

/// The properties a record asset type holds, in the order it writes them;
/// nil for a type that is not a record.
pub(crate) fn assets_schema(eng: &Engine, args: &[Value]) -> Result<Value> {
    let Some(schema) = crate::assets::schema(eng, text(args, 0)?) else {
        return Ok(Value::Nil);
    };
    Ok(Value::Map(
        schema
            .ordered()
            .map(|(name, spec)| Ok((name.into(), crate::node_api::from_toml(spec)?)))
            .collect::<Result<_>>()?,
    ))
}

/// The three writers a script has. They emit through `tracing`, so a scripted
/// line lands in the same stream, and the same `logbuf`, as an engine one --
/// which is what makes `log.since` able to show both.
pub(crate) fn log_info(_: &Engine, args: &[Value]) -> Result<Value> {
    tracing::info!(target: words::SCRIPT, "{}", text(args, 0)?);
    Ok(Value::Nil)
}

pub(crate) fn log_warn(_: &Engine, args: &[Value]) -> Result<Value> {
    tracing::warn!(target: words::SCRIPT, "{}", text(args, 0)?);
    Ok(Value::Nil)
}

pub(crate) fn log_error(_: &Engine, args: &[Value]) -> Result<Value> {
    tracing::error!(target: words::SCRIPT, "{}", text(args, 0)?);
    Ok(Value::Nil)
}

/// A line on standard output as it stands, for a tool reading a headless
/// run: no level, no tag, and not in the buffer `recent` reads.
pub(crate) fn log_print(_: &Engine, args: &[Value]) -> Result<Value> {
    use std::io::Write as _;
    let line = text(args, 0)?;
    // A reader that closed the pipe is its own business, not the script's.
    let _ = writeln!(std::io::stdout().lock(), "{line}");
    Ok(Value::Nil)
}

pub(crate) fn log_since(_: &Engine, args: &[Value]) -> Result<Value> {
    let cursor = match args.first() {
        Some(Value::Int(n)) => u64::try_from(*n).unwrap_or(0),
        _ => 0,
    };
    let (entries, cursor, missed) = crate::logbuf::since(cursor);
    let count = |n: u64| Value::Int(i64::try_from(n).unwrap_or(i64::MAX));
    Ok(Value::Map(vec![
        (
            "entries".into(),
            Value::List(entries.iter().map(log_entry).collect()),
        ),
        ("cursor".into(), count(cursor)),
        ("missed".into(), count(missed)),
    ]))
}

pub(crate) fn log_file(_: &Engine, _: &[Value]) -> Result<Value> {
    Ok(crate::logbuf::file_path().map_or(Value::Nil, |path| {
        Value::Str(path.to_string_lossy().into_owned())
    }))
}

/// One entry as a script sees it. The structured fields ride along: a viewer
/// that drops them shows a message the event deliberately did not put there.
fn log_entry(e: &crate::logbuf::LogEntry) -> Value {
    let fields = e
        .fields
        .iter()
        .map(|(name, value)| {
            Value::Map(vec![
                // copy: the script gets its own text.
                (words::scene_toml::NAME.into(), Value::Str(name.clone())),
                // copy: the script gets its own text.
                (keys::VALUE.into(), Value::Str(value.clone())),
            ])
        })
        .collect();
    Value::Map(vec![
        (
            "seq".into(),
            Value::Int(i64::try_from(e.seq).unwrap_or(i64::MAX)),
        ),
        (keys::TIME.into(), Value::Num(e.time)),
        ("level".into(), Value::Str(e.level.clone())),
        ("tag".into(), Value::Str(e.tag.clone())),
        ("message".into(), Value::Str(e.message.clone())),
        (keys::FIELDS.into(), Value::List(fields)),
    ])
}

pub(crate) fn log_clear(_: &Engine, _: &[Value]) -> Result<Value> {
    crate::logbuf::clear();
    Ok(Value::Nil)
}

pub(crate) fn rng_seed(eng: &Engine, args: &[Value]) -> Result<Value> {
    let seed = match args.first() {
        Some(Value::Int(n)) => *n,
        Some(Value::Num(n)) => *n as i64,
        other => return Err(anyhow!("seed should be a number, got {other:?}")),
    };
    crate::rng::with_rng(eng, |rng| *rng = Pcg32::new(seed as u64));
    Ok(Value::Nil)
}

pub(crate) fn rng_random(eng: &Engine, _: &[Value]) -> Result<Value> {
    let v = crate::rng::with_rng(eng, Pcg32::next_f64);
    Ok(Value::Num(v))
}

pub(crate) fn rng_range(eng: &Engine, args: &[Value]) -> Result<Value> {
    let (lo, hi) = (number(args, 0)?, number(args, 1)?);
    let v = crate::rng::with_rng(eng, Pcg32::next_f64);
    Ok(Value::Num(v.mul_add(hi - lo, lo)))
}

pub(crate) fn rng_int(eng: &Engine, args: &[Value]) -> Result<Value> {
    let (lo, hi) = (integer(args, 0)?, integer(args, 1)?);
    let v = crate::rng::with_rng(eng, |rng| rng.next_range_i64(lo, hi));
    Ok(Value::Int(v))
}

/// An environment variable's value; nil when unset, and always on the web,
/// which has no environment.
pub(crate) fn environment(eng: &Engine, args: &[Value]) -> Result<Value> {
    let Some(Value::Str(name)) = args.first() else {
        return Err(anyhow::anyhow!("environment takes a variable's name"));
    };
    // A recording keeps the answer, and its replay answers the same.
    let value = crate::outside::environment(eng, name, || {
        (!cfg!(target_family = "wasm"))
            .then(|| std::env::var(name).ok())
            .flatten()
    });
    Ok(value.map_or(Value::Nil, Value::Str))
}

pub(crate) fn platform(eng: &Engine, _: &[Value]) -> Result<Value> {
    let facts = crate::facts::platform(eng);
    Ok(Value::Map(vec![
        ("os".into(), Value::Str(facts.os)),
        ("web".into(), Value::Bool(facts.web)),
        ("mobile".into(), Value::Bool(facts.mobile)),
        ("touchscreen".into(), Value::Bool(facts.touchscreen)),
        ("editor".into(), Value::Bool(facts.editor)),
        ("dev".into(), Value::Bool(facts.dev)),
    ]))
}

pub(crate) fn device_id(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(crate::facts::platform_with(eng, |facts| {
        Value::text(facts.device_id.as_str())
    }))
}

pub(crate) fn focused(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(Value::Bool(crate::facts::device(eng).focused))
}

pub(crate) fn dark_mode(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(Value::Bool(crate::facts::dark_mode(eng)))
}

pub(crate) fn prefers_reduced_motion(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(Value::Bool(crate::facts::prefers_reduced_motion(eng)))
}

pub(crate) fn unix_time(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(Value::Num(crate::facts::unix_time(eng)))
}

pub(crate) fn utc_offset(eng: &Engine, args: &[Value]) -> Result<Value> {
    let at = match args.first() {
        Some(Value::Num(at)) => *at,
        #[allow(clippy::cast_precision_loss, reason = "seconds since 1970")]
        Some(Value::Int(at)) => *at as f64,
        _ => crate::facts::unix_time(eng),
    };
    Ok(Value::Int(crate::facts::utc_offset(at)))
}

pub(crate) fn time_zone(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(crate::facts::time_zone(eng).map_or(Value::Nil, Value::text))
}

pub(crate) fn strings_system_locale(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(crate::facts::platform_with(eng, |facts| {
        facts
            .system_locale
            .as_deref()
            .map_or(Value::Nil, Value::text)
    }))
}

pub(crate) fn scene_tagged(eng: &Engine, args: &[Value]) -> Result<Value> {
    let tag = text(args, 0)?;
    let world = eng.world();
    Ok(Value::List(
        crate::scene::tagged(&world, eng.root(), tag)
            .into_iter()
            .map(|e| Value::Node(crate::node_id_of(e).0))
            .collect(),
    ))
}

pub(crate) fn hex_digest(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    let digest = sha2::Sha256::digest(bytes);
    hex_of(&digest)
}

pub(crate) fn hash_sha256_file(eng: &Engine, args: &[Value]) -> Result<Value> {
    let path = crate::file_api::resolve(eng, text(args, 0)?)?;
    let bytes = crate::files::backend(eng).read(&path)?;
    Ok(Value::Str(hex_digest(&bytes)))
}

/// `hash.sha256_file_async`: the file read and hashed on a worker; one that
/// cannot be read answers an error map.
pub(crate) fn hash_sha256_file_async(eng: &Engine, args: &[Value]) -> Result<Value> {
    let path = crate::file_api::resolve(eng, text(args, 0)?)?;
    Ok(crate::file_api::off_frame_files(eng, move |fs| {
        fs.read(&path).map_or_else(
            |why| crate::handler::failed(format!("{why:#}")),
            |bytes| Value::Str(hex_digest(&bytes)),
        )
    }))
}

pub(crate) fn hash_sha256_text(_: &Engine, args: &[Value]) -> Result<Value> {
    Ok(Value::Str(hex_digest(text(args, 0)?.as_bytes())))
}

/// `hash.sha256_text_async`: `sha256_text` on a worker (`task::off_frame`).
pub(crate) fn hash_sha256_text_async(eng: &Engine, args: &[Value]) -> Result<Value> {
    let text = text(args, 0)?.to_owned();
    Ok(crate::task::off_frame(eng, move || {
        Value::Str(hex_digest(text.as_bytes()))
    }))
}

/// Bytes as lowercase hex.
fn hex_of(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
}
