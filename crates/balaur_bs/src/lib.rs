//! Balaur Script (`.bs`): a small statically typed scripting language for
//! Balaur, compiled straight to WebAssembly so the same module runs on wasmtime, wasmi and a browser.
//!
//! Values: `int`, `float`, `bool`, `Node` and structs are plain values;
//! `str`, `[T]` and a `class`'s objects are reference counted. `ARCHITECTURE.md` "Scripting" is the
//! design, and `docs/PLAN-balaur-script.md` what is left.

// Wasm addresses, lengths and counts are i32 by definition; a module past 2 GiB fails to load first.
#![allow(clippy::cast_possible_wrap)]

pub mod analysis;
mod anys;
mod ast;
#[cfg(feature = "c")]
pub mod c;
mod codegen;
mod decode;
mod enums;
pub mod fmt;
mod maps;
mod modules;
mod names;
mod parse;
mod prelude;
mod reach;
pub mod runtime;
pub mod similar;
mod stored;
mod trap_lint;
mod unused;
mod vocabulary;
pub mod words;

pub use ast::{Pos, Ty};
pub use modules::{EditorFiles, Find, Modules, Parsed};
pub use names::{Event, NamedCall, Names, Pass, events, names};
pub use prelude::KINDS;
use rustc_hash::FxHashMap;
pub use trap_lint::{
    EXPECT_LINT, PLAIN_NODE_PATH, SCRIPT_LINT_RULES, STALE_EXPECTATION, ScriptLint,
    node_path_steps, plain_node_path_message, plain_step,
};
pub use unused::{Exports, exports, unused_exports};

/// What a module is known by outside the runtime: a compiled-module cache's
/// file name, and the native build of it an export made. Two FNV-1a passes.
#[must_use]
pub fn module_hash(wasm: &[u8]) -> String {
    format!("{:032x}", twox_hash::XxHash3_128::oneshot(wasm))
}

/// The field of an enum's holder that carries its variant's index.
pub const ENUM_TAG: &str = enums::TAG;

/// The field of an enum's holder that carries `variant`'s `field`.
#[must_use]
pub fn enum_slot(variant: &str, field: &str) -> String {
    enums::slot(variant, field)
}

/// The variant and the field an enum holder's field `slot` carries:
/// [`enum_slot`] read back. `None` for a field that is no variant's.
#[must_use]
pub fn enum_slot_parts(slot: &str) -> Option<(&str, &str)> {
    enums::parts(slot)
}

/// A typed map class's key and value types, read off `fields`, the table it
/// is; `None` for any other type.
#[must_use]
pub fn map_types(ty: &str, fields: &[(String, Ty)]) -> Option<(Ty, Ty)> {
    if !maps::is_map(ty) {
        return None;
    }
    let element = |name: &str| match fields.iter().find(|(n, _)| n == name)?.1.clone() {
        Ty::Array(inner) => Some(*inner),
        _ => None,
    };
    Some((element(maps::KEYS)?, element(maps::VALUES)?))
}

/// Typed map class `ty` holding `keys` and `values`, entry by entry, as the
/// runtime takes a value: its table of slots is made at its first lookup.
#[must_use]
pub fn map_value(
    ty: &str,
    keys: Vec<runtime::Value>,
    values: Vec<runtime::Value>,
) -> runtime::Value {
    runtime::Value::Struct(
        ty.into(),
        vec![
            (maps::KEYS.into(), runtime::Value::Array(keys)),
            (maps::VALUES.into(), runtime::Value::Array(values)),
        ],
    )
}

/// The class a script file declares, named after the file:
/// `scripts/rail_drag.bs` declares `RailDrag`. A node running the file is an
/// object of it; a file without it is a module others `use`.
#[must_use]
pub fn script_class(key: &str) -> String {
    let stem = key.rsplit('/').next().unwrap_or(key);
    let stem = stem.strip_suffix(".bs").unwrap_or(stem);
    stem.split(['_', '-'])
        .map(|part| {
            let mut chars = part.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().chain(chars).collect::<String>())
                .unwrap_or_default()
        })
        .collect()
}

pub(crate) fn fnv(bytes: &[u8], seed: u64) -> u64 {
    bytes.iter().fold(seed, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}
pub(crate) use codegen::show;

/// A compile error, at the place in the source that caused it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub pos: Pos,
    pub msg: String,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}: {}", self.pos.line, self.pos.col, self.msg)
    }
}

