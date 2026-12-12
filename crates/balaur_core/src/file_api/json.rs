//! A script value as JSON, and back.

use anyhow::{Result, anyhow};
use balaur_script::Value;
use serde::ser::{Error as _, Serialize, SerializeMap, SerializeSeq, Serializer};

/// The text `json.encode` answers, written from the value without building a
/// `serde_json::Value` first.
pub(super) fn json_text(value: &Value) -> Result<String> {
    Ok(serde_json::to_string(&Encoded(value))?)
}

/// A value written as JSON in place: what [`to_json`] builds, keys sorted and
/// the last of a repeated key kept, as a `serde_json` object does.
struct Encoded<'a>(&'a Value);

impl Serialize for Encoded<'_> {
    fn serialize<S: Serializer>(&self, out: S) -> std::result::Result<S::Ok, S::Error> {
        match self.0 {
            Value::Nil => out.serialize_unit(),
            Value::Bool(b) => out.serialize_bool(*b),
            Value::Int(i) => out.serialize_i64(*i),
            Value::Num(n) if n.is_finite() => out.serialize_f64(*n),
            Value::Num(n) => Err(S::Error::custom(format!("{n} has no JSON representation"))),
            Value::Str(s) => out.serialize_str(s),
            Value::Vec2(a) => numbers(out, a),
            Value::Vec3(a) => numbers(out, a),
            Value::Color(a) => numbers(out, a),
            Value::Transform2d(a) => numbers(out, a),
            Value::Transform3d(a) => numbers(out, a),
            Value::List(items) => {
                let mut seq = out.serialize_seq(Some(items.len()))?;
                for item in items {
                    seq.serialize_element(&Encoded(item))?;
                }
                seq.end()
            }
            Value::Map(pairs) => {
                let mut sorted: Vec<&(String, Value)> = pairs.iter().collect();
                sorted.sort_by(|a, b| a.0.cmp(&b.0));
                let mut map = out.serialize_map(None)?;
                for (at, (key, value)) in sorted.iter().enumerate() {
                    if sorted.get(at + 1).is_some_and(|next| next.0 == *key) {
                        continue;
                    }
                    map.serialize_entry(key, &Encoded(value))?;
                }
                map.end()
            }
            other => Err(S::Error::custom(refused(other))),
        }
    }
}

fn numbers<S: Serializer>(out: S, a: &[f32]) -> std::result::Result<S::Ok, S::Error> {
    let mut seq = out.serialize_seq(Some(a.len()))?;
    for n in a {
        if !n.is_finite() {
            return Err(S::Error::custom(format!("{n} has no JSON representation")));
        }
        seq.serialize_element(&f64::from(*n))?;
    }
    seq.end()
}

/// Why a value that is no JSON data is refused.
fn refused(value: &Value) -> &'static str {
    match value {
        Value::Node(_) => "a node is not JSON data",
        // JSON has no byte string, and guessing an encoding here would make
        // the round trip lossy in a way the caller never asked for.
        Value::Bytes(_) => "bytes are not JSON data; encode them first",
        _ => "several values are not one JSON document",
    }
}

/// Unlike TOML, JSON has null, so nil survives a round trip.
pub fn from_json(v: &serde_json::Value) -> Result<Value> {
    Ok(match v {
        serde_json::Value::Null => Value::Nil,
        serde_json::Value::Bool(b) => Value::Bool(*b),
        serde_json::Value::Number(n) => match n.as_i64() {
            Some(i) => Value::Int(i),
            None => Value::Num(
                n.as_f64()
                    .ok_or_else(|| anyhow!("{n} does not fit a script number"))?,
            ),
        },
        serde_json::Value::String(s) => Value::Str(s.clone()),
        serde_json::Value::Array(items) => {
            Value::List(items.iter().map(from_json).collect::<Result<_>>()?)
        }
        serde_json::Value::Object(map) => Value::Map(
            map.iter()
                .map(|(k, val)| Ok((k.as_str().into(), from_json(val)?)))
                .collect::<Result<_>>()?,
        ),
    })
}

pub fn to_json(v: &Value) -> Result<serde_json::Value> {
    Ok(match v {
        Value::Nil => serde_json::Value::Null,
        Value::Bool(b) => serde_json::Value::Bool(*b),
        Value::Int(i) => serde_json::Value::Number((*i).into()),
        // JSON has no NaN or infinity, so those error instead of encoding.
        Value::Num(n) => serde_json::Number::from_f64(*n)
            .map(serde_json::Value::Number)
            .ok_or_else(|| anyhow!("{n} has no JSON representation"))?,
        Value::Str(s) => serde_json::Value::String(s.clone()),
        Value::Node(_) | Value::Bytes(_) | Value::Many(_) => return Err(anyhow!(refused(v))),
        Value::Vec2(a) => json_number_list(a)?,
        Value::Vec3(a) => json_number_list(a)?,
        Value::Color(a) => json_number_list(a)?,
        Value::Transform2d(a) => json_number_list(a)?,
        Value::Transform3d(a) => json_number_list(a)?,
        Value::List(items) => {
            serde_json::Value::Array(items.iter().map(to_json).collect::<Result<_>>()?)
        }
        Value::Map(pairs) => serde_json::Value::Object(
            pairs
                .iter()
                // copy: JSON owns its keys.
                .map(|(k, val)| Ok((k.clone(), to_json(val)?)))
                .collect::<Result<_>>()?,
        ),
    })
}

fn json_number_list(a: &[f32]) -> Result<serde_json::Value> {
    Ok(serde_json::Value::Array(
        a.iter()
            .map(|n| {
                serde_json::Number::from_f64(f64::from(*n))
                    .map(serde_json::Value::Number)
                    .ok_or_else(|| anyhow!("{n} has no JSON representation"))
            })
            .collect::<Result<_>>()?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoding_in_place_writes_what_the_built_tree_writes() {
        let value = Value::Map(vec![
            (
                "b".into(),
                Value::List(vec![Value::Int(1), Value::Num(0.5)]),
            ),
            ("a".into(), Value::Str("first".into())),
            ("a".into(), Value::Str("\"last\"".into())),
            ("v".into(), Value::Vec2([1.0, 2.5])),
            ("n".into(), Value::Nil),
        ]);
        let built = serde_json::to_string(&to_json(&value).unwrap()).unwrap();
        assert_eq!(json_text(&value).unwrap(), built);
        assert_eq!(
            built,
            r#"{"a":"\"last\"","b":[1,0.5],"n":null,"v":[1.0,2.5]}"#
        );
    }

    #[test]
    fn a_value_with_no_json_form_is_refused_by_name() {
        let error = json_text(&Value::List(vec![Value::Num(f64::NAN)])).unwrap_err();
        assert_eq!(error.to_string(), "NaN has no JSON representation");
        let error = json_text(&Value::Node(3)).unwrap_err();
        assert_eq!(error.to_string(), "a node is not JSON data");
    }
}
