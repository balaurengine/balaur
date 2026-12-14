// Between the seam's neutral values and the script's typed ones.

use crate::api::Structs;
use crate::vocabulary::keys;
use balaur_bs::runtime::{CallArgs, Value as L};
use balaur_bs::{Meta, Ty};
use balaur_script::Value as N;
use smol_str::SmolStr;

const ORIGIN: &str = "origin";

/// What a value crossing here may be declared as: the records a script's
/// module knows, or the engine's own.
pub(crate) trait Records {
    fn fields_of(&self, name: &str) -> Option<&[(String, Ty)]>;
    /// An enum's variant names in tag order; `None` for any other record.
    fn variants_of(&self, _name: &str) -> Option<&[String]> {
        None
    }
    /// Whether `name` is a class: a node handed where one is wanted stays a
    /// node, and the runtime finds the script it runs.
    fn is_class(&self, _name: &str) -> bool {
        false
    }
}

impl Records for Meta {
    fn fields_of(&self, name: &str) -> Option<&[(String, Ty)]> {
        self.fields(name)
    }
    fn is_class(&self, name: &str) -> bool {
        Meta::is_class(self, name)
    }
    fn variants_of(&self, name: &str) -> Option<&[String]> {
        self.variants(name)
    }
}

impl Records for Structs {
    fn fields_of(&self, name: &str) -> Option<&[(String, Ty)]> {
        self.get(name).map(Vec::as_slice)
    }
}

const VEC: [(&str, &[&str]); 3] = [
    ("Vec2", &["x", "y"]),
    ("Vec3", &["x", "y", "z"]),
    ("Color", &["r", "g", "b", "a"]),
];

/// The argument at `index` as the seam's value, a vector read from its slots.
pub(crate) fn neutral_at(args: &mut dyn CallArgs, index: usize) -> N {
    match args.vector(index) {
        Some(([x, y, ..], 2)) => N::Vec2([x, y]),
        Some(([x, y, z, _], 3)) => N::Vec3([x, y, z]),
        Some((color, 4)) => N::Color(color),
        _ => into_neutral(args.take(index)),
    }
}

/// [`to_neutral`] of a value its holder is done with: strings, lists and
/// records are moved across rather than copied.
pub(crate) fn into_neutral(v: L) -> N {
    match v {
        L::Str(s) => N::Str(s),
        L::Array(items) => N::List(items.into_iter().map(into_neutral).collect()),
        L::Map(entries) => N::Map(
            entries
                .into_iter()
                .map(|(k, v)| (k.to_string(), into_neutral(v)))
                .collect(),
        ),
        L::Struct(name, fields) if !is_vector_record(&name) => N::Map(
            fields
                .into_iter()
                .filter(|(_, v)| !matches!(v, L::Void))
                .map(|(k, v)| (k.to_string(), into_neutral(v)))
                .collect(),
        ),
        other => to_neutral(&other),
    }
}

fn is_vector_record(name: &str) -> bool {
    matches!(
        name,
        "Vec2" | "Vec3" | "Color" | "Transform2d" | "Transform3d"
    )
}

pub(crate) fn to_neutral(v: &L) -> N {
    match v {
        L::Vector(numbers) => N::List(numbers.iter().map(|n| N::Num(*n)).collect()),
        // A held cell is passed into its own module, never read out of it.
        L::Void | L::Held(_) => N::Nil,
        L::Int(x) => N::Int(*x),
        L::Float(x) => N::Num(*x),
        L::Bool(b) => N::Bool(*b),
        L::Node(x) => N::Node(x.cast_unsigned()),
        L::Str(s) => N::Str(s.clone()),
        L::Bytes(b) => N::Bytes(b.clone()),
        L::Array(items) => N::List(items.iter().map(to_neutral).collect()),
        L::Map(entries) => N::Map(
            entries
                .iter()
                .map(|(k, v)| (k.to_string(), to_neutral(v)))
                .collect(),
        ),
        L::Struct(name, fields) => {
            let f = |i: usize| match fields.get(i).map(|(_, v)| v) {
                Some(L::Float(x)) => *x as f32,
                Some(L::Int(x)) => *x as f32,
                _ => 0.0,
            };
            match name.as_str() {
                "Vec2" => N::Vec2([f(0), f(1)]),
                "Vec3" => N::Vec3([f(0), f(1), f(2)]),
                "Color" => N::Color([f(0), f(1), f(2), f(3)]),
                "Transform2d" => N::Transform2d(columns(fields)),
                "Transform3d" => N::Transform3d(columns(fields)),
                // A record's nil field is one it leaves out, as a table would.
                _ => N::Map(
                    fields
                        .iter()
                        .filter(|(_, v)| !matches!(v, L::Void))
                        .map(|(k, v)| (k.to_string(), to_neutral(v)))
                        .collect(),
                ),
            }
        }
    }
}

