// wasmi: a pure-Rust interpreter, so it runs everywhere, iOS included.

use super::engine::{
    Args, Bases, ImportCtx, Outcome, Raw, Setup, Shared, Wasm, copy_from, own_global, read_from,
    shared_global, shared_starts, unit_layout,
};
use super::host::dispatch;
use super::values::float;
use crate::{Compiled, Slot, words};
use rustc_hash::FxHashMap;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};
use wasmi::{
    AsContextMut, Caller, Engine, Extern, ExternType, Func, FuncType, Global, Instance, Linker,
    Memory, MemoryType, Mutability, Nullable, Ref, RefType, Store, Table, TableType, Val, ValType,
};

struct Data {
    mem: Option<wasmi::Memory>,
    /// The allocator's bump pointer and count of live blocks, found once:
    /// what a block taken from here instead (`heap::take`) moves.
    heap: Option<Heap>,
    host: Shared,
    limits: Option<wasmi::StoreLimits>,
    /// What the host function a stop parked in still owes the module: nothing
    /// for a probe of its own, one i64 for the entry point a direct module's
    /// probe rides in.
    owed: Vec<ValType>,
    /// A script built as units: them all, its own first.
    links: Option<Rc<RefCell<Links>>>,
}

/// The units of one script, in one store: its memory, its `fn` table and its
/// allocator's globals shared, each unit made on its first call.
struct Links {
    units: Vec<LinkUnit>,
    by_key: FxHashMap<String, usize>,
    memory: Memory,
    table: Table,
    globals: Vec<Global>,
    fuel: bool,
    /// The link slots waiting for a unit not made yet, by that unit: each
    /// slot and the export it calls, filled the moment the unit is made.
    waiting: FxHashMap<usize, Vec<(u64, String)>>,
    /// The stand-in for each function of a unit not made yet, which every
    /// slot calling it holds until then.
    stand_ins: FxHashMap<(usize, String), Func>,
}

struct LinkUnit {
    /// `None` for the script's own, made with the store.
    compiled: Option<Arc<Compiled>>,
    /// Where its static data goes.
    base: u32,
    inst: Option<Instance>,
    /// The id of the function each of its `fn` slots holds, and where those
    /// slots start once it is made.
    fns: Vec<i64>,
    table: Option<u32>,
}

#[derive(Clone, Copy)]
struct Heap {
    bump: Global,
    live: Global,
}

impl Heap {
    // A script's own instance's, or the ones every unit of a linked script
    // shares.
    fn of(cx: impl wasmi::AsContext<Data = Data>, inst: Instance) -> Option<Self> {
        let find = |name: &str| shared(&cx, name).or_else(|| inst.get_global(&cx, name));
        Some(Self {
            bump: find(words::BUMP)?,
            live: find(words::LIVE)?,
        })
    }

    // A block of `size` bytes taken as the module's `__alloc` takes one
    // (`heap::take`), and counted as live; `None` leaves it to the module.
    fn take(self, mut cx: impl wasmi::AsContextMut<Data = Data>, size: usize) -> Option<u32> {
        let mem = cx.as_context().data().mem?;
        let (Val::I32(bump), Val::I32(live)) = (self.bump.get(&cx), self.live.get(&cx)) else {
            return None;
        };
        let (at, after) = super::heap::take(mem.data_mut(&mut cx), bump.cast_unsigned(), size)?;
        self.bump.set(&mut cx, Val::I32(after.cast_signed())).ok()?;
        self.live
            .set(&mut cx, Val::I32(live.wrapping_add(1)))
            .ok()?;
        Some(at)
    }
}

// One of the globals every unit of a linked script shares.
fn shared(cx: impl wasmi::AsContext<Data = Data>, name: &str) -> Option<Global> {
    let at = shared_global(name)?;
    let cx = cx.as_context();
    let links = cx.data().links.as_ref()?.borrow();
    Some(links.globals[at])
}

fn unit_fns(meta: &crate::Meta) -> Vec<i64> {
    meta.unit
        .as_ref()
        .map(crate::Unit::fn_ids)
        .unwrap_or_default()
}

// The id of the function `slot` holds, off the made unit whose slots it is in.
fn fn_id(cx: impl wasmi::AsContext<Data = Data>, slot: u32) -> i64 {
    let cx = cx.as_context();
    let Some(links) = cx.data().links.as_ref() else {
        return i64::from(slot);
    };
    links
        .borrow()
        .units
        .iter()
        .find_map(|u| u.fns.get(slot.checked_sub(u.table?)? as usize).copied())
        .unwrap_or(i64::from(slot))
}

