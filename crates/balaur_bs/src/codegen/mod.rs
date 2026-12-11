mod assertions;
mod asyncs;
mod batch;
mod call;
mod convert;
mod direct;
mod expr;
mod func;
mod hoist;
mod host;
mod intrinsics;
mod lend;
mod lower;
mod optional;
mod releases;
pub(crate) mod rt;
mod sections;
mod stmt;
mod units;

use crate::ast::{Expr, ExprKind, FnDecl, Program, StmtKind, Ty};
use crate::{
    Compiled, Error, ExternInfo, FnInfo, HostApi, HostSignature, Import, Meta, Options, Probe,
    Slot, words,
};
mod checks;
pub(crate) use call::is_math_builtin;
use checks::{check_structs, check_types, consts, defaults};
pub(crate) use checks::{checked, errors, lints, script_lints, unknown_type};
pub(crate) use func::show;
/// Where a module's static data starts: past the scratch space and the
/// allocator's free lists. A linked script's units put theirs from here.
#[cfg(any(
    jit,
    native,
    feature = "wasmi",
    all(target_arch = "wasm32", feature = "web")
))]
pub(crate) const DATA_START: u32 = DATA_BASE;
/// The shadow stack a linked script's debug units share.
#[cfg(any(
    jit,
    native,
    feature = "wasmi",
    all(target_arch = "wasm32", feature = "web")
))]
pub(crate) const SHADOW_STACK: u32 = rt::DEBUG_STACK;
use crate::vocabulary::words as vocab;
use func::{FnGen, LVal, Mode, R, err};
use rt::{DATA_BASE, G_MEMORY_BASE, HELPER_COUNT, Helpers};
use sections::{code_sections, export_section, memory_and_globals, table_sections};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use units::{
    AskedGlobals, UnitPlan, host_ctx_import, link_list, link_stubs, unit_imports, unit_tables,
};
use wasm_encoder::{
    ConstExpr, DataSection, EntityType, ExportKind, GlobalType, ImportSection, Instruction as I,
    Module, TypeSection, ValType,
};

/// A function of another unit, called through the link slots from `slot`:
/// one for a plain function; `$start`, `$poll` and `$frame` for an async one.
pub(crate) struct Linked {
    pub slot: u32,
    pub file: String,
}

type Signature = (Vec<ValType>, Vec<ValType>);
type Structs = HashMap<String, Vec<(String, Ty)>>;

/// A class object: [count i32][pad], then one 8-byte slot per field slot.
pub(crate) const OBJ_HEADER: u64 = 8;

pub(crate) struct FuncBody {
    pub locals: Vec<ValType>,
    pub code: Vec<I<'static>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    Extern,
    /// An engine function from the host API: called like an `extern fn`.
    Host,
    ExternAsync,
    /// An engine function awaited like an `extern async fn`.
    HostAsync,
    Script,
    Async,
}

#[derive(Clone)]
pub(crate) struct Sig {
    pub idx: u32,
    pub params: Vec<Ty>,
    /// Per parameter, whether it is `&mut`: passed in, and handed back after
    /// `self` with the result, for the caller to store where it came from.
    pub refs: Vec<bool>,
    pub ret: Ty,
    pub owner: Option<String>,
    pub kind: Kind,
}

impl Sig {
    /// The `&mut` parameters' types, in order.
    pub(crate) fn ref_tys(&self) -> impl Iterator<Item = &Ty> {
        self.params
            .iter()
            .zip(&self.refs)
            .filter(|(_, r)| **r)
            .map(|(t, _)| t)
    }
    pub(crate) fn has_refs(&self) -> bool {
        self.refs.contains(&true)
    }
    /// How many arguments a named call must pass: trailing `T?` and `any`
    /// parameters may be left out, and are nil. A `&mut` one is a place the
    /// call stores back, so it and all before it are given.
    pub(crate) fn least(&self) -> usize {
        let given = self.refs.iter().rposition(|r| *r).map_or(0, |at| at + 1);
        given + crate::least(&self.params[given..])
    }
}

#[derive(Clone)]
pub(crate) enum Site {
    Host,
    Script { child: u32 },
}

pub(crate) struct Builtins {
    pub fmt_f64: u32,
    pub await_i64: u32,
    pub await_f64: u32,
    pub await_i32: u32,
    pub await_heap: u32,
    pub parse_f64: u32,
    pub script_of: u32,
    pub math: HashMap<&'static str, (u32, usize)>,
    pub fail: u32,
    pub dbg_probe: u32,
}

pub(crate) const MATH: [(&str, usize); 10] = [
    (vocab::math::SIN, 1),
    (vocab::math::COS, 1),
    (vocab::math::TAN, 1),
    (vocab::math::ASIN, 1),
    (vocab::math::ACOS, 1),
    (vocab::math::ATAN, 1),
    (vocab::math::ATAN2, 2),
    (vocab::math::POW, 2),
    (vocab::math::EXP, 1),
    (vocab::math::LN, 1),
];

#[derive(Default)]
struct Dyn {
    base: u32,
    by_key: HashMap<String, u32>,
    pending: Vec<(u32, Made)>,
    count: u32,
}

/// A function made only once something calls it.
enum Made {
    /// The release of a type the module touched.
    Release(Ty),
    /// A prelude function, by key.
    Lazy(String),
    /// A type into an `any`, or with false an `any` into the type.
    Convert(Ty, bool),
}

