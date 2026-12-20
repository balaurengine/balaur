// Every import a module makes, answered in one place whichever engine runs it:
// the script's `extern fn`s, the engine's functions, and the built-ins.

use super::args::{CallArgs, Params, Slots, vector_width};
use super::debugger::{self, Debugger};
use super::engine::{ImportCtx, Raw, Raws, Shared};
use super::values::{Part, Reader, Value, encode_plain, width};
use crate::vocabulary::words as vocab;
use crate::{Meta, Ty, words};
use smol_str::SmolStr;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

pub(crate) type SyncFn = Box<dyn FnMut(&[Value]) -> Value>;
pub(crate) type AsyncFn = Box<dyn FnMut(&[Value]) -> (f64, Value)>;
/// One engine function, bound to what it calls when the module is made, so a
/// call parses no key and looks nothing up. Shared, since the engine may call
/// back into the same file while it answers.
pub type Bound = Rc<dyn Fn(&mut dyn CallArgs) -> Result<Value, String>>;
/// Binds an engine function by its key and the type it must return.
pub(crate) type Binder = Rc<dyn Fn(&str, &Ty) -> Result<Bound, String>>;
/// Where a node's script object lives, when it runs class `class` of file
/// `file` in this instance: its pointer, which the host counts once more for
/// the script that asked.
pub(crate) type ScriptOf = Rc<FindScript>;
pub(crate) type FindScript = dyn Fn(i64, &str, &str) -> Option<i32>;

/// The host functions a script may call: its own `extern fn`s by name, and the
/// engine's through one binder.
#[derive(Default)]
pub struct HostFns {
    pub(crate) sync: HashMap<String, SyncFn>,
    pub(crate) asynch: HashMap<String, AsyncFn>,
    pub(crate) binder: Option<Binder>,
    pub(crate) script_of: Option<ScriptOf>,
}

impl HostFns {
    #[must_use]
    pub fn on(mut self, name: &str, f: impl FnMut(&[Value]) -> Value + 'static) -> Self {
        self.sync.insert(name.into(), Box::new(f));
        self
    }
    /// An `extern async fn`: `f` says how many seconds until it resolves, and to what.
    #[must_use]
    pub fn on_async(
        mut self,
        name: &str,
        f: impl FnMut(&[Value]) -> (f64, Value) + 'static,
    ) -> Self {
        self.asynch.insert(name.into(), Box::new(f));
        self
    }
    /// The engine's functions: `module::name`, `node.name`,
    /// `component.property.get`/`.set`, answered by key on every call.
    #[must_use]
    pub fn engine(
        self,
        f: impl Fn(&str, &[Value], &Ty) -> Result<Value, String> + 'static,
    ) -> Self {
        let f = Rc::new(f);
        self.bind_engine(move |key, ret| {
            let (f, key, ret) = (f.clone(), key.to_string(), ret.clone());
            Ok(Rc::new(move |args: &mut dyn CallArgs| {
                let values: Vec<Value> = (0..args.len()).map(|index| args.take(index)).collect();
                f(&key, &values, &ret)
            }) as Bound)
        })
    }
    /// The engine's functions, each bound once by key when a module is made:
    /// `bind(key, ret)` answers with what a call to it runs.
    #[must_use]
    pub fn bind_engine(
        mut self,
        bind: impl Fn(&str, &Ty) -> Result<Bound, String> + 'static,
    ) -> Self {
        self.binder = Some(Rc::new(bind));
        self
    }
    /// What `node.script` finds: a node's script object, by the node, the
    /// file and its class; nil without this.
    #[must_use]
    pub fn scripts(mut self, find: impl Fn(i64, &str, &str) -> Option<i32> + 'static) -> Self {
        self.script_of = Some(Rc::new(find));
        self
    }
}

/// An import's key, parameters and result, shared so a call clones nothing.
pub(crate) struct Sig {
    pub(crate) key: String,
    params: Params,
    ret: Ty,
}

fn sig(meta: &Meta, key: &str, params: &[Ty], ret: &Ty) -> Rc<Sig> {
    Rc::new(Sig {
        key: key.to_string(),
        params: Params::of(meta, params),
        ret: ret.clone(),
    })
}

/// One engine function as a module imports it, whole, so a call counts one
/// reference and looks nothing up.
struct EngineCall {
    sig: Rc<Sig>,
    /// Runs no script code, so its strings are read where they lie. A call
    /// that changes a node may announce it, and a hook runs at once.
    lends: bool,
    /// Holds its `any` arguments by their address, to pass them on.
    passes: bool,
    bound: Bound,
    types: Types,
    /// How many floats its result is when one of the engine's vectors.
    answers_vector: usize,
}