impl std::error::Error for Error {}

#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches of a build, not a state enum"
)]
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Instrument every statement for the debugger: slower, never shipped.
    pub debug: bool,
    /// What the engine offers beyond the script's own `extern fn`s.
    pub host: std::sync::Arc<HostApi>,
    /// Count loop passes and calls in the module itself, against the fuel a
    /// call is given: for an engine with no fuel of its own, a browser's.
    pub meter: bool,
    /// Count every statement run, and each function's calls and own
    /// statements, for a profiler: slower, so on only while one is wanted.
    pub profile: bool,
    /// The most memory the module may grow to, declared in it so an engine
    /// with no limiter of its own (a browser's) keeps to it.
    pub memory_max: Option<usize>,
    /// Import a few generic entry points the engine exports instead of one
    /// function per import, so a browser wires the script straight to the
    /// engine's WebAssembly and a call never passes through JavaScript.
    pub direct_imports: bool,
    /// Where `use name;` finds `name`'s file, from the file that uses it.
    pub modules: Option<Modules>,
    /// This file's own key, which `modules` resolves a `use` from.
    pub path: String,
    /// Compile this file alone, as a unit: the modules it uses are read for
    /// their declarations only, and a call into one goes through a link the
    /// runtime fills with that module's own unit, compiled once for every
    /// script that uses it ([`Compiled::linked`]). `debug`, `profile`, `meter`
    /// and `direct_imports` each hold of the unit, and it links with units
    /// built otherwise.
    pub unit: bool,
    /// The module files read so far, kept across compiles by the caller.
    pub parsed: Option<Parsed>,
    /// Which files are the editor's; none without it. Such a file may call a
    /// host function marked [`HostSignature::editor`], and a file that is not
    /// may not `use` one that is.
    pub editor: Option<EditorFiles>,
    /// The nodes under each scene node that binds this file's script, for the
    /// trap lint to prove `self.node.get_node(..)` against. `None` when they
    /// are unknown.
    pub scenes: Option<std::sync::Arc<[BoundScene]>>,
}

/// The nodes under one scene node that binds a script, by their paths from it.
#[derive(Clone, Debug, Default)]
pub struct BoundScene {
    /// The scene file, as the project spells it.
    pub scene: String,
    pub paths: std::collections::BTreeSet<String>,
    /// The names `%Name` finds from the binding node; `None` when unknown.
    pub uniques: Option<std::collections::BTreeSet<String>>,
}

/// The engine's side, as the compiler types it: functions a script calls as
/// `module::name(..)` or `node.name(..)`, and components it reads and writes
/// as `node.component.property`.
#[derive(Clone, Debug, Default)]
pub struct HostApi {
    /// Keyed `module::name`, or `node.name` for an operation on a node, which
    /// takes the node first.
    pub functions: Vec<HostSignature>,
    pub components: Vec<(String, Vec<(String, Ty)>)>,
    /// Keyed `module::NAME`, written into the module where a script names it.
    pub constants: Vec<(String, Literal)>,
    /// Records the engine hands back, keyed `module::Name`: a script reads
    /// and builds them as it does its own structs.
    pub structs: Vec<(String, Vec<(String, Ty)>)>,
}

/// The reference's effect for a [`library`] function: the checker reads its
/// body, so it declares none.
pub const SCRIPT_EFFECT: &str = vocabulary::words::effects::SCRIPT;

/// What a host function does besides answering, for the trap lint: a call
/// keeps the facts it cannot change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HostEffect {
    /// Reads or computes, and changes nothing.
    Reads,
    /// Acts outside the scene: a file, the log, a device, the network.
    External,
    /// Changes how nodes draw or sound, never which nodes exist.
    Draws,
    /// Adds, moves or writes nodes, but frees none and runs no script.
    Changes,
    /// May free nodes, but runs no script.
    Frees,
    /// May run script code: every fact is forgotten.
    #[default]
    Calls,
}

impl HostEffect {
    /// Every effect, in the order a stored unit numbers them.
    pub const ALL: [Self; 6] = [
        Self::Reads,
        Self::External,
        Self::Draws,
        Self::Changes,
        Self::Frees,
        Self::Calls,
    ];

