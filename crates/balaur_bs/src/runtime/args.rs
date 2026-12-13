//! What an engine function is handed: the call's arguments where the module
//! left them. A number, a flag or a node is read from its slot when asked
//! for. A value of another kind is read out of the module's memory before the
//! call, once, since the engine function may call back into the module and
//! change it. A call that runs no script code reads a string where it lies.

use super::engine::{ImportCtx, Raw};
use super::host::CtxReader;
use super::values::{Reader, Value, decode, float, rd32, width};
use crate::{Meta, Ty};
use smallvec::SmallVec;
use std::borrow::Cow;

/// A call's arguments, each read as the engine function asks for it: `None`
/// for one not of that kind, which [`CallArgs::value`] reads whatever it is.
pub trait CallArgs {
    fn len(&self) -> usize;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn int(&self, index: usize) -> Option<i64>;
    fn float(&self, index: usize) -> Option<f64>;
    fn bool(&self, index: usize) -> Option<bool>;
    fn node(&self, index: usize) -> Option<i64>;
    fn text(&self, index: usize) -> Option<&str>;
    /// Missing, or nil.
    fn is_nil(&self, index: usize) -> bool;
    /// The argument whatever its kind; `Value::Void` past the last. Lent
    /// where it was read already, so converting it copies nothing twice.
    fn value(&self, index: usize) -> Cow<'_, Value>;
    /// [`CallArgs::value`] moved out where it was read already: a second read
    /// of the same argument finds `Value::Void`.
    fn take(&mut self, index: usize) -> Value {
        self.value(index).into_owned()
    }
    /// One of the engine's vectors, read from its slots: its numbers, and how
    /// many. `None` for anything else, which [`CallArgs::value`] reads.
    fn vector(&self, index: usize) -> Option<([f32; 4], usize)> {
        let _ = index;
        None
    }
    /// The address of an `any` argument held where the script left it, for a
    /// call that passes it on ([`crate::HostSignature::passes_any`]); 0 for nil.
    fn held_any(&self, index: usize) -> Option<u32> {
        let _ = index;
        None
    }
    /// The argument told to `out` where it lies in the script's memory, with
    /// no value built; `false` where it is not kept there, and
    /// [`CallArgs::value`] reads it.
    fn walk(&self, index: usize, out: &mut dyn super::Walk) -> bool {
        let _ = (index, out);
        false
    }
}

/// What a call that passes its `any` arguments on answers when it cannot,
/// before it runs anything: the call is made again with them read out.
pub const COPY_ARGS: &str = "the call copies its arguments";

/// Values already read, as an `extern fn` or a test has them.
pub struct Read<'a>(pub &'a [Value]);

impl CallArgs for Read<'_> {
    fn len(&self) -> usize {
        self.0.len()
    }
    fn int(&self, index: usize) -> Option<i64> {
        match self.0.get(index) {
            Some(Value::Int(number)) => Some(*number),
            _ => None,
        }
    }
    fn float(&self, index: usize) -> Option<f64> {
        match self.0.get(index) {
            Some(Value::Float(number)) => Some(*number),
            _ => None,
        }
    }
    fn bool(&self, index: usize) -> Option<bool> {
        match self.0.get(index) {
            Some(Value::Bool(flag)) => Some(*flag),
            _ => None,
        }
    }
    fn node(&self, index: usize) -> Option<i64> {
        match self.0.get(index) {
            Some(Value::Node(id)) => Some(*id),
            _ => None,
        }
    }
    fn text(&self, index: usize) -> Option<&str> {
        match self.0.get(index) {
            Some(Value::Str(text)) => Some(text),
            _ => None,
        }
    }
    fn is_nil(&self, index: usize) -> bool {
        matches!(self.0.get(index), None | Some(Value::Void))
    }
    fn value(&self, index: usize) -> Cow<'_, Value> {
        self.0
            .get(index)
            .map_or(Cow::Owned(Value::Void), Cow::Borrowed)
    }
}

/// What an import takes, worked out once: each parameter's type, where it
/// starts in the slots, with one more for where the last ends, how many floats
/// it is when one of the engine's vectors, and which live in memory.
pub(crate) struct Params {
    pub(crate) tys: Vec<Ty>,
    at: Vec<usize>,
    vectors: Vec<u8>,
    in_memory: Vec<usize>,
}