enum Kind {
    Sync(usize, Rc<Sig>),
    Async(usize, Rc<Sig>),
    Engine(Rc<EngineCall>),
    EngineAsync(Rc<Sig>, Bound),
    FmtF64,
    ParseF64,
    ScriptOf,
    FnId,
    FnSlot,
    AwaitI64,
    AwaitF64,
    AwaitI32,
    AwaitHeap,
    Unary(fn(f64) -> f64),
    Binary(fn(f64, f64) -> f64),
    Fail,
    Probe,
}

pub(crate) struct HostState {
    pub meta: Arc<Meta>,
    kinds: Vec<Kind>,
    /// A linked script's other units by their index less one, once made: each
    /// one's own types, and what its imports run.
    units: Vec<Option<(Arc<crate::Compiled>, Vec<Kind>)>>,
    /// What a unit made later binds its imports from.
    fns: HostFns,
    /// Each `extern fn` taken out of `fns` so far, by name, and where it went
    /// in `sync` or `asynch`: two units calling one share it.
    bound: HashMap<String, usize>,
    sync: Vec<SyncFn>,
    asynch: Vec<AsyncFn>,

    pub timers: HashMap<i64, (f64, Value)>,
    pub resolved: HashMap<i64, Value>,
    /// An engine token a script awaits: its handle, and what it resolves to.
    pub tokens: HashMap<u64, (i64, Ty)>,
    /// What a handle resolves to when that is a string, an array or an
    /// `any`: the value is rebuilt in the module when the await takes it.
    pub heap_awaits: HashMap<i64, Ty>,
    next_handle: i64,
    pub now: f64,
    pub debugger: Debugger,
    /// The module's context while an engine function it called is running:
    /// where a call back into the same file goes ([`super::Reentry`]).
    pub(crate) inside: Option<*mut (dyn ImportCtx + 'static)>,
    /// A direct module's call results past the first, until it reads them.
    extra: Raws,
    /// Calls out of the module so far, for a budget to count.
    pub calls: u64,
    /// A unit of the instance was built with counters.
    pub(crate) counted: bool,
    /// Each engine function called while counted, by key, and how often.
    pub(crate) engine_calls: HashMap<String, u64>,
    /// The engine call running with its strings lent, which no call may
    /// reach back into the module from.
    pub(crate) sealed: Option<Rc<Sig>>,
    /// Something tried to reach the module while it was sealed.
    pub(crate) breached: bool,
    /// Which slots of each script struct hold a class, worked out once, or
    /// nil for one that holds a string, list or `any` outside a class and so
    /// cannot be shared ([`super::Runtime::share`]).
    /// By unit, since two scripts may each name a type `Spinner`.
    pub(crate) shares: Vec<rustc_hash::FxHashMap<String, Option<Rc<[usize]>>>>,
    /// What letting go of a value of each type releases ([`Release`]), by unit.
    pub(crate) releases: Vec<rustc_hash::FxHashMap<String, Rc<[Release]>>>,
    /// A batch call's object slots while it runs, by base and count: an
    /// object let go of meanwhile has its slot cleared, and the batch skips it.
    pub(crate) batching: Option<(u32, u32)>,
}

/// One heap slot of a struct being let go of: where it sits, its type, and
/// the module's release function for it when it has one.
pub(crate) struct Release {
    pub slot: usize,
    pub ty: Ty,
    pub dec: Option<String>,
}

fn math(name: &str) -> Option<Kind> {
    let one: Option<fn(f64) -> f64> = match name {
        vocab::math::SIN => Some(libm::sin),
        vocab::math::COS => Some(libm::cos),
        vocab::math::TAN => Some(libm::tan),
        vocab::math::ASIN => Some(libm::asin),
        vocab::math::ACOS => Some(libm::acos),
        vocab::math::ATAN => Some(libm::atan),
        vocab::math::EXP => Some(libm::exp),
        vocab::math::LN => Some(libm::log),
        _ => None,
    };
    one.map(Kind::Unary).or(match name {
        vocab::math::ATAN2 => Some(Kind::Binary(libm::atan2)),
        vocab::math::POW => Some(Kind::Binary(libm::pow)),
        _ => None,
    })
}

impl HostState {
    /// What `node.script` finds with, for a value the engine hands in.
    pub(crate) fn script_finder(&self) -> Option<ScriptOf> {
        self.fns.script_of.clone()
    }
    pub(crate) fn new(key: &str, meta: Arc<Meta>, fns: HostFns) -> Result<Self, String> {
        let debugger = Debugger::new(key, meta.clone());
        let meta_profiled = meta.profiled;
        let mut state = HostState {
            meta,
            kinds: vec![],
            units: vec![],
            fns,
            bound: HashMap::new(),
            sync: vec![],
            asynch: vec![],
            timers: HashMap::new(),
            resolved: HashMap::new(),
            tokens: HashMap::new(),
            heap_awaits: HashMap::new(),
            next_handle: 0,
            inside: None,
            extra: Raws::new(),
            calls: 0,
            counted: meta_profiled,
            engine_calls: HashMap::new(),
            sealed: None,
            breached: false,
            shares: vec![],
            releases: vec![],
            batching: None,
            now: 0.0,
            debugger,
        };
        let own = state.meta.clone();
        state.kinds = state.kinds_of(&own, &Types::Own(own.clone()))?;
        Ok(state)
    }

