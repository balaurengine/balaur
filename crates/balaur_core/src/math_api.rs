//! The `math` script module: transcendental functions through pure-Rust
//! `libm`, so a game computes the same bits on every platform, plus the
//! everyday helpers a script reaches for.
//!
//! A language's own float methods call the platform libm and differ across
//! operating systems; `docs/DETERMINISM.md` says which to avoid.

// Every declaration shares one signature so they can sit in a table of
// function pointers; several of them have nothing to fail at.
#![allow(clippy::unnecessary_wraps)]

use anyhow::Result;
use balaur_script::{Effect, Module, Value};

use crate::engine::Engine;
use crate::engine_api::{EngineOp, OpCall, number};
use crate::vocabulary::words;

pub const MATH_OPS: &[EngineOp] = &[
    EngineOp {
        module: "math",
        name: "sin",
        effect: Effect::Reads,
        call: OpCall::Values(sin),
    },
    EngineOp {
        module: "math",
        name: "cos",
        effect: Effect::Reads,
        call: OpCall::Values(cos),
    },
    EngineOp {
        module: "math",
        name: "tan",
        effect: Effect::Reads,
        call: OpCall::Values(tan),
    },
    EngineOp {
        module: "math",
        name: "asin",
        effect: Effect::Reads,
        call: OpCall::Values(asin),
    },
    EngineOp {
        module: "math",
        name: "acos",
        effect: Effect::Reads,
        call: OpCall::Values(acos),
    },
    EngineOp {
        module: "math",
        name: "atan",
        effect: Effect::Reads,
        call: OpCall::Values(atan),
    },
    EngineOp {
        module: "math",
        name: "atan2",
        effect: Effect::Reads,
        call: OpCall::Values(atan2),
    },
    EngineOp {
        module: "math",
        name: "sinh",
        effect: Effect::Reads,
        call: OpCall::Values(sinh),
    },
    EngineOp {
        module: "math",
        name: "cosh",
        effect: Effect::Reads,
        call: OpCall::Values(cosh),
    },
    EngineOp {
        module: "math",
        name: "tanh",
        effect: Effect::Reads,
        call: OpCall::Values(tanh),
    },
    EngineOp {
        module: "math",
        name: "exp",
        effect: Effect::Reads,
        call: OpCall::Values(exp),
    },
    EngineOp {
        module: "math",
        name: "log",
        effect: Effect::Reads,
        call: OpCall::Values(log),
    },
    EngineOp {
        module: "math",
        name: "log10",
        effect: Effect::Reads,
        call: OpCall::Values(log10),
    },
    EngineOp {
        module: "math",
        name: "pow",
        effect: Effect::Reads,
        call: OpCall::Values(pow),
    },
    EngineOp {
        module: "math",
        name: "sqrt",
        effect: Effect::Reads,
        call: OpCall::Values(sqrt),
    },
    EngineOp {
        module: "math",
        name: "abs",
        effect: Effect::Reads,
        call: OpCall::Values(abs),
    },
    EngineOp {
        module: "math",
        name: "floor",
        effect: Effect::Reads,
        call: OpCall::Values(floor),
    },
    EngineOp {
        module: "math",
        name: "ceil",
        effect: Effect::Reads,
        call: OpCall::Values(ceil),
    },
    EngineOp {
        module: "math",
        name: "round",
        effect: Effect::Reads,
        call: OpCall::Values(round),
    },
    EngineOp {
        module: "math",
        name: "min",
        effect: Effect::Reads,
        call: OpCall::Values(min),
    },
    EngineOp {
        module: "math",
        name: "max",
        effect: Effect::Reads,
        call: OpCall::Values(max),
    },
    EngineOp {
        module: "math",
        name: "clamp",
        effect: Effect::Reads,
        call: OpCall::Values(clamp),
    },
    EngineOp {
        module: "math",
        name: "to_radians",
        effect: Effect::Reads,
        call: OpCall::Values(rad),
    },
    EngineOp {
        module: "math",
        name: "to_degrees",
        effect: Effect::Reads,
        call: OpCall::Values(deg),
    },
];