    /// Its name in the generated reference.
    #[must_use]
    pub fn word(self) -> &'static str {
        use crate::vocabulary::words::effects;
        match self {
            Self::Reads => effects::READS,
            Self::External => effects::EXTERNAL,
            Self::Draws => effects::DRAWS,
            Self::Changes => effects::CHANGES,
            Self::Frees => effects::FREES,
            Self::Calls => effects::CALLS,
        }
    }
}

#[allow(
    clippy::struct_excessive_bools,
    reason = "each is a property of the binding of its own"
)]
#[derive(Clone, Debug, Default)]
pub struct HostSignature {
    pub key: String,
    pub params: Vec<Ty>,
    pub ret: Ty,
    /// Awaited, as an `extern async fn` is: the call hands back a token, and
    /// the host resolves it with [`runtime::Runtime::wake`].
    pub is_async: bool,
    /// The editor's: only a file [`Options::editor`] holds may call it, and a
    /// game's runtime does not have it.
    pub editor: bool,
    pub effect: HostEffect,
    /// The node it returns is live: never nil, and not freed.
    pub live_result: bool,
    /// A node operation that fails on a freed node as well as on nil.
    pub live_receiver: bool,
    /// Hands each `any` argument on to a script of the same module as it is,
    /// by its address: `node.call`.
    pub passes_any: bool,
}

/// A type as a script writes it: `[str]`, `ui::Rect?`.
impl std::fmt::Display for Ty {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&show(self))
    }
}

impl HostSignature {
    /// How many arguments a call must pass: trailing `T?` and `any`
    /// parameters may be left out, and are nil.
    pub fn least(&self) -> usize {
        least(&self.params)
    }

    /// `(str, int?) -> bool`, as a script reads it.
    pub fn text(&self) -> String {
        let params: Vec<String> = self.params.iter().map(show).collect();
        match &self.ret {
            Ty::Void => format!("({})", params.join(", ")),
            r => format!("({}) -> {}", params.join(", "), show(r)),
        }
    }
}

/// A function of a module the prelude writes in Balaur Script, which a
/// script calls by name as it does an engine function: `encoding::base64`.
#[derive(Clone, Debug)]
pub struct LibraryFunction {
    pub signature: HostSignature,
    /// What it does: the `///` lines above it.
    pub doc: String,
}

/// A module the prelude writes for a script to call by name.
#[derive(Clone, Debug)]
pub struct LibraryModule {
    pub name: String,
    /// What it is for: the `//!` lines it opens with.
    pub doc: String,
    pub functions: Vec<LibraryFunction>,
}

/// The prelude's modules a script calls by name, which a reference lists
/// beside the engine's.
#[must_use]
pub fn library() -> Vec<LibraryModule> {
    let lib = prelude::library();
    lib.modules
        .iter()
        .map(|(module, doc)| {
            let prefix = format!("{module}::");
            let functions = prelude::called()
                .into_iter()
                .filter(|func| func.name.starts_with(&prefix))
                .map(|func| LibraryFunction {
                    doc: lib
                        .docs
                        .iter()
                        .find(|(key, _)| *key == func.name)
                        // copy: the library is shared; the listing keeps its own.
                        .map(|(_, doc)| doc.clone())
                        .unwrap_or_default(),
                    signature: HostSignature {
                        params: func.params.into_iter().map(|param| param.ty).collect(),
                        ret: func.ret,
                        key: func.name,
                        is_async: false,
                        editor: false,
                        ..HostSignature::default()
                    },
                })
                .collect();
            LibraryModule {
                // copy: the library is shared; the listing keeps its own.
                name: module.clone(),
                // copy: the library is shared; the listing keeps its own.
                doc: doc.clone(),
                functions,
            }
        })
        .collect()
}

pub(crate) fn least(params: &[Ty]) -> usize {
    let optional = params
        .iter()
        .rev()
        .take_while(|t| matches!(t, Ty::Optional(_) | Ty::Any))
        .count();
    params.len() - optional
}

impl HostApi {
    pub fn function(&self, key: &str) -> Option<&HostSignature> {
        self.functions.iter().find(|f| f.key == key)
    }
    pub fn record(&self, key: &str) -> Option<&[(String, Ty)]> {
        self.structs
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, f)| f.as_slice())
    }
    pub fn constant(&self, key: &str) -> Option<&Literal> {
        self.constants
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }
    pub fn property(&self, component: &str, property: &str) -> Option<&Ty> {
        let (_, props) = self.components.iter().find(|(c, _)| c == component)?;
        props.iter().find(|(p, _)| p == property).map(|(_, t)| t)
    }
}