    // The types unit `unit` reads and answers calls by: 0 is the script's.
    fn types(&self, unit: usize) -> Types {
        match unit {
            0 => Types::Own(self.meta.clone()),
            u => Types::Unit(self.made(u).0.clone()),
        }
    }

    fn kinds(&self, unit: usize) -> &[Kind] {
        match unit {
            0 => &self.kinds,
            u => &self.made(u).1,
        }
    }

    fn made(&self, unit: usize) -> &(Arc<crate::Compiled>, Vec<Kind>) {
        self.units[unit - 1]
            .as_ref()
            .expect("a unit calls out only once it is made, its imports bound")
    }

    /// Unit `index` of a linked script, its imports bound.
    #[cfg(any(
        jit,
        native,
        feature = "wasmi",
        all(target_arch = "wasm32", feature = "web")
    ))]
    pub(crate) fn bind_unit(
        &mut self,
        index: usize,
        unit: Arc<crate::Compiled>,
    ) -> Result<(), String> {
        let kinds = self.kinds_of(&unit.meta, &Types::Unit(unit.clone()))?;
        if self.units.len() < index {
            self.units.resize_with(index, || None);
        }
        self.units[index - 1] = Some((unit, kinds));
        Ok(())
    }

    // What each of `meta`'s imports runs.
    fn kinds_of(&mut self, meta: &Meta, types: &Types) -> Result<Vec<Kind>, String> {
        let mut kinds = vec![];
        for imp in &meta.imports {
            let name = imp.name.as_str();
            let missing = || format!("the script needs host function `{name}`");
            let kind = if let Some(x) = meta.externs.iter().find(|x| x.name == name) {
                let at = match self.bound.get(name) {
                    Some(at) => *at,
                    None if x.is_async => {
                        let f = self.fns.asynch.remove(name).ok_or_else(missing)?;
                        self.asynch.push(f);
                        self.asynch.len() - 1
                    }
                    None => {
                        let f = self.fns.sync.remove(name).ok_or_else(missing)?;
                        self.sync.push(f);
                        self.sync.len() - 1
                    }
                };
                self.bound.insert(name.to_string(), at);
                if x.is_async {
                    Kind::Async(at, sig(meta, name, &x.params, &x.ret))
                } else {
                    Kind::Sync(at, sig(meta, name, &x.params, &x.ret))
                }
            } else if let Some(f) = meta.host_calls.iter().find(|f| f.key == name) {
                let Some(bind) = &self.fns.binder else {
                    return Err(format!(
                        "the script calls the engine's `{name}`, and this host has no engine"
                    ));
                };
                // An async one answers with the token it is woken by.
                let signature = sig(meta, &f.key, &f.params, &f.ret);
                if f.is_async {
                    Kind::EngineAsync(signature, bind(&f.key, &Ty::Int)?)
                } else {
                    Kind::Engine(Rc::new(EngineCall {
                        sig: signature,
                        lends: matches!(
                            f.effect,
                            crate::HostEffect::Reads | crate::HostEffect::External
                        ),
                        passes: f.passes_any,
                        bound: bind(&f.key, &f.ret)?,
                        types: types.clone(),
                        answers_vector: usize::from(vector_width(&f.ret)),
                    }))
                }
            } else if let Some(m) = name.strip_prefix(words::MATH_PREFIX) {
                math(m).ok_or_else(missing)?
            } else {
                match name {
                    words::FMT_F64 => Kind::FmtF64,
                    words::PARSE_F64 => Kind::ParseF64,
                    words::SCRIPT_OF => Kind::ScriptOf,
                    words::FN_ID => Kind::FnId,
                    words::FN_SLOT => Kind::FnSlot,
                    words::AWAIT_I64 => Kind::AwaitI64,
                    words::AWAIT_F64 => Kind::AwaitF64,
                    words::AWAIT_I32 => Kind::AwaitI32,
                    words::AWAIT_HEAP => Kind::AwaitHeap,
                    words::DBG_PROBE => Kind::Probe,
                    words::FAIL => Kind::Fail,
                    _ => return Err(missing()),
                }
            };
            kinds.push(kind);
        }
        Ok(kinds)
    }
}

