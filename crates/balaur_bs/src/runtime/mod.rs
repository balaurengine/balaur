//! The host side: runs a compiled module on wasmi, on wasmtime (`wasmtime`
//! feature) or in the browser's own engine (`web` feature, on wasm32).
//!
//! Script state lives on the host as [`Object`]s; a method is called with its
//! fields and hands them back, so a reload is a new instance plus a copy of
//! each object's fields by name.

mod any_owned;
mod args;
mod debugger;
mod engine;
mod heap;
mod host;
mod marshal;
#[cfg(native)]
mod native_engine;
mod profile;
mod reentry;
mod stepping;
mod values;
mod walk;
#[cfg(feature = "wasmi")]
mod wasmi_engine;
#[cfg(jit)]
mod wasmtime_engine;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
mod web_engine;

pub use args::{COPY_ARGS, CallArgs, Read};
pub use debugger::{Command, Debugger, Frame, Paused, StopReason};
pub use engine::EngineKind;
pub use host::{Bound, HostFns};
pub use reentry::Reentry;
pub use stepping::Step;
pub use values::Value;
pub use walk::Walk;

use crate::{Compiled, FnInfo, Literal, Meta, Ty, show, words};
use engine::{Raw, Raws, Setup, Shared, Wasm};
use smallvec::SmallVec;
use std::cell::{RefCell, RefMut};
use std::rc::Rc;
use std::sync::Arc;
use values::{Reader, decode, has_heap, rd32, rd64, slots, width, zero};

/// How a compiled module is written to the cache: whole, through a file of
/// its own, as `balaur_core::whole::write_cached` does, which this crate
/// builds without.
pub type Keep = fn(&std::path::Path, &[u8]) -> std::io::Result<()>;

/// Keep what an engine compiles to machine code in `dir` between runs,
/// written there with `keep`, so a script compiles once rather than on every
/// load. The first call wins; a build with no such engine ignores it.
pub fn cache_compiled_in(dir: &std::path::Path, keep: Keep) {
    #[cfg(jit)]
    wasmtime_engine::cache_in(dir.to_path_buf(), keep);
    #[cfg(not(jit))]
    let _ = (dir, keep);
}

/// Opens the native build of a game's scripts an export made (`crate::c`,
/// compiled for the device) and runs each module it has from there from now
/// on; how many modules it holds.
///
/// # Errors
/// A library that does not open, or one built for another runtime.
#[cfg(native)]
pub fn load_native(path: &std::path::Path) -> Result<usize, String> {
    native_engine::load(path)
}

/// Whether a loaded native build has `wasm`.
#[cfg(native)]
#[must_use]
pub fn has_native(wasm: &[u8]) -> bool {
    native_engine::find(wasm).is_some()
}

/// A failure while running: a trap, with the script line when it is known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunError {
    pub msg: String,
    pub line: Option<u32>,
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.line {
            Some(l) => write!(f, "line {l}: {}", self.msg),
            None => f.write_str(&self.msg),
        }
    }
}

impl std::error::Error for RunError {}

fn fail<T>(msg: impl Into<String>) -> Result<T, RunError> {
    Err(RunError {
        msg: msg.into(),
        line: None,
    })
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Limits {
    /// Instructions one call may run before it traps; the browser's engine has none.
    pub fuel: Option<u64>,
    pub memory_bytes: Option<usize>,
    pub engine: EngineKind,
    /// Run on the engine this would have had without a native build, though
    /// a loaded one has the module: what a project needs once a file of it
    /// changed since the build was made.
    pub skip_native: bool,
}

/// A class object held by the host: its pointer, counted once for the host,
/// and the unit whose class it is.
#[derive(Debug)]
pub struct Object {
    /// Always a `Ty::Struct`; shared, so a call or a release builds no name.
    ty: Rc<Ty>,
    raw: SmallVec<[Raw; 1]>,
    unit: usize,
}

fn ty_name(ty: &Ty) -> &str {
    match ty {
        Ty::Struct(name) => name,
        _ => "",
    }
}

impl Object {
    pub fn type_name(&self) -> &str {
        ty_name(&self.ty)
    }
}

/// One run of an `async fn`, started by the host.
#[derive(Debug)]
pub struct Task {
    key: String,
    frame: u32,
    waiting: Option<i64>,
    done: bool,
    /// The unit whose function runs.
    unit: usize,
}

struct Live<'a>(&'a dyn Wasm);

impl Reader for Live<'_> {
    fn bytes(&self, at: usize, len: usize) -> Vec<u8> {
        self.0.read(at, len)
    }
    fn fill(&self, at: usize, out: &mut [u8]) {
        self.0.read_into(at, out);
    }
}

pub struct Runtime {
    wasm: Box<dyn Wasm>,
    host: Shared,
    /// The types and functions of the unit calls go to now ([`Runtime::in_unit`]).
    meta: Arc<Meta>,
    /// Each unit's, by its index in the instance, the script's own first: a
    /// project's scripts are units of one instance ([`Runtime::link`]).
    units: Rc<RefCell<Vec<Arc<Meta>>>>,
    /// The unit calls go to now: the script's own, 0, unless a call on
    /// another's object runs.
    unit: usize,
    limits: Limits,
    parked_call: Option<stepping::ParkedCall>,
    error_stop: Option<Paused>,
    /// A [`Reentry`]'s: a call inside another call of the same module, which
    /// neither refuels nor resets the shadow stack under it.
    nested: bool,
}