pub(crate) struct Gen {
    pub structs: Structs,
    pub classes: BTreeSet<String>,
    /// The file that declares each class, the script's own and its modules'.
    pub class_files: HashMap<String, String>,
    /// Each struct's declared field defaults, which a literal leaving the
    /// field out takes.
    pub field_defaults: HashMap<String, Vec<(String, Option<Expr>)>>,
    pub consts: HashMap<String, Expr>,
    pub sigs: HashMap<String, Sig>,
    pub h: Helpers,
    pub imp: Builtins,
    pub host: HostApi,
    pub host_calls: Vec<HostSignature>,
    /// The file is the editor's ([`crate::Options::editor`]).
    pub editor: bool,
    pub meter: bool,
    /// A metered module's fuel.
    pub fuel: u32,
    /// A profiled module's first global: the statement count, then the
    /// callees' share of the call running, then the table's address.
    pub prof_globals: Option<u32>,
    /// A debug unit's index in its instance, which its shadow frames carry.
    pub dbg_unit: Option<u32>,
    types: RefCell<(Vec<Signature>, HashMap<Signature, u32>)>,
    data: RefCell<(Vec<u8>, HashMap<String, u32>)>,
    dyns: RefCell<Dyn>,
    probes: RefCell<Vec<Probe>>,
    /// The functions a `fn` value names, in table order from slot 1: each
    /// one's index and its key.
    fn_refs: RefCell<Vec<(u32, String)>>,
    /// A call goes through a `fn` value: the module needs a table, even with
    /// no function of its own named as one (the value came out of an `any`).
    pub(crate) calls_indirect: std::cell::Cell<bool>,
    /// Compiled as a unit ([`crate::Options::unit`]).
    pub unit: bool,
    /// A unit's calls into other units, by function key.
    pub links: HashMap<String, Linked>,
    /// A unit's module functions none of its own names: no index, no link.
    pub unused: std::collections::HashSet<String>,
    /// The prelude's functions, by key, each given an index by its first call.
    pub lazy: HashMap<String, FnDecl>,
    /// Who may name what.
    pub reach: crate::reach::Reach,
    /// What [`crate::lints`] reports, found as the code is made.
    pub lints: RefCell<Vec<Error>>,
    pub trap_sites: Option<RefCell<crate::trap_lint::Sites>>,
}