pub(crate) struct CtxReader<'a>(pub &'a dyn ImportCtx);

impl Reader for CtxReader<'_> {
    fn bytes(&self, at: usize, len: usize) -> Vec<u8> {
        self.0.read(at, len)
    }
    fn fill(&self, at: usize, out: &mut [u8]) {
        self.0.read_into(at, out);
    }
    fn fn_id(&self, slot: u32) -> i64 {
        self.0.fn_id(slot)
    }
}

/// A host call's arguments, kept inline: a call allocates nothing for them.
// An `extern fn`'s arguments, each read whole.
fn values_of(meta: &Meta, ctx: &dyn ImportCtx, sig: &Sig, raw: &[Raw]) -> Vec<Value> {
    Slots::read(meta, ctx, &sig.params, raw).into_values()
}

/// `v` as a value of `ty` the script owns: a string or array is allocated in
/// the module, with the one reference the caller now holds.
pub(crate) fn encode_owned(
    ctx: &mut dyn ImportCtx,
    meta: &Meta,
    ty: &Ty,
    v: &Value,
) -> Result<Raws, String> {
    if let Some(out) = scalar(ty, v) {
        return Ok(out);
    }
    Ok(match (ty, v) {
        (Ty::Str, Value::Str(_) | Value::Void) => {
            let s = if let Value::Str(s) = v {
                s.as_str()
            } else {
                ""
            };
            smallvec::smallvec![Raw::I32(packed_owned(ctx, s.as_bytes())? as i32)]
        }
        (Ty::Bytes, Value::Bytes(_) | Value::Void) => {
            let b: &[u8] = if let Value::Bytes(b) = v { b } else { &[] };
            smallvec::smallvec![Raw::I32(packed_owned(ctx, b)? as i32)]
        }
        (Ty::Array(et), Value::Array(_) | Value::Void) => {
            let items: &[Value] = if let Value::Array(items) = v {
                items
            } else {
                &[]
            };
            smallvec::smallvec![Raw::I32(array_owned(ctx, meta, et, items.iter())? as i32)]
        }
        (Ty::Any, v) => {
            if let Some(cell) = super::any_owned::any_owned(ctx, v)? {
                return Ok(smallvec::smallvec![Raw::I32(cell as i32)]);
            }
            let cell = super::values::any_cell(v, |part| {
                let p = match part {
                    Part::Packed(b) => packed_owned(ctx, b)?,
                    Part::List(items) => array_owned(ctx, meta, &Ty::Any, items.iter())?,
                    Part::Keys(entries) => strs_owned(ctx, entries)?,
                    Part::Values(entries) => {
                        array_owned(ctx, meta, &Ty::Any, entries.iter().map(|(_, v)| v))?
                    }
                };
                Ok::<u32, String>(p as u32)
            })?;
            let Some((tag, payload)) = cell else {
                return Ok(smallvec::smallvec![Raw::I32(0)]);
            };
            let p = ctx.alloc(crate::anys::CELL as usize)?;
            ctx.write(p, &super::values::cell_bytes(tag, payload));
            smallvec::smallvec![Raw::I32(p as i32)]
        }
        (Ty::Fn(..), Value::Int(id)) => {
            smallvec::smallvec![Raw::I32(ctx.fn_slot(*id).cast_signed())]
        }
        (Ty::Optional(_), Value::Void) => Raws::from_vec(super::values::zero(meta, ty)),
        (Ty::Optional(t), v) => {
            let mut out = encode_owned(ctx, meta, t, v)?;
            out.push(Raw::I32(1));
            out
        }
        (Ty::Struct(s), Value::Vector(numbers)) => {
            let fields = meta.fields(s).map_or(0, <[_]>::len);
            numbers.iter().take(fields).map(|n| Raw::F64(*n)).collect()
        }
        (Ty::Struct(s), Value::Struct(_, fields)) => {
            let mut out = Raws::new();
            for (n, t) in meta.fields(s).unwrap_or(&[]) {
                let fv = fields
                    .iter()
                    .find(|(k, _)| k == n)
                    .map_or(&Value::Void, |(_, v)| v);
                out.extend(encode_owned(ctx, meta, t, fv)?);
            }
            // A class: those slots in a new object, counted once.
            if meta.is_class(s) {
                let p = ctx.alloc(super::values::object_size(meta, s))?;
                let mut b = 1i32.to_le_bytes().to_vec();
                b.extend([0; 4]);
                b.extend(out.iter().flat_map(|r| r.bytes()));
                ctx.write(p, &b);
                return Ok(smallvec::smallvec![Raw::I32(p as i32)]);
            }
            out
        }
        _ => Raws::from_vec(encode_plain(meta, ty, v)?),
    })
}