/// A wasm value type, for an engine linking the module's imports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    I32,
    I64,
    F64,
}

/// One function the module imports, in the module's own order.
#[derive(Clone, Debug)]
pub struct Import {
    pub name: String,
    pub params: Vec<Slot>,
    pub results: Vec<Slot>,
}

/// A field's default, as written.
#[derive(Clone, Debug, PartialEq)]
pub enum Literal {
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    Vec2([f64; 2]),
}

#[derive(Clone, Debug)]
pub struct Compiled {
    pub wasm: Vec<u8>,
    /// Shared with each instance that links the build, not copied into it.
    pub meta: std::sync::Arc<Meta>,
    /// A unit's file key, which links from the units it uses name it by.
    pub key: String,
    /// A unit's: the units of every module it uses, by file key, which the
    /// runtime instantiates beside it on their first call.
    pub linked: Vec<(String, std::sync::Arc<Compiled>)>,
    /// [`Compiled::hash`], once it is asked for.
    pub(crate) hash: std::sync::OnceLock<String>,
}

impl Compiled {
    /// [`module_hash`] of the build, read over its bytes once: a file joining
    /// an instance asks for that of every unit it uses.
    #[must_use]
    pub fn hash(&self) -> &str {
        self.hash.get_or_init(|| module_hash(&self.wasm))
    }
}

/// One struct and its fields: held once however many units of a pack name
/// it, each unit's list pointing at the project unit's
/// ([`Compiled::from_bytes_over`]).
pub type StructFields = std::sync::Arc<(String, Vec<(String, Ty)>)>;

/// One struct's `pub` fields, each with its doc, held as [`StructFields`] is.
pub type PublicFields = std::sync::Arc<(String, Vec<(String, String)>)>;

/// A struct's declared defaults: field, whether it is `pub`, the literal.
pub type FieldDefaults = Vec<(String, bool, Literal)>;

#[allow(
    clippy::struct_excessive_bools,
    reason = "what the build was asked for, one switch each"
)]
#[derive(Clone, Debug, Default)]
pub struct Meta {
    pub structs: Vec<StructFields>,
    /// The structs declared `class`, each held as a pointer to its object.
    pub classes: Vec<String>,
    pub fns: Vec<FnInfo>,
    /// Where each of `fns` sits, by key: the host finds `Type.update` on
    /// every call, and a module of the editor's size has thousands.
    pub by_key: FxHashMap<String, usize>,
    /// The same for methods, by type and then name, so finding one builds
    /// no key.
    pub by_owner: FxHashMap<String, FxHashMap<String, usize>>,
    /// Where each of `structs` sits by name, and whether it is a class: the
    /// runtime asks both of every struct value it encodes or reads.
    pub by_struct: FxHashMap<String, (Option<usize>, bool)>,
    pub externs: Vec<ExternInfo>,
    pub probes: Vec<Probe>,
    pub func_names: Vec<String>,
    pub debug: bool,
    /// The module counts its own fuel in [`words::FUEL`].
    pub metered: bool,
    /// The module counts its statements in [`words::STEPS`], and each of
    /// `func_names` its calls and own statements in [`words::PROF`]'s table.
    pub profiled: bool,
    /// Its imports are [`words::DIRECT_CALL`] entry points; `imports` still
    /// lists what each import index means.
    pub direct: bool,
    /// The files `use` linked in, by key: a change to one rebuilds this.
    pub uses: Vec<String>,
    /// Every import in the module's order, so any engine can link them.
    pub imports: Vec<Import>,
    /// The engine functions the module calls: key, parameters, result.
    pub host_calls: Vec<HostSignature>,
    /// Per struct, each field that has a default: name, whether it is `pub`, value.
    pub defaults: Vec<(String, FieldDefaults)>,
    /// A unit's: what the runtime lays out and fills to link it.
    pub unit: Option<Unit>,
    /// Each class the module names and the file that declares it: what a host
    /// checks an object against before a field of the class holds it.
    pub class_files: Vec<(String, String)>,
    /// Each struct's `pub` fields in declaration order, with the `///` text
    /// above each: what a scene may set and an inspector lists.
    pub public_fields: Vec<PublicFields>,
    /// Each enum's variant names, in tag order.
    pub variants: Vec<(String, Vec<String>)>,
}