impl Gen {
    pub(crate) fn slots(&self, ty: &Ty) -> Vec<(ValType, Option<Ty>)> {
        match ty {
            Ty::Int | Ty::Node => vec![(ValType::I64, None)],
            Ty::Float => vec![(ValType::F64, None)],
            Ty::Bool | Ty::Fn(..) => vec![(ValType::I32, None)],
            Ty::Str | Ty::Array(_) | Ty::Any => vec![(ValType::I32, Some(ty.clone()))],
            Ty::Void => vec![],
            // A class is its object's pointer, released like a string.
            Ty::Struct(s) if self.classes.contains(s) => vec![(ValType::I32, Some(ty.clone()))],
            Ty::Struct(s) => self.object_slots(s),
            Ty::Optional(t) => {
                let mut v = self.slots(t);
                v.push((ValType::I32, None));
                v
            }
            Ty::Map(..) => unreachable!("a map type is made its class before code is made"),
        }
    }
    /// A struct's fields laid flat: a value's slots, or a class object's.
    pub(crate) fn object_slots(&self, s: &str) -> Vec<(ValType, Option<Ty>)> {
        self.structs[s]
            .iter()
            .flat_map(|(_, t)| self.slots(t))
            .collect()
    }
    pub(crate) fn is_class<'t>(&self, ty: &'t Ty) -> Option<&'t str> {
        match ty {
            Ty::Struct(s) if self.classes.contains(s) => Some(s),
            _ => None,
        }
    }
    /// Where field `field` of class `s` sits in its object, and its type.
    pub(crate) fn class_field(&self, s: &str, field: &str) -> Option<(u64, Ty)> {
        let mut off = OBJ_HEADER;
        for (f, t) in &self.structs[s] {
            if f == field {
                return Some((off, t.clone()));
            }
            off += 8 * self.slots(t).len() as u64;
        }
        None
    }
    /// Where function `idx` sits in the table a `fn` value indexes; slot 0
    /// is empty, so a `fn` never set traps when called. A unit's are from
    /// its table base, which the runtime keeps off slot 0.
    pub(crate) fn fn_ref(&self, idx: u32, name: &str) -> u32 {
        let mut refs = self.fn_refs.borrow_mut();
        let at = refs.iter().position(|(i, _)| *i == idx).unwrap_or_else(|| {
            refs.push((idx, name.to_string()));
            refs.len() - 1
        });
        at as u32 + u32::from(!self.unit)
    }
    /// The function each `fn` slot holds, in table order, by key; taken out,
    /// so it is the table's last read.
    fn take_ref_names(&self) -> Vec<String> {
        self.fn_refs
            .take()
            .into_iter()
            .map(|(_, name)| name)
            .collect()
    }
    pub(crate) fn elem_size(&self, ty: &Ty) -> u32 {
        8 * self.slots(ty).len() as u32
    }
    fn vts(&self, ty: &Ty) -> Vec<ValType> {
        self.slots(ty).into_iter().map(|(v, _)| v).collect()
    }
    pub(crate) fn type_idx(&self, p: Vec<ValType>, r: Vec<ValType>) -> u32 {
        let mut t = self.types.borrow_mut();
        let key = (p, r);
        if let Some(i) = t.1.get(&key) {
            return *i;
        }
        let i = t.0.len() as u32;
        t.0.push(key.clone());
        t.1.insert(key, i);
        i
    }
    /// A static string object: a negative count, so retain and release skip it.
    pub(crate) fn string(&self, s: &str) -> u32 {
        let mut d = self.data.borrow_mut();
        if let Some(p) = d.1.get(s) {
            return *p;
        }
        while !d.0.len().is_multiple_of(8) {
            d.0.push(0);
        }
        // A unit's data is wherever the runtime puts it: this is from there.
        let p = if self.unit { 0 } else { DATA_BASE } + d.0.len() as u32;
        d.0.extend_from_slice(&(-1i32).to_le_bytes());
        d.0.extend_from_slice(&(s.len() as u32).to_le_bytes());
        d.0.extend_from_slice(s.as_bytes());
        d.1.insert(s.to_string(), p);
        p
    }
    /// The code that leaves the address of static string `s`.
    pub(crate) fn str_addr(&self, s: &str) -> Vec<I<'static>> {
        let p = self.string(s) as i32;
        if self.unit {
            vec![I::I32Const(p), I::GlobalGet(G_MEMORY_BASE), I::I32Add]
        } else {
            vec![I::I32Const(p)]
        }
    }
    pub(crate) fn dec_fn(&self, ty: &Ty) -> u32 {
        if *ty == Ty::Str {
            return self.h.dec_str;
        }
        self.made(show(ty), || Made::Release(ty.clone()))
    }
    /// The function converting a `ty` into an `any` (`into`) or back.
    pub(crate) fn converter(&self, ty: &Ty, into: bool) -> u32 {
        let tag = format!("{} {}", if into { "box" } else { "unbox" }, show(ty));
        self.made(tag, || Made::Convert(ty.clone(), into))
    }
    /// The index a call to `key` goes to: its own, or for a prelude function
    /// the one its first call gives it.
    /// Whether function `key` borrows its heap parameters from its caller,
    /// who releases them once it returns: a prelude function, and a map's
    /// method, neither of which a host or a `fn` value calls.
    pub(crate) fn lends_to(&self, key: &str) -> bool {
        self.lazy.contains_key(key) || crate::maps::is_method(key)
    }
    pub(crate) fn callee(&self, key: &str, sig: &Sig) -> u32 {
        if !self.lazy.contains_key(key) {
            return sig.idx;
        }
        self.made(format!("fn {key}"), || Made::Lazy(key.to_string()))
    }
    // The index of the function `tag` names, given the next free one and
    // queued to be made the first time it is asked for.
    fn made(&self, tag: String, made: impl FnOnce() -> Made) -> u32 {
        let mut dyns = self.dyns.borrow_mut();
        if let Some(index) = dyns.by_key.get(&tag) {
            return *index;
        }
        let index = dyns.base + dyns.count;
        dyns.count += 1;
        dyns.by_key.insert(tag, index);
        dyns.pending.push((index, made()));
        index
    }
    pub(crate) fn probe(&self, p: Probe) -> u32 {
        let mut v = self.probes.borrow_mut();
        v.push(p);
        v.len() as u32 - 1
    }
    fn wasm_sig(&self, s: &Sig) -> Signature {
        let mut p = self.self_vts(s.owner.as_ref());
        for t in &s.params {
            p.extend(self.vts(t));
        }
        let mut r = vec![];
        for t in s.ref_tys() {
            r.extend(self.vts(t));
        }
        r.extend(self.vts(&s.ret));
        (p, r)
    }
    fn self_vts(&self, owner: Option<&String>) -> Vec<ValType> {
        owner
            .map(|o| self.vts(&Ty::Struct(o.clone()))) // copy: a struct type owns its name.
            .unwrap_or_default()
    }
}

fn has_heap(t: &Ty, structs: &Structs, classes: &BTreeSet<String>) -> bool {
    match t {
        Ty::Str | Ty::Array(_) | Ty::Any => true,
        Ty::Struct(s) if classes.contains(s) => true,
        Ty::Struct(s) => structs[s]
            .iter()
            .any(|(_, f)| has_heap(f, structs, classes)),
        Ty::Optional(t) => has_heap(t, structs, classes),
        _ => false,
    }
}

// User externs, then the engine functions the script names: the first imports.
fn import_sigs(
    prog: &Program,
    options: &Options,
    sigs: &mut HashMap<String, Sig>,
) -> (u32, Vec<HostSignature>) {
    let mut idx = 0u32;
    for x in &prog.externs {
        let kind = if x.is_async {
            Kind::ExternAsync
        } else {
            Kind::Extern
        };
        sigs.insert(
            x.name.clone(),
            Sig {
                idx,
                // copy: the signature table keeps its own types.
                params: x.params.iter().map(|p| p.ty.clone()).collect(),
                refs: vec![false; x.params.len()],
                ret: x.ret.clone(),
                owner: None,
                kind,
            },
        );
        idx += 1;
    }
    let host_calls = host::host_calls(prog, &options.host);
    for f in &host_calls {
        let sig = Sig {
            idx,
            params: f.params.clone(),
            refs: vec![false; f.params.len()],
            ret: f.ret.clone(),
            owner: None,
            kind: if f.is_async {
                Kind::HostAsync
            } else {
                Kind::Host
            },
        };
        sigs.insert(f.key.clone(), sig);
        idx += 1;
    }
    (idx, host_calls)
}