/// A string the script owns, written in one go.
// A `str` and a `bytes` are laid out alike.
fn packed_owned(ctx: &mut dyn ImportCtx, b: &[u8]) -> Result<usize, String> {
    let p = ctx.alloc(8 + b.len())?;
    ctx.write(p, &super::values::str_header(b.len()));
    ctx.write(p + 8, b);
    Ok(p)
}

/// An array of `et` the script owns, its items encoded into one buffer and
/// written once, not a write a slot.
fn array_owned<'a>(
    ctx: &mut dyn ImportCtx,
    meta: &Meta,
    et: &Ty,
    items: impl ExactSizeIterator<Item = &'a Value>,
) -> Result<usize, String> {
    let len = items.len();
    let esz = 8 * width(meta, et);
    let data = if len == 0 { 0 } else { ctx.alloc(len * esz)? };
    let mut bytes = Vec::with_capacity(len * esz);
    for (i, it) in items.enumerate() {
        for raw in encode_owned(ctx, meta, et, it)? {
            bytes.extend(raw.bytes());
        }
        bytes.resize((i + 1) * esz, 0);
    }
    if data != 0 {
        ctx.write(data, &bytes);
    }
    let h = ctx.alloc(16)?;
    ctx.write(h, &super::values::array_header(len, data as u32));
    Ok(h)
}

/// A map's keys as a `[str]` the script owns.
fn strs_owned(ctx: &mut dyn ImportCtx, entries: &[(SmolStr, Value)]) -> Result<usize, String> {
    let data = if entries.is_empty() {
        0
    } else {
        ctx.alloc(entries.len() * 8)?
    };
    let mut bytes = Vec::with_capacity(entries.len() * 8);
    for (key, _) in entries {
        bytes.extend(Raw::I32(packed_owned(ctx, key.as_bytes())? as i32).bytes());
    }
    if data != 0 {
        ctx.write(data, &bytes);
    }
    let h = ctx.alloc(16)?;
    ctx.write(h, &super::values::array_header(entries.len(), data as u32));
    Ok(h)
}

/// What nearly every call answers, a number, a flag, a node or nothing, as its
/// slots: nothing to allocate.
fn scalar(ty: &Ty, v: &Value) -> Option<Raws> {
    Some(match (ty, v) {
        (Ty::Void, _) => Raws::new(),
        (Ty::Int, Value::Int(x)) | (Ty::Node, Value::Node(x) | Value::Int(x)) => {
            smallvec::smallvec![Raw::I64(*x)]
        }
        (Ty::Float, Value::Float(x)) => smallvec::smallvec![Raw::F64(*x)],
        (Ty::Bool, Value::Bool(b)) => smallvec::smallvec![Raw::I32(i32::from(*b))],
        _ => return None,
    })
}

fn write_text(ctx: &mut dyn ImportCtx, out: i32, text: &str) -> Raws {
    ctx.write(out as u32 as usize, text.as_bytes());
    smallvec::smallvec![Raw::I32(text.len() as i32)]
}

/// The types a call is read and answered by: the script's own, or a unit's.
#[derive(Clone)]
enum Types {
    Own(Arc<Meta>),
    Unit(Arc<crate::Compiled>),
}

impl std::ops::Deref for Types {
    type Target = Meta;
    fn deref(&self) -> &Meta {
        match self {
            Types::Own(m) => m,
            Types::Unit(c) => &c.meta,
        }
    }
}

// `node.script` as a class: the node's object, counted once more for the
// script that asked, when it runs class `args[2]` of file `args[1]` in this
// instance; else 0.
fn script_of(ctx: &mut dyn ImportCtx, find: Option<&FindScript>, node: i64, args: &[Raw]) -> Raws {
    let (file_at, class_at) = (args[1].i32() as u32 as usize, args[2].i32() as u32 as usize);
    let found = match (find, ctx.memory_bytes()) {
        (None, _) => None,
        // Two static names, read where they stand in memory.
        (Some(find), Some(memory)) => find(node, str_in(memory, file_at), str_in(memory, class_at)),
        (Some(find), None) => {
            let text = |ctx: &mut dyn ImportCtx, at: usize| match super::values::read_str(
                &CtxReader(ctx),
                at,
            ) {
                Value::Str(text) => text,
                _ => String::new(),
            };
            let (file, class) = (text(ctx, file_at), text(ctx, class_at));
            find(node, &file, &class)
        }
    };
    let pointer = found.unwrap_or(0);
    if pointer != 0 {
        let count = super::values::rd32(&CtxReader(ctx), pointer as u32 as usize);
        ctx.write(pointer as u32 as usize, &(count + 1).to_le_bytes());
    }
    smallvec::smallvec![Raw::I32(pointer)]
}

