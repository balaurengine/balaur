// A script built as units: each file compiled alone, the modules it uses
// linked in when it runs, and every answer the same as the whole file's.

use balaur_bs::runtime::{Command, EngineKind, HostFns, Limits, Object, Runtime, Step, Value};
use balaur_bs::{Compiled, Modules, Options, Parsed, compile};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

fn modules(files: &[(&str, &str)]) -> Modules {
    let files: HashMap<String, String> = files
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect();
    // Keys are `/`-separated on every OS, as a host's are: `Path::join` would
    // write a `\` on Windows.
    Modules(Rc::new(move |from: &str, name: &str| {
        let file = format!("{}.bs", name.replace("::", "/"));
        let mut dir = Some(from.rsplit_once('/').map_or("", |(d, _)| d));
        while let Some(d) = dir {
            let key = if d.is_empty() {
                file.clone()
            } else {
                format!("{d}/{file}")
            };
            if let Some(src) = files.get(&key) {
                return Some((key, src.clone()));
            }
            dir = (!d.is_empty()).then(|| d.rsplit_once('/').map_or("", |(up, _)| up));
        }
        None
    }))
}

/// `path` and every module it uses built as units and linked, as a host
/// builds a script.
fn linked(path: &str, files: &[(&str, &str)]) -> Compiled {
    let parsed = Parsed::default();
    let source = |key: &str| {
        files
            .iter()
            .find(|(k, _)| *k == key)
            .map_or_else(|| panic!("no {key}"), |(_, s)| *s)
    };
    let unit = |key: &str| {
        let options = Options {
            modules: Some(modules(files)),
            path: key.into(),
            unit: true,
            parsed: Some(parsed.clone()),
            ..Options::default()
        };
        compile(source(key), &options).unwrap_or_else(|e| panic!("{key}: {e}"))
    };
    let mut root = unit(path);
    let mut queue = root.meta.uses.clone();
    let mut linked: Vec<(String, Arc<Compiled>)> = vec![];
    while let Some(k) = queue.pop() {
        if k == path || linked.iter().any(|(l, _)| *l == k) {
            continue;
        }
        let u = unit(&k);
        queue.extend(u.meta.uses.iter().cloned());
        linked.push((k, Arc::new(u)));
    }
    root.linked = linked;
    root
}

fn whole(path: &str, files: &[(&str, &str)]) -> Compiled {
    let src = files.iter().find(|(k, _)| *k == path).unwrap().1;
    let options = Options {
        modules: Some(modules(files)),
        path: path.into(),
        ..Options::default()
    };
    compile(src, &options).unwrap_or_else(|e| panic!("{e}"))
}

/// Each test once on each engine, so the engines run side by side. Each names
/// its engine: `Auto` would take a native build the process loaded before.
macro_rules! on_every_engine {
    ($($test:ident),* $(,)?) => {$(
        mod $test {
            use balaur_bs::runtime::EngineKind;

            #[test]
            fn on_wasmi() {
                super::$test(EngineKind::Wasmi);
            }

            #[cfg(jit)]
            #[test]
            fn on_wasmtime() {
                super::$test(EngineKind::Wasmtime);
            }

            #[cfg(all(feature = "c", feature = "native"))]
            #[test]
            fn on_native() {
                super::$test(EngineKind::Native);
            }
        }
    )*};
}

on_every_engine!(
    units_answer_as_the_whole_file_does,
    units_may_use_each_other_and_the_file_that_uses_them,
    an_async_function_of_another_unit_is_awaited,
    an_internal_async_function_of_another_file_in_the_package_is_awaited,
    a_unit_leaves_out_what_another_unit_declares_optional,
    a_unit_is_made_only_when_it_is_first_called,
    a_unit_reads_a_deeper_module_only_for_the_types_it_meets,
    units_of_two_files_each_call_a_different_module_by_one_name,
    a_script_calls_another_script_of_its_instance_as_its_class,
    a_function_a_field_holds_still_answers_after_a_reload,
    a_held_function_the_new_code_dropped_holds_none_after_a_reload,
    a_function_in_an_any_still_answers_after_a_reload,
    a_function_in_an_any_the_new_code_dropped_is_none_after_a_reload,
    a_function_in_an_any_is_its_own_files_where_two_files_name_one_alike,
);

/// On the native engine, `units` built into a library and loaded first, as
/// an export builds a project's; on any other, nothing.
fn native<'a>(engine: EngineKind, units: impl IntoIterator<Item = &'a Compiled>) {
    #[cfg(all(feature = "c", feature = "native"))]
    if engine == EngineKind::Native {
        let units: Vec<&Compiled> = units.into_iter().collect();
        super::native::build(&units);
        return;
    }
    let _ = (engine, units.into_iter());
}

/// A linked script and every unit it uses.
fn with_uses(c: &Compiled) -> Vec<&Compiled> {
    std::iter::once(c)
        .chain(c.linked.iter().map(|(_, u)| u.as_ref()))
        .collect()
}

fn runtime(c: &Compiled, engine: EngineKind) -> Runtime {
    native(engine, with_uses(c));
    let limits = Limits {
        engine,
        ..Limits::default()
    };
    Runtime::new(c, HostFns::default(), limits).unwrap_or_else(|e| panic!("{e}"))
}

const UTIL: &str = r##"
use defs;
pub class Rect { pub w: float, pub h: float }
impl Rect {
    pub fn area() -> float { self.w * self.h }
}
pub class Bag { pub items: [str], pub total: int }
impl Bag {
    pub fn add(item: str) { self.items.push(item); self.total += item.len(); }
}
pub fn bag() -> Bag { Bag { items: [], total: 0 } }
const SCALE: float = 2.0;
fn twice(x: float) -> float { x * 2.0 }
pub fn grow(r: Rect) -> Rect { Rect { w: r.w * SCALE, h: twice(r.h) } }
pub fn label(n: int) -> str { "#{n} {defs::NAME}" }
pub fn pick(f: fn(int) -> int, x: int) -> int { f(x) }
pub fn first(xs: [str]) -> str? { if xs.len() > 0 { xs[0] } else { nil } }
pub fn bump(n: &mut int) { n += 1; }
pub fn table() -> any { { "a": 1, "b": [1, 2, 3] } }
pub fn halve() -> fn(int) -> int { half }
fn half(n: int) -> int { n / 2 }
"##;

