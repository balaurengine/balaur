// Script values as the host sees them, read from and written to the slots and
// memory the compiler lays out: one 8-byte slot per scalar.

use super::engine::Raw;
use crate::{Meta, Ty};
use smol_str::SmolStr;

/// A script value as the host sees it.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Void,
    Int(i64),
    Float(f64),
    Bool(bool),
    Node(i64),
    Str(String),
    Bytes(Vec<u8>),
    Array(Vec<Value>),
    /// The struct's name, then its fields in declaration order. Names are
    /// short and repeated, so they are held inline and copied without an
    /// allocation.
    Struct(SmolStr, Vec<(SmolStr, Value)>),
    /// What an `any` holds when it is a map: keys in the order they came.
    Map(Vec<(SmolStr, Value)>),
    /// One of the engine's vectors as a binding answers it: its numbers in
    /// field order, for the struct the call returns, with nothing to allocate.
    Vector([f64; 4]),
    /// An `any` already in the module's memory, at this address: handed to an
    /// `any` parameter of the same module as it is, one count more, never copied.
    Held(u32),
}

impl Value {
    pub fn field(&self, name: &str) -> Option<&Value> {
        match self {
            Value::Struct(_, fields) => fields.iter().find(|(n, _)| n == name).map(|(_, v)| v),
            _ => None,
        }
    }
}

/// Something module memory can be read from: a live instance, or a copy.
pub(crate) trait Reader {
    fn bytes(&self, at: usize, len: usize) -> Vec<u8>;
    /// `out.len()` bytes at `at` into `out`, allocating nothing.
    fn fill(&self, at: usize, out: &mut [u8]);
    /// The id of the function table slot `slot` holds: a copy has no table,
    /// so it answers the slot.
    fn fn_id(&self, slot: u32) -> i64 {
        i64::from(slot)
    }
}

impl Reader for [u8] {
    fn bytes(&self, at: usize, len: usize) -> Vec<u8> {
        self.get(at..at + len)
            .map_or_else(|| vec![0; len], <[u8]>::to_vec)
    }
    fn fill(&self, at: usize, out: &mut [u8]) {
        super::engine::copy_from(self, at, out);
    }
}

pub(crate) fn rd32(r: &(impl Reader + ?Sized), at: usize) -> u32 {
    let mut word = [0; 4];
    r.fill(at, &mut word);
    u32::from_le_bytes(word)
}
pub(crate) fn rd64(r: &(impl Reader + ?Sized), at: usize) -> u64 {
    let mut word = [0; 8];
    r.fill(at, &mut word);
    u64::from_le_bytes(word)
}

/// The float in `bits`, as a module hands it out. A NaN's sign and payload
/// are the hardware's, so the host only ever sees the canonical NaN.
pub(crate) fn float(bits: u64) -> f64 {
    const CANONICAL_NAN: u64 = 0x7ff8_0000_0000_0000;
    let x = f64::from_bits(bits);
    if x.is_nan() {
        f64::from_bits(CANONICAL_NAN)
    } else {
        x
    }
}

/// Field and element layout, as the compiler lays them out.
pub(crate) fn slots(meta: &Meta, ty: &Ty) -> Vec<(crate::Slot, Option<Ty>)> {
    use crate::Slot;
    match ty {
        Ty::Int | Ty::Node => vec![(Slot::I64, None)],
        Ty::Float => vec![(Slot::F64, None)],
        Ty::Bool | Ty::Fn(..) => vec![(Slot::I32, None)],
        Ty::Str | Ty::Bytes | Ty::Array(_) | Ty::Any => vec![(Slot::I32, Some(ty.clone()))],
        Ty::Void => vec![],
        Ty::Struct(s) if meta.is_class(s) => vec![(Slot::I32, Some(ty.clone()))],
        Ty::Struct(s) => meta
            .fields(s)
            .unwrap_or(&[])
            .iter()
            .flat_map(|(_, t)| slots(meta, t))
            .collect(),
        Ty::Optional(t) => {
            let mut v = slots(meta, t);
            v.push((Slot::I32, None));
            v
        }
        Ty::Map(..) => unreachable!("a map type is made its class before code is made"),
    }
}