/// What a unit needs from the runtime that runs it.
#[derive(Clone, Debug, Default)]
pub struct Unit {
    /// The bytes of static data it places at its memory base.
    pub data_len: u32,
    /// The function each of its `fn` table slots holds, from its table base,
    /// by key: the unit's file, then the function as that file names it.
    pub fns: Vec<String>,
    /// Each function of another unit it calls, in link slot order.
    pub links: Vec<Link>,
    /// A debug build's breakpoint table, a byte per probe, in its static data.
    pub breaks_at: u32,
    /// A profiled build's table, 16 bytes per function, in its static data.
    pub rows_at: u32,
}

/// One function a unit calls in another: the file whose unit has it, the
/// export there, and its wasm signature.
#[derive(Clone, Debug)]
pub struct Link {
    pub file: String,
    pub export: String,
    pub params: Vec<Slot>,
    pub results: Vec<Slot>,
}

impl Unit {
    /// The `fn` table slots its own functions fill.
    #[must_use]
    pub fn refs(&self) -> u32 {
        self.fns.len() as u32
    }

    /// Each of its `fn` slots' function as an id made from its key, what a
    /// `fn` value is outside the instance's table: a slot is where its unit
    /// was made, so another instance, or a reload, has the function at
    /// another. Past every slot, and exact as a float.
    #[must_use]
    pub fn fn_ids(&self) -> Vec<i64> {
        const PAST_SLOTS: u64 = 1 << 52;
        self.fns
            .iter()
            .map(|key| (PAST_SLOTS + fnv(key.as_bytes(), 0) % PAST_SLOTS).cast_signed())
            .collect()
    }
}

impl Meta {
    pub fn is_class(&self, ty: &str) -> bool {
        self.by_struct.get(ty).is_some_and(|&(_, class)| class)
    }
    pub fn fields(&self, ty: &str) -> Option<&[(String, Ty)]> {
        let at = self.by_struct.get(ty)?.0?;
        Some(self.structs[at].1.as_slice())
    }
    /// With its lookups built from `structs`, `classes` and `fns`.
    #[must_use]
    pub(crate) fn indexed(mut self) -> Self {
        // copy: each lookup keeps its own keys.
        for (i, s) in self.structs.iter().enumerate() {
            self.by_struct
                .entry(s.0.clone())
                .or_insert((Some(i), false));
        }
        for class in &self.classes {
            self.by_struct
                .entry(class.clone())
                .or_insert((None, false))
                .1 = true;
        }
        for (i, f) in self.fns.iter().enumerate() {
            self.by_key.insert(f.key.clone(), i);
            if let Some(owner) = &f.owner {
                let name = f.key.rsplit('.').next().unwrap_or(&f.key);
                let methods = self.by_owner.entry(owner.clone()).or_default();
                methods.insert(name.to_string(), i);
            }
        }
        self
    }
    pub fn function(&self, key: &str) -> Option<&FnInfo> {
        self.by_key.get(key).map(|&i| &self.fns[i])
    }
    /// `ty`'s method `name`, without building its key.
    pub fn method(&self, ty: &str, name: &str) -> Option<&FnInfo> {
        let i = self.by_owner.get(ty)?.get(name)?;
        Some(&self.fns[*i])
    }
    /// `ty`'s `pub` fields in declaration order, each with its doc.
    pub fn public_fields(&self, ty: &str) -> &[(String, String)] {
        self.public_fields
            .iter()
            .find(|s| s.0 == ty)
            .map_or(&[], |s| s.1.as_slice())
    }
    /// Enum `ty`'s variant names, in tag order; `None` for any other type.
    pub fn variants(&self, ty: &str) -> Option<&[String]> {
        self.variants
            .iter()
            .find(|(n, _)| n == ty)
            .map(|(_, v)| v.as_slice())
    }
    /// A typed map class's key and value types, read off the table it is.
    pub fn map_types(&self, ty: &str) -> Option<(Ty, Ty)> {
        map_types(ty, self.fields(ty)?)
    }
    /// The file that declares class `ty`.
    pub fn class_file(&self, ty: &str) -> Option<&str> {
        self.class_files
            .iter()
            .find(|(class, _)| class == ty)
            .map(|(_, file)| file.as_str())
    }
    pub fn defaults(&self, ty: &str) -> &[(String, bool, Literal)] {
        self.defaults
            .iter()
            .find(|(n, _)| n == ty)
            .map_or(&[], |(_, d)| d.as_slice())
    }
}