impl Runtime {
    pub fn new(compiled: &Compiled, host: HostFns, limits: Limits) -> Result<Runtime, RunError> {
        let meta = compiled.meta.clone();
        let mut state = host::HostState::new(&compiled.key, meta.clone(), host)
            .map_err(|msg| RunError { msg, line: None })?;
        let mut units = vec![meta.clone()];
        for (key, unit) in &compiled.linked {
            let unit_meta = unit.meta.clone();
            state.counted |= unit_meta.profiled;
            state.debugger.add_unit(key, unit_meta.clone());
            units.push(unit_meta);
        }
        let state = Rc::new(RefCell::new(state));
        let setup = Setup {
            wasm: &compiled.wasm,
            meta: &meta,
            host: state.clone(),
            fuel: limits.fuel,
            memory_bytes: limits.memory_bytes,
            key: &compiled.key,
            linked: &compiled.linked,
            native: !limits.skip_native,
        };
        let wasm = engine::instantiate(limits.engine, setup)
            .map_err(|msg| RunError { msg, line: None })?;
        let mut rt = Runtime {
            wasm,
            host: state,
            meta,
            units: Rc::new(RefCell::new(units)),
            unit: 0,
            limits,
            parked_call: None,
            error_stop: None,
            nested: false,
        };
        rt.arm_profile()?;
        Ok(rt)
    }

    pub fn meta(&self) -> &Meta {
        &self.meta
    }

    /// Whether a loaded native build runs it, rather than an engine.
    pub fn runs_natively(&self) -> bool {
        self.wasm.native()
    }