/// How many bytes a class object of `s` takes: its header, then its fields.
pub(crate) fn object_size(meta: &Meta, s: &str) -> usize {
    OBJ_HEADER
        + 8 * meta
            .fields(s)
            .unwrap_or(&[])
            .iter()
            .map(|(_, t)| width(meta, t))
            .sum::<usize>()
}

/// Where a class object's fields start, after its count.
pub(crate) const OBJ_HEADER: usize = 8;

/// How many slots a value of `ty` takes, without listing them: what a host
/// call counts on every call.
pub(crate) fn width(meta: &Meta, ty: &Ty) -> usize {
    match ty {
        Ty::Void => 0,
        Ty::Optional(t) => width(meta, t) + 1,
        Ty::Struct(s) if meta.is_class(s) => 1,
        Ty::Struct(s) => meta
            .fields(s)
            .unwrap_or(&[])
            .iter()
            .map(|(_, t)| width(meta, t))
            .sum(),
        _ => 1,
    }
}

pub(crate) fn has_heap(meta: &Meta, ty: &Ty) -> bool {
    match ty {
        Ty::Str | Ty::Bytes | Ty::Array(_) | Ty::Any => true,
        Ty::Optional(t) => has_heap(meta, t),
        Ty::Struct(s) if meta.is_class(s) => true,
        Ty::Struct(s) => meta
            .fields(s)
            .unwrap_or(&[])
            .iter()
            .any(|(_, t)| has_heap(meta, t)),
        _ => false,
    }
}

/// A value whose slots start at `at` in memory.
pub(crate) fn read_value(meta: &Meta, m: &(impl Reader + ?Sized), ty: &Ty, at: usize) -> Value {
    match ty {
        Ty::Int => Value::Int(rd64(m, at) as i64),
        Ty::Node => Value::Node(rd64(m, at) as i64),
        Ty::Float => Value::Float(float(rd64(m, at))),
        Ty::Bool => Value::Bool(rd32(m, at) != 0),
        Ty::Fn(..) => Value::Int(m.fn_id(rd32(m, at))),
        Ty::Str => read_str(m, rd32(m, at) as usize),
        Ty::Bytes => read_bytes(m, rd32(m, at) as usize),
        Ty::Array(et) => read_array(meta, m, et, rd32(m, at) as usize),
        Ty::Any => read_any(meta, m, rd32(m, at) as usize),
        Ty::Void => Value::Void,
        // Nil reads as nothing; the flag sits after the value's own slots.
        Ty::Optional(t) => {
            if rd32(m, at + 8 * width(meta, t)) == 0 {
                Value::Void
            } else {
                read_value(meta, m, t, at)
            }
        }
        Ty::Struct(s) if meta.is_class(s) => read_object(meta, m, s, rd32(m, at) as usize),
        Ty::Map(..) => unreachable!("a map type is made its class before code is made"),
        Ty::Struct(s) => {
            let mut off = at;
            let fields = meta.fields(s).unwrap_or(&[]);
            let values = fields
                .iter()
                .map(|(n, t)| {
                    let v = read_value(meta, m, t, off);
                    off += 8 * width(meta, t);
                    (SmolStr::new(n), v)
                })
                .collect();
            Value::Struct(SmolStr::new(s), values)
        }
    }
}

thread_local! {
    /// The objects and `any` cells being read, outermost first: scripts that
    /// hold each other, or a map holding itself, make a cycle, and one met
    /// again inside itself reads as nil.
    static READING: std::cell::RefCell<Vec<usize>> = const { std::cell::RefCell::new(vec![]) };
}

/// The fields of the class object at `p`, as a struct; a null one is nothing.
pub(crate) fn read_object(meta: &Meta, m: &(impl Reader + ?Sized), s: &str, p: usize) -> Value {
    if p == 0 || READING.with(|reading| reading.borrow().contains(&p)) {
        return Value::Void;
    }
    Value::Struct(SmolStr::new(s), read_fields(meta, m, s, p, &|_| true))
}