#[derive(Clone, Debug)]
pub struct FnInfo {
    /// `name`, or `Struct.name` for a method.
    pub key: String,
    pub owner: Option<String>,
    pub params: Vec<Ty>,
    pub ret: Ty,
    pub is_async: bool,
    pub public: bool,
    /// Bytes the host allocates for one run of an async fn.
    pub frame_size: u32,
}

#[derive(Clone, Debug)]
pub struct ExternInfo {
    pub name: String,
    pub params: Vec<Ty>,
    pub ret: Ty,
    pub is_async: bool,
}

/// A place the debugger can stop: a statement, and the variables in scope there.
#[derive(Clone, Debug)]
pub struct Probe {
    pub func: u32,
    pub line: u32,
    pub col: u32,
    pub vars: Vec<VarInfo>,
}

#[derive(Clone, Debug)]
pub struct VarInfo {
    pub name: String,
    pub ty: Ty,
    /// Where the variable's first slot sits in its function's debug frame.
    pub offset: u32,
}

// The engine's records as structs, but for one the file declares itself.
fn host_structs(host: &HostApi, prog: &ast::Program) -> Vec<(String, Vec<ast::Field>)> {
    host.structs
        .iter()
        .filter(|(n, _)| !prog.structs.iter().any(|(m, _)| m == n))
        .map(|(n, fields)| {
            let fields = fields
                .iter()
                .map(|(name, ty)| ast::Field {
                    // copy: the program owns its fields; the host keeps its own.
                    name: name.clone(),
                    // copy: the program owns its fields; the host keeps its own.
                    ty: ty.clone(),
                    public: true,
                    internal: false,
                    required: false,
                    default: None,
                    pos: Pos::default(),
                    doc: String::new(),
                })
                .collect();
            // copy: the program owns its fields; the host keeps its own.
            (n.clone(), fields)
        })
        .collect()
}

pub fn compile(src: &str, options: &Options) -> Result<Compiled, Error> {
    let (prog, uses) = front(src, options)?;
    let mut compiled = codegen::generate(&prog, options)?;
    std::sync::Arc::make_mut(&mut compiled.meta).uses = uses;
    Ok(compiled)
}

/// The files `src`'s `use`s link in, near or far, by key, as
/// [`Meta::uses`] lists them, without building it: what has to ship beside
/// it.
///
/// # Errors
/// A file that does not parse, or a `use` that finds no file.
pub fn uses(src: &str, options: &Options) -> Result<Vec<String>, Error> {
    let mut prog = parse::parse(src)?;
    if prog.uses.is_empty() {
        return Ok(vec![]);
    }
    modules::link(
        &mut prog,
        &options.path,
        options.modules.as_ref(),
        true,
        None,
    )
}

/// Every error in `src`: the first that stops it being read at all, else one
/// for each function that does not compile. Empty when it compiles.
pub fn errors(src: &str, options: &Options) -> Vec<Error> {
    match front(src, options) {
        Ok((prog, _)) => codegen::errors(&prog, options),
        Err(e) => vec![e],
    }
}

/// Every error in `src`, as [`errors`] finds them, or its unit as [`compile`]
/// builds it with what [`lints`] would say: one pass over the file for the three.
///
/// # Errors
/// What [`errors`] answers, when that is not empty.
pub fn check(src: &str, options: &Options) -> Result<(Compiled, Vec<Error>), Vec<Error>> {
    let (prog, uses) = front(src, options).map_err(|e| vec![e])?;
    let (mut compiled, mut found) = codegen::checked(&prog, options)?;
    std::sync::Arc::make_mut(&mut compiled.meta).uses = uses;
    found.extend(unused::unused(src));
    found.sort_by_key(|e| (e.pos.line, e.pos.col));
    Ok((compiled, found))
}

/// What `src` should say otherwise, though it compiles: a trailing `nil` a
/// call may leave out, and a private item or a `use` nothing in it names
/// (`unused`). Empty when it does not compile.
pub fn lints(src: &str, options: &Options) -> Vec<Error> {
    let Ok((prog, _)) = front(src, options) else {
        return vec![];
    };
    let mut found = codegen::lints(&prog, options);
    found.extend(unused::unused(src));
    found.sort_by_key(|e| (e.pos.line, e.pos.col));
    found
}