// A transform's axes and origin, one after the other, as the seam holds them.
fn columns<const N: usize>(axes: &[(SmolStr, L)]) -> [f32; N] {
    let mut out = [0.0; N];
    let numbers = axes.iter().flat_map(|(_, axis)| match axis {
        L::Struct(_, fields) => fields.as_slice(),
        _ => &[],
    });
    for (slot, (_, number)) in out.iter_mut().zip(numbers) {
        if let L::Float(x) = number {
            *slot = *x as f32;
        }
    }
    out
}

// The seam's transform as a script's, or `None` when `v` is not that one.
fn transform(name: &str, v: &N) -> Option<L> {
    let (columns, axes, vector, width): (&[f32], &[&str], &str, usize) = match (name, v) {
        ("Transform2d", N::Transform2d(c)) => (c, &["x", "y", ORIGIN], "Vec2", 2),
        ("Transform3d", N::Transform3d(c)) => (c, &["x", "y", "z", ORIGIN], "Vec3", 3),
        _ => return None,
    };
    let (_, names) = VEC.iter().find(|(n, _)| *n == vector)?;
    let fields = axes
        .iter()
        .zip(columns.chunks(width))
        .map(|(axis, numbers)| {
            let numbers = names
                .iter()
                .zip(numbers)
                .map(|(n, x)| (SmolStr::new(n), L::Float(f64::from(*x))))
                .collect();
            (SmolStr::new(axis), L::Struct(SmolStr::new(vector), numbers))
        })
        .collect();
    Some(L::Struct(SmolStr::new(name), fields))
}

fn numbers(v: &N) -> Option<Vec<f64>> {
    match v {
        N::Vec2(a) => Some(a.iter().map(|x| f64::from(*x)).collect()),
        N::Vec3(a) => Some(a.iter().map(|x| f64::from(*x)).collect()),
        N::Color(a) => Some(a.iter().map(|x| f64::from(*x)).collect()),
        N::List(items) | N::Many(items) => items
            .iter()
            .map(|i| match i {
                N::Num(x) => Some(*x),
                N::Int(x) => Some(*x as f64),
                _ => None,
            })
            .collect(),
        _ => None,
    }
}

/// `v` as what an `any` holds: a vector is a list of its numbers, and a
/// transform a map of its axes, which reads back as a `Transform3d`.
pub(crate) fn dynamic(v: &N) -> L {
    match v {
        N::Bool(b) => L::Bool(*b),
        N::Int(x) => L::Int(*x),
        N::Num(x) => L::Float(*x),
        N::Str(s) => L::Str(s.clone()),
        N::Node(x) => L::Node(x.cast_signed()),
        N::List(items) | N::Many(items) => L::Array(items.iter().map(dynamic).collect()),
        N::Bytes(b) => L::Bytes(b.clone()),
        N::Map(entries) => L::Map(
            entries
                .iter()
                .map(|(k, v)| (SmolStr::from(k.as_str()), dynamic(v)))
                .collect(),
        ),
        N::Transform2d(_) | N::Transform3d(_) => {
            let name = if matches!(v, N::Transform2d(_)) {
                "Transform2d"
            } else {
                "Transform3d"
            };
            let Some(L::Struct(_, axes)) = transform(name, v) else {
                return L::Void;
            };
            L::Map(
                axes.into_iter()
                    .map(|(axis, value)| {
                        let L::Struct(_, numbers) = value else {
                            return (axis, L::Void);
                        };
                        (
                            axis,
                            L::Array(numbers.into_iter().map(|(_, x)| x).collect()),
                        )
                    })
                    .collect(),
            )
        }
        _ => numbers(v).map_or(L::Void, |xs| {
            L::Array(xs.into_iter().map(L::Float).collect())
        }),
    }
}

/// [`dynamic`] for a value its holder is done with: its strings and lists
/// are moved into what the `any` holds, where `dynamic` would copy each one
/// out of a tree dropped the line after. A parsed document is megabytes of
/// them.
pub(crate) fn dynamic_owned(v: N) -> L {
    match v {
        N::Str(s) => L::Str(s),
        N::Bytes(b) => L::Bytes(b),
        N::List(items) | N::Many(items) => L::Array(items.into_iter().map(dynamic_owned).collect()),
        N::Map(entries) => L::Map(
            entries
                .into_iter()
                .map(|(k, v)| (SmolStr::from(k), dynamic_owned(v)))
                .collect(),
        ),
        other => dynamic(&other),
    }
}

