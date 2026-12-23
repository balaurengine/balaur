// A function kept as a value outside its own unit: in a field or an `any`,
// across a reload, and beside another file's of the same name.

use super::units::{linked, native, on_every_engine, runtime, with_uses};
use balaur_bs::runtime::{EngineKind, HostFns, Object, Runtime, Value};

on_every_engine!(
    a_function_a_field_holds_still_answers_after_a_reload,
    a_held_function_the_new_code_dropped_holds_none_after_a_reload,
    a_function_in_an_any_still_answers_after_a_reload,
    a_function_in_an_any_the_new_code_dropped_is_none_after_a_reload,
    a_function_in_an_any_is_its_own_files_where_two_files_name_one_alike,
);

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
