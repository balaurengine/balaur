// A build as bytes, opened by the hash of the compiler's source: a host skips
// the compiler when nothing changed, and reads any other compiler's as none.

use std::collections::HashMap;
use std::sync::Arc;

use crate::{
    Compiled, ExternInfo, FnInfo, HostSignature, Import, Link, Literal, Meta, Probe, Slot, Ty,
    Unit, VarInfo,
};

impl Compiled {
    /// The build of the compiler this is, as [`Compiled::to_bytes`] opens
    /// with: a hash of its source.
    pub const COMPILER: &str = env!("BALAUR_BS_SOURCE");

    /// The build of the compiler that wrote `bytes`, as [`Compiled::COMPILER`] spells
    /// it; `None` for bytes [`Compiled::to_bytes`] did not write.
    #[must_use]
    pub fn compiler_of(bytes: &[u8]) -> Option<String> {
        let hash = Reader(bytes).str()?;
        (hash.len() == Self::COMPILER.len() && hash.bytes().all(|b| b.is_ascii_hexdigit()))
            .then_some(hash)
    }

    /// This build as bytes: [`Compiled::from_bytes`] reads it back. `linked`
    /// is not kept.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        self.to_bytes_over(None)
    }

    /// This build as bytes, each run of structs and of `pub` fields that
    /// `base` holds too written as where it sits there: a pack's units name
    /// the engine's records its project unit holds, some 600 of them each.
    /// [`Compiled::from_bytes_over`] reads it back over the same `base`.
    #[must_use]
    pub fn to_bytes_over(&self, base: Option<&Compiled>) -> Vec<u8> {
        let mut w = Writer(Vec::with_capacity(self.wasm.len() + 4096));
        let none = Meta::default();
        let base = base.map_or(&none, |b| &*b.meta);
        w.str(Self::COMPILER);
        w.bytes(&self.wasm);
        w.str(&self.key);
        let m = &self.meta;
        w.shared(&m.structs, &base.structs, |w, shape| {
            let (n, fields) = &**shape;
            w.str(n);
            w.list(fields, |w, (f, t)| {
                w.str(f);
                w.ty(t);
            });
        });
        w.list(&m.classes, |w, c| w.str(c));
        w.list(&m.fns, |w, f| {
            w.str(&f.key);
            w.str(f.owner.as_deref().unwrap_or_default());
            w.list(&f.params, Writer::ty);
            w.ty(&f.ret);
            w.bool(f.is_async);
            w.bool(f.public);
            w.u32(f.frame_size);
        });
        w.list(&m.externs, |w, x| {
            w.str(&x.name);
            w.list(&x.params, Writer::ty);
            w.ty(&x.ret);
            w.bool(x.is_async);
        });
        w.list(&m.func_names, |w, n| w.str(n));
        w.bool(m.debug);
        w.list(&m.probes, |w, probe| {
            w.u32(probe.func);
            w.u32(probe.line);
            w.u32(probe.col);
            w.list(&probe.vars, |w, var| {
                w.str(&var.name);
                w.ty(&var.ty);
                w.u32(var.offset);
            });
        });
        w.bool(m.metered);
        w.bool(m.profiled);
        w.bool(m.direct);
        w.list(&m.uses, |w, u| w.str(u));
        w.list(&m.imports, |w, i| {
            w.str(&i.name);
            w.slots(&i.params);
            w.slots(&i.results);
        });
        w.list(&m.host_calls, Writer::host_call);
        w.list(&m.defaults, |w, (n, fields)| {
            w.str(n);
            w.list(fields, |w, (f, public, lit)| {
                w.str(f);
                w.bool(*public);
                w.literal(lit);
            });
        });
        w.bool(m.unit.is_some());
        if let Some(u) = &m.unit {
            w.u32(u.data_len);
            w.list(&u.fns, |w, f| w.str(f));
            w.list(&u.links, |w, l| {
                w.str(&l.file);
                w.str(&l.export);
                w.slots(&l.params);
                w.slots(&l.results);
            });
            w.u32(u.breaks_at);
            w.u32(u.rows_at);
        }
        w.list(&m.class_files, |w, (class, file)| {
            w.str(class);
            w.str(file);
        });
        w.shared(&m.public_fields, &base.public_fields, |w, shown| {
            let (ty, fields) = &**shown;
            w.str(ty);
            w.list(fields, |w, (name, doc)| {
                w.str(name);
                w.str(doc);
            });
        });
        w.list(&m.variants, |w, (ty, names)| {
            w.str(ty);
            w.list(names, |w, name| w.str(name));
        });
        w.0
    }

    /// A build [`Compiled::to_bytes`] wrote, or `None` for bytes it did not
    /// write, or that another build of the compiler did.
    #[must_use]
    pub fn from_bytes(bytes: &[u8]) -> Option<Compiled> {
        Self::from_bytes_over(bytes, None)
    }

    /// A build [`Compiled::to_bytes_over`] wrote over `base`, or `None` as
    /// for [`Compiled::from_bytes`], or for a run past what `base` holds.
    #[must_use]
    pub fn from_bytes_over(bytes: &[u8], base: Option<&Compiled>) -> Option<Compiled> {
        let none = Meta::default();
        let base = base.map_or(&none, |b| &*b.meta);
        let mut r = Reader(bytes);
        if r.str()? != Self::COMPILER {
            return None;
        }
        let wasm = r.bytes()?.to_vec();
        let key = r.str()?;
        let structs = r.shared(&base.structs, |r| {
            Some(Arc::new((r.str()?, r.list(|r| Some((r.str()?, r.ty()?)))?)))
        })?;
        let classes = r.list(Reader::str)?;
        let fns = r.list(|r| {
            Some(FnInfo {
                key: r.str()?,
                // "" for none: no struct is named that.
                owner: Some(r.str()?).filter(|o| !o.is_empty()),
                params: r.list(Reader::ty)?,
                ret: r.ty()?,
                is_async: r.bool()?,
                public: r.bool()?,
                frame_size: r.u32()?,
            })
        })?;
        let externs = r.list(|r| {
            Some(ExternInfo {
                name: r.str()?,
                params: r.list(Reader::ty)?,
                ret: r.ty()?,
                is_async: r.bool()?,
            })
        })?;
        let func_names = r.list(Reader::str)?;
        let debug = r.bool()?;
        let probes = r.list(Reader::probe)?;
        let (metered, profiled, direct) = (r.bool()?, r.bool()?, r.bool()?);
        let uses = r.list(Reader::str)?;
        let imports = r.list(|r| {
            Some(Import {
                name: r.str()?,
                params: r.slots()?,
                results: r.slots()?,
            })
        })?;
        let host_calls = r.list(|r| {
            Some(HostSignature {
                key: r.str()?,
                params: r.list(Reader::ty)?,
                ret: r.ty()?,
                is_async: r.bool()?,
                // Who may call it was settled when the unit compiled.
                editor: false,
                effect: *crate::HostEffect::ALL.get(r.u32()? as usize)?,
                passes_any: r.bool()?,
                ..HostSignature::default()
            })
        })?;
        let defaults = r.list(|r| {
            Some((
                r.str()?,
                r.list(|r| Some((r.str()?, r.bool()?, r.literal()?)))?,
            ))
        })?;
        let unit = if r.bool()? { Some(r.unit()?) } else { None };
        let (class_files, public_fields, variants) = r.shapes(&base.public_fields)?;
        let meta = Meta {
            structs,
            classes,
            fns,
            externs,
            probes,
            func_names,
            debug,
            metered,
            profiled,
            direct,
            uses,
            imports,
            host_calls,
            defaults,
            unit,
            class_files,
            public_fields,
            variants,
            ..Meta::default()
        };
        r.0.is_empty().then_some(Compiled {
            wasm,
            meta: Arc::new(meta.indexed()),
            key,
            linked: vec![],
            hash: std::sync::OnceLock::new(),
        })
    }
}