/// [`from_neutral`] for a value its holder is done with, as an engine
/// call's answer is: what `ty` takes as it comes (a string, a list, an
/// `any`) is moved, not copied; anything else is read as `from_neutral`
/// reads it.
pub(crate) fn from_neutral_owned<R: Records>(v: N, ty: &Ty, records: &R) -> L {
    match (ty, v) {
        (Ty::Any, v) => dynamic_owned(v),
        (Ty::Str, N::Str(s)) => L::Str(s),
        (Ty::Bytes, N::Bytes(b)) => L::Bytes(b),
        (Ty::Optional(t), v) if !matches!(v, N::Nil) => from_neutral_owned(v, t, records),
        (Ty::Array(et), N::List(items) | N::Many(items)) => L::Array(
            items
                .into_iter()
                .map(|i| from_neutral_owned(i, et, records))
                .collect(),
        ),
        (ty, v) => from_neutral(&v, ty, records),
    }
}

/// `v` as a value of `ty`; a field it does not carry stays at its default.
pub(crate) fn from_neutral<R: Records>(v: &N, ty: &Ty, records: &R) -> L {
    match (ty, v) {
        (Ty::Any, v) => dynamic(v),
        (Ty::Optional(_), N::Nil) => L::Void,
        (Ty::Optional(t), v) => from_neutral(v, t, records),
        (Ty::Float, N::Num(x)) => L::Float(*x),
        (Ty::Float, N::Int(x)) => L::Float(*x as f64),
        (Ty::Int, N::Int(x)) => L::Int(*x),
        (Ty::Int, N::Num(x)) => L::Int(*x as i64),
        (Ty::Bool, N::Bool(b)) => L::Bool(*b),
        (Ty::Str, N::Str(s)) => L::Str(s.clone()),
        (Ty::Node, N::Node(x)) => L::Node(x.cast_signed()),
        (Ty::Array(_), N::Nil) => L::Array(vec![]),
        (Ty::Bytes, N::Bytes(b)) => L::Bytes(b.clone()),
        (Ty::Array(et), N::List(items) | N::Many(items)) => {
            L::Array(items.iter().map(|i| from_neutral(i, et, records)).collect())
        }
        (Ty::Struct(name), N::Node(x)) if records.is_class(name) => L::Node(x.cast_signed()),
        (Ty::Struct(name), v) => {
            if let Some(value) = transform(name, v) {
                return value;
            }
            if let Some((_, fields)) = VEC.iter().find(|(n, _)| n == name)
                && let Some(xs) = numbers(v)
            {
                let values = fields
                    .iter()
                    .zip(xs.into_iter().chain(std::iter::repeat(0.0)))
                    .map(|(f, x)| (SmolStr::new(f), L::Float(x)))
                    .collect();
                return L::Struct(SmolStr::new(name), values);
            }
            if let Some(fields) = records.fields_of(name) {
                if let Some((key, value)) = balaur_bs::map_types(name, fields) {
                    return map(name, &key, &value, v, records);
                }
                if let Some(variants) = records.variants_of(name)
                    && let Some((tag, kind, given)) = tagged(variants, v)
                {
                    let tag = N::Int(tag);
                    return record(name, fields, records, |slot| {
                        if slot == balaur_bs::ENUM_TAG {
                            return Some(&tag);
                        }
                        let (variant, field) = balaur_bs::enum_slot_parts(slot)?;
                        (variant == kind && field != keys::KIND)
                            .then(|| given.iter().find(|(k, _)| k == field).map(|(_, v)| v))?
                    });
                }
                let entries = entries_of(v);
                return record(name, fields, records, |field| {
                    entries.iter().find(|(k, _)| k == field).map(|(_, v)| v)
                });
            }
            match v {
                N::Map(_) => L::Struct(SmolStr::new(name), vec![]),
                _ => L::Void,
            }
        }
        _ => L::Void,
    }
}

type Entries = [(String, N)];

// An enum as a scene writes it, its variant's name or `{ kind, ..fields }`:
// the variant's tag, its name, and the fields given. `None` for a value
// already spelled as its holder's fields.
fn tagged<'v>(variants: &[String], v: &'v N) -> Option<(i64, &'v str, &'v Entries)> {
    let (kind, fields): (&str, &Entries) = match v {
        N::Str(kind) => (kind, &[]),
        N::Map(entries) => match entries.iter().find(|(k, _)| k == keys::KIND) {
            Some((_, N::Str(kind))) => (kind, entries),
            _ => return None,
        },
        _ => return None,
    };
    let at = variants.iter().position(|name| name == kind)?;
    Some((i64::try_from(at).ok()?, kind, fields))
}