impl Params {
    pub(crate) fn of(meta: &Meta, tys: &[Ty]) -> Self {
        Self {
            tys: tys.to_vec(),
            at: offsets(meta, tys),
            vectors: tys.iter().map(vector_width).collect(),
            in_memory: (0..tys.len()).filter(|at| in_memory(&tys[*at])).collect(),
        }
    }
}

/// An import's arguments in its slots.
pub(crate) struct Slots<'a> {
    meta: &'a Meta,
    params: &'a Params,
    raw: &'a [Raw],
    /// Each argument that lives in memory, by its place.
    held: SmallVec<[(usize, Held<'a>); 2]>,
}

/// An argument that lives in memory: read before the call, a string lent
/// where it lies, a list or `any` left in the memory it lies in until it is
/// read or walked, or an `any`'s address for a call that passes it on.
enum Held<'a> {
    Read(Value),
    Lent(&'a str),
    Lies(&'a [u8]),
    At(u32),
}

/// What [`Slots::reading`] leaves where it lies.
#[derive(Clone, Copy)]
enum Keep<'a> {
    Nothing,
    Strings(&'a [u8]),
    Anys,
}

impl<'a> Slots<'a> {
    /// Each argument in memory read out of it before the call.
    pub(crate) fn read(
        meta: &'a Meta,
        ctx: &dyn ImportCtx,
        params: &'a Params,
        raw: &'a [Raw],
    ) -> Self {
        Self::reading(meta, ctx, params, raw, Keep::Nothing)
    }

    /// [`Slots::read`], with each string lent from `memory` rather than
    /// copied: for a call that runs no script code, so nothing changes the
    /// memory while it runs.
    pub(crate) fn lent(
        meta: &'a Meta,
        ctx: &'a dyn ImportCtx,
        params: &'a Params,
        raw: &'a [Raw],
    ) -> Self {
        match ctx.memory_bytes() {
            Some(memory) => Self::reading(meta, ctx, params, raw, Keep::Strings(memory)),
            None => Self::read(meta, ctx, params, raw),
        }
    }

    /// [`Slots::read`], with each `any` held by its address and not read.
    pub(crate) fn passing(
        meta: &'a Meta,
        ctx: &dyn ImportCtx,
        params: &'a Params,
        raw: &'a [Raw],
    ) -> Self {
        Self::reading(meta, ctx, params, raw, Keep::Anys)
    }

    fn reading(
        meta: &'a Meta,
        ctx: &dyn ImportCtx,
        params: &'a Params,
        raw: &'a [Raw],
        keep: Keep<'a>,
    ) -> Self {
        let mut held = SmallVec::new();
        for index in &params.in_memory {
            let (index, ty) = (*index, &params.tys[*index]);
            let slots = &raw[params.at[index]..params.at[index + 1]];
            let at = slots[0].i32() as u32;
            match (keep, ty) {
                (Keep::Strings(memory), Ty::Str) => {
                    if let Some(text) = lent_str(memory, at as usize) {
                        held.push((index, Held::Lent(text)));
                        continue;
                    }
                }
                (Keep::Strings(memory), Ty::Array(_)) => {
                    held.push((index, Held::Lies(memory)));
                    continue;
                }
                (Keep::Strings(memory), Ty::Any) if at != 0 => {
                    held.push((index, Held::Lies(memory)));
                    continue;
                }
                (Keep::Anys, Ty::Any) => {
                    held.push((index, Held::At(at)));
                    continue;
                }
                _ => {}
            }
            let value = match ctx.memory_bytes() {
                Some(memory) => read_held(meta, memory, ty, slots),
                None => read_held(meta, &CtxReader(ctx), ty, slots),
            };
            held.push((index, Held::Read(value)));
        }
        Slots {
            meta,
            params,
            raw,
            held,
        }
    }

    fn held(&self, index: usize) -> Option<&Held<'a>> {
        self.held
            .iter()
            .find(|(place, _)| *place == index)
            .map(|(_, held)| held)
    }

    /// Every argument whole, what was read moved out rather than copied.
    pub(crate) fn into_values(mut self) -> Vec<Value> {
        (0..self.params.tys.len())
            .map(|index| self.take(index))
            .collect()
    }

    fn slots_of(&self, index: usize) -> &'a [Raw] {
        &self.raw[self.params.at[index]..self.params.at[index + 1]]
    }

    fn slot(&self, index: usize) -> Option<Raw> {
        self.params
            .at
            .get(index)
            .and_then(|start| self.raw.get(*start))
            .copied()
    }
}