/// Declare the module's functions and its constants.
pub fn install_math_api(m: &mut Module<Engine>) {
    m.module_doc(
        "Deterministic float maths backed by pure-Rust `libm`: the same inputs give the same bits on every platform.",
    );
    m.describe(&[
        ("sin", &[], "(angle: float) -> float", "The sine of an angle in radians."),
        ("cos", &[], "(angle: float) -> float", "The cosine of an angle in radians."),
        ("tan", &[], "(angle: float) -> float", "The tangent of an angle in radians."),
        ("asin", &[], "(x: float) -> float", "The angle in radians whose sine is the argument, from -PI/2 to PI/2; NaN outside -1..1."),
        ("acos", &[], "(x: float) -> float", "The angle in radians whose cosine is the argument, from 0 to PI; NaN outside -1..1."),
        ("atan", &[], "(x: float) -> float", "The angle in radians whose tangent is the argument, from -PI/2 to PI/2."),
        ("atan2", &[], "(y: float, x: float) -> float", "The angle in radians from the positive x axis to the point, taking y first and x second."),
        ("sinh", &[], "(x: float) -> float", "The hyperbolic sine."),
        ("cosh", &[], "(x: float) -> float", "The hyperbolic cosine."),
        ("tanh", &[], "(x: float) -> float", "The hyperbolic tangent, between -1 and 1."),
        ("exp", &[], "(power: float) -> float", "e raised to the given power."),
        (words::modules::LOG, &[], "(x: float) -> float", "The natural logarithm; -INF at zero and NaN below it."),
        ("log10", &[], "(x: float) -> float", "The base-10 logarithm; -INF at zero and NaN below it."),
        ("pow", &[], "(base: float, exponent: float) -> float", "The first argument raised to the power of the second."),
        ("sqrt", &[], "(x: float) -> float", "The square root; NaN for a negative argument."),
        ("abs", &[], "(x: float) -> float", "The magnitude, with the sign dropped."),
        ("floor", &[], "(x: float) -> float", "The largest whole number at or below the argument, still a float."),
        ("ceil", &[], "(x: float) -> float", "The smallest whole number at or above the argument, still a float."),
        ("round", &[], "(x: float) -> float", "The nearest whole number, with halfway cases going away from zero."),
        ("min", &[], "(a: float, b: float) -> float", "The smaller of two numbers."),
        ("max", &[], "(a: float, b: float) -> float", "The larger of two numbers."),
        ("clamp", &[], "(x: float, low: float, high: float) -> float", "The first argument held inside the range given by the second (low) and third (high)."),
        ("to_radians", &[], "(degrees: float) -> float", "Degrees converted to radians."),
        ("to_degrees", &[], "(radians: float) -> float", "Radians converted to degrees."),
    ]);
    for d in MATH_OPS {
        d.register(m);
    }
    m.constant("PI", Value::Num(std::f64::consts::PI));
    m.constant("TAU", Value::Num(std::f64::consts::TAU));
    m.constant("INFINITY", Value::Num(f64::INFINITY));
}

macro_rules! unary {
    ($($name:ident => $f:expr_2021),* $(,)?) => { $(
        fn $name(_: &Engine, args: &[Value]) -> Result<Value> {
            Ok(Value::Num($f(number(args, 0)?)))
        }
    )* };
}

unary! {
    sin => libm::sin,
    cos => libm::cos,
    tan => libm::tan,
    asin => libm::asin,
    acos => libm::acos,
    atan => libm::atan,
    sinh => libm::sinh,
    cosh => libm::cosh,
    tanh => libm::tanh,
    exp => libm::exp,
    log => libm::log,
    log10 => libm::log10,
    sqrt => libm::sqrt,
    abs => libm::fabs,
    floor => libm::floor,
    ceil => libm::ceil,
    round => libm::round,
    rad => f64::to_radians,
    deg => f64::to_degrees,
}

fn atan2(_: &Engine, args: &[Value]) -> Result<Value> {
    Ok(Value::Num(libm::atan2(number(args, 0)?, number(args, 1)?)))
}

fn pow(_: &Engine, args: &[Value]) -> Result<Value> {
    Ok(Value::Num(libm::pow(number(args, 0)?, number(args, 1)?)))
}

fn min(_: &Engine, args: &[Value]) -> Result<Value> {
    Ok(Value::Num(number(args, 0)?.min(number(args, 1)?)))
}

fn max(_: &Engine, args: &[Value]) -> Result<Value> {
    Ok(Value::Num(number(args, 0)?.max(number(args, 1)?)))
}

fn clamp(_: &Engine, args: &[Value]) -> Result<Value> {
    let (x, lo, hi) = (number(args, 0)?, number(args, 1)?, number(args, 2)?);
    Ok(Value::Num(x.max(lo).min(hi)))
}