// Function indices: user imports, builtin imports, fixed helpers, script
// functions, then the release functions generated for each array type.
fn layout(prog: &Program, options: &Options) -> R<Gen> {
    let debug = options.debug;
    check_structs(prog)?;
    check_types(prog)?;
    let structs: Structs = prog
        .structs
        .iter()
        .map(|(n, fs)| {
            (
                n.clone(), // copy: the generator keeps its own struct table.
                fs.iter().map(|p| (p.name.clone(), p.ty.clone())).collect(), // copy: the same.
            )
        })
        .collect();
    // copy: the generator keeps its own class set.
    let classes: BTreeSet<String> = prog.classes.iter().cloned().collect();
    let mut sigs = HashMap::new();
    let (base, host_calls) = import_sigs(prog, options, &mut sigs);
    let math = MATH
        .iter()
        .enumerate()
        .map(|(slot, (name, arity))| (*name, (base + 7 + slot as u32, *arity)))
        .collect();
    let fail = base + 7 + MATH.len() as u32;
    let dbg = fail + 1;
    let pick = |k: u32| if debug { dbg + k } else { u32::MAX };
    let imp = Builtins {
        fmt_f64: base,
        await_i64: base + 1,
        await_f64: base + 2,
        await_i32: base + 3,
        await_heap: base + 4,
        parse_f64: base + 5,
        script_of: base + 6,
        math,
        fail,
        dbg_probe: pick(0),
    };
    let mut idx = dbg + u32::from(debug);
    let h = Helpers::at(idx);
    idx += HELPER_COUNT;
    let mut plan = UnitPlan::of(prog, options.unit);
    let idx = script_sigs(prog, &mut plan, idx, (&structs, &classes), &mut sigs)?;
    let lazy = lazy_sigs(prog, &mut sigs);
    let class_files = prog
        .classes
        .iter()
        // copy: the generator keeps its own class files.
        .map(|class| (class.clone(), options.path.clone()))
        .chain(prog.class_origin.iter().cloned())
        .collect();
    let asked = AskedGlobals::of(options);
    let field_defaults = prog
        .structs
        .iter()
        .map(|(name, fields)| {
            let declared = fields
                .iter()
                .filter(|f| f.required || f.default.is_some())
                // copy: the generator keeps its own defaults.
                .map(|f| (f.name.clone(), f.default.clone()))
                .collect();
            (name.clone(), declared) // copy: the generator keeps its own defaults.
        })
        .collect();
    Ok(Gen {
        structs,
        classes,
        class_files,
        field_defaults,
        consts: consts(prog, &options.host)?,
        sigs,
        h,
        imp,
        host: options.host.clone(),
        host_calls,
        editor: options
            .editor
            .as_ref()
            .is_some_and(|editor| editor.holds(&options.path)),
        meter: options.meter,
        fuel: asked.fuel,
        prof_globals: asked.prof,
        dbg_unit: asked.dbg_unit,
        types: RefCell::new((vec![], HashMap::new())),
        data: RefCell::new((vec![], HashMap::new())),
        dyns: RefCell::new(Dyn {
            base: idx,
            ..Dyn::default()
        }),
        probes: RefCell::new(vec![]),
        fn_refs: RefCell::new(vec![]),
        calls_indirect: std::cell::Cell::new(false),
        reach: prog.reach.clone(),
        lints: RefCell::new(vec![]),
        trap_sites: None,
        unit: options.unit,
        links: plan.links,
        unused: plan.unused,
        lazy,
    })
}

// The prelude's signatures, with no index until a call gives them one.
fn lazy_sigs(prog: &Program, sigs: &mut HashMap<String, Sig>) -> HashMap<String, FnDecl> {
    let mut lazy = HashMap::new();
    for func in &prog.lazy {
        let sig = Sig {
            idx: u32::MAX,
            params: func.params.iter().map(|param| param.ty.clone()).collect(), // copy: kept.
            refs: func.params.iter().map(|param| param.by_ref).collect(),
            ret: func.ret.clone(),
            owner: None,
            kind: Kind::Script,
        };
        sigs.insert(func.key(), sig);
        lazy.insert(func.key(), func.clone());
    }
    lazy
}