    /// What runs it: `native`, `wasmtime`, `wasmi` or `browser`.
    pub fn engine_name(&self) -> &'static str {
        self.wasm.name()
    }

    /// `unit` and the units of the modules it uses, `uses`, as units of this
    /// instance, each added unless it is one: the index `unit` has, for
    /// [`Runtime::in_unit`]. Each is made on its first call. A project's
    /// scripts are units of one instance this way, so a class object passes
    /// between them by pointer and a module they share is made once.
    ///
    /// # Errors
    /// A runtime not built as units, or a module allocation that traps.
    pub fn link(
        &mut self,
        key: &str,
        unit: &Arc<Compiled>,
        uses: &[(String, Arc<Compiled>)],
    ) -> Result<usize, RunError> {
        self.refuel();
        for (used, compiled) in uses {
            self.link_one(used, compiled)?;
        }
        self.link_one(key, unit)
    }

    fn link_one(&mut self, key: &str, unit: &Arc<Compiled>) -> Result<usize, RunError> {
        let index = self
            .wasm
            .link(key, unit.clone())
            .map_err(|msg| RunError { msg, line: None })?;
        let mut units = self.units.borrow_mut();
        if index == units.len() {
            let meta = unit.meta.clone();
            let mut host = self.host.borrow_mut();
            host.counted |= meta.profiled;
            host.debugger.add_unit(key, meta.clone());
            units.push(meta);
        }
        Ok(index)
    }

    /// `f` with calls going to unit `unit` and types read in its declarations:
    /// a free function, an async method or a new object of another script of
    /// this instance. A call on an [`Object`] goes to its own unit by itself.
    pub fn in_unit<R>(&mut self, unit: usize, f: impl FnOnce(&mut Runtime) -> R) -> R {
        if unit == self.unit {
            return f(self);
        }
        let Some(meta) = self.units.borrow().get(unit).map(Arc::clone) else {
            return f(self);
        };
        let was = (
            std::mem::replace(&mut self.unit, unit),
            std::mem::replace(&mut self.meta, meta),
        );
        let out = f(self);
        (self.unit, self.meta) = was;
        out
    }

    pub fn debugger(&mut self) -> RefMut<'_, Debugger> {
        RefMut::map(self.host.borrow_mut(), |h| &mut h.debugger)
    }

    /// The fuel the last call left, when the engine meters it: the limit less
    /// this is what the call spent.
    pub fn fuel_left(&mut self) -> Option<u64> {
        self.wasm.fuel()
    }

    /// Calls out of the module so far, to the host or the engine.
    pub fn host_calls(&self) -> u64 {
        self.host.borrow().calls
    }

    /// Objects allocated in the module and not yet freed: a leak shows here.
    pub fn live(&mut self) -> i32 {
        self.wasm.global(words::LIVE).unwrap_or(-1)
    }

    /// The module's linear memory, in bytes: it grows only when the free lists run dry.
    pub fn memory_bytes(&self) -> usize {
        self.wasm.memory_len()
    }

    pub fn now(&self) -> f64 {
        self.host.borrow().now
    }

    /// Moves the host clock on and resolves every async call that is due.
    pub fn advance(&mut self, dt: f64) {
        let mut h = self.host.borrow_mut();
        h.now += dt;
        let now = h.now;
        // order: each moves to `resolved` under its own key.
        let due: Vec<i64> = h
            .timers
            .iter()
            .filter(|(_, (t, _))| *t <= now + 1e-9)
            .map(|(k, _)| *k)
            .collect();
        for k in due {
            if let Some((_, v)) = h.timers.remove(&k) {
                h.resolved.insert(k, v);
            }
        }
    }

    /// What a script awaiting the engine's `token` expects it to resolve to;
    /// `None` when nothing here awaits it.
    pub fn awaits(&self, token: u64) -> Option<Ty> {
        self.host
            .borrow()
            .tokens
            .get(&token)
            // copy: the host table is borrowed only here.
            .map(|(_, ty)| ty.clone())
    }

    /// The engine token `task` is parked on, when it awaits one.
    pub fn awaited_token(&self, task: &Task) -> Option<u64> {
        let handle = task.waiting?;
        self.host
            .borrow()
            .tokens
            .iter()
            .find(|(_, (awaiting, _))| *awaiting == handle)
            .map(|(token, _)| *token)
    }

    /// Resolves the engine's `token` to `value`: the task awaiting it runs on
    /// at its next [`Runtime::poll`]. False when nothing here awaits it.
    pub fn wake(&mut self, token: u64, value: Value) -> bool {
        let mut h = self.host.borrow_mut();
        let Some((handle, _)) = h.tokens.remove(&token) else {
            return false;
        };
        h.resolved.insert(handle, value);
        true
    }

    /// Ends `task` where it stands and frees its frame. What its locals held
    /// is not released: a cancelled task leaks its strings and arrays.
    #[allow(
        clippy::needless_pass_by_value,
        reason = "taking the task is what keeps it from being polled again"
    )]
    pub fn cancel(&mut self, task: Task) -> Result<(), RunError> {
        let Task {
            frame,
            waiting,
            done,
            unit,
            ..
        } = task;
        if done {
            return Ok(());
        }
        let mut h = self.host.borrow_mut();
        if let Some(handle) = waiting {
            h.resolved.remove(&handle);
            h.heap_awaits.remove(&handle);
            h.tokens.retain(|_, (awaiting, _)| *awaiting != handle);
        }
        drop(h);
        self.in_unit(unit, |rt| {
            rt.invoke(words::FREE, &[Raw::I32(frame as i32)], 0)
        })?;
        Ok(())
    }

    /// A new `ty`, a class: fields from `init`, then each field's declared
    /// default, then empty. It lives in the module, and the host holds its
    /// pointer, so a call copies nothing in or out.
    pub fn object(&mut self, ty: &str, init: &[(&str, Value)]) -> Result<Object, RunError> {
        if self.meta.fields(ty).is_none() {
            return fail(format!("no class `{ty}`"));
        }
        if !self.meta.is_class(ty) {
            return fail(format!(
                "`{ty}` is a struct: a script's own object is a class, `pub class {ty}`"
            ));
        }
        let raw = self.encode_struct(ty, |n| init.iter().find(|(k, _)| *k == n).map(|(_, v)| v))?;
        let ty = Rc::new(Ty::Struct(ty.into()));
        Ok(Object {
            ty,
            raw: raw.into_iter().collect(),
            unit: self.unit,
        })
    }

    pub fn get(&mut self, obj: &Object, field: &str) -> Option<Value> {
        self.in_unit(obj.unit, |rt| {
            let (off, ty) = field_at(&rt.meta, obj.type_name(), field)?;
            let raw = rt.held(obj, off, ty);
            Some(decode(&rt.meta, &Live(&*rt.wasm), ty, &raw))
        })
    }

    // The slots of the field at `off` in `obj`'s object.
    fn held(&self, obj: &Object, off: usize, ty: &Ty) -> Vec<Raw> {
        let base = obj.raw[0].i32() as u32 as usize + values::OBJ_HEADER + 8 * off;
        slots(&self.meta, ty)
            .iter()
            .enumerate()
            .map(|(index, (slot, _))| {
                let bits = rd64(&Live(&*self.wasm), base + 8 * index);
                match slot {
                    crate::Slot::I32 => Raw::I32(bits as u32 as i32),
                    crate::Slot::I64 => Raw::I64(bits.cast_signed()),
                    crate::Slot::F64 => Raw::F64(values::float(bits)),
                }
            })
            .collect()
    }

    /// Each field of `obj` whose name `wanted` answers true for, by name. The
    /// rest are not read: one may hold another object, and all it holds.
    pub fn fields(
        &mut self,
        obj: &Object,
        wanted: &dyn Fn(&str) -> bool,
    ) -> Vec<(smol_str::SmolStr, Value)> {
        self.in_unit(obj.unit, |rt| {
            let at = obj.raw[0].i32() as u32 as usize;
            values::read_fields(&rt.meta, &Live(&*rt.wasm), obj.type_name(), at, wanted)
        })
    }

    pub fn set(&mut self, obj: &mut Object, field: &str, value: &Value) -> Result<(), RunError> {
        self.in_unit(obj.unit, |rt| {
            let meta = Arc::clone(&rt.meta);
            let (off, ty) = field_at(&meta, obj.type_name(), field).ok_or(RunError {
                msg: format!("no field `{field}`"),
                line: None,
            })?;
            let new = rt.encode(ty, value)?;
            let old = rt.held(obj, off, ty);
            let base = obj.raw[0].i32() as u32 as usize + values::OBJ_HEADER + 8 * off;
            let bytes: Vec<u8> = new.iter().flat_map(|raw| raw.bytes()).collect();
            rt.wasm.write(base, &bytes);
            rt.release(ty, &old);
            Ok(())
        })
    }

    /// Point `obj`'s `field`, a class or `T?` of one, at the object at
    /// `pointer` in this instance, counted once more: nothing is copied, so a
    /// call through the field reaches that object. The caller has checked
    /// the object is of the field's class.
    pub fn set_object(
        &mut self,
        obj: &mut Object,
        field: &str,
        pointer: i32,
    ) -> Result<(), RunError> {
        self.in_unit(obj.unit, |rt| {
            let meta = Arc::clone(&rt.meta);
            let (off, ty) = field_at(&meta, obj.type_name(), field).ok_or(RunError {
                msg: format!("no field `{field}`"),
                line: None,
            })?;
            let mut new = vec![Raw::I32(pointer)];
            match ty {
                Ty::Struct(class) if rt.meta.is_class(class) => {}
                Ty::Optional(inner) if matches!(&**inner, Ty::Struct(c) if rt.meta.is_class(c)) => {
                    new.push(Raw::I32(1));
                }
                _ => return fail(format!("`{field}` holds no class")),
            }
            let count = rd32(&Live(&*rt.wasm), pointer as u32 as usize);
            rt.wasm
                .write(pointer as u32 as usize, &(count + 1).to_le_bytes());
            let old = rt.held(obj, off, ty);
            let base = obj.raw[0].i32() as u32 as usize + values::OBJ_HEADER + 8 * off;
            let bytes: Vec<u8> = new.iter().flat_map(|raw| raw.bytes()).collect();
            rt.wasm.write(base, &bytes);
            rt.release(ty, &old);
            Ok(())
        })
    }

    /// Where `obj` lives in the module: what a script holding it holds.
    pub fn pointer(obj: &Object) -> i32 {
        obj.raw.first().map_or(0, |raw| raw.i32())
    }

    // Taking the object is the point: once released, its fields must not be read.
    #[allow(clippy::needless_pass_by_value)]
    pub fn drop_object(&mut self, obj: Object) {
        let batching = self.host.borrow().batching;
        if let Some((base, count)) = batching {
            let held = obj.raw[0].bytes();
            for k in 0..count as usize {
                let slot = base as usize + 8 * k;
                if self.wasm.read(slot, 8) == held {
                    self.wasm.write(slot, &[0; 8]);
                }
            }
        }
        self.in_unit(obj.unit, |rt| {
            let ty = Rc::clone(&obj.ty);
            rt.release(&ty, &obj.raw);
        });
    }

    /// A second holder of `obj`, for a call into it while another runs: the
    /// same fields, each class it holds counted once more, so the copy keeps
    /// them whatever the running call does. `None` when it holds a string, a
    /// list or an `any`, which the running call may free under the copy.
    /// [`Runtime::drop_object`] lets go of it.
    pub fn share(&mut self, obj: &Object) -> Option<Object> {
        let plan = self.in_unit(obj.unit, |rt| rt.share_plan(obj.type_name()))?;
        for &k in plan.iter() {
            let p = obj.raw[k].i32();
            if p != 0 {
                let n = rd32(&Live(&*self.wasm), p as usize);
                self.wasm.write(p as usize, &(n + 1).to_le_bytes());
            }
        }
        Some(Object {
            ty: Rc::clone(&obj.ty),
            raw: obj.raw.clone(),
            unit: obj.unit,
        })
    }

    // The class slots of a `ty`, or nil when it holds other heap values: a
    // walk of its fields the first time, and a lookup on every call after.
    fn share_plan(&self, ty: &str) -> Option<Rc<[usize]>> {
        if let Some(plan) = self
            .host
            .borrow()
            .shares
            .get(self.unit)
            .and_then(|shares| shares.get(ty))
        {
            return plan.clone();
        }
        let slots = slots(&self.meta, &Ty::Struct(ty.to_string()));
        let classes = |h: &Ty| matches!(h, Ty::Struct(c) if self.meta.is_class(c));
        let plan = slots
            .iter()
            .all(|(_, h)| h.as_ref().is_none_or(classes))
            .then(|| {
                let heap = slots.iter().enumerate().filter(|(_, (_, h))| h.is_some());
                heap.map(|(k, _)| k).collect::<Rc<[usize]>>()
            });
        let mut host = self.host.borrow_mut();
        if host.shares.len() <= self.unit {
            host.shares.resize_with(self.unit + 1, Default::default);
        }
        host.shares[self.unit].insert(ty.to_string(), plan.clone());
        plan
    }

    /// Calls a free function.
    pub fn call(&mut self, key: &str, args: &[Value]) -> Result<Value, RunError> {
        let meta = Arc::clone(&self.meta);
        let info = meta.function(key).ok_or(RunError {
            msg: format!("no function `{key}`"),
            line: None,
        })?;
        if info.owner.is_some() || info.is_async {
            return fail(format!(
                "`{key}` is a method or async; use `call_method` or `start`"
            ));
        }
        let mut a = Raws::new();
        for (t, v) in info.params.iter().zip(args) {
            a.extend(self.encode(t, v)?);
        }
        let out = self.invoke(key, &a, width(&self.meta, &info.ret))?;
        Ok(self.take(&info.ret, &out))
    }

    /// `method` on each of `objs`, all `ty`s, with the same arguments, in one
    /// call: a frame's `update` costs one call however many nodes run the
    /// script. False when the method has no batch entry, one that takes or
    /// gives a string, an array or an `any`.
    pub fn call_batch(
        &mut self,
        ty: &str,
        objs: &[Object],
        method: &str,
        args: &[Value],
    ) -> Result<bool, RunError> {
        let unit = objs.first().map_or(self.unit, |obj| obj.unit);
        self.in_unit(unit, |rt| rt.batch_here(ty, objs, method, args))
    }

    fn batch_here(
        &mut self,
        ty: &str,
        objs: &[Object],
        method: &str,
        args: &[Value],
    ) -> Result<bool, RunError> {
        let key = format!("{ty}.{method}{}", words::BATCH);
        let meta = self.meta.clone();
        let unit = self.unit;
        let Some(info) = meta
            .method(ty, method)
            .filter(|_| self.wasm.has_func_in(unit, &key))
        else {
            return Ok(false);
        };
        let base = self.alloc((8 * objs.len()) as u32)?;
        let bytes: Vec<u8> = objs.iter().flat_map(|obj| obj.raw[0].bytes()).collect();
        self.wasm.write(base as usize, &bytes);
        let mut raw = vec![Raw::I32(base as i32), Raw::I32(objs.len() as i32)];
        for (ty, value) in info.params.iter().zip(args) {
            raw.extend(self.encode(ty, value)?);
        }
        self.host.borrow_mut().batching = Some((base, objs.len() as u32));
        let out = self.invoke(&key, &raw, 0);
        self.host.borrow_mut().batching = None;
        self.invoke(words::FREE, &[Raw::I32(base as i32)], 0)?;
        out.map(|_| true)
    }

    /// The `any` at `at` in the module's memory, read out: what an argument
    /// held by its address is to a parameter that is no `any`.
    #[must_use]
    pub fn read_held(&self, at: u32) -> Value {
        values::read_any(&self.meta, &Live(&*self.wasm), at as usize)
    }

    /// Calls `Struct.method` on `obj`, which comes back with whatever the method changed.
    pub fn call_method(
        &mut self,
        obj: &Object,
        method: &str,
        args: &[Value],
    ) -> Result<Value, RunError> {
        let meta = self
            .units
            .borrow()
            .get(obj.unit)
            .cloned()
            .unwrap_or_else(|| self.meta.clone());
        let info = meta
            .method(obj.type_name(), method)
            .ok_or_else(|| RunError {
                msg: format!("no method `{}.{method}`", obj.type_name()),
                line: None,
            })?;
        self.call_info(obj, info, args)
    }

    /// [`Runtime::call_method`] for a caller that looked the method up
    /// already, in this module's [`Meta`].
    pub fn call_info(
        &mut self,
        obj: &Object,
        info: &FnInfo,
        args: &[Value],
    ) -> Result<Value, RunError> {
        self.in_unit(obj.unit, |rt| {
            let mut a: Raws = obj.raw.iter().copied().collect();
            for (t, v) in info.params.iter().zip(args) {
                a.extend(rt.encode(t, v)?);
            }
            let ret = width(&rt.meta, &info.ret);
            let out = rt.invoke(&info.key, &a, ret)?;
            Ok(rt.take(&info.ret, &out))
        })
    }

    /// Starts `key` (`fn` or `Struct.method`); [`Runtime::poll`] runs it.
    pub fn start(&mut self, key: &str, args: &[Value]) -> Result<Task, RunError> {
        let meta = Arc::clone(&self.meta);
        let info = meta.function(key).ok_or(RunError {
            msg: format!("no function `{key}`"),
            line: None,
        })?;
        if !info.is_async {
            return fail(format!("`{key}` is not async"));
        }
        let frame = self.alloc(info.frame_size)?;
        let mut a: Raws = smallvec::smallvec![Raw::I32(frame as i32)];
        for (t, v) in info.params.iter().zip(args) {
            a.extend(self.encode(t, v)?);
        }
        self.invoke(&format!("{key}{}", words::START), &a, 0)?;
        Ok(Task {
            key: key.into(),
            frame,
            waiting: None,
            done: false,
            unit: self.unit,
        })
    }

    /// Runs `task` up to its next `await`, if what it waits for has resolved;
    /// `Some(value)` once it has finished.
    pub fn poll(
        &mut self,
        task: &mut Task,
        obj: Option<&Object>,
    ) -> Result<Option<Value>, RunError> {
        self.in_unit(task.unit, |rt| {
            let Some(call) = rt.poll_call(task, obj)? else {
                return Ok(None);
            };
            let out = rt.invoke(&call.name, &call.args, call.results)?;
            rt.polled(task, &call.ret, &out)
        })
    }

    // What polling `task` calls; `None` while what it waits for is pending.
    fn poll_call(
        &self,
        task: &Task,
        obj: Option<&Object>,
    ) -> Result<Option<stepping::Call>, RunError> {
        if task.done {
            return fail("the task has finished");
        }
        if task
            .waiting
            .is_some_and(|h| !self.host.borrow().resolved.contains_key(&h))
        {
            return Ok(None);
        }
        let info = self.meta.function(&task.key).ok_or(RunError {
            msg: format!("no function `{}`", task.key),
            line: None,
        })?;
        let mut args = vec![Raw::I32(task.frame as i32)];
        if let Some(o) = obj {
            args.extend(o.raw.iter().copied());
        }
        Ok(Some(stepping::Call {
            name: format!("{}{}", task.key, words::POLL),
            args,
            results: 1,
            ret: info.ret.clone(),
        }))
    }

    // A poll's result: the status.
    fn polled(
        &mut self,
        task: &mut Task,
        ret: &Ty,
        out: &[Raw],
    ) -> Result<Option<Value>, RunError> {
        if let Some(h) = task.waiting.take() {
            self.host.borrow_mut().resolved.remove(&h);
        }
        match out[0] {
            Raw::I64(0) => {
                task.done = true;
                let raw: Vec<Raw> = slots(&self.meta, ret)
                    .iter()
                    .enumerate()
                    .map(|(j, (s, _))| {
                        slot_at(&Live(&*self.wasm), *s, task.frame as usize + 8 + 8 * j)
                    })
                    .collect();
                let v = self.take(ret, &raw);
                self.invoke(words::FREE, &[Raw::I32(task.frame as i32)], 0)?;
                Ok(Some(v))
            }
            Raw::I64(h) => {
                task.waiting = Some(h);
                Ok(None)
            }
            _ => fail("internal: a poll returned no status"),
        }
    }

    /// Swaps in `next` and carries each object across by field name: a field
    /// that kept its name and type keeps its value, a new one starts from its
    /// default. Running tasks do not survive a reload.
    pub fn reload(
        &mut self,
        next: &Compiled,
        host: HostFns,
        objects: &mut [&mut Object],
    ) -> Result<Vec<Vec<String>>, RunError> {
        let mut fresh = Runtime::new(next, host, self.limits)?;
        let kept = self.carry_to(&mut fresh, objects, &vec![0; objects.len()])?;
        *self = fresh;
        Ok(kept)
    }

    /// Each of `objects` carried across by field name into `into`, the one at
    /// each index into the unit `units` gives it there: a field that kept its
    /// name and type keeps its value, a new one starts from its default. Each
    /// object is copied, so two that held one class object hold a copy each,
    /// and a task running on one does not move with it. What its fields held
    /// here is let go of.
    pub fn carry_to(
        &mut self,
        into: &mut Runtime,
        objects: &mut [&mut Object],
        units: &[usize],
    ) -> Result<Vec<Vec<String>>, RunError> {
        into.host.borrow_mut().now = self.now();
        // A field holding another of `objects` is pointed at its replacement
        // rather than copied, so a script two others hold stays one.
        let carried_at: rustc_hash::FxHashMap<i32, usize> = objects
            .iter()
            .enumerate()
            .map(|(index, obj)| (Runtime::pointer(obj), index))
            .collect();
        let mut links: Vec<(usize, String, usize)> = vec![];
        let mut kept_all = vec![];
        let mut replacements = vec![];
        for (index, (obj, unit)) in objects.iter().zip(units).enumerate() {
            let old_fields = self
                .in_unit(obj.unit, |rt| {
                    rt.meta.fields(obj.type_name()).map(<[_]>::to_vec)
                })
                .unwrap_or_default();
            let new_fields = into
                .in_unit(*unit, |rt| {
                    rt.meta.fields(obj.type_name()).map(<[_]>::to_vec)
                })
                .unwrap_or_default();
            let carried: Vec<bool> = old_fields
                .iter()
                .map(|(name, old)| new_fields.iter().any(|(k, ty)| k == name && ty == old))
                .collect();
            // A field pointed at its replacement is never read: what a panel
            // holds of the Editor would read the Editor whole.
            let mut values: Vec<(&str, Value)> = vec![];
            for ((name, ty), _) in old_fields.iter().zip(&carried).filter(|(_, kept)| **kept) {
                let held = self.in_unit(obj.unit, |rt| rt.held_object(obj, name));
                if let Some(target) = held.and_then(|pointer| carried_at.get(&pointer)) {
                    links.push((index, name.clone(), *target));
                    continue;
                }
                let Some(value) = self.get(obj, name) else {
                    continue;
                };
                let value = self.refit_fns(into, obj.unit, ty, value);
                values.push((name.as_str(), value));
            }
            replacements.push(into.in_unit(*unit, |rt| rt.object(obj.type_name(), &values))?);
            kept_all.push(
                old_fields
                    .into_iter()
                    .zip(carried)
                    .filter_map(|((name, _), kept)| kept.then_some(name))
                    .collect(),
            );
        }
        for (holder, field, target) in &links {
            let pointer = Runtime::pointer(&replacements[*target]);
            into.point_field(&replacements[*holder], field, pointer)?;
        }
        // Nothing changes until every object has its replacement.
        for (obj, replacement) in objects.iter_mut().zip(replacements) {
            let ty = Rc::clone(&obj.ty);
            self.in_unit(obj.unit, |rt| rt.release(&ty, &obj.raw));
            obj.raw = replacement.raw;
            obj.unit = replacement.unit;
        }
        Ok(kept_all)
    }

    // `value`, of type `ty` in unit `unit` here, with each `fn` in it the slot
    // its function has in `into`: a slot is where its unit was made, and
    // `into` may make that unit later, or at another place in its table.
    fn refit_fns(&mut self, into: &mut Runtime, unit: usize, ty: &Ty, value: Value) -> Value {
        match (ty, value) {
            // Carried by its function's name. One `into` has no function by
            // that name reads as none, as a `fn` field never set does.
            (Ty::Fn(..), Value::Int(slot)) => {
                let moved = u32::try_from(slot)
                    .ok()
                    .and_then(|slot| self.wasm.fn_at(slot))
                    .and_then(|name| into.wasm.fn_value(&name));
                Value::Int(moved.map_or(0, i64::from))
            }
            (Ty::Optional(inner), value) => self.refit_fns(into, unit, inner, value),
            (Ty::Array(inner), Value::Array(items)) => Value::Array(
                items
                    .into_iter()
                    .map(|item| self.refit_fns(into, unit, inner, item))
                    .collect(),
            ),
            (Ty::Struct(name), Value::Struct(named, fields)) => {
                let types = self
                    .in_unit(unit, |rt| rt.meta.fields(name).map(<[_]>::to_vec))
                    .unwrap_or_default();
                let fields = fields
                    .into_iter()
                    .map(
                        |(field, value)| match types.iter().find(|(k, _)| *k == field) {
                            Some((_, field_ty)) => {
                                let value = self.refit_fns(into, unit, field_ty, value);
                                (field, value)
                            }
                            None => (field, value),
                        },
                    )
                    .collect();
                Value::Struct(named, fields)
            }
            (_, value) => value,
        }
    }

    // The object field `field` of `obj` holds, a class or a class that is
    // there; `None` for a field of another type, or nil.
    fn held_object(&self, obj: &Object, field: &str) -> Option<i32> {
        let (off, ty) = field_at(&self.meta, obj.type_name(), field)?;
        let raw = self.held(obj, off, ty);
        match ty {
            Ty::Struct(class) if self.meta.is_class(class) => Some(raw[0].i32()),
            Ty::Optional(inner) => match &**inner {
                Ty::Struct(class) if self.meta.is_class(class) && raw[1].i32() != 0 => {
                    Some(raw[0].i32())
                }
                _ => None,
            },
            _ => None,
        }
        .filter(|pointer| *pointer != 0)
    }

    // Field `field` of `obj`, a class or a class that may be nil, pointed at
    // the object at `pointer`, counted once more; what it held is let go of.
    fn point_field(&mut self, obj: &Object, field: &str, pointer: i32) -> Result<(), RunError> {
        self.in_unit(obj.unit, |rt| {
            let meta = Arc::clone(&rt.meta);
            let (off, ty) = field_at(&meta, obj.type_name(), field).ok_or(RunError {
                msg: format!("no field `{field}`"),
                line: None,
            })?;
            let new = match ty {
                Ty::Optional(_) => [Raw::I32(pointer), Raw::I32(1)].to_vec(),
                _ => vec![Raw::I32(pointer)],
            };
            let count = rd32(&Live(&*rt.wasm), pointer as u32 as usize);
            rt.wasm
                .write(pointer as u32 as usize, &(count + 1).to_le_bytes());
            let old = rt.held(obj, off, ty);
            let base = obj.raw[0].i32() as u32 as usize + values::OBJ_HEADER + 8 * off;
            let bytes: Vec<u8> = new.iter().flat_map(|raw| raw.bytes()).collect();
            rt.wasm.write(base, &bytes);
            rt.release(ty, &old);
            Ok(())
        })
    }

    fn alloc(&mut self, n: u32) -> Result<u32, RunError> {
        let p = self.alloc_unzeroed(n)?;
        self.wasm.write(p as usize, &vec![0; n as usize]);
        Ok(p)
    }

    // A block the caller writes whole at once, so not zeroed first: taken
    // here as the module's allocator would, or asked of it.
    fn alloc_unzeroed(&mut self, n: u32) -> Result<u32, RunError> {
        if let Some(at) = self.wasm.take(n as usize) {
            return Ok(at);
        }
        Ok(self.invoke(words::ALLOC, &[Raw::I32(n as i32)], 1)?[0].i32() as u32)
    }

    // A call while another is parked runs above its frames on the shadow stack,
    // and any stop in it is passed by.
    fn invoke(&mut self, name: &str, args: &[Raw], results: usize) -> Result<Vec<Raw>, RunError> {
        self.error_stop = None;
        self.refuel();
        self.sync_debugger()?;
        self.wasm
            .call_in(self.unit, name, args, results)
            .map_err(|msg| self.trapped(msg))
    }

    // A trapped call: why, on what line, and in a debug build the stack it
    // died with, before the shadow stack is reset for the next call.
    fn trapped(&mut self, msg: String) -> RunError {
        let msg = self.trap_message(msg);
        let line = self.trap_line();
        if self.host.borrow().debugger.probed() {
            self.error_stop = self.stack_at_trap();
        }
        match self.parked_call.as_ref().and_then(|call| call.top) {
            Some(top) => self.wasm.set_global(words::DBG_SP, top),
            None if !self.nested && self.wasm.has_func(words::DBG_RESET) => {
                let _ = self.wasm.call(words::DBG_RESET, &[], 0);
            }
            None => {}
        }
        RunError { msg, line }
    }

    // A call's fuel: the engine's own, or the module's counter when it meters
    // itself (a browser's engine has none).
    fn refuel(&mut self) {
        if self.nested {
            return;
        }
        if let Some(fuel) = self.limits.fuel {
            self.wasm.set_fuel(fuel);
        }
        if self.meta.metered {
            let left = self
                .limits
                .fuel
                .map_or(i32::MAX, |f| i32::try_from(f).unwrap_or(i32::MAX));
            self.wasm.set_global(words::FUEL, left);
        }
    }

    // A metered module traps with nothing to say why; its counter does.
    fn trap_message(&mut self, msg: String) -> String {
        if self.meta.metered && self.wasm.global(words::FUEL).is_some_and(|f| f < 0) {
            "all fuel consumed".into()
        } else {
            msg
        }
    }

    // Debug builds: each unit's breakpoint table and the stepping flag, before
    // running, each unit they fill made now.
    fn sync_debugger(&mut self) -> Result<(), RunError> {
        let tables = {
            let mut host = self.host.borrow_mut();
            if !host.debugger.probed() {
                return Ok(());
            }
            host.debugger.take_tables()
        };
        let Some((tables, flags)) = tables else {
            return Ok(());
        };
        for (unit, table) in tables {
            self.wasm
                .make(unit)
                .map_err(|msg| RunError { msg, line: None })?;
            let at = self.wasm.global_in(unit, words::DBG_BREAKS).unwrap_or(0);
            self.wasm.write(at as u32 as usize, &table);
        }
        self.wasm.set_global(words::DBG_FLAGS, flags);
        Ok(())
    }

    fn trap_line(&mut self) -> Option<u32> {
        let stack = self.shadow()?;
        self.host.borrow().debugger.trap_line(&stack)
    }

    fn stack_at_trap(&mut self) -> Option<Paused> {
        let stack = self.shadow()?;
        let paused =
            self.host
                .borrow()
                .debugger
                .snapshot(&Live(&*self.wasm), &stack, StopReason::Error);
        Some(paused)
    }

    fn shadow(&mut self) -> Option<Vec<debugger::Shadow>> {
        if !self.host.borrow().debugger.probed() {
            return None;
        }
        let (base, top) = (
            self.wasm.global(words::DBG_BASE)?,
            self.wasm.global(words::DBG_SP)?,
        );
        Some(debugger::shadow_stack(
            &Live(&*self.wasm),
            base as u32,
            top as u32,
        ))
    }

    /// Where the last call that trapped died, in a debug build: its stack,
    /// with each frame's variables as of its last stop or call. Taken once.
    pub fn error_stop(&mut self) -> Option<Paused> {
        self.error_stop.take()
    }
}

fn slot_at(m: &(impl Reader + ?Sized), s: crate::Slot, at: usize) -> Raw {
    match s {
        crate::Slot::I64 => Raw::I64(values::rd64(m, at) as i64),
        crate::Slot::F64 => Raw::F64(values::float(values::rd64(m, at))),
        crate::Slot::I32 => Raw::I32(rd32(m, at) as i32),
    }
}

fn literal(l: &Literal) -> Value {
    match l {
        Literal::Int(v) => Value::Int(*v),
        Literal::Float(v) => Value::Float(*v),
        Literal::Bool(v) => Value::Bool(*v),
        Literal::Str(v) => Value::Str(v.clone()),
        Literal::Vec2([x, y]) => Value::Struct(
            "Vec2".into(),
            vec![
                ("x".into(), Value::Float(*x)),
                ("y".into(), Value::Float(*y)),
            ],
        ),
    }
}

// Where field `field` of struct `ty` starts, in slots, and its type.
fn field_at<'m>(meta: &'m Meta, ty: &str, field: &str) -> Option<(usize, &'m Ty)> {
    let mut off = 0;
    for (n, t) in meta.fields(ty)? {
        if n == field {
            return Some((off, t));
        }
        off += width(meta, t);
    }
    None
}
