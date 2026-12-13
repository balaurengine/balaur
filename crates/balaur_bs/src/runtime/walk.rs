//! A value walked where it lies in a module's memory, for a call that reads
//! its argument once and keeps nothing: `json::encode` writes a list from
//! the script's own memory, with no copy of it built first.

use std::borrow::Cow;

use super::Raw;
use super::values::{OBJ_HEADER, float, rd32, rd64, width};
use crate::{Meta, Ty};

/// What a walk tells, in order: a list's or a map's items between it and its
/// [`Walk::end`], a map's each after its [`Walk::key`].
pub trait Walk {
    fn nil(&mut self);
    fn flag(&mut self, b: bool);
    fn int(&mut self, n: i64);
    fn num(&mut self, x: f64);
    fn node(&mut self, id: i64);
    fn text(&mut self, s: &str);
    fn bytes(&mut self, b: &[u8]);
    fn list(&mut self);
    fn map(&mut self);
    fn key(&mut self, key: &str);
    fn end(&mut self);
}

/// The records a script holds as a struct and the engine as a list of its
/// numbers, and how many numbers each is.
const VECTORS: [(&str, usize); 5] = [
    ("Vec2", 2),
    ("Vec3", 3),
    ("Color", 4),
    ("Transform2d", 6),
    ("Transform3d", 12),
];

/// One walk over `memory`, with the objects and `any` cells it is inside:
/// one met again inside itself walks as nil, as a read reads it.
pub(crate) struct Walker<'a> {
    pub meta: &'a Meta,
    pub memory: &'a [u8],
    pub out: &'a mut dyn Walk,
    // Inline for the depths data has, so a walk allocates nothing.
    inside: smallvec::SmallVec<[usize; 16]>,
}

impl<'a> Walker<'a> {
    pub(crate) fn new(meta: &'a Meta, memory: &'a [u8], out: &'a mut dyn Walk) -> Self {
        Self {
            meta,
            memory,
            out,
            inside: smallvec::SmallVec::new(),
        }
    }

    /// The value of type `ty` in an argument's slots.
    pub(crate) fn slots(&mut self, ty: &Ty, raw: &[Raw]) {
        match ty {
            Ty::Int => self.out.int(bits(raw[0]).cast_signed()),
            Ty::Node => self.out.node(bits(raw[0]).cast_signed()),
            Ty::Float => self.out.num(float(bits(raw[0]))),
            Ty::Bool => self.out.flag(raw[0].i32() != 0),
            Ty::Fn(..) => self.out.int(i64::from(raw[0].i32())),
            Ty::Void => self.out.nil(),
            Ty::Optional(t) => match raw.last() {
                Some(flag) if flag.i32() != 0 => self.slots(t, &raw[..raw.len() - 1]),
                _ => self.out.nil(),
            },
            Ty::Struct(s) if !self.meta.is_class(s) => {
                if let Some(count) = vector_count(s) {
                    let mut numbers = vec![];
                    self.slot_numbers(ty, raw, &mut numbers);
                    return self.vector(&numbers, count);
                }
                let fields = self.meta.fields(s).unwrap_or(&[]);
                self.out.map();
                let mut at = 0;
                for (name, t) in fields {
                    let k = width(self.meta, t);
                    let part = &raw[at..at + k];
                    at += k;
                    if self.is_nil_slots(t, part) {
                        continue;
                    }
                    self.out.key(name);
                    self.slots(t, part);
                }
                self.out.end();
            }
            _ => self.pointed(ty, raw[0].i32().cast_unsigned() as usize),
        }
    }

    /// The value of type `ty` stored at `at`.
    fn at(&mut self, ty: &Ty, at: usize) {
        let m = self.memory;
        match ty {
            Ty::Int => self.out.int(rd64(m, at).cast_signed()),
            Ty::Node => self.out.node(rd64(m, at).cast_signed()),
            Ty::Float => self.out.num(float(rd64(m, at))),
            Ty::Bool => self.out.flag(rd32(m, at) != 0),
            Ty::Fn(..) => self.out.int(i64::from(rd32(m, at))),
            Ty::Void => self.out.nil(),
            Ty::Optional(t) => {
                if rd32(m, at + 8 * width(self.meta, t)) == 0 {
                    self.out.nil();
                } else {
                    self.at(t, at);
                }
            }
            Ty::Struct(s) if !self.meta.is_class(s) => self.fields_at(s, at),
            _ => self.pointed(ty, rd32(m, at) as usize),
        }
    }

    /// What a pointer of type `ty` points at: a string, bytes, a list, an
    /// `any` cell or a class object.
    fn pointed(&mut self, ty: &Ty, p: usize) {
        match ty {
            Ty::Str => {
                let text = self.text(p);
                self.out.text(&text);
            }
            Ty::Bytes => {
                let bytes = self.packed(p);
                self.out.bytes(bytes);
            }
            Ty::Array(et) => self.array(et, p),
            Ty::Any => self.any(p),
            Ty::Struct(_) if p == 0 || self.inside.contains(&p) => self.out.nil(),
            Ty::Struct(s) => {
                self.inside.push(p);
                self.fields_at(s, p + OBJ_HEADER);
                self.inside.pop();
            }
            _ => self.out.nil(),
        }
    }

    fn fields_at(&mut self, s: &str, start: usize) {
        if let Some(count) = vector_count(s) {
            let mut numbers = vec![];
            self.memory_numbers(&Ty::Struct(s.into()), start, &mut numbers);
            return self.vector(&numbers, count);
        }
        let meta = self.meta;
        self.out.map();
        let mut at = start;
        for (name, t) in meta.fields(s).unwrap_or(&[]) {
            let here = at;
            at += 8 * width(meta, t);
            if self.is_nil_at(t, here) {
                continue;
            }
            self.out.key(name);
            self.at(t, here);
        }
        self.out.end();
    }