const DEFS: &str = r#"pub const NAME: str = "defs";
pub fn shout(s: str) -> str { s.to_upper() }"#;

const MAIN: &str = r#"
use util;
use defs;
pub struct Main { n: int }
fn triple(x: int) -> int { x * 3 }
pub fn area() -> float {
    let r = util::grow(util::Rect { w: 1.0, h: 2.0 });
    r.area()
}
pub fn label() -> str { "{util::label(5)} {defs::NAME} {defs::shout("x")}" }
pub fn picked() -> int { util::pick(triple, 4) }
pub fn first() -> str { util::first(["a"]).or("none") }
pub fn bag() -> int {
    let b = util::bag();
    b.add("one");
    b.add("three");
    b.total + b.items.len()
}
pub fn bumped() -> int { let n = 1; util::bump(n); util::bump(n); n }
pub fn table() -> int { let t = util::table(); t["a"].as_int() + t["b"].len() }
pub fn halved() -> int { let f = util::halve(); f(10) }
"#;

const FILES: [(&str, &str); 3] = [
    ("scripts/main.bs", MAIN),
    ("scripts/util.bs", UTIL),
    ("scripts/defs.bs", DEFS),
];

fn units_answer_as_the_whole_file_does(engine: EngineKind) {
    let units = linked("scripts/main.bs", &FILES);
    assert!(units.meta.unit.is_some());
    assert_eq!(units.linked.len(), 2);
    let all = whole("scripts/main.bs", &FILES);
    let mut a = runtime(&units, engine);
    let mut b = runtime(&all, engine);
    for f in [
        "area", "label", "picked", "first", "bag", "bumped", "table", "halved",
    ] {
        let got = a.call(f, &[]).unwrap_or_else(|e| panic!("{f}: {e}"));
        assert_eq!(Ok(got), b.call(f, &[]), "{f} on {engine:?}");
    }
    assert_eq!(a.live(), 0, "every unit's allocations are let go of");
}

#[test]
fn a_unit_carries_only_its_own_functions() {
    let units = linked("scripts/main.bs", &FILES);
    let all = whole("scripts/main.bs", &FILES);
    assert!(
        units.wasm.len() < all.wasm.len(),
        "{} against {}",
        units.wasm.len(),
        all.wasm.len()
    );
    // The module's own unit is shared: built once, whoever uses it.
    let other = linked("scripts/main.bs", &FILES);
    let util = |c: &Compiled| {
        c.linked
            .iter()
            .find(|(k, _)| k == "scripts/util.bs")
            .map(|(_, u)| u.wasm.clone())
            .unwrap()
    };
    assert_eq!(util(&units), util(&other));
}

fn units_may_use_each_other_and_the_file_that_uses_them(engine: EngineKind) {
    let main = "use a;\nuse gamend::core;\npub struct S { n: int }\n\
                pub fn bump(n: int) -> int { n + 1 }\n\
                pub fn run() -> int { a::up(0) + core::given() }";
    let files = [
        ("scripts/main.bs", main),
        (
            "scripts/a.bs",
            "use b;\npub fn up(n: int) -> int { if n > 3 { n } else { b::up(n + 1) } }",
        ),
        (
            "scripts/b.bs",
            "use a;\nuse main;\npub fn up(n: int) -> int { a::up(main::bump(n)) }",
        ),
        ("scripts/gamend/core.bs", "pub fn given() -> int { 40 }"),
    ];
    let units = linked("scripts/main.bs", &files);
    let mut rt = runtime(&units, engine);
    assert_eq!(rt.call("run", &[]), Ok(Value::Int(44)), "{engine:?}");
}

const WAITS: &str = r"
extern async fn wait(seconds: float);
pub async fn slow(n: int) -> int {
    await wait(0.5);
    n * 2
}
pub class Counter { n: int }
impl Counter {
    pub async fn count(to: int) -> int {
        while self.n < to {
            await wait(0.25);
            self.n += 1;
        }
        self.n
    }
}
pub async fn counted(to: int) -> int {
    let n = 1;
    while n < to {
        let more = await slow(1);
        n += more / 2;
    }
    n
}
";

const WAITER: &str = r"
use waits;
pub async fn run() -> int {
    let a = await waits::slow(4);
    let b = await waits::counted(3);
    a + b
}
";

fn an_async_function_of_another_unit_is_awaited(engine: EngineKind) {
    let files = [("scripts/run.bs", WAITER), ("scripts/waits.bs", WAITS)];
    let units = linked("scripts/run.bs", &files);
    native(engine, with_uses(&units));
    let host = HostFns::default().on_async("wait", |args| {
        let Value::Float(s) = args[0] else { panic!() };
        (s, Value::Void)
    });
    let limits = Limits {
        engine,
        ..Limits::default()
    };
    let mut rt = Runtime::new(&units, host, limits).unwrap_or_else(|e| panic!("{e}"));
    let mut task = rt.start("run", &[]).unwrap();
    let mut out = None;
    for _ in 0..1000 {
        if let Some(v) = rt.poll(&mut task, None).unwrap() {
            out = Some(v);
            break;
        }
        rt.advance(0.125);
    }
    assert_eq!(out, Some(Value::Int(11)), "{engine:?}");
    assert_eq!(rt.live(), 0);
}