/// The string at `p` in `memory`, borrowed; empty where it is not text.
fn str_in(memory: &[u8], p: usize) -> &str {
    if p == 0 {
        return "";
    }
    let len = super::values::rd32(memory, p + 4) as usize;
    memory
        .get(p + 8..p + 8 + len)
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
        .unwrap_or("")
}

/// What a failed `assert` ends its call with: where it is, and its message.
fn failed(ctx: &dyn ImportCtx, args: &[Raw]) -> String {
    let at = args[0].i32() as u32 as usize;
    let message = match super::values::read_str(&CtxReader(ctx), at) {
        Value::Str(text) if !text.is_empty() => format!(": {text}"),
        _ => String::new(),
    };
    let (line, col) = (args[1].i32(), args[2].i32());
    format!("assertion failed at {line}:{col}{message}")
}

/// The number a string holds: 0 for one that does not parse.
fn parsed(ctx: &dyn ImportCtx, args: &[Raw]) -> f64 {
    match super::values::read_str(&CtxReader(ctx), args[0].i32() as u32 as usize) {
        Value::Str(text) => text.parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

/// Runs import `index` of the module with `args`, returning its results;
/// `unit` is a linked script's unit making the call, 0 for its own file.
pub(crate) fn dispatch(
    state: &Shared,
    ctx: &mut dyn ImportCtx,
    unit: usize,
    index: usize,
    args: &[Raw],
) -> Result<Raws, String> {
    let f64_at = |i: usize| match args[i] {
        Raw::F64(x) => x,
        r => f64::from(r.i32()),
    };
    let i64_at = |i: usize| match args[i] {
        Raw::I64(x) => x,
        r => i64::from(r.i32()),
    };
    let mut h = state.borrow_mut();
    h.calls += 1;
    let resolved = |h: &HostState| h.resolved.get(&i64_at(0)).cloned().unwrap_or(Value::Void);
    let kind = &h.kinds(unit)[index];
    match kind {
        // `{:?}` keeps the `.0` on whole floats, and is the shortest form that reads back exactly.
        Kind::FmtF64 => Ok(write_text(ctx, args[1].i32(), &format!("{:?}", f64_at(0)))),
        Kind::ParseF64 => Ok(smallvec::smallvec![Raw::F64(parsed(ctx, args))]),
        Kind::Fail => Err(failed(ctx, args)),
        Kind::ScriptOf => {
            let find = h.fns.script_of.clone();
            drop(h);
            Ok(script_of(ctx, find.as_deref(), i64_at(0), args))
        }
        Kind::FnId => Ok(smallvec::smallvec![Raw::I64(
            ctx.fn_id(args[0].i32().cast_unsigned())
        )]),
        // It may make the unit that has the function, which binds its imports.
        Kind::FnSlot => {
            drop(h);
            let slot = ctx.fn_slot(i64_at(0));
            Ok(smallvec::smallvec![Raw::I32(slot.cast_signed())])
        }
        Kind::AwaitI64 => Ok(smallvec::smallvec![Raw::I64(match resolved(&h) {
            Value::Int(x) | Value::Node(x) => x,
            _ => 0,
        })]),
        Kind::AwaitF64 => Ok(smallvec::smallvec![Raw::F64(match resolved(&h) {
            Value::Float(x) => x,
            Value::Int(x) => x as f64,
            _ => 0.0,
        })]),
        Kind::AwaitI32 => Ok(smallvec::smallvec![Raw::I32(i32::from(
            resolved(&h) == Value::Bool(true)
        ))]),
        Kind::Unary(f) => Ok(smallvec::smallvec![Raw::F64(f(f64_at(0)))]),
        Kind::Binary(f) => Ok(smallvec::smallvec![Raw::F64(f(f64_at(0), f64_at(1)))]),
        Kind::Probe => {
            drop(h);
            debugger::on_probe(state, ctx, unit, args[0].i32() as u32);
            Ok(Raws::new())
        }
        Kind::Sync(at, sig) => {
            let (at, sig) = (*at, sig.clone());
            let meta = h.types(unit);
            let values = values_of(&meta, ctx, &sig, args);
            let v = (h.sync[at])(&values);
            drop(h);
            encode_owned(ctx, &meta, &sig.ret, &v)
        }
        Kind::AwaitHeap => {
            let handle = i64_at(0);
            let meta = h.types(unit);
            // Taken, not copied: this await is its one reader, and it can be
            // a whole document. The key stays: it says the wait is over.
            let v = h
                .resolved
                .get_mut(&handle)
                .map_or(Value::Void, |kept| std::mem::replace(kept, Value::Void));
            let ty = h.heap_awaits.remove(&handle).unwrap_or(Ty::Void);
            drop(h);
            encode_owned(ctx, &meta, &ty, &v)
        }
        Kind::Async(at, sig) => {
            let (at, sig) = (*at, sig.clone());
            let meta = h.types(unit);
            let values = values_of(&meta, ctx, &sig, args);
            let (delay, v) = (h.asynch[at])(&values);
            h.next_handle += 1;
            let (handle, due) = (h.next_handle, h.now + delay);
            h.timers.insert(handle, (due, v));
            if sig.ret.is_heap() {
                h.heap_awaits.insert(handle, sig.ret.clone());
            }
            Ok(smallvec::smallvec![Raw::I64(handle)])
        }
        Kind::Engine(call) => {
            let call = call.clone();
            let entered = Entered::for_call(&mut h, state, ctx, &call);
            drop(h);
            engine_call(ctx, &call, args, entered)
        }
        // The engine answers with a token it wakes later; the script awaits a
        // handle of its own, so a token never collides with an extern's.
        Kind::EngineAsync(sig, bound) => {
            let (sig, bound) = (sig.clone(), bound.clone());
            if h.counted {
                tally(&mut h.engine_calls, &sig.key);
            }
            let meta = h.types(unit);
            let mut slots = Slots::read(&meta, ctx, &sig.params, args);
            let entered = Entered::new(&mut h, state, ctx);
            drop(h);
            let token = bound(&mut slots);
            drop(entered);
            engine_async(state, token, &sig.key, sig.ret.clone())
        }
    }
}

fn tally(calls: &mut HashMap<String, u64>, key: &str) {
    match calls.get_mut(key) {
        Some(count) => *count += 1,
        None => {
            calls.insert(key.to_string(), 1);
        }
    }
}

// The engine may run other scripts before it answers, so the state is not
// held across the call.
fn engine_call(
    ctx: &mut dyn ImportCtx,
    call: &EngineCall,
    args: &[Raw],
    entered: Entered<'_>,
) -> Result<Raws, String> {
    let answer = if call.lends {
        (call.bound)(&mut Slots::lent(&call.types, ctx, &call.sig.params, args))
    } else if call.passes {
        match (call.bound)(&mut Slots::passing(
            &call.types,
            ctx,
            &call.sig.params,
            args,
        )) {
            Err(why) if why == super::args::COPY_ARGS => {
                (call.bound)(&mut Slots::read(&call.types, ctx, &call.sig.params, args))
            }
            answer => answer,
        }
    } else {
        (call.bound)(&mut Slots::read(&call.types, ctx, &call.sig.params, args))
    };
    let breached = call.lends && std::mem::take(&mut entered.state.borrow_mut().breached);
    drop(entered);
    if breached {
        return Err(format!(
            "`{}` reached back into the script that called it, yet is not marked as running script code",
            call.sig.key
        ));
    }
    let answer = answer?;
    if let Some(out) = scalar(&call.sig.ret, &answer) {
        return Ok(out);
    }
    if let (Value::Vector(numbers), 1..) = (&answer, call.answers_vector) {
        return Ok(numbers[..call.answers_vector]
            .iter()
            .map(|number| Raw::F64(*number))
            .collect());
    }
    encode_owned(ctx, &call.types, &call.sig.ret, &answer)
}

fn engine_async(
    state: &Shared,
    token: Result<Value, String>,
    key: &str,
    ret: Ty,
) -> Result<Raws, String> {
    let mut h = state.borrow_mut();
    let Value::Int(token) = token? else {
        return Err(format!("`{key}` answered without a token"));
    };
    h.next_handle += 1;
    let handle = h.next_handle;
    if ret.is_heap() {
        h.heap_awaits.insert(handle, ret.clone());
    }
    h.tokens.insert(token.cast_unsigned(), (handle, ret));
    Ok(smallvec::smallvec![Raw::I64(handle)])
}

/// How a slot crosses a direct module's entry points: as an i64's bits.
pub(crate) fn to_bits(r: Raw) -> u64 {
    match r {
        Raw::I32(x) => u64::from(x.cast_unsigned()),
        Raw::I64(x) => x.cast_unsigned(),
        Raw::F64(x) => x.to_bits(),
    }
}

pub(crate) fn from_bits(s: crate::Slot, b: u64) -> Raw {
    match s {
        crate::Slot::I32 => Raw::I32(b as u32 as i32),
        crate::Slot::I64 => Raw::I64(b.cast_signed()),
        crate::Slot::F64 => Raw::F64(super::values::float(b)),
    }
}

/// The argument counts a direct module's entry points take, each once.
pub(crate) fn direct_arities(meta: &Meta) -> Vec<usize> {
    let mut n: Vec<usize> = meta.imports.iter().map(|i| i.params.len()).collect();
    n.sort_unstable();
    n.dedup();
    n
}

/// A direct module's call to import `index` of unit `unit`, its arguments as
/// the bits they crossed as: the first result back, the rest kept for
/// [`direct_result`].
pub(crate) fn direct_call(
    state: &Shared,
    ctx: &mut dyn ImportCtx,
    unit: usize,
    index: usize,
    bits: &[u64],
) -> Result<u64, String> {
    let meta = state.borrow().types(unit);
    let import = meta
        .imports
        .get(index)
        .ok_or("a call to an import the module does not have")?;
    let args: super::engine::Args = import
        .params
        .iter()
        .zip(bits)
        .map(|(s, b)| from_bits(*s, *b))
        .collect();
    let mut out = dispatch(state, ctx, unit, index, &args)?;
    let first = out.first().copied().map_or(0, to_bits);
    if out.len() > 1 {
        out.remove(0);
        state.borrow_mut().extra = out;
    }
    Ok(first)
}

/// Result `k` (1 or more) of a direct module's last call.
pub(crate) fn direct_result(state: &Shared, k: usize) -> u64 {
    state
        .borrow()
        .extra
        .get(k.wrapping_sub(1))
        .copied()
        .map_or(0, to_bits)
}

/// [`HostState::inside`] pointing at one engine call's `ctx`. Dropping it, on
/// return or on a panic unwinding through the call, puts back the one before.
struct Entered<'s> {
    state: &'s Shared,
    outer: Option<*mut (dyn ImportCtx + 'static)>,
    sealed: Option<Rc<Sig>>,
}

impl<'s> Entered<'s> {
    fn new(h: &mut HostState, state: &'s Shared, ctx: &mut dyn ImportCtx) -> Self {
        let outer = h.inside.replace(erase(ctx));
        let sealed = h.sealed.take();
        Self {
            state,
            outer,
            sealed,
        }
    }

    /// What an engine call runs inside, once it is counted.
    fn for_call(
        h: &mut HostState,
        state: &'s Shared,
        ctx: &mut dyn ImportCtx,
        call: &EngineCall,
    ) -> Self {
        if h.counted {
            tally(&mut h.engine_calls, &call.sig.key);
        }
        if call.lends {
            Self::sealed(h, state, &call.sig)
        } else {
            Self::new(h, state, ctx)
        }
    }

    /// For a call that reads its strings where they lie: no way back into the
    /// module while it runs, even through an outer call's context, so a
    /// mislabelled effect fails rather than writes under a lent string.
    fn sealed(h: &mut HostState, state: &'s Shared, sig: &Rc<Sig>) -> Self {
        let outer = h.inside.take();
        let sealed = h.sealed.replace(Rc::clone(sig));
        Self {
            state,
            outer,
            sealed,
        }
    }
}

impl Drop for Entered<'_> {
    fn drop(&mut self) {
        let mut h = self.state.borrow_mut();
        h.inside = self.outer;
        h.sealed = self.sealed.take();
    }
}

/// `ctx` with its lifetime forgotten, for [`HostState::inside`].
#[allow(
    clippy::transmute_ptr_to_ptr,
    reason = "a cast cannot extend a trait object's lifetime"
)]
fn erase(ctx: &mut dyn ImportCtx) -> *mut (dyn ImportCtx + 'static) {
    let p: *mut (dyn ImportCtx + '_) = ctx;
    // SAFETY: only the lifetime changes. `Entered` clears the pointer before
    // `dispatch` touches `ctx` again, even on a panic, and `Reentry` dereferences it only while the
    // engine call it was stored for is running, so it never outlives `ctx`.
    unsafe { std::mem::transmute::<*mut (dyn ImportCtx + '_), *mut (dyn ImportCtx + 'static)>(p) }
}
