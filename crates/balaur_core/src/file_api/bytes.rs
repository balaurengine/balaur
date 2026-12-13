//! A file's bytes as they are, for what is not text: a save in a format of
//! its own, a picture, a download.

use anyhow::Result;
use balaur_script::Value;

use super::{WriteHow, named, off_frame_files, packed_document, packed_files, writable, written};
use crate::engine::Engine;
use crate::files;

pub(crate) fn fs_read_bytes(eng: &Engine, args: &[Value]) -> Result<Value> {
    let named = &*named(eng, args, 0)?;
    if let Some(project) = packed_files(eng, named) {
        let project = project.borrow();
        if project.packs(named)
            && let Ok(bytes) = project.read(named)
        {
            return Ok(Value::Bytes(bytes));
        }
        drop(project);
        if let Some(text) = packed_document(eng, named) {
            return Ok(Value::Bytes(text.into_bytes()));
        }
    }
    let path = super::resolve(eng, named)?;
    Ok(files::backend(eng)
        .read(&path)
        .map_or(Value::Nil, Value::Bytes))
}

/// `fs.read_bytes` on a worker. A pack's file is read here, from memory the
/// pack already holds.
pub(crate) fn fs_read_bytes_async(eng: &Engine, args: &[Value]) -> Result<Value> {
    let named = &*named(eng, args, 0)?;
    if packed_files(eng, named).is_some() {
        let answer = fs_read_bytes(eng, args)?;
        return Ok(crate::task::off_frame(eng, move || answer));
    }
    let path = super::resolve(eng, named)?;
    Ok(off_frame_files(eng, move |fs| {
        fs.read(&path).map_or(Value::Nil, Value::Bytes)
    }))
}

pub(crate) fn fs_write_bytes(eng: &Engine, args: &[Value]) -> Result<Value> {
    let path = writable(eng, args, 0)?;
    let bytes = crate::handler::bytes_of(args.get(1).unwrap_or(&Value::Nil))?;
    written(&*files::backend(eng), &path, &bytes, WriteHow::of(args)?)?;
    Ok(Value::Nil)
}

/// `fs.write_bytes` on a worker; a write that fails answers an error map
/// rather than ending the script.
pub(crate) fn fs_write_bytes_async(eng: &Engine, args: &[Value]) -> Result<Value> {
    let path = writable(eng, args, 0)?;
    let bytes = crate::handler::bytes_of(args.get(1).unwrap_or(&Value::Nil))?;
    let how = WriteHow::of(args)?;
    Ok(off_frame_files(eng, move |fs| {
        written(fs, &path, &bytes, how).map_or_else(
            |why| crate::handler::failed(format!("{why:#}")),
            |()| Value::Nil,
        )
    }))
}