const INNER: &str = r"
extern async fn wait(seconds: float);
pub class Seen { pub calls: int }
internal async fn inner(seen: Seen, n: int) -> int {
    await wait(0.25);
    seen.calls += 1;
    n * 3
}
";

const OUTER: &str = r"
use other;
pub async fn run() -> int {
    let seen = other::Seen { calls: 0 };
    let tripled = await other::inner(seen, 5);
    tripled * 10 + seen.calls
}
";

fn an_internal_async_function_of_another_file_in_the_package_is_awaited(engine: EngineKind) {
    let files = [("scripts/outer.bs", OUTER), ("scripts/other.bs", INNER)];
    let units = linked("scripts/outer.bs", &files);
    native(engine, with_uses(&units));
    let host = HostFns::default().on_async("wait", |args| {
        let Value::Float(s) = args[0] else { panic!() };
        (s, Value::Void)
    });
    let limits = Limits {
        engine,
        ..Limits::default()
    };
    let mut rt = Runtime::new(&units, host, limits).unwrap_or_else(|e| panic!("{e}"));
    let mut task = rt.start("run", &[]).unwrap();
    let mut out = None;
    for _ in 0..100 {
        if let Some(v) = rt.poll(&mut task, None).unwrap_or_else(|e| panic!("{e}")) {
            out = Some(v);
            break;
        }
        rt.advance(0.125);
    }
    assert_eq!(out, Some(Value::Int(151)), "{engine:?}");
}

const LEFT_OUT: &str = r#"
use parts;
pub fn free() -> str {
    "{parts::label(1)}|{parts::label(2, "x")}|{parts::label(3, "y", 4)}"
}
pub fn method() -> str {
    let pen = parts::Pen { made: 0 };
    let a = pen.write("a");
    let b = pen.write("b", 2);
    let c = pen.write("c", 3, "t");
    "{a}|{b}|{c}"
}
pub fn after_mut() -> str {
    let n = 1;
    parts::bump(n);
    parts::bump(n, 5);
    "{n}"
}
pub async fn later() -> str {
    let a = await parts::nap(0.25);
    let b = await parts::nap(0.25, "x");
    let c = await parts::nap(0.25, "y", 1);
    "{a}|{b}|{c}"
}
"#;

const PARTS: &str = r#"
extern async fn wait(seconds: float);
pub fn label(id: int, name: str?, tag: any) -> str {
    "{id} {name.or("none")} {tag == nil}"
}
pub class Pen { pub made: int }
impl Pen {
    pub fn write(text: str, size: int?, note: any) -> str {
        self.made += 1;
        "{self.made} {text} {size.or(12)} {note == nil}"
    }
}
pub fn bump(n: &mut int, by: int?) {
    n += by.or(1);
}
pub async fn nap(seconds: float, label: str?, tag: any) -> str {
    await wait(seconds);
    "{label.or("nap")} {tag == nil}"
}
"#;

// The caller only sees what `parts` declares; the nil is made on its side.
fn a_unit_leaves_out_what_another_unit_declares_optional(engine: EngineKind) {
    let files = [("scripts/run.bs", LEFT_OUT), ("scripts/parts.bs", PARTS)];
    let units = linked("scripts/run.bs", &files);
    let flat = whole("scripts/run.bs", &files);
    for program in [&units, &flat] {
        native(engine, with_uses(program));
        let host = HostFns::default().on_async("wait", |args| {
            let Value::Float(s) = args[0] else { panic!() };
            (s, Value::Void)
        });
        let limits = Limits {
            engine,
            ..Limits::default()
        };
        let mut rt = Runtime::new(program, host, limits).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            rt.call("free", &[]).unwrap(),
            Value::Str("1 none true|2 x true|3 y false".into()),
            "{engine:?}"
        );
        assert_eq!(
            rt.call("method", &[]).unwrap(),
            Value::Str("1 a 12 true|2 b 2 true|3 c 3 false".into()),
            "{engine:?}"
        );
        assert_eq!(
            rt.call("after_mut", &[]).unwrap(),
            Value::Str("7".into()),
            "{engine:?}"
        );
        let mut task = rt.start("later", &[]).unwrap();
        let mut out = None;
        for _ in 0..1000 {
            if let Some(v) = rt.poll(&mut task, None).unwrap() {
                out = Some(v);
                break;
            }
            rt.advance(0.125);
        }
        assert_eq!(
            out,
            Some(Value::Str("nap true|x true|y false".into())),
            "{engine:?}"
        );
        assert_eq!(rt.live(), 0, "{engine:?}");
    }
}

// A unit refuses as the whole file does, from the declaration alone, and says
// the same of a nil that could go.
#[test]
fn a_unit_checks_a_call_against_the_declaration() {
    let options = |path: &str, files: &[(&str, &str)]| Options {
        modules: Some(modules(files)),
        path: path.into(),
        unit: true,
        ..Options::default()
    };
    let parts = "pub fn f(a: int, b: int?) -> int { a }\n";
    let few = "use parts;\npub fn g() -> int { parts::f() }\n";
    let files = [("scripts/run.bs", few), ("scripts/parts.bs", parts)];
    let e = compile(few, &options("scripts/run.bs", &files))
        .err()
        .map_or_else(|| panic!("compiled"), |e| e.to_string());
    assert!(
        e.contains("`parts::f` takes 1 to 2 argument(s), 0 given"),
        "{e}"
    );

    let lints = "use parts;\npub fn g() -> int { parts::f(1, nil) }\n";
    let files = [("scripts/run.bs", lints), ("scripts/parts.bs", parts)];
    let found: Vec<String> = balaur_bs::lints(lints, &options("scripts/run.bs", &files))
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(
        found,
        ["2:33: leave this `nil` out: `parts::f` reads a missing argument as nil"]
    );
}