thread_local! {
    /// The buffers of strings calls were handed, for the next call's: a script
    /// names an action or a node by a string, frame after frame.
    static SPARE: std::cell::RefCell<Vec<Vec<u8>>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The most buffers kept, and the longest: past those, a call's own are freed.
const SPARE_COUNT: usize = 16;
const SPARE_LENGTH: usize = 4096;

fn read_held(meta: &Meta, memory: &(impl Reader + ?Sized), ty: &Ty, slots: &[Raw]) -> Value {
    if matches!(ty, Ty::Str) {
        return spare_str(memory, slots[0].i32() as u32 as usize);
    }
    decode(meta, memory, ty, slots)
}

/// The string at `at` as it lies in `memory`; `None` where it is no UTF-8,
/// which the copy reads in its stead.
fn lent_str(memory: &[u8], at: usize) -> Option<&str> {
    if at == 0 {
        return Some("");
    }
    let text = at.checked_add(8)?;
    let length = u32::from_le_bytes(memory.get(text - 4..text)?.try_into().ok()?) as usize;
    std::str::from_utf8(memory.get(text..text.checked_add(length)?)?).ok()
}

fn spare_str(memory: &(impl Reader + ?Sized), at: usize) -> Value {
    if at == 0 {
        return Value::Str(String::new());
    }
    let length = rd32(memory, at + 4) as usize;
    let mut bytes = SPARE
        .with(|spare| spare.borrow_mut().pop())
        .unwrap_or_default();
    bytes.clear();
    bytes.resize(length, 0);
    memory.fill(at + 8, &mut bytes);
    Value::Str(
        String::from_utf8(bytes)
            .unwrap_or_else(|bad| String::from_utf8_lossy(bad.as_bytes()).into_owned()),
    )
}

impl Drop for Slots<'_> {
    fn drop(&mut self) {
        for (_, held) in &mut self.held {
            if let Held::Read(Value::Str(text)) = std::mem::replace(held, Held::Read(Value::Void))
                && (1..=SPARE_LENGTH).contains(&text.capacity())
            {
                SPARE.with(|spare| {
                    let mut spare = spare.borrow_mut();
                    if spare.len() < SPARE_COUNT {
                        spare.push(text.into_bytes());
                    }
                });
            }
        }
    }
}

/// Where each of `tys` starts in the slots, then where the last ends.
pub(crate) fn offsets(meta: &Meta, tys: &[Ty]) -> Vec<usize> {
    let mut at = Vec::with_capacity(tys.len() + 1);
    let mut start = 0;
    for ty in tys {
        at.push(start);
        start += width(meta, ty);
    }
    at.push(start);
    at
}

// Whether a value of `ty` is more than its slots say.
fn in_memory(ty: &Ty) -> bool {
    if vector_width(ty) > 0 {
        return false;
    }
    !matches!(
        ty,
        Ty::Int | Ty::Float | Ty::Bool | Ty::Node | Ty::Fn(..) | Ty::Void
    )
}

/// How many floats one of the engine's vectors is, 0 for any other type. All
/// its fields sit in the call's own slots, so a binding reads them with nothing
/// to allocate.
pub(crate) fn vector_width(ty: &Ty) -> u8 {
    let Ty::Struct(name) = ty else {
        return 0;
    };
    match name.as_str() {
        "Vec2" => 2,
        "Vec3" => 3,
        "Color" => 4,
        _ => 0,
    }
}

fn bits(raw: Raw) -> i64 {
    match raw {
        Raw::I32(number) => i64::from(number),
        Raw::I64(number) => number,
        Raw::F64(number) => number.to_bits().cast_signed(),
    }
}