// The slot that holds the function with id `id`, its unit made now if it is not.
fn fn_slot(mut cx: impl AsContextMut<Data = Data>, id: i64) -> u32 {
    let Some(links) = cx.as_context().data().links.clone() else {
        return super::engine::slot_itself(id);
    };
    let found = links.borrow().units.iter().enumerate().find_map(|(i, u)| {
        let at = u.fns.iter().position(|own| *own == id)?;
        Some((i, at as u32))
    });
    let Some((unit, at)) = found else {
        return 0;
    };
    if unit_instance(&mut cx, unit).is_err() {
        return 0;
    }
    let base = links.borrow().units[unit].table;
    base.map_or(0, |base| base + at)
}

// Global `name` of unit `unit`, when it is made: an export of its own.
fn own(cx: impl wasmi::AsContext<Data = Data>, unit: usize, name: &str) -> Option<i32> {
    let cx = cx.as_context();
    let inst = cx.data().links.as_ref()?.borrow().units.get(unit)?.inst?;
    match inst.get_global(cx, name)?.get(cx) {
        Val::I32(value) => Some(value),
        _ => None,
    }
}

struct Ctx<'a, 'b>(&'a mut Caller<'b, Data>);

impl Ctx<'_, '_> {
    // An export of the unit making the call, else of the script's own unit:
    // a call back into the script from a module's engine call.
    fn func(&mut self, name: &str) -> Option<Func> {
        if let Some(f) = self.0.get_export(name).and_then(Extern::into_func) {
            return Some(f);
        }
        let root = self.0.data().links.as_ref()?.borrow().units[0].inst?;
        root.get_func(&*self.0, name)
    }
}

/// What a probe traps with to park its call at a debugger stop.
#[derive(Debug)]
struct Park;

impl std::fmt::Display for Park {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("parked at a debugger stop")
    }
}

impl wasmi::errors::HostError for Park {}