fn a_unit_is_made_only_when_it_is_first_called(engine: EngineKind) {
    let main = "use never;\npub fn run() -> int { 1 }\npub fn other() -> int { never::boom() }";
    let files = [
        ("scripts/main.bs", main),
        (
            "scripts/never.bs",
            "pub fn boom() -> int { let xs: [int] = []; xs[3] }",
        ),
    ];
    let units = linked("scripts/main.bs", &files);
    let mut rt = runtime(&units, engine);
    assert_eq!(rt.call("run", &[]), Ok(Value::Int(1)));
    let e = rt.call("other", &[]).unwrap_err();
    assert!(!e.msg.is_empty(), "{engine:?}");
    // A trap in another unit leaves the script running.
    assert_eq!(rt.call("run", &[]), Ok(Value::Int(1)));
}

#[test]
fn what_a_file_declares_is_hashed_without_its_bodies() {
    let parsed = Parsed::default();
    let a = parsed
        .declarations("a.bs", "pub fn f() -> int { 1 }")
        .unwrap();
    let b = parsed
        .declarations("a.bs", "\n\npub fn f() -> int { 2 + 3 }")
        .unwrap();
    assert_eq!(a, b, "a body or a moved line changes no caller");
    let c = parsed
        .declarations("a.bs", "pub fn f() -> float { 1.0 }")
        .unwrap();
    assert_ne!(a, c);
    assert_eq!(parsed.known("a.bs"), Some(c));
}

fn a_unit_reads_a_deeper_module_only_for_the_types_it_meets(engine: EngineKind) {
    let main = "use shapes;\npub struct M { n: int }\n\
                pub fn width() -> float { let s = shapes::square(3.0); s.size.w + s.area() }";
    let files = [
        ("scripts/main.bs", main),
        (
            "scripts/shapes.bs",
            "use geo;\nuse unused;\npub class Square { pub size: geo::Size }\n\
             impl Square { pub fn area() -> float { geo::area(self.size) } }\n\
             pub fn square(w: float) -> Square { Square { size: geo::Size { w: w, h: w } } }\n\
             pub fn noise() -> int { unused::n() }",
        ),
        (
            "scripts/geo.bs",
            "pub struct Size { pub w: float, pub h: float }\npub fn area(s: Size) -> float { s.w * s.h }",
        ),
        ("scripts/unused.bs", "pub fn n() -> int { 7 }"),
    ];
    let units = linked("scripts/main.bs", &files);
    // `geo` for the type `shapes` hands back; `unused` only through `shapes`'s own unit.
    assert_eq!(units.meta.uses, ["scripts/shapes.bs", "scripts/geo.bs"]);
    assert_eq!(units.linked.len(), 3);
    let mut rt = runtime(&units, engine);
    assert_eq!(rt.call("width", &[]), Ok(Value::Float(12.0)), "{engine:?}");
}

// The game's `card` and an addon's, each the module its own files call
// `card`: the deeper one read for the type `deck` hands back.
fn units_of_two_files_each_call_a_different_module_by_one_name(engine: EngineKind) {
    let main = "use deck;\nuse parts::card;\n\
                pub fn shown() -> str { \"{card::make(\"a\").title} {deck::top().name} {deck::name()}\" }";
    let files = [
        ("scripts/main.bs", main),
        (
            "scripts/parts/card.bs",
            "pub struct Card { pub title: str }\npub fn make(t: str) -> Card { Card { title: t } }",
        ),
        (
            "scripts/deck.bs",
            "use addons::sdk::card;\npub fn top() -> card::Card { card::make(2) }\n\
             pub fn name() -> str { top().name }",
        ),
        (
            "addons/sdk/card.bs",
            "pub struct Card { pub id: int, pub name: str }\n\
             pub fn make(id: int) -> Card { Card { id: id, name: \"n{id}\" } }",
        ),
    ];
    let units = linked("scripts/main.bs", &files);
    assert_eq!(units.linked.len(), 3);
    let mut rt = runtime(&units, engine);
    assert_eq!(
        rt.call("shown", &[]),
        Ok(Value::Str("a n2 n2".into())),
        "{engine:?}"
    );
    let whole = whole("scripts/main.bs", &files);
    let mut rt = Runtime::new(&whole, HostFns::default(), Limits::default()).unwrap();
    assert_eq!(rt.call("shown", &[]), Ok(Value::Str("a n2 n2".into())));
}

#[test]
fn a_unit_kept_as_bytes_runs_as_it_was_built() {
    let mut units = linked("scripts/main.bs", &FILES);
    let back = Compiled::from_bytes(&units.to_bytes()).expect("reads back");
    assert_eq!(back.wasm, units.wasm);
    assert_eq!(back.meta.uses, units.meta.uses);
    assert_eq!(back.meta.fns.len(), units.meta.fns.len());
    let linked = std::mem::take(&mut units.linked);
    let mut back = back;
    back.linked = linked
        .iter()
        .map(|(k, u)| {
            (
                k.clone(),
                Arc::new(Compiled::from_bytes(&u.to_bytes()).unwrap()),
            )
        })
        .collect();
    for engine in without_native() {
        let mut rt = runtime(&back, engine);
        assert_eq!(rt.call("bag", &[]), Ok(Value::Int(10)), "{engine:?}");
        assert_eq!(rt.call("halved", &[]), Ok(Value::Int(5)), "{engine:?}");
    }
    assert!(
        Compiled::from_bytes(&back.wasm).is_none(),
        "not bytes it wrote"
    );
}

const EDITOR: &str = "pub class Editor { node: Node, edits: int, names: [str] }
impl Editor {
    pub fn edit(name: str) -> int {
        self.edits += 1;
        self.names.push(name);
        self.edits
    }
}
";

