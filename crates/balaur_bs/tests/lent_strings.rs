//! What a string argument costs an engine call: no more allocated than for a
//! number where the call runs no script code, which reads the string where
//! the script left it.
//!
//! Its own test binary, and one test in it: the counter below is the process's,
//! so a second test allocating beside it would be counted too.

use std::alloc::{GlobalAlloc, Layout, System};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use balaur_bs::runtime::{Bound, CallArgs, EngineKind, HostFns, Limits, Runtime, Value};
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

/// The long string is past what a call keeps a spare buffer for, so a copy
/// of it allocates.
const SCRIPT: &str = r#"
fn long() -> str {
    let long = "x";
    for _ in 0..14 {
        long = long + long;
    }
    long
}

pub fn reads(count: int) -> int {
    let short = "Player/Sprite";
    let long = long();
    let total = 0;
    for _ in 0..count {
        total += look::read(short) + look::read(long);
    }
    total
}

pub fn ints(count: int) -> int {
    let total = 0;
    for _ in 0..count {
        total += look::int(13) + look::int(16384);
    }
    total
}

pub fn runs(count: int) -> int {
    let short = "Player/Sprite";
    let long = long();
    let total = 0;
    for _ in 0..count {
        total += look::run(short) + look::run(long);
    }
    total
}
"#;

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
                signature("look::read", Ty::Str, HostEffect::Reads),
                signature("look::int", Ty::Int, HostEffect::Reads),
                signature("look::run", Ty::Str, HostEffect::Calls),
            ],
            ..HostApi::default()
        }),
        ..Options::default()
    };
    let compiled = compile(SCRIPT, &options).unwrap_or_else(|error| panic!("{error}"));
    let host = HostFns::default().bind_engine(|_, _| {
        Ok(Rc::new(|args: &mut dyn CallArgs| {
            Ok(Value::Int(match args.text(0) {
                Some(text) => i64::try_from(text.len()).unwrap_or(0),
                None => args.int(0).unwrap_or(0),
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
        assert_eq!(
            answer,
            Value::Int(count * (13 + 16_384)),
            "the strings arrived whole"
        );
        ALLOCATIONS.load(Ordering::Relaxed) - before
    };
    spent(1);
    let one = spent(1);
    spent(CALLS) - one
}

// wasmi allocates for each call into an untyped host function, so a call
// with a number is the floor.
#[test]
fn a_call_that_runs_no_script_reads_its_strings_where_they_lie() {
    let (ints, reads, runs) = (
        allocations("ints"),
        allocations("reads"),
        allocations("runs"),
    );
    assert_eq!(reads, ints, "reading strings in place allocated");
    // The control: a call that may run script code copies the long string.
    assert!(
        runs >= ints + 199,
        "{runs} allocations copying, {ints} for numbers"
    );
}