// What a table holds, none where it is no table.
fn entries_of(v: &N) -> &Entries {
    match v {
        N::Map(entries) => entries,
        _ => &[],
    }
}

// A table as typed map `name`, each key read as the map's key type. A key
// given twice, as `1` and `01` are, keeps the last value, as a literal does.
fn map<R: Records>(name: &str, key: &Ty, value: &Ty, v: &N, records: &R) -> L {
    let entries = entries_of(v);
    let mut keys: Vec<L> = Vec::with_capacity(entries.len());
    let mut values = Vec::with_capacity(entries.len());
    for (written, item) in entries {
        let k = match key {
            Ty::Int => {
                let Ok(n) = written.parse() else {
                    tracing::warn!("a `{name}` takes int keys, so `{written}` is left out");
                    continue;
                };
                L::Int(n)
            }
            _ => L::Str(written.clone()),
        };
        let item = from_neutral(item, value, records);
        if let Some(at) = keys.iter().position(|held| *held == k) {
            values[at] = item;
        } else {
            keys.push(k);
            values.push(item);
        }
    }
    balaur_bs::map_value(name, keys, values)
}

// A table as the record it is declared to be, field by field, each read by
// `given`; one it does not carry is that field's default.
fn record<'v, R: Records>(
    name: &str,
    fields: &[(String, Ty)],
    records: &R,
    given: impl Fn(&str) -> Option<&'v N>,
) -> L {
    let values = fields
        .iter()
        .map(|(f, t)| {
            let got = given(f).unwrap_or(&N::Nil);
            (SmolStr::new(f), from_neutral(got, t, records))
        })
        .collect();
    L::Struct(SmolStr::new(name), values)
}

/// Every argument of a call as the seam's values, for an engine function
/// that takes them all: a node operation, a raw binding.
pub(crate) fn neutral(args: &mut dyn CallArgs) -> smallvec::SmallVec<[N; 4]> {
    (0..args.len())
        .map(|index| neutral_at(args, index))
        .collect()
}

/// A script's arguments as a typed binding reads them: a number, a flag, a
/// node or a string straight from the call, anything else converted when it
/// is asked for.
pub(crate) struct Seam<'a>(pub &'a mut dyn CallArgs);

impl balaur_script::Args for Seam<'_> {
    fn len(&self) -> usize {
        self.0.len()
    }
    fn int(&self, index: usize) -> Option<i64> {
        self.0.int(index)
    }
    fn num(&self, index: usize) -> Option<f64> {
        self.0.float(index)
    }
    fn flag(&self, index: usize) -> Option<bool> {
        self.0.bool(index)
    }
    fn node(&self, index: usize) -> Option<u64> {
        self.0.node(index).map(i64::cast_unsigned)
    }
    fn text(&self, index: usize) -> Option<&str> {
        self.0.text(index)
    }
    fn is_nil(&self, index: usize) -> bool {
        self.0.is_nil(index)
    }
    fn walk(&self, index: usize, out: &mut dyn balaur_script::Walk) -> bool {
        self.0.walk(index, &mut Told(out))
    }
    fn value(&mut self, index: usize) -> N {
        match self.0.vector(index) {
            Some(([x, y, ..], 2)) => N::Vec2([x, y]),
            Some(([x, y, z, _], 3)) => N::Vec3([x, y, z]),
            Some((color, 4)) => N::Color(color),
            _ => into_neutral(self.0.take(index)),
        }
    }
}

/// A walk of the script's memory told to a binding's walk.
struct Told<'a>(&'a mut dyn balaur_script::Walk);

impl balaur_bs::runtime::Walk for Told<'_> {
    fn nil(&mut self) {
        self.0.nil();
    }
    fn flag(&mut self, b: bool) {
        self.0.flag(b);
    }
    fn int(&mut self, n: i64) {
        self.0.int(n);
    }
    fn num(&mut self, x: f64) {
        self.0.num(x);
    }
    fn node(&mut self, id: i64) {
        self.0.node(id.cast_unsigned());
    }
    fn text(&mut self, s: &str) {
        self.0.text(s);
    }
    fn bytes(&mut self, b: &[u8]) {
        self.0.bytes(b);
    }
    fn list(&mut self) {
        self.0.list();
    }
    fn map(&mut self) {
        self.0.map();
    }
    fn key(&mut self, key: &str) {
        self.0.key(key);
    }
    fn end(&mut self) {
        self.0.end();
    }
}

#[cfg(test)]
mod tests {
    use super::{L, N, dynamic};

    #[test]
    fn bytes_reach_a_script_as_bytes() {
        assert_eq!(
            dynamic(&N::Bytes(vec![0, 255, 16])),
            L::Bytes(vec![0, 255, 16])
        );
    }
}