// Each function's signature and index from `idx`, and where the release
// functions start after them all.
fn script_sigs(
    prog: &Program,
    plan: &mut UnitPlan,
    mut idx: u32,
    (structs, classes): (&Structs, &BTreeSet<String>),
    sigs: &mut HashMap<String, Sig>,
) -> R<u32> {
    for f in &prog.fns {
        let key = f.key();
        let kind = if f.is_async {
            Kind::Async
        } else {
            Kind::Script
        };
        let mut sig = Sig {
            idx,
            params: f.params.iter().map(|p| p.ty.clone()).collect(), // copy: the table keeps it.
            refs: f.params.iter().map(|p| p.by_ref).collect(),
            ret: f.ret.clone(),
            owner: f.owner.clone(),
            kind,
        };
        // An async fn is `$start` and `$poll`, and in a unit `$frame`.
        idx += match plan.module_fn(f, &key) {
            Some(n) => n,
            None if f.is_async => 2 + u32::from(plan.unit),
            None if batch::batchable(f, structs, classes) => 2,
            None => 1,
        };
        // One with no index has no call to make: a stray one fails to load.
        if plan.unused.contains(&key) {
            sig.idx = u32::MAX;
        }
        // A root function is also what a module that uses the root calls.
        if f.owner.is_none() && !key.contains("::") {
            sigs.insert(format!("{}::{key}", crate::modules::ROOT), sig.clone());
        }
        if sigs.insert(key.clone(), sig).is_some() {
            return err(f.pos, format!("`{key}` is defined twice"));
        }
    }
    Ok(idx)
}

fn imports(
    g: &Gen,
    prog: &Program,
    options: &Options,
) -> (ImportSection, Vec<ExternInfo>, Vec<Import>) {
    use ValType::{F64, I32, I64};
    let debug = options.debug;
    let mut sec = ImportSection::new();
    let mut externs = vec![];
    let mut list = vec![];
    let slot = |v: &ValType| match v {
        I64 => Slot::I64,
        F64 => Slot::F64,
        _ => Slot::I32,
    };
    let mut add = |sec: &mut ImportSection, name: &str, p: Vec<ValType>, r: Vec<ValType>| {
        list.push(Import {
            name: name.to_string(),
            params: p.iter().map(slot).collect(),
            results: r.iter().map(slot).collect(),
        });
        sec.import(
            words::HOST_MODULE,
            name,
            EntityType::Function(g.type_idx(p, r)),
        );
    };
    for x in &prog.externs {
        let s = &g.sigs[&x.name];
        let (p, mut r) = g.wasm_sig(s);
        if s.kind == Kind::ExternAsync {
            r = vec![I64];
        }
        add(&mut sec, &x.name, p, r);
        externs.push(ExternInfo {
            name: x.name.clone(),
            params: s.params.clone(),
            ret: s.ret.clone(),
            is_async: x.is_async,
        });
    }
    for f in &g.host_calls {
        let s = &g.sigs[&f.key];
        let (p, mut r) = g.wasm_sig(s);
        if s.kind == Kind::HostAsync {
            r = vec![I64];
        }
        add(&mut sec, &f.key, p, r);
    }
    let mut builtins: Vec<(String, Vec<ValType>, Vec<ValType>)> = vec![
        (words::FMT_F64.into(), vec![F64, I32], vec![I32]),
        (words::AWAIT_I64.into(), vec![I64], vec![I64]),
        (words::AWAIT_F64.into(), vec![I64], vec![F64]),
        (words::AWAIT_I32.into(), vec![I64], vec![I32]),
        (words::AWAIT_HEAP.into(), vec![I64], vec![I32]),
        (words::PARSE_F64.into(), vec![I32], vec![F64]),
        (words::SCRIPT_OF.into(), vec![I64, I32, I32], vec![I32]),
    ];
    builtins.extend(MATH.iter().map(|(name, n)| {
        (
            format!("{}{name}", words::MATH_PREFIX),
            vec![F64; *n],
            vec![F64],
        )
    }));
    builtins.push((words::FAIL.into(), vec![I32, I32, I32], vec![]));
    if debug {
        builtins.push((words::DBG_PROBE.into(), vec![I32], vec![]));
    }
    for (name, p, r) in builtins {
        add(&mut sec, &name, p, r);
    }
    if g.unit {
        unit_imports(&mut sec, options);
    }
    (sec, externs, list)
}

#[derive(Default)]
struct Emitted {
    bodies: Vec<(u32, FuncBody)>,
    exports: Vec<(String, u32)>,
    infos: Vec<FnInfo>,
    func_names: Vec<String>,
}

