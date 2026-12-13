//! What a list argument costs an engine call that walks it: no more
//! allocated than for a number where the call runs no script code, which
//! reads the list where the script left it.
//!
//! Its own test binary, and one test in it: the counter below is the process's,
//! so a second test allocating beside it would be counted too.

use std::alloc::{GlobalAlloc, Layout, System};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use balaur_bs::runtime::{Bound, CallArgs, EngineKind, HostFns, Limits, Runtime, Value, Walk};
use balaur_bs::{HostApi, HostEffect, HostSignature, Options, Ty, compile};

static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

struct Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        // SAFETY: the caller's contract, passed straight through.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: the caller's contract, passed straight through.
        unsafe { System.dealloc(pointer, layout) };
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const CALLS: i64 = 200;
const ROWS: i64 = 1000;

const SCRIPT: &str = r#"
fn rows() -> any {
    let rows: any = [];
    for at in 0..1000 {
        rows.push({ "id": at, "name": "row", "tags": [1, 2] });
    }
    rows
}

pub fn walks(count: int) -> int {
    let rows = rows();
    let total = 0;
    for _ in 0..count {
        total += look::walk(rows);
    }
    total
}

pub fn ints(count: int) -> int {
    let total = 0;
    for _ in 0..count {
        total += look::int(1000);
    }
    total
}

pub fn runs(count: int) -> int {
    let rows = rows();
    let total = 0;
    for _ in 0..count {
        total += look::run(rows);
    }
    total
}
"#;

/// How many maps a walk met.
#[derive(Default)]
struct Maps(i64);

impl Walk for Maps {
    fn nil(&mut self) {}
    fn flag(&mut self, _: bool) {}
    fn int(&mut self, _: i64) {}
    fn num(&mut self, _: f64) {}
    fn node(&mut self, _: i64) {}
    fn text(&mut self, _: &str) {}
    fn bytes(&mut self, _: &[u8]) {}
    fn list(&mut self) {}
    fn map(&mut self) {
        self.0 += 1;
    }
    fn key(&mut self, _: &str) {}
    fn end(&mut self) {}
}

fn signature(key: &str, param: Ty, effect: HostEffect) -> HostSignature {
    HostSignature {
        key: key.into(),
        params: vec![param],
        ret: Ty::Int,
        effect,
        ..HostSignature::default()
    }
}

/// The allocations `CALLS` rounds of `function` make, past one round's.
fn allocations(function: &str) -> usize {
    let options = Options {
        host: Arc::new(HostApi {
            functions: vec![
                signature("look::walk", Ty::Any, HostEffect::Reads),
                signature("look::int", Ty::Int, HostEffect::Reads),
                signature("look::run", Ty::Any, HostEffect::Calls),
            ],
            ..HostApi::default()
        }),
        ..Options::default()
    };
    let compiled = compile(SCRIPT, &options).unwrap_or_else(|error| panic!("{error}"));
    let host = HostFns::default().bind_engine(|_, _| {
        Ok(Rc::new(|args: &mut dyn CallArgs| {
            let mut maps = Maps::default();
            if args.walk(0, &mut maps) {
                return Ok(Value::Int(maps.0));
            }
            Ok(Value::Int(match args.value(0).as_ref() {
                Value::Array(rows) => i64::try_from(rows.len()).unwrap_or(0),
                _ => args.int(0).unwrap_or(0),
            }))
        }) as Bound)
    });
    let limits = Limits {
        engine: EngineKind::Wasmi,
        ..Limits::default()
    };
    let mut rt = Runtime::new(&compiled, host, limits).unwrap_or_else(|error| panic!("{error}"));
    let mut spent = |count| {
        let before = ALLOCATIONS.load(Ordering::Relaxed);
        let answer = rt.call(function, &[Value::Int(count)]).unwrap();
        assert_eq!(answer, Value::Int(count * ROWS), "every row arrived");
        ALLOCATIONS.load(Ordering::Relaxed) - before
    };
    spent(1);
    let one = spent(1);
    spent(CALLS) - one
}

// wasmi allocates for each call into an untyped host function, so a call
// with a number is the floor.
#[test]
fn a_call_that_runs_no_script_walks_its_list_where_it_lies() {
    let (ints, walks, runs) = (
        allocations("ints"),
        allocations("walks"),
        allocations("runs"),
    );
    assert_eq!(walks, ints, "walking a list in place allocated");
    // The control: a call that may run script code copies the rows.
    assert!(
        runs >= ints + 199 * 1000,
        "{runs} allocations copying, {ints} for numbers"
    );
}
