//! The `regex` module: `regex-lite` over script strings, a pattern compiled
//! on every call and a match answered as a table.

use anyhow::{Result, anyhow};
use balaur_script::Value;

use crate::engine::Engine;
use crate::engine_api::text;

/// A byte offset as the integer a script reads; a text past 2^63 bytes is not one.
fn offset(at: usize) -> i64 {
    i64::try_from(at).unwrap_or(i64::MAX)
}

fn regex_of(args: &[Value]) -> Result<regex_lite::Regex> {
    let pattern = text(args, 0)?;
    regex_lite::Regex::new(pattern).map_err(|e| anyhow!("regex `{pattern}`: {e}"))
}

/// One match as a table: where it is, its text, and each group's text in
/// order, nil for a group that took no part.
fn regex_match(caps: &regex_lite::Captures<'_>) -> Value {
    let whole = caps.get(0).expect("group 0 is the match");
    let groups = caps
        .iter()
        .skip(1)
        .map(|g| g.map_or(Value::Nil, |m| Value::Str(m.as_str().to_string())))
        .collect();
    Value::Map(vec![
        ("start".into(), Value::Int(offset(whole.start()))),
        ("end".into(), Value::Int(offset(whole.end()))),
        ("text".into(), Value::Str(whole.as_str().to_string())),
        ("groups".into(), Value::List(groups)),
    ])
}

pub(crate) fn regex_matches(_: &Engine, args: &[Value]) -> Result<Value> {
    Ok(Value::Bool(regex_of(args)?.is_match(text(args, 1)?)))
}

pub(crate) fn regex_search(_: &Engine, args: &[Value]) -> Result<Value> {
    Ok(regex_of(args)?
        .captures(text(args, 1)?)
        .map_or(Value::Nil, |caps| regex_match(&caps)))
}

pub(crate) fn regex_search_all(_: &Engine, args: &[Value]) -> Result<Value> {
    Ok(all_matches(&regex_of(args)?, text(args, 1)?))
}

fn all_matches(re: &regex_lite::Regex, text: &str) -> Value {
    Value::List(
        re.captures_iter(text)
            .map(|caps| regex_match(&caps))
            .collect(),
    )
}

/// `regex.search_all_async`: the pattern compiled here, so a typo in it ends
/// the script as `search_all` does, and the search run on a worker.
pub(crate) fn regex_search_all_async(eng: &Engine, args: &[Value]) -> Result<Value> {
    let re = regex_of(args)?;
    let text = text(args, 1)?.to_owned();
    Ok(crate::task::off_frame(eng, move || all_matches(&re, &text)))
}

pub(crate) fn regex_replace(_: &Engine, args: &[Value]) -> Result<Value> {
    let (re, with, all) = replace_args(args)?;
    Ok(Value::Str(replaced(&re, text(args, 1)?, with, all)))
}

/// `regex.replace_async`: as `search_all_async`, for `replace`.
pub(crate) fn regex_replace_async(eng: &Engine, args: &[Value]) -> Result<Value> {
    let (re, with, all) = replace_args(args)?;
    let (text, with) = (text(args, 1)?.to_owned(), with.to_owned());
    Ok(crate::task::off_frame(eng, move || {
        Value::Str(replaced(&re, &text, &with, all))
    }))
}

fn replace_args(args: &[Value]) -> Result<(regex_lite::Regex, &str, bool)> {
    let with = text(args, 2)?;
    let all = matches!(args.get(3), Some(Value::Bool(true)));
    Ok((regex_of(args)?, with, all))
}

fn replaced(re: &regex_lite::Regex, text: &str, with: &str, all: bool) -> String {
    if all {
        re.replace_all(text, with).into_owned()
    } else {
        re.replace(text, with).into_owned()
    }
}

pub(crate) fn regex_split(_: &Engine, args: &[Value]) -> Result<Value> {
    let parts = regex_of(args)?
        .split(text(args, 1)?)
        .map(|part| Value::Str(part.to_string()))
        .collect();
    Ok(Value::List(parts))
}

pub(crate) fn regex_escape(_: &Engine, args: &[Value]) -> Result<Value> {
    Ok(Value::Str(regex_lite::escape(text(args, 0)?)))
}