/// Every function's error, the module's own first: what `balaur check` lists.
// `sink`: collect each function's error and go on, rather than stop.
fn emit_fns(g: &Gen, prog: &Program, debug: bool, mut sink: Option<&mut Vec<Error>>) -> R<Emitted> {
    let mut out = Emitted::default();
    for (p, r, body) in rt::helpers(
        g.h,
        &rt::Imports {
            fmt_f64: g.imp.fmt_f64,
        },
    ) {
        out.bodies.push((g.type_idx(p, r), body));
    }
    let mut frame_sizes: HashMap<String, u32> = HashMap::new();
    let mut patches: Vec<(usize, usize, String)> = vec![];
    for f in &prog.fns {
        let key = f.key();
        let sig = g.sigs[&key].clone();
        if let Some(link) = g.links.get(&key) {
            link_stubs(g, &sig, link.slot, &mut out);
            continue;
        }
        if g.unused.contains(&key) {
            continue;
        }
        let pid = out.func_names.len() as u32;
        let fid = debug.then_some(pid);
        out.func_names.push(key.clone());
        let at = out.bodies.len() + usize::from(f.is_async);
        let made = if f.is_async {
            asyncs::emit(g, &sig, f, fid, &mut out)
        } else {
            emit_sync(g, &sig, f, (fid, pid), &mut out)
        };
        // A linked function's error names the file it is in.
        let made = made.map_err(|e| match prog.origin.iter().find(|(k, _)| *k == key) {
            Some((_, file)) => Error {
                pos: e.pos,
                msg: format!("in {file}: {}", e.msg),
            },
            None => e,
        });
        let (frame, pts) = match (made, sink.as_deref_mut()) {
            (Ok(v), _) => v,
            (Err(e), Some(found)) => {
                found.push(e);
                continue;
            }
            (Err(e), None) => return Err(e),
        };
        patches.extend(pts.into_iter().map(|(pos, k)| (at, pos, k)));
        if f.is_async {
            frame_sizes.insert(key.clone(), frame);
        }
        // A unit's async fn says how big its frame is, for a caller in
        // another unit.
        if f.is_async && g.unit {
            patches.push((out.bodies.len(), 0, key.clone()));
            let body = FuncBody {
                locals: vec![],
                code: vec![I::I32Const(0)],
            };
            out.bodies
                .push((g.type_idx(vec![], vec![ValType::I32]), body));
            if f.public || f.internal || f.owner.is_some() {
                out.exports
                    .push((format!("{}{key}{}", words::LINK, words::FRAME), sig.idx + 2));
            }
        }
        let info = FnInfo {
            key,
            owner: sig.owner,
            params: sig.params,
            ret: sig.ret,
            is_async: f.is_async,
            frame_size: frame,
            public: f.public,
        };
        out.infos.push(info);
    }
    if sink.is_some_and(|found| !found.is_empty()) {
        return Ok(out);
    }
    for (at, pos, key) in patches {
        // Another unit's callee: its `$frame` says.
        if g.links.contains_key(&key) {
            out.bodies[at].1.code[pos] = I::Call(g.sigs[&key].idx + 2);
            continue;
        }
        let size = *frame_sizes.get(&key).ok_or(Error {
            pos: crate::ast::Pos::default(),
            msg: format!("internal: no frame size for `{key}`"),
        })?;
        out.bodies[at].1.code[pos] = I::I32Const(size as i32);
    }
    Ok(out)
}

// `ids`: the debugger's id for the function, in a debug build, and its row
// in a profiled module's table.
fn emit_sync(
    g: &Gen,
    sig: &Sig,
    f: &FnDecl,
    ids: (Option<u32>, u32),
    out: &mut Emitted,
) -> R<(u32, Vec<(usize, String)>)> {
    let key = f.key();
    let (body, pts) = sync_fn(g, sig, f, ids)?;
    let (p, r) = g.wasm_sig(sig);
    out.bodies.push((g.type_idx(p, r), body));
    // Every method is exported for the host, bar one with a `&mut` parameter,
    // which no caller outside the module can hand its value back to; a unit's
    // methods are exported for the units that call them, `&mut` or not.
    if g.unit && (f.public || f.internal || f.owner.is_some()) {
        out.exports.push((format!("{}{key}", words::LINK), sig.idx));
    }
    if (f.public || f.owner.is_some()) && !sig.has_refs() {
        out.exports.push((key.clone(), sig.idx));
        if batch::batchable(f, &g.structs, &g.classes) {
            let (bt, bf) = batch::batch_fn(g, sig);
            out.bodies.push((bt, bf));
            out.exports
                .push((format!("{key}{}", words::BATCH), sig.idx + 1));
        }
    }
    Ok((0, pts))
}

// What the module's code called on the way: the release of each type it
// touched and each prelude function, in index order. Making one may call
// for more. The releases are handed back, for the exports.
fn emit_dyns(g: &Gen, out: &mut Emitted) -> R<Vec<(u32, Ty)>> {
    let mut dyns: Vec<(u32, Option<Ty>, u32, FuncBody)> = vec![];
    loop {
        let next = g.dyns.borrow_mut().pending.pop();
        let Some((index, made)) = next else { break };
        match made {
            Made::Release(ty) => {
                let body = match &ty {
                    Ty::Array(element) => g.dec_array(element),
                    Ty::Any => g.dec_any(),
                    Ty::Struct(name) => g.dec_class(name),
                    _ => unreachable!(
                        "only arrays, classes and `any` get a generated release function"
                    ),
                };
                let type_index = g.type_idx(vec![ValType::I32], vec![]);
                dyns.push((index, Some(ty), type_index, body));
            }
            Made::Lazy(key) => {
                let func = &g.lazy[&key];
                let mut sig = g.sigs[&key].clone();
                sig.idx = index;
                let pid = out.func_names.len() as u32;
                // The prelude's own line, not the script's that called it.
                let (body, _) = sync_fn(g, &sig, func, (None, pid)).map_err(|error| Error {
                    pos: error.pos,
                    msg: format!("internal: in the prelude's `{key}`: {}", error.msg),
                })?;
                out.func_names.push(key);
                let (params, results) = g.wasm_sig(&sig);
                dyns.push((index, None, g.type_idx(params, results), body));
            }
            Made::Convert(ty, into) => {
                let fields = match &ty {
                    Ty::Struct(name) => g.structs[name].clone(),
                    _ => vec![],
                };
                let func = convert::function(&ty, into, &fields);
                let sig = Sig {
                    idx: index,
                    // copy: the signature table keeps its own types; the body is made from `func` after.
                    params: func.params.iter().map(|param| param.ty.clone()).collect(),
                    refs: vec![false],
                    ret: func.ret.clone(),
                    owner: None,
                    kind: Kind::Script,
                };
                let pid = out.func_names.len() as u32;
                out.func_names.push(func.name.clone());
                let (body, _) = sync_fn(g, &sig, &func, (None, pid))?;
                let (params, results) = g.wasm_sig(&sig);
                dyns.push((index, None, g.type_idx(params, results), body));
            }
        }
    }
    dyns.sort_by_key(|made| made.0);
    let mut list = vec![];
    for (index, ty, type_index, body) in dyns {
        if let Some(ty) = ty {
            list.push((index, ty));
        }
        out.bodies.push((type_index, body));
    }
    Ok(list)
}

