//! The `strings` module's calls: the player's language and its translations.

use anyhow::Result;
use balaur_script::Value;

use super::text;
use crate::engine::Engine;

pub(super) fn strings_tr(eng: &Engine, args: &[Value]) -> Result<Value> {
    let args_table = match args.get(1) {
        Some(Value::Map(fields)) => fields.clone(),
        _ => Vec::new(),
    };
    Ok(Value::Str(crate::strings::tr(
        eng,
        text(args, 0)?,
        &args_table,
    )))
}

pub(super) fn strings_locale(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(Value::Str(crate::strings::locale(eng)))
}

pub(super) fn strings_right_to_left(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(Value::Bool(crate::strings::right_to_left(eng)))
}

pub(super) fn strings_set_locale(eng: &Engine, args: &[Value]) -> Result<Value> {
    let was = crate::strings::locale(eng);
    crate::strings::set_locale(eng, text(args, 0)?);
    let now = crate::strings::locale(eng);
    if now != was {
        crate::facts::notice(eng, crate::hooks::ON_LOCALE_CHANGED, Value::Str(now));
    }
    Ok(Value::Nil)
}

pub(super) fn strings_locales(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(Value::List(
        crate::strings::locales(eng)
            .into_iter()
            .map(Value::text)
            .collect(),
    ))
}
