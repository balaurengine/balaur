//! `time`'s calendar: a unix time read as a date in the player's zone or in
//! UTC, a date turned back into a unix time, and ISO 8601 both ways.

use anyhow::{Result, anyhow};
use balaur_script::Value;

use crate::engine::Engine;
use crate::engine_api::{number, text};
use crate::vocabulary::keys::date;

const DAY: i64 = 86_400;
const HOUR: i64 = 3_600;
const MINUTE: i64 = 60;

/// Days since 1970-01-01 of a proleptic Gregorian date (Howard Hinnant's
/// `days_from_civil`). A month outside 1 to 12 rolls into the year and a day
/// past the month's into the next, so a date may be stepped by its fields.
#[must_use]
pub(crate) fn days_from(year: i64, month: i64, day: i64) -> i64 {
    let year = year + (month - 1).div_euclid(12);
    let month = (month - 1).rem_euclid(12) + 1;
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The year, month and day of day `days` since 1970-01-01.
#[must_use]
pub(crate) fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

fn days_in_month(year: i64, month: i64) -> i64 {
    days_from(year, month + 1, 1) - days_from(year, month, 1)
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "a unix time in seconds fits an i64"
)]
fn whole(at: f64) -> i64 {
    at.floor() as i64
}

#[allow(clippy::cast_precision_loss, reason = "seconds since 1970")]
fn seconds(at: i64) -> f64 {
    at as f64
}

/// The date `at` falls on, `offset` seconds east of UTC.
fn date_of(at: f64, offset: i64) -> Value {
    let local = whole(at) + offset;
    let days = local.div_euclid(DAY);
    let into = local.rem_euclid(DAY);
    let (year, month, day) = civil(days);
    Value::Map(vec![
        (date::YEAR.into(), Value::Int(year)),
        (date::MONTH.into(), Value::Int(month)),
        (date::DAY.into(), Value::Int(day)),
        // 1970-01-01 was a Thursday; ISO counts Monday as 1.
        (
            date::WEEKDAY.into(),
            Value::Int((days + 3).rem_euclid(7) + 1),
        ),
        (date::HOUR.into(), Value::Int(into / HOUR)),
        (date::MINUTE.into(), Value::Int(into % HOUR / MINUTE)),
        (date::SECOND.into(), Value::Int(into % MINUTE)),
        (date::OFFSET.into(), Value::Int(offset)),
    ])
}

pub(crate) fn time_date(_: &Engine, args: &[Value]) -> Result<Value> {
    let at = number(args, 0)?;
    Ok(date_of(at, crate::facts::utc_offset(at)))
}

pub(crate) fn time_utc_date(_: &Engine, args: &[Value]) -> Result<Value> {
    Ok(date_of(number(args, 0)?, 0))
}

/// A reader of the `time::Date` a call named `call` takes first.
pub(crate) fn date_fields<'a>(
    args: &'a [Value],
    call: &'a str,
) -> Result<impl Fn(&str) -> Result<i64> + 'a> {
    let Some(Value::Map(fields)) = args.first() else {
        return Err(anyhow!("{call} takes a time::Date"));
    };
    Ok(move |key: &str| {
        match fields
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
        {
            Some(Value::Int(n)) => Ok(*n),
            Some(Value::Num(n)) => Ok(whole(*n)),
            _ => Err(anyhow!("{call}: the date has no `{key}`")),
        }
    })
}

pub(crate) fn time_from_date(_: &Engine, args: &[Value]) -> Result<Value> {
    let field = date_fields(args, crate::vocabulary::words::functions::FROM_DATE)?;
    let days = days_from(field(date::YEAR)?, field(date::MONTH)?, field(date::DAY)?);
    let clock = field(date::HOUR)? * HOUR + field(date::MINUTE)? * MINUTE + field(date::SECOND)?;
    Ok(Value::Num(seconds(
        days * DAY + clock - field(date::OFFSET)?,
    )))
}

pub(crate) fn time_iso(_: &Engine, args: &[Value]) -> Result<Value> {
    let at = whole(number(args, 0)?);
    let (year, month, day) = civil(at.div_euclid(DAY));
    let into = at.rem_euclid(DAY);
    Ok(Value::text(format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        into / HOUR,
        into % HOUR / MINUTE,
        into % MINUTE
    )))
}

pub(crate) fn time_from_iso(_: &Engine, args: &[Value]) -> Result<Value> {
    Ok(parse_iso(text(args, 0)?).map_or(Value::Nil, Value::Num))
}

/// An ISO 8601 date, or date and time with an optional fraction and zone, in
/// seconds since 1970; a time with no zone is UTC. `None` for anything else.
#[must_use]
pub(crate) fn parse_iso(text: &str) -> Option<f64> {
    let b = text.as_bytes();
    let digits = |from: usize, len: usize| -> Option<i64> {
        b.get(from..from + len)?.iter().try_fold(0_i64, |n, c| {
            c.is_ascii_digit().then(|| n * 10 + i64::from(c - b'0'))
        })
    };
    let year = digits(0, 4)?;
    if b.get(4) != Some(&b'-') || b.get(7) != Some(&b'-') {
        return None;
    }
    let (month, day) = (digits(5, 2)?, digits(8, 2)?);
    if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
        return None;
    }
    let mut at = days_from(year, month, day) * DAY;
    if b.len() == 10 {
        return Some(seconds(at));
    }
    if !matches!(b[10], b'T' | b't' | b' ') || b.get(13) != Some(&b':') {
        return None;
    }
    let (hour, minute) = (digits(11, 2)?, digits(14, 2)?);
    let mut next = 16;
    let mut second = 0;
    let mut fraction = 0.0;
    if b.get(next) == Some(&b':') {
        second = digits(next + 1, 2)?;
        next += 3;
        if matches!(b.get(next), Some(b'.' | b',')) {
            let start = next + 1;
            let end = start + b[start..].iter().take_while(|c| c.is_ascii_digit()).count();
            if end == start {
                return None;
            }
            fraction = format!("0.{}", &text[start..end]).parse::<f64>().ok()?;
            next = end;
        }
    }
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    at += hour * HOUR + minute * MINUTE + second;
    let east = match b.get(next) {
        None => 0,
        Some(b'Z' | b'z') if next + 1 == b.len() => 0,
        Some(sign @ (b'+' | b'-')) => {
            let hours = digits(next + 1, 2)?;
            let minutes = match b.len() - (next + 3) {
                0 => 0,
                2 => digits(next + 3, 2)?,
                3 if b[next + 3] == b':' => digits(next + 4, 2)?,
                _ => return None,
            };
            if hours > 23 || minutes > 59 {
                return None;
            }
            let east = hours * HOUR + minutes * MINUTE;
            if *sign == b'-' { -east } else { east }
        }
        _ => return None,
    };
    Some(seconds(at - east) + fraction)
}