/// A map's pairs in key order, so two builds of one file write the same bytes.
fn sorted(map: &HashMap<String, String>) -> Vec<(String, String)> {
    let mut pairs: Vec<(String, String)> = map.clone().into_iter().collect();
    pairs.sort();
    pairs
}

pub(crate) fn generate(prog: &Program, options: &Options) -> Result<Compiled, Error> {
    let g = layout(prog, options)?;
    let defaults = defaults(prog)?;
    let imported = imports(&g, prog, options);
    let out = emit_fns(&g, prog, options.debug, None)?;
    assemble(&g, prog, options, defaults, imported, out)
}

// The module from its emitted functions.
fn assemble(
    g: &Gen,
    prog: &Program,
    options: &Options,
    defaults: Vec<(String, crate::FieldDefaults)>,
    (imports, externs, import_list): (ImportSection, Vec<ExternInfo>, Vec<Import>),
    mut out: Emitted,
) -> Result<Compiled, Error> {
    let debug = options.debug;
    let dyns = emit_dyns(g, &mut out)?;
    // A browser build calls the engine through its exports, never JavaScript.
    let direct = options.direct_imports && direct::applies(&import_list);
    let host_ctx = AskedGlobals::of(options).host_ctx;
    let (imports, shift) = if direct {
        direct_imports(g, &import_list, &mut out.bodies, options)
    } else {
        (imports, 0)
    };
    let (funcs, code) = code_sections(&out.bodies);
    let (table, elements) = table_sections(g, shift);
    let mut exports = export_section(g, &out, &dyns, debug, shift);
    if direct && !g.unit {
        exports.export(words::HOST_CTX, ExportKind::Global, host_ctx);
    }
    let mut data = g.data.borrow().0.clone();
    let mut types = TypeSection::new();
    for (p, r) in &g.types.borrow().0 {
        types.ty().function(p.clone(), r.clone());
    }
    let (memory, mut globals) = memory_and_globals(
        data.len() as u32,
        g.probes.borrow().len() as u32,
        debug,
        options,
    );
    if direct {
        let mutable = GlobalType {
            val_type: ValType::I32,
            mutable: true,
            shared: false,
        };
        globals.global(mutable, &ConstExpr::i32_const(0));
    }
    let (breaks_at, rows_at) = if g.unit {
        let rows = usize::from(options.profile) * out.func_names.len();
        unit_tables(&mut data, g.probes.borrow().len(), rows)
    } else {
        (0, 0)
    };
    let data_len = data.len() as u32;
    let mut ds = DataSection::new();
    let at = if g.unit {
        ConstExpr::global_get(G_MEMORY_BASE)
    } else {
        ConstExpr::i32_const(DATA_BASE as i32)
    };
    ds.active(0, &at, data);
    let mut m = Module::new();
    m.section(&types).section(&imports).section(&funcs);
    if let Some(t) = &table {
        m.section(t);
    }
    // A unit's memory and globals are the script's, imported.
    if !g.unit {
        m.section(&memory).section(&globals);
    }
    m.section(&exports);
    if let Some(e) = &elements {
        m.section(e);
    }
    m.section(&code).section(&ds);
    let (by_key, by_owner) = lookups(&out.infos);
    let meta = Meta {
        structs: struct_fields(prog),
        classes: prog.classes.clone(),
        fns: out.infos,
        by_key,
        by_owner,
        externs,
        probes: g.probes.take(),
        func_names: out.func_names,
        debug,
        metered: options.meter,
        profiled: options.profile,
        direct,
        uses: vec![],
        imports: import_list,
        host_calls: g.host_calls.clone(),
        defaults,
        unit: g.unit.then(|| crate::Unit {
            data_len,
            fns: g.take_ref_names(),
            links: link_list(g, prog),
            breaks_at,
            rows_at,
        }),
        class_files: sorted(&g.class_files),
        public_fields: public_fields(prog),
        variants: variants(prog),
    };
    Ok(Compiled {
        wasm: m.finish(),
        meta: std::sync::Arc::new(meta),
        key: options.path.clone(),
        linked: vec![],
    })
}

// A direct module's imports, its functions moved past its entry points: a
// unit's shared memory, table and globals after them, then its own id.
fn direct_imports(
    g: &Gen,
    import_list: &[Import],
    bodies: &mut Vec<(u32, FuncBody)>,
    options: &Options,
) -> (ImportSection, u32) {
    let host_ctx = AskedGlobals::of(options).host_ctx;
    let (mut sec, shift) = direct::rewrite(g, import_list, bodies, host_ctx);
    if g.unit {
        unit_imports(&mut sec, options);
        host_ctx_import(&mut sec);
    }
    (sec, shift)
}