/// Lengths are little-endian u32s, a type a tag byte and its parts; no
/// `linked`. A shared list's piece is a tag byte, 0 for an item written out, 1
/// for a run of a base build's own, its start and length.
struct Writer(Vec<u8>);

/// One piece of a shared list: an item of its own, or a run of the base's.
enum Piece {
    Own(usize),
    Run(usize, usize),
}

/// What a shared list's items are found by in the base.
trait Named {
    fn name(&self) -> &str;
}

impl<T> Named for (String, T) {
    fn name(&self) -> &str {
        &self.0
    }
}

impl<T: Named> Named for Arc<T> {
    fn name(&self) -> &str {
        (**self).name()
    }
}

impl Writer {
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn host_call(&mut self, h: &HostSignature) {
        self.str(&h.key);
        self.list(&h.params, Writer::ty);
        self.ty(&h.ret);
        self.bool(h.is_async);
        let effect = crate::HostEffect::ALL.iter().position(|e| *e == h.effect);
        self.len(effect.unwrap_or_default());
        self.bool(h.passes_any);
    }
    fn len(&mut self, n: usize) {
        self.u32(u32::try_from(n).unwrap_or(u32::MAX));
    }
    fn bool(&mut self, b: bool) {
        self.0.push(u8::from(b));
    }
    fn bytes(&mut self, b: &[u8]) {
        self.len(b.len());
        self.0.extend_from_slice(b);
    }
    fn str(&mut self, s: &str) {
        self.bytes(s.as_bytes());
    }
    fn list<T>(&mut self, items: &[T], mut each: impl FnMut(&mut Self, &T)) {
        self.len(items.len());
        for item in items {
            each(self, item);
        }
    }
    /// `items` as pieces: each run `base` holds in the same order as where it
    /// starts there and how long it is, anything else written out by `each`.
    fn shared<T: PartialEq + Named>(
        &mut self,
        items: &[T],
        base: &[T],
        mut each: impl FnMut(&mut Self, &T),
    ) {
        let mut at: HashMap<&str, usize> = HashMap::default();
        for (i, item) in base.iter().enumerate() {
            at.entry(item.name()).or_insert(i);
        }
        let mut pieces = Vec::new();
        let mut i = 0;
        while i < items.len() {
            if let Some(&j) = at.get(items[i].name()).filter(|&&j| base[j] == items[i]) {
                let run = items[i..]
                    .iter()
                    .zip(&base[j..])
                    .take_while(|(a, b)| a == b)
                    .count();
                pieces.push(Piece::Run(j, run));
                i += run;
            } else {
                pieces.push(Piece::Own(i));
                i += 1;
            }
        }
        self.len(pieces.len());
        for piece in pieces {
            match piece {
                Piece::Own(i) => {
                    self.0.push(0);
                    each(self, &items[i]);
                }
                Piece::Run(start, len) => {
                    self.0.push(1);
                    self.len(start);
                    self.len(len);
                }
            }
        }
    }
    fn slots(&mut self, slots: &[Slot]) {
        self.list(slots, |w, s| {
            w.0.push(match s {
                Slot::I32 => 0,
                Slot::I64 => 1,
                Slot::F64 => 2,
            });
        });
    }
    fn ty(&mut self, t: &Ty) {
        match t {
            Ty::Int => self.0.push(0),
            Ty::Float => self.0.push(1),
            Ty::Bool => self.0.push(2),
            Ty::Str => self.0.push(3),
            Ty::Node => self.0.push(4),
            Ty::Void => self.0.push(5),
            Ty::Any => self.0.push(6),
            Ty::Array(e) => {
                self.0.push(7);
                self.ty(e);
            }
            Ty::Optional(e) => {
                self.0.push(8);
                self.ty(e);
            }
            Ty::Struct(s) => {
                self.0.push(9);
                self.str(s);
            }
            Ty::Fn(params, ret, refs) => {
                self.0.push(10);
                self.list(params, Writer::ty);
                self.ty(ret);
                self.list(refs, |w, r| w.bool(*r));
            }
            Ty::Map(key, value) => {
                self.0.push(11);
                self.ty(key);
                self.ty(value);
            }
            Ty::Bytes => self.0.push(12),
        }
    }
    fn literal(&mut self, l: &Literal) {
        match l {
            Literal::Int(x) => {
                self.0.push(0);
                self.0.extend_from_slice(&x.to_le_bytes());
            }
            Literal::Float(x) => {
                self.0.push(1);
                self.0.extend_from_slice(&x.to_bits().to_le_bytes());
            }
            Literal::Bool(b) => {
                self.0.push(2);
                self.bool(*b);
            }
            Literal::Str(s) => {
                self.0.push(3);
                self.str(s);
            }
            Literal::Vec2(values) => {
                self.0.push(4);
                for value in values {
                    self.0.extend_from_slice(&value.to_bits().to_le_bytes());
                }
            }
        }
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    /// A unit's link data.
    fn unit(&mut self) -> Option<Unit> {
        Some(Unit {
            data_len: self.u32()?,
            fns: self.list(Reader::str)?,
            links: self.list(|r| {
                Some(Link {
                    file: r.str()?,
                    export: r.str()?,
                    params: r.slots()?,
                    results: r.slots()?,
                })
            })?,
            breaks_at: self.u32()?,
            rows_at: self.u32()?,
        })
    }

    /// Each class's file, each struct's `pub` fields, and each enum's variants.
    #[allow(
        clippy::type_complexity,
        reason = "three of Meta's own fields, read in order"
    )]
    fn shapes(
        &mut self,
        base: &[crate::PublicFields],
    ) -> Option<(
        Vec<(String, String)>,
        Vec<crate::PublicFields>,
        Vec<(String, Vec<String>)>,
    )> {
        let class_files = self.list(|r| Some((r.str()?, r.str()?)))?;
        let public_fields = self.shared(base, |r| {
            Some(Arc::new((
                r.str()?,
                r.list(|r| Some((r.str()?, r.str()?)))?,
            )))
        })?;
        let variants = self.list(|r| Some((r.str()?, r.list(Reader::str)?)))?;
        Some((class_files, public_fields, variants))
    }

    fn probe(&mut self) -> Option<Probe> {
        Some(Probe {
            func: self.u32()?,
            line: self.u32()?,
            col: self.u32()?,
            vars: self.list(|r| {
                Some(VarInfo {
                    name: r.str()?,
                    ty: r.ty()?,
                    offset: r.u32()?,
                })
            })?,
        })
    }

    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }
    fn byte(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    fn bool(&mut self) -> Option<bool> {
        Some(self.byte()? != 0)
    }
    fn bytes(&mut self) -> Option<&[u8]> {
        let n = self.u32()? as usize;
        self.take(n)
    }
    fn str(&mut self) -> Option<String> {
        String::from_utf8(self.bytes()?.to_vec()).ok()
    }
    fn list<T>(&mut self, mut each: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let n = self.u32()? as usize;
        // A count past what is left is no list this wrote.
        if n > self.0.len() {
            return None;
        }
        (0..n).map(|_| each(self)).collect()
    }
    /// A list [`Writer::shared`] wrote over `base`.
    fn shared<T: Clone>(
        &mut self,
        base: &[T],
        mut each: impl FnMut(&mut Self) -> Option<T>,
    ) -> Option<Vec<T>> {
        let n = self.u32()? as usize;
        if n > self.0.len() {
            return None;
        }
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            match self.byte()? {
                0 => out.push(each(self)?),
                1 => {
                    let start = self.u32()? as usize;
                    let len = self.u32()? as usize;
                    out.extend_from_slice(base.get(start..start.checked_add(len)?)?);
                }
                _ => return None,
            }
        }
        Some(out)
    }
    fn slots(&mut self) -> Option<Vec<Slot>> {
        self.list(|r| match r.byte()? {
            0 => Some(Slot::I32),
            1 => Some(Slot::I64),
            2 => Some(Slot::F64),
            _ => None,
        })
    }
    fn ty(&mut self) -> Option<Ty> {
        Some(match self.byte()? {
            0 => Ty::Int,
            1 => Ty::Float,
            2 => Ty::Bool,
            3 => Ty::Str,
            4 => Ty::Node,
            5 => Ty::Void,
            6 => Ty::Any,
            7 => Ty::Array(Box::new(self.ty()?)),
            8 => Ty::Optional(Box::new(self.ty()?)),
            9 => Ty::Struct(self.str()?),
            10 => Ty::Fn(
                self.list(Reader::ty)?,
                Box::new(self.ty()?),
                self.list(Reader::bool)?,
            ),
            11 => Ty::Map(Box::new(self.ty()?), Box::new(self.ty()?)),
            12 => Ty::Bytes,
            _ => return None,
        })
    }
    fn literal(&mut self) -> Option<Literal> {
        Some(match self.byte()? {
            0 => Literal::Int(self.u64()?.cast_signed()),
            1 => Literal::Float(f64::from_bits(self.u64()?)),
            2 => Literal::Bool(self.bool()?),
            3 => Literal::Str(self.str()?),
            4 => Literal::Vec2([f64::from_bits(self.u64()?), f64::from_bits(self.u64()?)]),
            _ => return None,
        })
    }
}