    /// A vector record's numbers as a list, as the engine holds it.
    fn vector(&mut self, numbers: &[f64], count: usize) {
        self.out.list();
        for at in 0..count {
            let number = numbers.get(at).copied().unwrap_or(0.0);
            self.out.num(f64::from(number as f32));
        }
        self.out.end();
    }

    #[allow(clippy::cast_precision_loss, reason = "a vector holds floats")]
    fn slot_numbers(&self, ty: &Ty, raw: &[Raw], out: &mut Vec<f64>) {
        match ty {
            Ty::Float => out.push(float(bits(raw[0]))),
            Ty::Int => out.push(bits(raw[0]).cast_signed() as f64),
            Ty::Struct(s) if !self.meta.is_class(s) => {
                let mut at = 0;
                for (_, t) in self.meta.fields(s).unwrap_or(&[]) {
                    let k = width(self.meta, t);
                    self.slot_numbers(t, &raw[at..at + k], out);
                    at += k;
                }
            }
            _ => {}
        }
    }

    #[allow(clippy::cast_precision_loss, reason = "a vector holds floats")]
    fn memory_numbers(&self, ty: &Ty, at: usize, out: &mut Vec<f64>) {
        match ty {
            Ty::Float => out.push(float(rd64(self.memory, at))),
            Ty::Int => out.push(rd64(self.memory, at).cast_signed() as f64),
            Ty::Struct(s) if !self.meta.is_class(s) => {
                let mut off = at;
                for (_, t) in self.meta.fields(s).unwrap_or(&[]) {
                    self.memory_numbers(t, off, out);
                    off += 8 * width(self.meta, t);
                }
            }
            _ => {}
        }
    }

    fn is_nil_slots(&self, ty: &Ty, raw: &[Raw]) -> bool {
        match ty {
            Ty::Void => true,
            Ty::Optional(_) => raw.last().is_none_or(|flag| flag.i32() == 0),
            Ty::Any => raw[0].i32() == 0,
            Ty::Struct(s) if self.meta.is_class(s) => {
                self.no_object(raw[0].i32().cast_unsigned() as usize)
            }
            _ => false,
        }
    }

    fn is_nil_at(&self, ty: &Ty, at: usize) -> bool {
        match ty {
            Ty::Void => true,
            Ty::Optional(t) => rd32(self.memory, at + 8 * width(self.meta, t)) == 0,
            Ty::Any => rd32(self.memory, at) == 0,
            Ty::Struct(s) if self.meta.is_class(s) => {
                self.no_object(rd32(self.memory, at) as usize)
            }
            _ => false,
        }
    }

    /// An object field that reads as nil: none, or one the walk is inside.
    fn no_object(&self, p: usize) -> bool {
        p == 0 || self.inside.contains(&p)
    }

    fn array(&mut self, et: &Ty, p: usize) {
        self.out.list();
        if p != 0 {
            let m = self.memory;
            let (len, data) = (rd32(m, p + 4) as usize, rd32(m, p + 12) as usize);
            let size = 8 * width(self.meta, et);
            for i in 0..len {
                self.at(et, data + i * size);
            }
        }
        self.out.end();
    }

    fn any(&mut self, p: usize) {
        use crate::anys::{BOOL, BYTES, FLOAT, INT, LIST, MAP, NODE, STR};
        if p == 0 {
            return self.out.nil();
        }
        let m = self.memory;
        let at = p + 8;
        match rd32(m, p + 4).cast_signed() {
            BOOL => self.out.flag(rd32(m, at) != 0),
            INT => self.out.int(rd64(m, at).cast_signed()),
            NODE => self.out.node(rd64(m, at).cast_signed()),
            FLOAT => self.out.num(float(rd64(m, at))),
            STR => self.pointed(&Ty::Str, rd32(m, at) as usize),
            BYTES => self.pointed(&Ty::Bytes, rd32(m, at) as usize),
            LIST | MAP if self.inside.contains(&p) => self.out.nil(),
            LIST => {
                self.inside.push(p);
                self.array(&Ty::Any, rd32(m, at) as usize);
                self.inside.pop();
            }
            MAP => {
                self.inside.push(p);
                self.any_map(rd32(m, at) as usize, rd32(m, at + 4) as usize);
                self.inside.pop();
            }
            _ => self.out.nil(),
        }
    }

    fn any_map(&mut self, keys: usize, values: usize) {
        let m = self.memory;
        let key_data = if keys == 0 {
            0
        } else {
            rd32(m, keys + 12) as usize
        };
        let (len, data) = if values == 0 {
            (0, 0)
        } else {
            (rd32(m, values + 4) as usize, rd32(m, values + 12) as usize)
        };
        self.out.map();
        for i in 0..len {
            let p = if key_data == 0 {
                0
            } else {
                rd32(m, key_data + i * 8) as usize
            };
            let key = self.text(p);
            self.out.key(&key);
            self.any(rd32(m, data + i * 8) as usize);
        }
        self.out.end();
    }

    fn packed(&self, p: usize) -> &'a [u8] {
        if p == 0 {
            return &[];
        }
        let len = rd32(self.memory, p + 4) as usize;
        self.memory.get(p + 8..p + 8 + len).unwrap_or(&[])
    }

    fn text(&self, p: usize) -> Cow<'a, str> {
        String::from_utf8_lossy(self.packed(p))
    }
}

fn bits(r: Raw) -> u64 {
    match r {
        Raw::I32(x) => u64::from(x.cast_unsigned()),
        Raw::I64(x) => x.cast_unsigned(),
        Raw::F64(x) => x.to_bits(),
    }
}

fn vector_count(name: &str) -> Option<usize> {
    VECTORS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, count)| *count)
}