// Each struct's fields, by name and type.
fn variants(prog: &Program) -> Vec<(String, Vec<String>)> {
    prog.enums
        .iter()
        .map(|e| {
            (
                e.name.clone(), // copy: the module's metadata outlives the program.
                e.variants.iter().map(|v| v.name.clone()).collect(), // copy: the same.
            )
        })
        .collect()
}

fn public_fields(prog: &Program) -> Vec<crate::PublicFields> {
    prog.structs
        .iter()
        .map(|(name, fields)| {
            let shown = fields.iter().filter(|f| f.public);
            (
                name.clone(), // copy: the module's metadata outlives the program.
                shown.map(|f| (f.name.clone(), f.doc.clone())).collect(), // copy: the same.
            )
        })
        .filter(|(_, fields): &(String, Vec<(String, String)>)| !fields.is_empty())
        .map(std::sync::Arc::new)
        .collect()
}

fn struct_fields(prog: &Program) -> Vec<crate::StructFields> {
    prog.structs
        .iter()
        .map(|(name, fields)| {
            // copy: the module's metadata outlives the program, its fields and name too.
            let fields = fields.iter().map(|f| (f.name.clone(), f.ty.clone()));
            std::sync::Arc::new((name.clone(), fields.collect())) // copy: the same.
        })
        .collect()
}

pub(crate) type ByOwner = rustc_hash::FxHashMap<String, rustc_hash::FxHashMap<String, usize>>;

// Where each function sits by key, and each method by its type and name.
pub(crate) fn lookups(infos: &[FnInfo]) -> (rustc_hash::FxHashMap<String, usize>, ByOwner) {
    let by_key = infos
        .iter()
        .enumerate()
        .map(|(i, f)| (f.key.clone(), i)) // copy: the lookup keeps its own keys.
        .collect();
    let mut by_owner = ByOwner::default();
    for (i, f) in infos.iter().enumerate() {
        if let Some(owner) = &f.owner {
            let name = f.key.rsplit('.').next().unwrap_or(&f.key);
            by_owner
                .entry(owner.clone())
                .or_default()
                .insert(name.to_string(), i);
        }
    }
    (by_key, by_owner)
}

fn sync_fn(
    g: &Gen,
    sig: &Sig,
    f: &FnDecl,
    (fid, pid): (Option<u32>, u32),
) -> R<(FuncBody, Vec<(usize, String)>)> {
    let (p, _) = g.wasm_sig(sig);
    let mut fg = FnGen::new(g, p.len(), Mode::Normal { ret: f.ret.clone() });
    fg.prelude = crate::prelude::owns(&f.key()) || crate::maps::owns(&f.key());
    fg.module = crate::reach::module_of(&f.key()).to_string();
    let lent = g.lends_to(&f.key());
    let mut slot = 0u32;
    if let Some(o) = &sig.owner {
        let n = g.slots(&Ty::Struct(o.clone())).len() as u32;
        fg.self_lv = Some(LVal {
            ty: Ty::Struct(o.clone()),
            slots: (0..n).collect(),
        });
        slot = n;
    }
    for prm in &f.params {
        let n = g.slots(&prm.ty).len() as u32;
        let lv = LVal {
            ty: prm.ty.clone(),
            slots: (slot..slot + n).collect(),
        };
        // A `&mut` value goes back to its caller, so this call never frees it.
        if prm.by_ref {
            fg.refs.push(lv.clone());
        } else if lent && prm.ty.is_heap() {
            fg.lent_slots.extend(&lv.slots);
        } else {
            fg.own(&lv);
        }
        fg.declare(&prm.name, lv);
        slot += n;
    }
    if let Some(id) = fid {
        let frame = fg.local(ValType::I32);
        fg.dbg = Some((frame, id));
    }
    fg.charge();
    fg.prof_enter(pid);
    // A list literal at the end is read as the result type, as a `let` reads it.
    let lit_tail = matches!(
        f.body.tail.as_deref().map(|e| &e.kind),
        Some(ExprKind::ArrayLit(_))
    );
    let t = if lit_tail || matches!(f.ret, Ty::Optional(_) | Ty::Any | Ty::Node) {
        fg.block_as(&f.body, &f.ret)?
    } else {
        fg.block_body(&f.body)?
    };
    let returns_last = matches!(
        f.body.stmts.last().map(|s| &s.kind),
        Some(StmtKind::Return(_))
    ) && f.body.tail.is_none();
    if f.ret == Ty::Void {
        fg.discard(&t);
        fg.leave(&Ty::Void, false);
    } else if t == Ty::Void && returns_last {
        fg.e(I::Unreachable);
    } else {
        let at = f.body.tail.as_ref().map_or(f.pos, |e| e.pos);
        if t == Ty::Void {
            return err(
                at,
                format!(
                    "`{}` must return {}; end it with a value or `return`",
                    f.key(),
                    show(&f.ret)
                ),
            );
        }
        fg.coerce(&t, &f.ret, at)?;
        fg.leave(&f.ret, false);
    }
    let size = 8 * (fg.nparams + fg.locals.len() as u32);
    let mut code = fg.dbg_enter(size);
    let shift = code.len();
    code.append(&mut fg.code);
    let patches = fg
        .patches
        .into_iter()
        .map(|(p, k)| (p + shift, k))
        .collect();
    Ok((
        FuncBody {
            locals: fg.locals,
            code,
        },
        patches,
    ))
}