impl ImportCtx for Ctx<'_, '_> {
    fn has_func(&mut self, name: &str) -> bool {
        self.func(name).is_some()
    }
    fn read(&self, at: usize, len: usize) -> Vec<u8> {
        self.0
            .data()
            .mem
            .map_or_else(|| vec![0; len], |m| read_from(m.data(&*self.0), at, len))
    }
    fn read_into(&self, at: usize, out: &mut [u8]) {
        match self.0.data().mem {
            Some(m) => copy_from(m.data(&*self.0), at, out),
            None => out.fill(0),
        }
    }
    fn memory_bytes(&self) -> Option<&[u8]> {
        self.0.data().mem.map(|m| m.data(&*self.0))
    }
    fn write(&mut self, at: usize, bytes: &[u8]) {
        if let Some(m) = self.0.data().mem {
            m.data_mut(&mut *self.0)[at..at + bytes.len()].copy_from_slice(bytes);
        }
    }
    fn global(&mut self, name: &str) -> Option<i32> {
        let found = shared(&*self.0, name)
            .or_else(|| self.0.get_export(name).and_then(Extern::into_global));
        match found.map(|global| global.get(&*self.0)) {
            Some(Val::I32(v)) => Some(v),
            _ => None,
        }
    }
    fn set_global(&mut self, name: &str, value: i32) {
        let found = shared(&*self.0, name)
            .or_else(|| self.0.get_export(name).and_then(Extern::into_global));
        if let Some(global) = found {
            let _ = global.set(&mut *self.0, Val::I32(value));
        }
    }
    fn global_in(&mut self, unit: usize, name: &str) -> Option<i32> {
        own(&*self.0, unit, name)
    }
    fn make(&mut self, unit: usize) -> Result<(), String> {
        unit_instance(&mut *self.0, unit).map(|_| ())
    }
    fn fn_id(&self, slot: u32) -> i64 {
        fn_id(&*self.0, slot)
    }
    fn fn_slot(&mut self, id: i64) -> u32 {
        fn_slot(&mut *self.0, id)
    }
    fn lend_heap(&mut self, f: &mut dyn FnMut(&mut super::heap::Lent<'_>)) -> bool {
        let (Some(heap), Some(mem)) = (self.0.data().heap, self.0.data().mem) else {
            return false;
        };
        let (Val::I32(bump), Val::I32(live)) = (heap.bump.get(&*self.0), heap.live.get(&*self.0))
        else {
            return false;
        };
        let mut lent = super::heap::Lent {
            memory: mem.data_mut(&mut *self.0),
            bump: bump.cast_unsigned(),
            live,
        };
        f(&mut lent);
        let (bump, live) = (lent.bump, lent.live);
        let _ = heap.bump.set(&mut *self.0, Val::I32(bump.cast_signed()));
        let _ = heap.live.set(&mut *self.0, Val::I32(live));
        true
    }
    fn alloc(&mut self, size: usize) -> Result<usize, String> {
        if let Some(heap) = self.0.data().heap
            && let Some(at) = heap.take(&mut *self.0, size)
        {
            return Ok(at as usize);
        }
        let returned = self.call(words::ALLOC, &[Raw::I32(size as i32)], 1)?;
        Ok(returned
            .first()
            .map_or(0, |pointer| pointer.i32() as u32 as usize))
    }
    fn call(&mut self, name: &str, args: &[Raw], results: usize) -> Result<Vec<Raw>, String> {
        self.call_in(0, name, args, results)
    }
    fn call_in(
        &mut self,
        unit: usize,
        name: &str,
        args: &[Raw],
        results: usize,
    ) -> Result<Vec<Raw>, String> {
        let f = if unit == 0 {
            self.func(name)
        } else {
            let inst = unit_instance(&mut *self.0, unit)?;
            inst.get_func(&*self.0, name)
        }
        .ok_or_else(|| format!("no export `{name}`"))?;
        let a: Vec<Val> = args.iter().map(|r| val(*r)).collect();
        let mut out = vec![Val::I32(0); results];
        f.call(&mut *self.0, &a, &mut out)
            .map_err(|e| e.to_string())?;
        Ok(out.iter().map(raw).collect())
    }
    fn has_func_in(&mut self, unit: usize, name: &str) -> bool {
        if unit == 0 {
            return self.func(name).is_some();
        }
        unit_instance(&mut *self.0, unit)
            .ok()
            .and_then(|inst| inst.get_func(&*self.0, name))
            .is_some()
    }
    fn link(&mut self, key: &str, unit: Arc<Compiled>) -> Result<usize, String> {
        link_unit(&mut *self.0, key, unit)
    }
}

fn vt(s: Slot) -> ValType {
    match s {
        Slot::I32 => ValType::I32,
        Slot::I64 => ValType::I64,
        Slot::F64 => ValType::F64,
    }
}

fn raw(v: &Val) -> Raw {
    match v {
        Val::I64(x) => Raw::I64(*x),
        Val::F64(x) => Raw::F64(float(f64::from(*x).to_bits())),
        Val::I32(x) => Raw::I32(*x),
        _ => Raw::I32(0),
    }
}

fn val(r: Raw) -> Val {
    match r {
        Raw::I32(x) => Val::I32(x),
        Raw::I64(x) => Val::I64(x),
        Raw::F64(x) => Val::F64(x.into()),
    }
}

// A direct module's entry point for calls of its unit: it stands for every
// import that takes as many slots.
fn direct_entry(
    unit: usize,
) -> impl Fn(Caller<'_, Data>, &[Val], &mut [Val]) -> Result<(), wasmi::Error> + Send + Sync + 'static
{
    use super::host::direct_call;
    move |mut caller, params, results| {
        let host = caller.data().host.clone();
        let index = params[1].i32().unwrap_or(0) as usize;
        let bits: smallvec::SmallVec<[u64; 8]> = params[2..]
            .iter()
            .map(|value| value.i64().unwrap_or(0).cast_unsigned())
            .collect();
        let first = direct_call(&host, &mut Ctx(&mut caller), unit, index, &bits)
            .map_err(wasmi::Error::new)?;
        if host.borrow_mut().debugger.take_parking() {
            caller.data_mut().owed = vec![ValType::I64];
            return Err(wasmi::Error::host(Park));
        }
        results[0] = Val::I64(first.cast_signed());
        Ok(())
    }
}

// A direct module's way to the second and later results of a call.
fn direct_answer()
-> impl Fn(Caller<'_, Data>, &[Val], &mut [Val]) -> Result<(), wasmi::Error> + Send + Sync + 'static
{
    |caller, params, results| {
        let which = params[1].i32().unwrap_or(0) as usize;
        let answer = super::host::direct_result(&caller.data().host, which);
        results[0] = Val::I64(answer.cast_signed());
        Ok(())
    }
}

// A direct module's entry points, each standing for every import that takes
// as many slots.
fn link_direct(linker: &mut Linker<Data>, meta: &crate::Meta) -> Result<(), String> {
    for arity in super::host::direct_arities(meta) {
        let mut params = vec![ValType::I32, ValType::I32];
        params.extend(vec![ValType::I64; arity]);
        let ty = FuncType::new(params, [ValType::I64]);
        let name = format!("{}{arity}", words::DIRECT_CALL);
        linker
            .func_new(words::HOST_MODULE, &name, ty, direct_entry(0))
            .map_err(|e| e.to_string())?;
    }
    let ty = FuncType::new([ValType::I32, ValType::I32], [ValType::I64]);
    linker
        .func_new(
            words::HOST_MODULE,
            words::DIRECT_RESULT,
            ty,
            direct_answer(),
        )
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub(crate) fn instantiate(setup: &Setup<'_>) -> Result<Box<dyn Wasm>, String> {
    if setup.meta.unit.is_some() {
        return instantiate_linked(setup);
    }
    let mut config = wasmi::Config::default();
    config.consume_fuel(setup.fuel.is_some());
    let engine = Engine::new(&config);
    let module =
        wasmi::Module::new(&engine, setup.wasm).map_err(|e| format!("invalid module: {e}"))?;
    let mut linker = Linker::<Data>::new(&engine);
    if setup.meta.direct {
        link_direct(&mut linker, setup.meta)?;
    }
    // A direct module imports only its entry points.
    let one_each: &[crate::Import] = if setup.meta.direct {
        &[]
    } else {
        &setup.meta.imports
    };
    for (index, imp) in one_each.iter().enumerate() {
        let ty = FuncType::new(
            imp.params.iter().map(|s| vt(*s)),
            imp.results.iter().map(|s| vt(*s)),
        );
        let owed: Vec<ValType> = imp.results.iter().map(|s| vt(*s)).collect();
        let call = move |mut c: Caller<'_, Data>, params: &[Val], results: &mut [Val]| {
            let host = c.data().host.clone();
            let args: Args = params.iter().map(raw).collect();
            let out =
                dispatch(&host, &mut Ctx(&mut c), 0, index, &args).map_err(wasmi::Error::new)?;
            if host.borrow_mut().debugger.take_parking() {
                c.data_mut().owed.clone_from(&owed);
                return Err(wasmi::Error::host(Park));
            }
            for (slot, r) in results.iter_mut().zip(out) {
                *slot = val(r);
            }
            Ok(())
        };
        linker
            .func_new(words::HOST_MODULE, &imp.name, ty, call)
            .map_err(|e| e.to_string())?;
    }
    let mut store = store_for(&engine, setup);
    let inst = linker
        .instantiate_and_start(&mut store, &module)
        .map_err(|e| e.to_string())?;
    store.data_mut().mem = inst.get_memory(&store, words::MEMORY);
    store.data_mut().heap = Heap::of(&store, inst);
    Ok(Box::new(Wasmi {
        store,
        inst,
        parked: None,
    }))
}

fn store_for(eng: &Engine, setup: &Setup<'_>) -> Store<Data> {
    let limits = setup
        .memory_bytes
        .map(|m| wasmi::StoreLimitsBuilder::new().memory_size(m).build());
    let mut store = Store::new(
        eng,
        Data {
            mem: None,
            heap: None,
            host: setup.host.clone(),
            limits,
            owed: Vec::new(),
            links: None,
        },
    );
    if store.data().limits.is_some() {
        store.limiter(|d| {
            d.limits
                .as_mut()
                .expect("limits are built whenever a memory cap is set")
        });
    }
    if let Some(f) = setup.fuel {
        let _ = store.set_fuel(f);
    }
    store
}

/// One engine per process for each fuel setting, so the units every script
/// shares are translated once.
fn shared_engine(fuel: bool) -> Engine {
    static METERED: OnceLock<Engine> = OnceLock::new();
    static FREE: OnceLock<Engine> = OnceLock::new();
    let cell = if fuel { &METERED } else { &FREE };
    cell.get_or_init(|| {
        let mut config = wasmi::Config::default();
        config.consume_fuel(fuel);
        Engine::new(&config)
    })
    .clone()
}

/// Units translated this run, by module hash and fuel.
#[allow(clippy::type_complexity, reason = "a cache keyed as its users ask")]
static UNITS: OnceLock<Mutex<FxHashMap<(String, bool), wasmi::Module>>> = OnceLock::new();

fn unit_module(eng: &Engine, wasm: &[u8], fuel: bool) -> Result<wasmi::Module, String> {
    let key = (crate::module_hash(wasm), fuel);
    let units = UNITS.get_or_init(Mutex::default);
    if let Some(m) = units.lock().map_err(|e| e.to_string())?.get(&key) {
        return Ok(m.clone());
    }
    let m = wasmi::Module::new(eng, wasm).map_err(|e| format!("invalid module: {e}"))?;
    units
        .lock()
        .map_err(|e| e.to_string())?
        .insert(key, m.clone());
    Ok(m)
}

// A script built as units: its memory, table and globals made here, its own
// unit instantiated now and each other one on its first call.
fn instantiate_linked(setup: &Setup<'_>) -> Result<Box<dyn Wasm>, String> {
    let fuel = setup.fuel.is_some();
    let engine = shared_engine(fuel);
    let mut store = store_for(&engine, setup);
    let e = |e: wasmi::Error| e.to_string();
    let layout = unit_layout(setup.meta, setup.linked);
    let bases = &layout.bases;
    let memory = Memory::new(
        &mut store,
        MemoryType::new(layout.heap.div_ceil(65536), None),
    )
    .map_err(e)?;
    let table = Table::new(
        &mut store,
        TableType::new(RefType::Func, 1, None),
        Ref::Func(Nullable::Null),
    )
    .map_err(e)?;
    let globals = shared_starts(&layout)
        .into_iter()
        .map(|start| Global::new(&mut store, Val::I32(start), Mutability::Var))
        .collect();
    let mut units = vec![LinkUnit {
        compiled: None,
        base: bases[0],
        inst: None,
        fns: unit_fns(setup.meta),
        table: None,
    }];
    let mut by_key = FxHashMap::default();
    by_key.insert(setup.key.to_string(), 0);
    for ((key, compiled), base) in setup.linked.iter().zip(&bases[1..]) {
        by_key.insert(key.clone(), units.len());
        units.push(LinkUnit {
            fns: unit_fns(&compiled.meta),
            compiled: Some(compiled.clone()),
            base: *base,
            inst: None,
            table: None,
        });
    }
    store.data_mut().mem = Some(memory);
    store.data_mut().links = Some(Rc::new(RefCell::new(Links {
        units,
        by_key,
        memory,
        table,
        globals,
        fuel,
        waiting: FxHashMap::default(),
        stand_ins: FxHashMap::default(),
    })));
    let unit = setup.meta.unit.as_ref().ok_or("not a unit")?;
    let inst = make_unit(&mut store, 0, setup.wasm, unit, setup.key)?;
    store.data_mut().heap = Heap::of(&store, inst);
    Ok(Box::new(Wasmi {
        store,
        inst,
        parked: None,
    }))
}

/// `unit` as unit `key` of the script, added unless it is one: its index. Its
/// static data takes a block of the heap, since the space before the heap was
/// laid out for the units known when the store was made. It is made on its
/// first call.
fn link_unit(
    mut cx: impl AsContextMut<Data = Data>,
    key: &str,
    unit: Arc<Compiled>,
) -> Result<usize, String> {
    let links = cx
        .as_context()
        .data()
        .links
        .clone()
        .ok_or_else(|| format!("{key}: this script is not built as units"))?;
    if let Some(index) = links.borrow().by_key.get(key) {
        return Ok(*index);
    }
    let len = unit.meta.unit.as_ref().map_or(0, |u| u.data_len);
    let base = if len == 0 {
        0
    } else {
        let (root, live) = {
            let l = links.borrow();
            let live = words::UNIT_GLOBALS
                .iter()
                .position(|g| *g == words::LIVE)
                .map(|at| l.globals[at]);
            (
                l.units[0].inst.ok_or("the script's own unit is not made")?,
                live,
            )
        };
        let e = |e: wasmi::Error| format!("{key}: {e}");
        let alloc = root
            .get_typed_func::<i32, i32>(&cx, words::ALLOC)
            .map_err(e)?;
        let block = alloc.call(&mut cx, (len + 15) as i32).map_err(e)?;
        // Held as long as the instance, so no object a leak count watches.
        if let Some(live) = live
            && let Val::I32(count) = live.get(&cx)
        {
            live.set(&mut cx, Val::I32(count - 1))
                .map_err(|e| format!("{key}: {e}"))?;
        }
        (block as u32).next_multiple_of(16)
    };
    let mut links = links.borrow_mut();
    let index = links.units.len();
    links.by_key.insert(key.to_string(), index);
    links.units.push(LinkUnit {
        fns: unit_fns(&unit.meta),
        compiled: Some(unit),
        base,
        inst: None,
        table: None,
    });
    Ok(index)
}

// Unit `i` of the script, made now if this is its first call.
fn unit_instance(mut cx: impl AsContextMut<Data = Data>, i: usize) -> Result<Instance, String> {
    let links = cx
        .as_context()
        .data()
        .links
        .clone()
        .ok_or("the script is not built as units")?;
    let compiled = {
        let l = links.borrow();
        if let Some(inst) = l.units[i].inst {
            return Ok(inst);
        }
        l.units[i]
            .compiled
            .clone()
            .ok_or("the script's own unit is not made")?
    };
    let unit = compiled
        .meta
        .unit
        .as_ref()
        .ok_or_else(|| format!("{} is not built as a unit", compiled.key))?;
    let host = cx.as_context().data().host.clone();
    host.borrow_mut().bind_unit(i, compiled.clone())?;
    make_unit(&mut cx, i, &compiled.wasm, unit, &compiled.key)
}

// Instantiates unit `i` from `wasm` and fills its link slots.
fn make_unit(
    mut cx: impl AsContextMut<Data = Data>,
    i: usize,
    wasm: &[u8],
    unit: &crate::Unit,
    key: &str,
) -> Result<Instance, String> {
    let links = cx
        .as_context()
        .data()
        .links
        .clone()
        .ok_or("the script is not built as units")?;
    let (table, fuel) = {
        let l = links.borrow();
        (l.table, l.fuel)
    };
    let engine = cx.as_context().engine().clone();
    let module = unit_module(&engine, wasm, fuel)?;
    let table_base = table.size(&cx) as u32;
    let bases = Bases {
        index: i as u32,
        memory: links.borrow().units[i].base,
        table: table_base,
        link: table_base + unit.refs(),
        host_ctx: 0,
    };
    links.borrow_mut().units[i].table = Some(table_base);
    table
        .grow(
            &mut cx,
            u64::from(unit.refs()) + unit.links.len() as u64,
            Ref::Func(Nullable::Null),
        )
        .map_err(|e| format!("{key}: {e}"))?;
    let imports = unit_imports(&mut cx, &links, &module, &bases, unit, key)?;
    let inst = Instance::new(&mut cx, &module, &imports).map_err(|e| format!("{key}: {e}"))?;
    links.borrow_mut().units[i].inst = Some(inst);
    // Every slot that waited for this unit calls it now.
    let waited = links.borrow_mut().waiting.remove(&i).unwrap_or_default();
    for (slot, export) in waited {
        let f = inst
            .get_func(&cx, &export)
            .ok_or_else(|| format!("{key}: no `{}`", &export[1..]))?;
        table
            .set(&mut cx, slot, Ref::Func(Nullable::Val(f)))
            .map_err(|e| format!("{key}: {e}"))?;
    }
    links.borrow_mut().stand_ins.retain(|(t, _), _| *t != i);
    fill_links(&mut cx, &links, unit, bases.link, key)?;
    Ok(inst)
}

// What a unit imports, in its module's order: its engine calls and the
// script's memory, table and globals.
fn unit_imports(
    mut cx: impl AsContextMut<Data = Data>,
    links: &Rc<RefCell<Links>>,
    module: &wasmi::Module,
    bases: &Bases,
    unit: &crate::Unit,
    key: &str,
) -> Result<Vec<Extern>, String> {
    let (memory, table, globals) = {
        let l = links.borrow();
        (l.memory, l.table, l.globals.clone())
    };
    let numbered = bases.index as usize;
    let mut imports: Vec<Extern> = vec![];
    let mut index = 0usize;
    for imp in module.imports() {
        let name = imp.name();
        let ext: Extern = match imp.ty() {
            ExternType::Func(ty) if name == words::DIRECT_RESULT => {
                Func::new(&mut cx, ty.clone(), direct_answer()).into()
            }
            ExternType::Func(ty) if name.starts_with(words::DIRECT_CALL) => {
                Func::new(&mut cx, ty.clone(), direct_entry(numbered)).into()
            }
            ExternType::Func(ty) => {
                let at = index;
                index += 1;
                let probe = name == words::DBG_PROBE;
                let call = move |mut c: Caller<'_, Data>, params: &[Val], results: &mut [Val]| {
                    let host = c.data().host.clone();
                    let args: Args = params.iter().map(raw).collect();
                    let out = dispatch(&host, &mut Ctx(&mut c), numbered, at, &args)
                        .map_err(wasmi::Error::new)?;
                    if probe && host.borrow_mut().debugger.take_parking() {
                        return Err(wasmi::Error::host(Park));
                    }
                    for (slot, r) in results.iter_mut().zip(out) {
                        *slot = val(r);
                    }
                    Ok(())
                };
                Func::new(&mut cx, ty.clone(), call).into()
            }
            ExternType::Memory(_) => memory.into(),
            ExternType::Table(_) => table.into(),
            ExternType::Global(global) => {
                if let Some(value) = own_global(name, bases, unit) {
                    let mutable = global.mutability();
                    Global::new(&mut cx, Val::I32(value as i32), mutable).into()
                } else {
                    let at = shared_global(name)
                        .ok_or_else(|| format!("{key}: imports an unknown global `{name}`"))?;
                    globals[at].into()
                }
            }
        };
        imports.push(ext);
    }
    Ok(imports)
}

// A unit's link slots, from `link_base`: each the function it calls when that
// one's unit is made, else a stand-in that makes it on the first call.
fn fill_links(
    mut cx: impl AsContextMut<Data = Data>,
    links: &Rc<RefCell<Links>>,
    unit: &crate::Unit,
    link_base: u32,
    key: &str,
) -> Result<(), String> {
    let table = links.borrow().table;
    for (j, link) in unit.links.iter().enumerate() {
        let slot = u64::from(link_base) + j as u64;
        let (target, ready) = {
            let l = links.borrow();
            let t = *l
                .by_key
                .get(&link.file)
                .ok_or_else(|| format!("{key}: no unit for {}", link.file))?;
            (t, l.units[t].inst)
        };
        let func = if let Some(t) = ready {
            t.get_func(&cx, &link.export)
                .ok_or_else(|| format!("{}: no `{}` for {key}", link.file, &link.export[1..]))?
        } else {
            links
                .borrow_mut()
                .waiting
                .entry(target)
                .or_default()
                .push((slot, link.export.clone()));
            let at = (target, link.export.clone());
            let kept = links.borrow().stand_ins.get(&at).copied();
            if let Some(f) = kept {
                f
            } else {
                let f = stand_in(&mut cx, link, target);
                links.borrow_mut().stand_ins.insert(at, f);
                f
            }
        };
        table
            .set(&mut cx, slot, Ref::Func(Nullable::Val(func)))
            .map_err(|e| format!("{key}: {e}"))?;
    }
    Ok(())
}

// What a link slot holds until the unit it calls is made: on the first call
// it makes that unit, which fills every slot waiting for it, and calls it.
fn stand_in(cx: impl AsContextMut<Data = Data>, link: &crate::Link, target: usize) -> Func {
    let ty = FuncType::new(
        link.params.iter().map(|s| vt(*s)),
        link.results.iter().map(|s| vt(*s)),
    );
    let (export, file) = (link.export.clone(), link.file.clone());
    let call = move |mut c: Caller<'_, Data>, params: &[Val], results: &mut [Val]| {
        let inst = unit_instance(&mut c, target).map_err(wasmi::Error::new)?;
        let f = inst
            .get_func(&c, &export)
            .ok_or_else(|| wasmi::Error::new(format!("{file}: no `{}`", &export[1..])))?;
        f.call(&mut c, params, results)
    };
    Func::new(cx, ty, call)
}

struct Wasmi {
    store: Store<Data>,
    inst: wasmi::Instance,
    /// A call a debugger stop parked, and how many results it owes.
    parked: Option<(wasmi::ResumableCallHostTrap, usize)>,
}

impl Wasmi {
    fn settle(&mut self, call: wasmi::ResumableCall, out: &[Val]) -> Result<Outcome, String> {
        match call {
            wasmi::ResumableCall::Finished => Ok(Outcome::Done(out.iter().map(raw).collect())),
            wasmi::ResumableCall::HostTrap(trap)
                if trap.host_error().downcast_ref::<Park>().is_some() =>
            {
                self.parked = Some((trap, out.len()));
                Ok(Outcome::Parked)
            }
            wasmi::ResumableCall::HostTrap(trap) => Err(trap.into_host_error().to_string()),
            wasmi::ResumableCall::OutOfFuel(_) => Err("all fuel consumed".into()),
        }
    }
}

impl Wasmi {
    // Unit `unit`'s instance, made now if this is its first call.
    fn instance_of(&mut self, unit: usize) -> Result<Instance, String> {
        if unit == 0 {
            return Ok(self.inst);
        }
        unit_instance(&mut self.store, unit)
    }