impl CallArgs for Slots<'_> {
    fn len(&self) -> usize {
        self.params.tys.len()
    }
    fn int(&self, index: usize) -> Option<i64> {
        matches!(self.params.tys.get(index), Some(Ty::Int)).then(|| self.slot(index).map(bits))?
    }
    fn float(&self, index: usize) -> Option<f64> {
        if !matches!(self.params.tys.get(index), Some(Ty::Float)) {
            return None;
        }
        self.slot(index).map(|raw| match raw {
            Raw::F64(number) => number,
            other => float(bits(other).cast_unsigned()),
        })
    }
    fn bool(&self, index: usize) -> Option<bool> {
        matches!(self.params.tys.get(index), Some(Ty::Bool))
            .then(|| self.slot(index).map(|raw| raw.i32() != 0))?
    }
    fn node(&self, index: usize) -> Option<i64> {
        matches!(self.params.tys.get(index), Some(Ty::Node)).then(|| self.slot(index).map(bits))?
    }
    fn text(&self, index: usize) -> Option<&str> {
        match self.held(index) {
            Some(Held::Read(Value::Str(text))) => Some(text),
            Some(Held::Lent(text)) => Some(text),
            _ => None,
        }
    }
    fn is_nil(&self, index: usize) -> bool {
        index >= self.params.tys.len()
            || matches!(
                self.held(index),
                Some(Held::Read(Value::Void) | Held::At(0))
            )
    }
    fn held_any(&self, index: usize) -> Option<u32> {
        match self.held(index) {
            Some(Held::At(at)) => Some(*at),
            _ => None,
        }
    }
    fn take(&mut self, index: usize) -> Value {
        match self.held.iter_mut().find(|(place, _)| *place == index) {
            Some((_, Held::Read(value))) => std::mem::replace(value, Value::Void),
            Some((_, Held::Lent(text))) => Value::Str((*text).to_string()),
            Some((_, Held::At(at))) => Value::Held(*at),
            Some((_, Held::Lies(_))) | None => self.value(index).into_owned(),
        }
    }
    fn walk(&self, index: usize, out: &mut dyn super::Walk) -> bool {
        let Some(Held::Lies(memory)) = self.held(index) else {
            return false;
        };
        super::walk::Walker::new(self.meta, memory, out)
            .slots(&self.params.tys[index], self.slots_of(index));
        true
    }
    fn value(&self, index: usize) -> Cow<'_, Value> {
        match self.held(index) {
            Some(Held::Read(value)) => return Cow::Borrowed(value),
            Some(Held::Lent(text)) => return Cow::Owned(Value::Str((*text).to_string())),
            Some(Held::At(at)) => return Cow::Owned(Value::Held(*at)),
            Some(Held::Lies(memory)) => {
                let ty = &self.params.tys[index];
                return Cow::Owned(decode(self.meta, *memory, ty, self.slots_of(index)));
            }
            None => {}
        }
        let Some(raw) = self.slot(index) else {
            return Cow::Owned(Value::Void);
        };
        Cow::Owned(match &self.params.tys[index] {
            Ty::Int | Ty::Fn(..) => Value::Int(bits(raw)),
            Ty::Node => Value::Node(bits(raw)),
            Ty::Float => Value::Float(self.float(index).unwrap_or(0.0)),
            Ty::Bool => Value::Bool(raw.i32() != 0),
            ty @ Ty::Struct(_) => {
                let at = &self.params.at;
                decode(self.meta, &[][..], ty, &self.raw[at[index]..at[index + 1]])
            }
            _ => Value::Void,
        })
    }
    fn vector(&self, index: usize) -> Option<([f32; 4], usize)> {
        let width = usize::from(*self.params.vectors.get(index)?);
        if width == 0 {
            return None;
        }
        let start = *self.params.at.get(index)?;
        let mut out = [0.0; 4];
        for (slot, raw) in out.iter_mut().zip(self.raw.get(start..start + width)?) {
            *slot = match raw {
                Raw::F64(number) => *number,
                other => float(bits(*other).cast_unsigned()),
            } as f32;
        }
        Some((out, width))
    }
}