/// The fields `wanted` names of the class object at `p`, which is not null.
pub(crate) fn read_fields(
    meta: &Meta,
    m: &(impl Reader + ?Sized),
    s: &str,
    p: usize,
    wanted: &dyn Fn(&str) -> bool,
) -> Vec<(SmolStr, Value)> {
    READING.with(|reading| reading.borrow_mut().push(p));
    let mut off = p + OBJ_HEADER;
    let fields = meta.fields(s).unwrap_or(&[]);
    let values = fields
        .iter()
        .filter_map(|(n, t)| {
            let at = off;
            off += 8 * width(meta, t);
            wanted(n).then(|| (SmolStr::new(n), read_value(meta, m, t, at)))
        })
        .collect();
    READING.with(|reading| reading.borrow_mut().pop());
    values
}

pub(crate) fn read_str(m: &(impl Reader + ?Sized), p: usize) -> Value {
    if p == 0 {
        return Value::Str(String::new());
    }
    let len = rd32(m, p + 4) as usize;
    Value::Str(
        String::from_utf8(m.bytes(p + 8, len))
            .unwrap_or_else(|bad| String::from_utf8_lossy(bad.as_bytes()).into_owned()),
    )
}

pub(crate) fn read_bytes(m: &(impl Reader + ?Sized), p: usize) -> Value {
    if p == 0 {
        return Value::Bytes(vec![]);
    }
    Value::Bytes(m.bytes(p + 8, rd32(m, p + 4) as usize))
}

/// The `i`th string of the array whose items start at `data`.
fn read_key(m: &(impl Reader + ?Sized), data: usize, i: usize) -> SmolStr {
    let p = if data == 0 {
        0
    } else {
        rd32(m, data + i * 8) as usize
    };
    if p == 0 {
        return SmolStr::default();
    }
    let len = rd32(m, p + 4) as usize;
    SmolStr::new(String::from_utf8_lossy(&m.bytes(p + 8, len)))
}

/// What the `any` cell at `p` holds; nil is `Void`.
pub(crate) fn read_any(meta: &Meta, m: &(impl Reader + ?Sized), p: usize) -> Value {
    use crate::anys::{BOOL, BYTES, FLOAT, INT, LIST, MAP, NODE, STR};
    if p == 0 {
        return Value::Void;
    }
    let at = p + 8;
    match rd32(m, p + 4) as i32 {
        BOOL => Value::Bool(rd32(m, at) != 0),
        INT => Value::Int(rd64(m, at) as i64),
        NODE => Value::Node(rd64(m, at) as i64),
        FLOAT => Value::Float(float(rd64(m, at))),
        STR => read_str(m, rd32(m, at) as usize),
        BYTES => read_bytes(m, rd32(m, at) as usize),
        LIST | MAP if READING.with(|reading| reading.borrow().contains(&p)) => Value::Void,
        LIST => {
            READING.with(|reading| reading.borrow_mut().push(p));
            let items = read_array(meta, m, &Ty::Any, rd32(m, at) as usize);
            READING.with(|reading| reading.borrow_mut().pop());
            items
        }
        MAP => {
            READING.with(|reading| reading.borrow_mut().push(p));
            let keys = rd32(m, at) as usize;
            let values = read_array(meta, m, &Ty::Any, rd32(m, at + 4) as usize);
            READING.with(|reading| reading.borrow_mut().pop());
            let Value::Array(values) = values else {
                return Value::Map(vec![]);
            };
            // Each key read straight into the pair: a short one is held inline.
            let data = if keys == 0 {
                0
            } else {
                rd32(m, keys + 12) as usize
            };
            Value::Map(
                values
                    .into_iter()
                    .enumerate()
                    .map(|(i, v)| (read_key(m, data, i), v))
                    .collect(),
            )
        }
        _ => Value::Void,
    }
}