    // Every unit made: a stop cannot park a call through a stand-in, whose
    // call of the unit it just made is a host function's.
    fn make_all(&mut self) -> Result<(), String> {
        let Some(links) = self.store.data().links.clone() else {
            return Ok(());
        };
        let count = links.borrow().units.len();
        for unit in 1..count {
            unit_instance(&mut self.store, unit)?;
        }
        Ok(())
    }
}

impl Wasm for Wasmi {
    fn name(&self) -> &'static str {
        "wasmi"
    }
    fn call(&mut self, name: &str, args: &[Raw], results: usize) -> Result<Vec<Raw>, String> {
        self.call_in(0, name, args, results)
    }
    fn take(&mut self, size: usize) -> Option<u32> {
        self.store.data().heap?.take(&mut self.store, size)
    }
    fn call_in(
        &mut self,
        unit: usize,
        name: &str,
        args: &[Raw],
        results: usize,
    ) -> Result<Vec<Raw>, String> {
        let f = self
            .instance_of(unit)?
            .get_func(&self.store, name)
            .ok_or_else(|| format!("no export `{name}`"))?;
        let a: Vec<Val> = args.iter().map(|r| val(*r)).collect();
        let mut out = vec![Val::I32(0); results];
        f.call(&mut self.store, &a, &mut out)
            .map_err(|e| e.to_string())?;
        Ok(out.iter().map(raw).collect())
    }
    fn has_func(&mut self, name: &str) -> bool {
        self.inst.get_func(&self.store, name).is_some()
    }
    fn has_func_in(&mut self, unit: usize, name: &str) -> bool {
        self.instance_of(unit)
            .ok()
            .and_then(|inst| inst.get_func(&self.store, name))
            .is_some()
    }
    fn link(&mut self, key: &str, unit: Arc<Compiled>) -> Result<usize, String> {
        link_unit(&mut self.store, key, unit)
    }
    fn read(&self, at: usize, len: usize) -> Vec<u8> {
        self.store
            .data()
            .mem
            .map_or_else(|| vec![0; len], |m| read_from(m.data(&self.store), at, len))
    }
    fn read_into(&self, at: usize, out: &mut [u8]) {
        match self.store.data().mem {
            Some(m) => copy_from(m.data(&self.store), at, out),
            None => out.fill(0),
        }
    }
    fn memory_len(&self) -> usize {
        self.store
            .data()
            .mem
            .map_or(0, |m| m.data(&self.store).len())
    }
    fn write(&mut self, at: usize, bytes: &[u8]) {
        if let Some(m) = self.store.data().mem {
            m.data_mut(&mut self.store)[at..at + bytes.len()].copy_from_slice(bytes);
        }
    }
    fn global(&mut self, name: &str) -> Option<i32> {
        let found = shared(&self.store, name).or_else(|| self.inst.get_global(&self.store, name));
        match found.map(|global| global.get(&self.store)) {
            Some(Val::I32(v)) => Some(v),
            _ => None,
        }
    }
    fn set_global(&mut self, name: &str, value: i32) {
        let found = shared(&self.store, name).or_else(|| self.inst.get_global(&self.store, name));
        if let Some(global) = found {
            let _ = global.set(&mut self.store, Val::I32(value));
        }
    }
    fn global_in(&mut self, unit: usize, name: &str) -> Option<i32> {
        if self.store.data().links.is_none() && unit == 0 {
            return self.global(name);
        }
        own(&self.store, unit, name)
    }
    fn make(&mut self, unit: usize) -> Result<(), String> {
        self.instance_of(unit).map(|_| ())
    }
    fn fn_id(&self, slot: u32) -> i64 {
        fn_id(&self.store, slot)
    }
    fn fn_slot(&mut self, id: i64) -> u32 {
        fn_slot(&mut self.store, id)
    }
    fn set_fuel(&mut self, fuel: u64) {
        let _ = self.store.set_fuel(fuel);
    }
    fn fuel(&mut self) -> Option<u64> {
        self.store.get_fuel().ok()
    }
    fn can_park(&self) -> bool {
        true
    }
    fn call_resumable(
        &mut self,
        unit: usize,
        name: &str,
        args: &[Raw],
        results: usize,
    ) -> Result<Outcome, String> {
        self.make_all()?;
        let f = self
            .instance_of(unit)?
            .get_func(&self.store, name)
            .ok_or_else(|| format!("no export `{name}`"))?;
        let a: Vec<Val> = args.iter().map(|r| val(*r)).collect();
        let mut out = vec![Val::I32(0); results];
        let call = f
            .call_resumable(&mut self.store, &a, &mut out)
            .map_err(|e| e.to_string())?;
        self.settle(call, &out)
    }
    fn resume(&mut self) -> Result<Outcome, String> {
        let (trap, results) = self.parked.take().ok_or("no call is parked")?;
        let mut out = vec![Val::I32(0); results];
        // The probe answered nothing; what the function it trapped in owes is
        // handed back as zeros, which the module never reads.
        let owed: Vec<Val> = std::mem::take(&mut self.store.data_mut().owed)
            .into_iter()
            .map(Val::default_for_ty)
            .collect();
        let call = trap
            .resume(&mut self.store, &owed, &mut out)
            .map_err(|e| e.to_string())?;
        self.settle(call, &out)
    }
}
