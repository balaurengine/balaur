//! The `strings` module's calls: the player's language and its translations.

use anyhow::{Result, anyhow};
use balaur_script::Value;

use super::text;
use crate::engine::Engine;
use crate::vocabulary::words;

pub(super) fn strings_tr(eng: &Engine, args: &[Value]) -> Result<Value> {
    let fields = match args.get(1) {
        Some(Value::Map(fields)) => fields.as_slice(),
        _ => &[],
    };
    Ok(Value::Str(crate::strings::tr(eng, text(args, 0)?, fields)))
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

/// `strings::number`: a number as the locale in force writes it.
pub(super) fn strings_number(eng: &Engine, args: &[Value]) -> Result<Value> {
    let formats = crate::locale_formats::of(&crate::strings::locale(eng));
    Ok(Value::Str(
        formats.number(number(args, 0)?, places(args, 1)?),
    ))
}

/// `strings::percent`: a ratio as a percentage, as the locale in force writes it.
pub(super) fn strings_percent(eng: &Engine, args: &[Value]) -> Result<Value> {
    let formats = crate::locale_formats::of(&crate::strings::locale(eng));
    Ok(Value::Str(
        formats.percent(number(args, 0)?, places(args, 1)?),
    ))
}

/// `strings::date`: a `time::Date` in the locale's short or long form.
pub(super) fn strings_date(eng: &Engine, args: &[Value]) -> Result<Value> {
    let field = crate::calendar::date_fields(args, "strings::date")?;
    let day = crate::locale_formats::Day {
        year: field(crate::vocabulary::keys::date::YEAR)?,
        month: u32::try_from(field(crate::vocabulary::keys::date::MONTH)?).unwrap_or(1),
        day: u32::try_from(field(crate::vocabulary::keys::date::DAY)?).unwrap_or(1),
    };
    let style = text(args, 1)?;
    let long = match style {
        words::date_styles::SHORT => false,
        words::date_styles::LONG => true,
        other => {
            return Err(anyhow!(
                "strings::date writes a `strings::SHORT` or `strings::LONG` date, not `{other}`"
            ));
        }
    };
    let formats = crate::locale_formats::of(&crate::strings::locale(eng));
    Ok(Value::Str(formats.date(&day, long)))
}

fn number(args: &[Value], at: usize) -> Result<f64> {
    match args.get(at) {
        Some(Value::Int(n)) => Ok(*n as f64),
        Some(Value::Num(n)) => Ok(*n),
        other => Err(anyhow!("expected a number, got {other:?}")),
    }
}

// Places after the point: none to twenty, as far as a float holds digits.
fn places(args: &[Value], at: usize) -> Result<usize> {
    match args.get(at) {
        Some(Value::Int(n)) if (0..=20).contains(n) => Ok(usize::try_from(*n).unwrap_or_default()),
        None | Some(Value::Nil) => Ok(0),
        other => Err(anyhow!("decimal places are 0 to 20, got {other:?}")),
    }
}

pub(super) fn strings_locales(eng: &Engine, _: &[Value]) -> Result<Value> {
    Ok(Value::List(
        crate::strings::locales(eng)
            .into_iter()
            .map(Value::text)
            .collect(),
    ))
}