/// Possible call failures and discarded results in a file that compiles.
pub fn script_lints(src: &str, options: &Options, rules: &[String]) -> Vec<ScriptLint> {
    if rules.is_empty() {
        return vec![];
    }
    let Ok((prog, _)) = front(src, options) else {
        return vec![];
    };
    codegen::script_lints(&prog, options, src, rules)
}

/// A name a script declares may not start with `__`: the runtime's exports
/// and the prelude's helpers do, and a function by one of their names wrote a
/// module with that export twice.
fn no_reserved_names(prog: &ast::Program, host: &HostApi) -> Result<(), Error> {
    use vocabulary::words::builtins;
    let constructor = |name: &str| {
        let own = name.rsplit("::").next().unwrap_or(name);
        let own = own.trim_start_matches('#');
        builtins::constructor(own).is_some()
            || matches!(own, builtins::ASSERT | builtins::ASSERT_EQ)
    };
    for function in prog.fns.iter().filter(|f| f.owner.is_none()) {
        let name = &function.name;
        if constructor(name)
            || matches!(name.as_str(), decode::DECODE | decode::JSON_DECODE)
            || codegen::is_math_builtin(name)
            || host.function(name).is_some()
        {
            return Err(Error {
                pos: function.pos,
                msg: format!("`{name}` names a built-in function"),
            });
        }
    }
    for function in &prog.externs {
        if constructor(&function.name) {
            return Err(Error {
                pos: function.pos,
                msg: format!("`{}` names a built-in function", function.name),
            });
        }
    }
    for (name, pos) in &prog.decls {
        let own = name
            .rsplit("::")
            .next()
            .unwrap_or(name)
            .trim_start_matches('#');
        if (parse::primitive_type(own).is_some()
            || matches!(own, decode::DECODE_ERROR | decode::CHECKED_DATA)
            || analysis::value_types()
                .iter()
                .any(|(built_in, _)| *built_in == own))
            && prog.structs.iter().any(|(ty, _)| ty == name)
        {
            return Err(Error {
                pos: *pos,
                msg: format!("`{own}` names a built-in type"),
            });
        }
    }
    let fns = prog.fns.iter().map(|f| (f.name.as_str(), f.pos));
    let externs = prog.externs.iter().map(|e| (e.name.as_str(), e.pos));
    let decls = prog.decls.iter().map(|(name, pos)| (name.as_str(), *pos));
    for (name, pos) in fns.chain(externs).chain(decls) {
        let own = name.rsplit("::").next().unwrap_or(name);
        if own.starts_with("__") {
            return Err(Error {
                pos,
                msg: format!("`{own}`: a name starting with `__` is the runtime's"),
            });
        }
    }
    Ok(())
}

// The engine calls only a `pub` method, so a private hook would never run.
fn no_private_hooks(prog: &ast::Program) -> Result<(), Error> {
    use vocabulary::words::hooks;
    let hook = |name: &str| {
        [hooks::INIT, hooks::UPDATE, hooks::FIXED_UPDATE].contains(&name)
            || name.starts_with(hooks::ON)
    };
    let private = prog.fns.iter().find(|f| {
        !f.public && hook(&f.name) && f.owner.as_ref().is_some_and(|o| prog.classes.contains(o))
    });
    match private {
        Some(f) => Err(Error {
            pos: f.pos,
            msg: format!(
                "the engine calls `{}` only on a `pub` method: mark it `pub`",
                f.name
            ),
        }),
        None => Ok(()),
    }
}

// The file parsed, its modules linked in, the prelude and the engine's
// records beside its own structs; the files linked.
fn front(src: &str, options: &Options) -> Result<(ast::Program, Vec<String>), Error> {
    let mut prog = parse::parse(src)?;
    no_private_hooks(&prog)?;
    modules::no_editors_use(
        &prog,
        &options.path,
        options.modules.as_ref(),
        options.editor.as_ref(),
    )?;
    let uses = if prog.uses.is_empty() {
        vec![]
    } else {
        modules::link(
            &mut prog,
            &options.path,
            options.modules.as_ref(),
            !options.unit,
            options.parsed.as_ref(),
        )?
    };
    no_reserved_names(&prog, &options.host)?;
    reach::seal(&mut prog)?;
    let mut structs = host_structs(&options.host, &prog);
    structs.append(&mut prog.structs);
    prog.structs = structs;
    prelude::add(&mut prog)?;
    decode::lower(&mut prog)?;
    enums::lower(&mut prog)?;
    maps::lower(&mut prog)?;
    Ok((prog, uses))
}