const PANEL: &str = "use editor;
pub class Panel { node: Node, editor_node: Node }
impl Panel {
    pub fn poke() -> int {
        let found: editor::Editor? = self.editor_node.script;
        if found == nil {
            return -1;
        }
        found.unwrap().edit(\"panel\")
    }
    pub fn mistaken() -> bool {
        let wrong: editor::Editor? = self.node.script;
        wrong == nil
    }
}
";

const PROJECT: [(&str, &str); 3] = [
    ("project.bs", ""),
    ("scripts/editor.bs", EDITOR),
    ("scripts/panel.bs", PANEL),
];

/// Each of `files` built alone as a unit, as a host keeps them.
fn units_of(files: &[(&str, &str)]) -> HashMap<String, Arc<Compiled>> {
    built_as(files, |_, _| {})
}

/// [`units_of`], `build` saying how each file's unit is built.
fn built_as(
    files: &[(&str, &str)],
    build: impl Fn(&str, &mut Options),
) -> HashMap<String, Arc<Compiled>> {
    let parsed = Parsed::default();
    files
        .iter()
        .map(|(key, source)| {
            let mut options = Options {
                modules: Some(modules(files)),
                path: (*key).into(),
                unit: true,
                parsed: Some(parsed.clone()),
                ..Options::default()
            };
            build(key, &mut options);
            let unit = compile(source, &options).unwrap_or_else(|e| panic!("{key}: {e}"));
            ((*key).to_string(), Arc::new(unit))
        })
        .collect()
}

/// [`PROJECT`]'s instance, an editor on node 1 and a panel on node 2.
struct Linked {
    rt: Runtime,
    editor: Object,
    panel: Object,
    editor_unit: usize,
    panel_unit: usize,
}

fn linked_project(units: &HashMap<String, Arc<Compiled>>, engine: EngineKind) -> Linked {
    let found: Rc<std::cell::RefCell<Vec<(i64, i32)>>> = Rc::default();
    let scripts = found.clone();
    let host = HostFns::default().scripts(move |node, file, class| {
        let editor = file == "scripts/editor.bs" && class == "Editor";
        let held = scripts.borrow();
        held.iter()
            .find(|(n, _)| *n == node && editor)
            .map(|(_, pointer)| *pointer)
    });
    let limits = Limits {
        engine,
        ..Limits::default()
    };
    let mut rt = Runtime::new(&units["project.bs"], host, limits).unwrap_or_else(|e| panic!("{e}"));
    let editor_unit = rt
        .link("scripts/editor.bs", &units["scripts/editor.bs"], &[])
        .unwrap();
    let uses = [(
        "scripts/editor.bs".to_string(),
        units["scripts/editor.bs"].clone(),
    )];
    let panel_unit = rt
        .link("scripts/panel.bs", &units["scripts/panel.bs"], &uses)
        .unwrap();
    assert_eq!(
        rt.link("scripts/editor.bs", &units["scripts/editor.bs"], &[]),
        Ok(editor_unit),
        "a unit linked twice is the one unit"
    );
    let editor = rt
        .in_unit(editor_unit, |rt| {
            rt.object("Editor", &[("node", Value::Node(1))])
        })
        .unwrap();
    found.borrow_mut().push((1, Runtime::pointer(&editor)));
    let panel = rt
        .in_unit(panel_unit, |rt| {
            rt.object(
                "Panel",
                &[("node", Value::Node(2)), ("editor_node", Value::Node(1))],
            )
        })
        .unwrap();
    Linked {
        rt,
        editor,
        panel,
        editor_unit,
        panel_unit,
    }
}

// A project's scripts are units of one instance: a script reaches another
// node's script as its class, a direct call that copies nothing, and a node
// running another file reads as nil.
fn a_script_calls_another_script_of_its_instance_as_its_class(engine: EngineKind) {
    let units = units_of(&PROJECT);
    native(engine, units.values().map(AsRef::as_ref));
    let Linked {
        mut rt,
        editor,
        panel,
        ..
    } = linked_project(&units, engine);
    assert_eq!(rt.call_method(&panel, "poke", &[]), Ok(Value::Int(1)));
    assert_eq!(rt.call_method(&panel, "poke", &[]), Ok(Value::Int(2)));
    assert_eq!(rt.get(&editor, "edits"), Some(Value::Int(2)), "{engine:?}");
    assert_eq!(
        rt.get(&editor, "names"),
        Some(Value::Array(vec![
            Value::Str("panel".into()),
            Value::Str("panel".into())
        ]))
    );
    assert_eq!(
        rt.call_method(&panel, "mistaken", &[]),
        Ok(Value::Bool(true))
    );
    rt.drop_object(panel);
    rt.drop_object(editor);
    assert_eq!(rt.live(), 0, "{engine:?}");
}

/// The engines that run a module no native build holds: one with probes or
/// counters, or one read back from bytes.
fn without_native() -> Vec<EngineKind> {
    vec![
        EngineKind::Wasmi,
        #[cfg(jit)]
        EngineKind::Wasmtime,
    ]
}

// A profiler's counters are one count across the units a call runs in, and
// each function's row is in its own unit.
#[test]
fn a_typed_call_counts_in_every_unit_it_runs_in() {
    let units = built_as(&PROJECT, |_, options| options.profile = true);
    for engine in without_native() {
        let Linked {
            mut rt,
            editor,
            panel,
            ..
        } = linked_project(&units, engine);
        let before = rt.steps().expect("a profiled instance counts");
        assert_eq!(rt.call_method(&panel, "poke", &[]), Ok(Value::Int(1)));
        let spent = rt.steps().unwrap().wrapping_sub(before);
        // `edit`: three statements; `poke`: its `let`, its `if`, its tail.
        assert_eq!(spent, 6, "{engine:?}");
        let mut costs = rt.function_costs();
        costs.sort();
        assert_eq!(
            costs,
            [
                ("Editor.edit".to_string(), 1, 3),
                ("Panel.poke".to_string(), 1, 3),
            ],
            "{engine:?}"
        );
        rt.clear_profile();
        assert!(rt.function_costs().is_empty());
        rt.drop_object(panel);
        rt.drop_object(editor);
        assert_eq!(rt.live(), 0, "{engine:?}");
    }
}

// Only the file asked about has probes. A stop in it, reached by a typed call
// from a unit without any, parks the whole call; a call made meanwhile runs
// on and passes the breakpoint by.
#[test]
fn a_typed_call_stops_in_the_unit_with_probes() {
    let units = built_as(&PROJECT, |key, options| {
        options.debug = key == "scripts/editor.bs";
    });
    assert!(units["scripts/editor.bs"].meta.debug);
    assert!(!units["scripts/panel.bs"].meta.debug);
    let mut linked = linked_project(&units, EngineKind::Wasmi);
    let (panel, editor) = (&linked.panel, &linked.editor);
    let rt = &mut linked.rt;
    rt.debugger().set_breakpoint_in(linked.editor_unit, 4);
    let Ok(Step::Paused(stop)) = rt.call_method_steppable(panel, "poke", &[]) else {
        panic!("the breakpoint stopped the call");
    };
    assert_eq!(stop.line, 4);
    assert_eq!(stop.frames.len(), 1, "a unit with no probes has no frame");
    assert_eq!(stop.frames[0].func, "Editor.edit");
    assert_eq!(stop.frames[0].file, "scripts/editor.bs");

    assert_eq!(
        rt.call_method(panel, "mistaken", &[]),
        Ok(Value::Bool(true))
    );
    assert_eq!(rt.call_method(panel, "poke", &[]), Ok(Value::Int(1)));
    assert_eq!(rt.get(editor, "edits"), Some(Value::Int(1)));
    assert!(rt.paused().is_some(), "the stop still holds");

    assert_eq!(rt.resume(Command::Continue), Ok(Step::Done(Value::Int(2))));
    assert!(rt.paused().is_none());
    assert_eq!(rt.get(editor, "edits"), Some(Value::Int(2)));
}

// A stack across units with probes names each frame's file, and a step goes
// from one unit into the next.
#[test]
fn a_stack_across_units_reads_each_frame_by_its_unit() {
    let units = built_as(&PROJECT, |_, options| options.debug = true);
    let mut linked = linked_project(&units, EngineKind::Wasmi);
    let (panel, editor) = (&linked.panel, &linked.editor);
    let rt = &mut linked.rt;
    rt.debugger().set_breakpoint_in(linked.panel_unit, 9);
    let Ok(Step::Paused(stop)) = rt.call_method_steppable(panel, "poke", &[]) else {
        panic!("the breakpoint stopped the call");
    };
    assert_eq!((stop.line, stop.frames.len()), (9, 1));
    assert_eq!(stop.frames[0].file, "scripts/panel.bs");
    let Ok(Step::Paused(stop)) = rt.resume(Command::StepInto) else {
        panic!("stepping in stops in the other unit");
    };
    assert_eq!(stop.frames.len(), 2);
    assert_eq!(stop.frames[0].file, "scripts/editor.bs");
    assert_eq!(stop.frames[0].func, "Editor.edit");
    assert_eq!(stop.frames[1].file, "scripts/panel.bs");
    assert_eq!(stop.frames[1].func, "Panel.poke");
    assert_eq!(stop.line, 4);
    assert_eq!(rt.resume(Command::Continue), Ok(Step::Done(Value::Int(1))));
    assert_eq!(rt.get(editor, "edits"), Some(Value::Int(1)));
}

const FALLS: [(&str, &str); 3] = [
    ("project.bs", ""),
    (
        "scripts/falls.bs",
        "pub fn at(i: int) -> int {\n    let items = [1, 2];\n    items[i]\n}\n",
    ),
    (
        "scripts/caller.bs",
        "use falls;\npub class Caller { n: int }\nimpl Caller {\n    pub fn go() -> int {\n        let reached = 7;\n        falls::at(reached)\n    }\n}\n",
    ),
];

// A trap under probes leaves its stack, across units; and a call made while
// another is parked that traps goes back to the parked call's stack.
#[test]
fn a_trap_across_units_leaves_the_stack_it_died_with() {
    let units = built_as(&FALLS, |_, options| options.debug = true);
    let limits = Limits {
        engine: EngineKind::Wasmi,
        ..Limits::default()
    };
    let mut rt = Runtime::new(&units["project.bs"], HostFns::default(), limits).unwrap();
    let uses = [(
        "scripts/falls.bs".to_string(),
        units["scripts/falls.bs"].clone(),
    )];
    let caller = rt
        .link("scripts/caller.bs", &units["scripts/caller.bs"], &uses)
        .unwrap();
    let obj = rt.in_unit(caller, |rt| rt.object("Caller", &[])).unwrap();
    rt.debugger().keep_locals(true);
    let trap = rt.call_method(&obj, "go", &[]).unwrap_err();
    assert_eq!(trap.line, Some(3), "{trap}");
    let stop = rt.error_stop().expect("a debug build leaves its stack");
    assert_eq!(stop.frames.len(), 2);
    assert_eq!(stop.frames[0].file, "scripts/falls.bs");
    assert_eq!(stop.frames[1].file, "scripts/caller.bs");
    assert!(
        stop.frames[1]
            .locals
            .contains(&("reached".to_string(), Value::Int(7))),
        "{:?}",
        stop.frames[1].locals
    );

    rt.debugger().set_breakpoint_in(caller, 5);
    let Ok(Step::Paused(_)) = rt.call_method_steppable(&obj, "go", &[]) else {
        panic!("the breakpoint stopped the call");
    };
    assert!(rt.call_method(&obj, "go", &[]).is_err());
    assert!(rt.paused().is_some(), "the stop still holds");
    let Err(trap) = rt.resume(Command::Continue) else {
        panic!("the parked call goes on to the same trap");
    };
    assert_eq!(trap.line, Some(3), "{trap}");
}

// A browser's build: metered, and calling the engine through its entry points.
#[test]
fn a_typed_call_runs_metered_and_direct() {
    let units = built_as(&PROJECT, |_, options| {
        options.meter = true;
        options.direct_imports = true;
    });
    assert!(
        units
            .values()
            .all(|unit| unit.meta.direct && unit.meta.metered)
    );
    for engine in without_native() {
        let Linked {
            mut rt,
            editor,
            panel,
            ..
        } = linked_project(&units, engine);
        assert_eq!(rt.call_method(&panel, "poke", &[]), Ok(Value::Int(1)));
        assert_eq!(rt.get(&editor, "edits"), Some(Value::Int(1)), "{engine:?}");
        assert_eq!(
            rt.call_method(&panel, "mistaken", &[]),
            Ok(Value::Bool(true))
        );
        rt.drop_object(panel);
        rt.drop_object(editor);
        assert_eq!(rt.live(), 0, "{engine:?}");
    }
}

// All at once, as a web editor debugging a profiled project builds them; a
// stop parks through a direct unit's entry point.
#[test]
fn a_typed_call_stops_under_every_switch_at_once() {
    let units = built_as(&PROJECT, |_, options| {
        options.debug = true;
        options.profile = true;
        options.meter = true;
        options.direct_imports = true;
    });
    let mut linked = linked_project(&units, EngineKind::Wasmi);
    let (panel, editor) = (&linked.panel, &linked.editor);
    let rt = &mut linked.rt;
    rt.debugger().set_breakpoint_in(linked.editor_unit, 4);
    let Ok(Step::Paused(stop)) = rt.call_method_steppable(panel, "poke", &[]) else {
        panic!("the breakpoint stopped the call");
    };
    assert_eq!(stop.frames[0].file, "scripts/editor.bs");
    assert_eq!(stop.frames[1].file, "scripts/panel.bs");
    assert_eq!(rt.resume(Command::Continue), Ok(Step::Done(Value::Int(1))));
    assert_eq!(rt.get(editor, "edits"), Some(Value::Int(1)));
    assert_eq!(rt.steps(), Some(6));
}

#[test]
fn a_unit_kept_as_bytes_keeps_its_probes_and_its_tables() {
    let units = built_as(&PROJECT, |_, options| {
        options.debug = true;
        options.profile = true;
    });
    let unit = &units["scripts/editor.bs"];
    let back = Compiled::from_bytes(&unit.to_bytes()).expect("reads back");
    assert!(back.meta.debug && back.meta.profiled);
    assert_eq!(back.meta.probes.len(), unit.meta.probes.len());
    assert_eq!(back.meta.probes[0].line, unit.meta.probes[0].line);
    let (kept, built) = (
        back.meta.unit.clone().unwrap(),
        unit.meta.unit.clone().unwrap(),
    );
    assert_eq!(kept.breaks_at, built.breaks_at);
    assert_eq!(kept.rows_at, built.rows_at);
    assert_eq!(kept.data_len, built.data_len);
}

#[test]
fn node_script_reads_only_as_a_scripts_class() {
    let files = [
        ("scripts/util.bs", "pub class Thing { n: int }"),
        (
            "scripts/main.bs",
            "use util;\npub class Main { node: Node }\nimpl Main {\n    pub fn go() { let t: util::Thing? = self.node.script; }\n}\n",
        ),
        (
            "scripts/plain.bs",
            "pub class Plain { node: Node }\nimpl Plain {\n    pub fn go() { let s = self.node.script; }\n}\n",
        ),
    ];
    let compile_one = |key: &str| {
        let source = files.iter().find(|(k, _)| *k == key).unwrap().1;
        let options = Options {
            modules: Some(modules(&files)),
            path: key.into(),
            ..Options::default()
        };
        compile(source, &options).map(|_| ()).unwrap_err().msg
    };
    let named = compile_one("scripts/main.bs");
    assert!(
        named.contains("`util::Thing` is no script's class"),
        "{named}"
    );
    let bare = compile_one("scripts/plain.bs");
    assert!(
        bare.contains("reads as the class it is wanted as"),
        "{bare}"
    );
}

// The function a held `fn` names is its own unit's, which a reload may make
// later than it was made before, or at another place in the table.
const PICKS: &str = r"
fn triple(x: int) -> int { x * 3 }
pub fn picked() -> fn(int) -> int { triple }
";

const HOLDER: &str = r"
use picks;
pub class Holder { run: fn(int) -> int }
impl Holder {
    pub fn pick() { self.run = picks::picked(); }
    pub fn call(x: int) -> int { let f = self.run; f(x) }
}
";

fn a_function_a_field_holds_still_answers_after_a_reload(engine: EngineKind) {
    let files = [("scripts/main.bs", HOLDER), ("scripts/picks.bs", PICKS)];
    let units = linked("scripts/main.bs", &files);
    let mut rt = runtime(&units, engine);
    let mut holder = rt.object("Holder", &[]).unwrap();
    rt.call_method(&holder, "pick", &[]).unwrap();
    assert_eq!(
        rt.call_method(&holder, "call", &[Value::Int(2)]),
        Ok(Value::Int(6)),
        "{engine:?}"
    );
    rt.reload(&units, HostFns::default(), &mut [&mut holder])
        .unwrap();
    assert_eq!(
        rt.call_method(&holder, "call", &[Value::Int(5)]),
        Ok(Value::Int(15)),
        "{engine:?}: the held function after a reload"
    );
    rt.drop_object(holder);
}

// `double` takes the place `triple` had in the table, so a held `fn` kept by
// its slot would answer for a function the new code no longer has.
const PICKS_LATER: &str = r"
fn double(x: int) -> int { x * 2 }
pub fn picked() -> fn(int) -> int { double }
";

fn a_held_function_the_new_code_dropped_holds_none_after_a_reload(engine: EngineKind) {
    let before = [("scripts/main.bs", HOLDER), ("scripts/picks.bs", PICKS)];
    let after = [
        ("scripts/main.bs", HOLDER),
        ("scripts/picks.bs", PICKS_LATER),
    ];
    let (old, new) = (
        linked("scripts/main.bs", &before),
        linked("scripts/main.bs", &after),
    );
    let mut rt = runtime(&old, engine);
    let mut holder = rt.object("Holder", &[]).unwrap();
    rt.call_method(&holder, "pick", &[]).unwrap();
    native(engine, with_uses(&new));
    rt.reload(&new, HostFns::default(), &mut [&mut holder])
        .unwrap();
    assert_eq!(rt.get(&holder, "run"), Some(Value::Int(0)), "{engine:?}");
    assert!(
        rt.call_method(&holder, "call", &[Value::Int(5)]).is_err(),
        "{engine:?}"
    );
    rt.drop_object(holder);
}

// `triple` sits one place further in the table than in `PICKS`.
const PICKS_MOVED: &str = r"
fn double(x: int) -> int { x * 2 }
fn triple(x: int) -> int { x * 3 }
pub fn other() -> fn(int) -> int { double }
pub fn picked() -> fn(int) -> int { triple }
";

// A button's row: its handler in an `any`, held by the script and, as a
// widget's data is, by the engine.
const ROWS: &str = r#"
use picks;
pub class Rows { row: any }
impl Rows {
    pub fn made() -> any { { "line": 4, "fn": picks::picked() } }
    pub fn keep() { self.row = self.made(); }
    pub fn pressed(row: any, x: int) -> int { let f: fn(int) -> int = row["fn"]; f(x) }
    pub fn press_kept(x: int) -> int { self.pressed(self.row, x) }
}
"#;

// `Rows` with a row kept and one handed out, reloaded into `picks`.
fn rows_reloaded(engine: EngineKind, picks: &str) -> (Runtime, Object, Value) {
    let before = [("scripts/main.bs", ROWS), ("scripts/picks.bs", PICKS)];
    let after = [("scripts/main.bs", ROWS), ("scripts/picks.bs", picks)];
    let old = linked("scripts/main.bs", &before);
    let new = linked("scripts/main.bs", &after);
    let mut rt = runtime(&old, engine);
    let mut rows = rt.object("Rows", &[]).unwrap();
    rt.call_method(&rows, "keep", &[]).unwrap();
    let row = rt.call_method(&rows, "made", &[]).unwrap();
    assert_eq!(
        rt.call_method(&rows, "pressed", &[row.clone(), Value::Int(2)]),
        Ok(Value::Int(6)),
        "{engine:?}: before the reload"
    );
    native(engine, with_uses(&new));
    rt.reload(&new, HostFns::default(), &mut [&mut rows])
        .unwrap();
    (rt, rows, row)
}

fn a_function_in_an_any_still_answers_after_a_reload(engine: EngineKind) {
    let (mut rt, rows, row) = rows_reloaded(engine, PICKS_MOVED);
    assert_eq!(
        rt.call_method(&rows, "press_kept", &[Value::Int(5)]),
        Ok(Value::Int(15)),
        "{engine:?}: the row the script kept"
    );
    assert_eq!(
        rt.call_method(&rows, "pressed", &[row, Value::Int(5)]),
        Ok(Value::Int(15)),
        "{engine:?}: the row the engine held"
    );
    rt.drop_object(rows);
}

fn a_function_in_an_any_the_new_code_dropped_is_none_after_a_reload(engine: EngineKind) {
    let (mut rt, rows, row) = rows_reloaded(engine, PICKS_LATER);
    assert!(
        rt.call_method(&rows, "press_kept", &[Value::Int(5)])
            .is_err(),
        "{engine:?}: the row the script kept"
    );
    assert!(
        rt.call_method(&rows, "pressed", &[row, Value::Int(5)])
            .is_err(),
        "{engine:?}: the row the engine held"
    );
    rt.drop_object(rows);
}

// Two files that each name a private `handler`, as two of an editor's panels
// do: a row's function is its own file's, whichever unit was linked first.
const ROWS_ALIKE: [(&str, &str); 3] = [
    (
        "scripts/main.bs",
        "use first;\nuse second;\n\
         pub fn first_pressed() -> int { first::pressed(first::row(), 1) }\n\
         pub fn second_pressed() -> int { second::pressed(second::row(), 1) }",
    ),
    (
        "scripts/first.bs",
        "fn handler(x: int) -> int { x + 100 }\n\
         pub fn row() -> any { { \"fn\": handler } }\n\
         pub fn pressed(row: any, x: int) -> int { let f: fn(int) -> int = row[\"fn\"]; f(x) }",
    ),
    (
        "scripts/second.bs",
        "fn handler(x: int) -> int { x + 1 }\n\
         pub fn row() -> any { { \"fn\": handler } }\n\
         pub fn pressed(row: any, x: int) -> int { let f: fn(int) -> int = row[\"fn\"]; f(x) }",
    ),
];

fn a_function_in_an_any_is_its_own_files_where_two_files_name_one_alike(engine: EngineKind) {
    let units = linked("scripts/main.bs", &ROWS_ALIKE);
    let mut rt = runtime(&units, engine);
    assert_eq!(
        rt.call("first_pressed", &[]),
        Ok(Value::Int(101)),
        "{engine:?}"
    );
    assert_eq!(
        rt.call("second_pressed", &[]),
        Ok(Value::Int(2)),
        "{engine:?}"
    );
}