/// What the payload of an `any` cell points at, borrowed from the value the
/// cell holds: a string's or a `bytes`'s bytes, a list's items, or a map's keys or values, each
/// made by the encoder as the array or string it is in memory.
///
/// Borrowed, so a map's values are written from where they stand: built as
/// a list of their own, every level of a nested map copied all below it
/// again, and a parsed document paid for its depth over and over.
pub(crate) enum Part<'a> {
    Packed(&'a [u8]),
    List(&'a [Value]),
    Keys(&'a [(SmolStr, Value)]),
    Values(&'a [(SmolStr, Value)]),
}

/// The tag and payload of a cell holding `v`, with whatever the payload
/// points at made by `heap`.
pub(crate) fn any_cell<E>(
    v: &Value,
    mut heap: impl FnMut(Part<'_>) -> Result<u32, E>,
) -> Result<Option<(i32, u64)>, E> {
    use crate::anys::{BOOL, BYTES, FLOAT, INT, LIST, MAP, NODE, STR};
    Ok(Some(match v {
        // A binding answers a vector only for a struct, never for an `any`;
        // a held cell is encoded as itself, before it would reach here.
        Value::Void | Value::Vector(_) | Value::Held(_) => return Ok(None),
        Value::Bool(b) => (BOOL, u64::from(*b)),
        Value::Int(x) => (INT, *x as u64),
        Value::Node(x) => (NODE, *x as u64),
        Value::Float(x) => (FLOAT, x.to_bits()),
        Value::Str(s) => (STR, u64::from(heap(Part::Packed(s.as_bytes()))?)),
        Value::Bytes(b) => (BYTES, u64::from(heap(Part::Packed(b))?)),
        Value::Array(items) => (LIST, u64::from(heap(Part::List(items))?)),
        Value::Map(entries) | Value::Struct(_, entries) => {
            let k = heap(Part::Keys(entries))?;
            let v = heap(Part::Values(entries))?;
            (MAP, u64::from(k) | (u64::from(v) << 32))
        }
    }))
}

/// A string's 8-byte header in memory: its count of one, its length. Its text
/// follows, written from the string itself.
pub(crate) fn str_header(len: usize) -> [u8; 8] {
    let mut b = [0; 8];
    b[..4].copy_from_slice(&1i32.to_le_bytes());
    b[4..].copy_from_slice(&(len as u32).to_le_bytes());
    b
}

/// An array's 16-byte header: its count of one, its length and capacity,
/// where its items are.
pub(crate) fn array_header(len: usize, data: u32) -> [u8; 16] {
    let mut b = [0; 16];
    b[..4].copy_from_slice(&1i32.to_le_bytes());
    b[4..8].copy_from_slice(&(len as u32).to_le_bytes());
    b[8..12].copy_from_slice(&(len as u32).to_le_bytes());
    b[12..].copy_from_slice(&data.to_le_bytes());
    b
}

/// The 16 bytes of a cell: one reference, the tag, the payload.
pub(crate) fn cell_bytes(tag: i32, payload: u64) -> [u8; 16] {
    let mut b = [0; 16];
    b[..4].copy_from_slice(&1i32.to_le_bytes());
    b[4..8].copy_from_slice(&tag.to_le_bytes());
    b[8..].copy_from_slice(&payload.to_le_bytes());
    b
}

fn read_array(meta: &Meta, m: &(impl Reader + ?Sized), et: &Ty, p: usize) -> Value {
    if p == 0 {
        return Value::Array(vec![]);
    }
    let (len, data) = (rd32(m, p + 4) as usize, rd32(m, p + 12) as usize);
    let esz = 8 * width(meta, et);
    Value::Array(
        (0..len)
            .map(|i| read_value(meta, m, et, data + i * esz))
            .collect(),
    )
}

/// A value held in slots outside memory: scalars from the slots themselves,
/// strings and arrays through `m`.
pub(crate) fn decode(meta: &Meta, m: &(impl Reader + ?Sized), ty: &Ty, raw: &[Raw]) -> Value {
    let scalar = |r: Raw| match r {
        Raw::I32(x) => x as u64,
        Raw::I64(x) => x as u64,
        Raw::F64(x) => x.to_bits(),
    };
    match ty {
        Ty::Int => Value::Int(scalar(raw[0]) as i64),
        Ty::Node => Value::Node(scalar(raw[0]) as i64),
        Ty::Float => match raw[0] {
            Raw::F64(x) => Value::Float(x),
            r => Value::Float(float(scalar(r))),
        },
        Ty::Bool => Value::Bool(raw[0].i32() != 0),
        Ty::Fn(..) => Value::Int(m.fn_id(raw[0].i32().cast_unsigned())),
        Ty::Str => read_str(m, raw[0].i32() as u32 as usize),
        Ty::Bytes => read_bytes(m, raw[0].i32() as u32 as usize),
        Ty::Array(et) => read_array(meta, m, et, raw[0].i32() as u32 as usize),
        Ty::Any => read_any(meta, m, raw[0].i32() as u32 as usize),
        Ty::Void => Value::Void,
        Ty::Optional(t) => match raw.last() {
            Some(flag) if flag.i32() != 0 => decode(meta, m, t, &raw[..raw.len() - 1]),
            _ => Value::Void,
        },
        Ty::Struct(s) if meta.is_class(s) => read_object(meta, m, s, raw[0].i32() as u32 as usize),
        Ty::Map(..) => unreachable!("a map type is made its class before code is made"),
        Ty::Struct(s) => {
            let mut at = 0;
            let fields = meta.fields(s).unwrap_or(&[]);
            let values = fields
                .iter()
                .map(|(n, t)| {
                    let k = width(meta, t);
                    let v = decode(meta, m, t, &raw[at..at + k]);
                    at += k;
                    (SmolStr::new(n), v)
                })
                .collect();
            Value::Struct(SmolStr::new(s), values)
        }
    }
}

/// The slots of a value with no strings or arrays in it, for a host function's result.
pub(crate) fn encode_plain(meta: &Meta, ty: &Ty, v: &Value) -> Result<Vec<Raw>, String> {
    Ok(match (ty, v) {
        (Ty::Void, _) => vec![],
        (Ty::Int, Value::Int(x)) | (Ty::Node, Value::Node(x) | Value::Int(x)) => vec![Raw::I64(*x)],
        (Ty::Float, Value::Float(x)) => vec![Raw::F64(*x)],
        (Ty::Float, Value::Int(x)) => vec![Raw::F64(*x as f64)],
        (Ty::Bool, Value::Bool(b)) => vec![Raw::I32(i32::from(*b))],
        (Ty::Struct(s), _) if meta.is_class(s) => {
            return Err(format!("a {s} is an object the module makes"));
        }
        (Ty::Struct(s), Value::Struct(_, fields)) => {
            let mut out = vec![];
            for (n, t) in meta.fields(s).unwrap_or(&[]) {
                let fv = fields
                    .iter()
                    .find(|(k, _)| k == n)
                    .map_or(&Value::Void, |(_, v)| v);
                out.extend(encode_plain(meta, t, fv)?);
            }
            out
        }
        (
            Ty::Int | Ty::Node | Ty::Float | Ty::Bool | Ty::Struct(_) | Ty::Any | Ty::Optional(_),
            Value::Void,
        ) => zero(meta, ty),
        (Ty::Optional(t), v) => {
            let mut out = encode_plain(meta, t, v)?;
            out.push(Raw::I32(1));
            out
        }
        _ => return Err(format!("{v:?} is not a {}", crate::show(ty))),
    })
}

pub(crate) fn zero(meta: &Meta, ty: &Ty) -> Vec<Raw> {
    slots(meta, ty)
        .into_iter()
        .map(|(s, _)| match s {
            crate::Slot::I64 => Raw::I64(0),
            crate::Slot::F64 => Raw::F64(0.0),
            crate::Slot::I32 => Raw::I32(0),
        })
        .collect()
}
