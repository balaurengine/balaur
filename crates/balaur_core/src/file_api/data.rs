//! `toml` and `json` reading and writing a file as data: the text stays in
//! the engine, where `fs::read` and `fs::write` would carry it through the
//! script.

use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow, bail};
use balaur_script::Value;

use super::{
    WriteHow, fs_read, json_text, named, off_frame_files, packed_files, parsed, patched, resolve,
    toml_parsed, writable, written,
};
use crate::engine::Engine;
use crate::files::{self, FileBackend};

pub(crate) fn toml_read(eng: &Engine, args: &[Value]) -> Result<Value> {
    read_as(eng, args, toml_parsed)
}

pub(crate) fn toml_read_async(eng: &Engine, args: &[Value]) -> Result<Value> {
    read_as_async(eng, args, toml_parsed)
}

pub(crate) fn json_read(eng: &Engine, args: &[Value]) -> Result<Value> {
    read_as(eng, args, parsed)
}

pub(crate) fn json_read_async(eng: &Engine, args: &[Value]) -> Result<Value> {
    read_as_async(eng, args, parsed)
}

pub(crate) fn toml_write(eng: &Engine, args: &[Value]) -> Result<Value> {
    let (path, value) = write_args(eng, args)?;
    let text = toml::to_string(&crate::node_api::to_toml_in(eng, value)?)?;
    written(
        &*files::backend(eng),
        &path,
        text.as_bytes(),
        WriteHow::of(args)?,
    )?;
    Ok(Value::Nil)
}

/// The table is read here, where a node has a path, and written out as text
/// on a worker.
pub(crate) fn toml_write_async(eng: &Engine, args: &[Value]) -> Result<Value> {
    let (path, value) = write_args(eng, args)?;
    let table = crate::node_api::to_toml_in(eng, value)?;
    let how = WriteHow::of(args)?;
    Ok(write_off_frame(eng, path, how, move || {
        Ok(toml::to_string(&table)?)
    }))
}

pub(crate) fn json_write(eng: &Engine, args: &[Value]) -> Result<Value> {
    let (path, value) = write_args(eng, args)?;
    let text = json_text(value)?;
    written(
        &*files::backend(eng),
        &path,
        text.as_bytes(),
        WriteHow::of(args)?,
    )?;
    Ok(Value::Nil)
}

pub(crate) fn json_write_async(eng: &Engine, args: &[Value]) -> Result<Value> {
    let (path, value) = write_args(eng, args)?;
    let value = value.clone();
    let how = WriteHow::of(args)?;
    Ok(write_off_frame(eng, path, how, move || json_text(&value)))
}

/// `toml.patch` over a file: a file not there yet is an empty document.
pub(crate) fn toml_patch_file(eng: &Engine, args: &[Value]) -> Result<Value> {
    let path = writable(eng, args, 0)?;
    let table = table_of(eng, args.get(1))?;
    let fs = files::backend(eng);
    let text = patched(&existing(&*fs, &path), &table)?;
    written(&*fs, &path, text.as_bytes(), WriteHow::default())?;
    Ok(Value::Nil)
}

/// The table is read here, where a node has a path, and the file read,
/// patched and written on a worker.
pub(crate) fn toml_patch_file_async(eng: &Engine, args: &[Value]) -> Result<Value> {
    let path = writable(eng, args, 0)?;
    let table = table_of(eng, args.get(1))?;
    Ok(off_frame_files(eng, move |fs| {
        patched(&existing(fs, &path), &table)
            .and_then(|text| written(fs, &path, text.as_bytes(), WriteHow::default()))
            .map_or_else(
                |why| crate::handler::failed(format!("{why:#}")),
                |()| Value::Nil,
            )
    }))
}

/// What `toml.patch` writes over a document: a table, a node in it named by
/// its path.
pub(super) fn table_of(eng: &Engine, value: Option<&Value>) -> Result<toml::Table> {
    let value = value.ok_or_else(|| anyhow!("nothing to write into the document"))?;
    let toml::Value::Table(table) = crate::node_api::to_toml_in(eng, value)? else {
        bail!("toml.patch writes a table over a document");
    };
    Ok(table)
}

fn existing(fs: &dyn FileBackend, path: &Path) -> String {
    fs.read(path)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_default()
}

fn read_as(eng: &Engine, args: &[Value], parse: fn(&str) -> Value) -> Result<Value> {
    Ok(match fs_read(eng, args)? {
        Value::Str(text) => parse(&text),
        _ => Value::Nil,
    })
}

/// `fs.read_async` with the text parsed on the worker too.
fn read_as_async(eng: &Engine, args: &[Value], parse: fn(&str) -> Value) -> Result<Value> {
    let named = &*named(eng, args, 0)?;
    if packed_files(eng, named).is_some() {
        let answer = fs_read(eng, args)?;
        return Ok(crate::task::off_frame(eng, move || match answer {
            Value::Str(text) => parse(&text),
            _ => Value::Nil,
        }));
    }
    let path = resolve(eng, named)?;
    Ok(off_frame_files(eng, move |fs| {
        fs.read(&path)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .map_or(Value::Nil, |text| parse(&text))
    }))
}

fn write_args<'a>(eng: &Engine, args: &'a [Value]) -> Result<(PathBuf, &'a Value)> {
    let path = writable(eng, args, 0)?;
    let value = args.get(1).ok_or_else(|| anyhow!("nothing to write"))?;
    Ok((path, value))
}

fn write_off_frame(
    eng: &Engine,
    path: PathBuf,
    how: WriteHow,
    text: impl FnOnce() -> Result<String> + Send + 'static,
) -> Value {
    off_frame_files(eng, move |fs| {
        text()
            .and_then(|text| written(fs, &path, text.as_bytes(), how))
            .map_or_else(
                |why| crate::handler::failed(format!("{why:#}")),
                |()| Value::Nil,
            )
    })
}
