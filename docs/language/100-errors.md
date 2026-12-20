---
title: Errors and traps
description: "What goes wrong in Balaur Script and how each kind shows: compile errors, traps that end a call, and calls that answer nil or false."
image: /img/social/scripting.png
sidebar_position: 100
---

# Errors and traps

There is no exception and no `try`. A problem shows up in one of three ways.

| Kind | When | What happens |
| --- | --- | --- |
| Compile error | on save or at `balaur check` | the old code keeps running |
| Trap | at run time, on a bug | the call ends, and the next call runs |
| An answer of nil or `false` | at run time, on an expected failure | the caller checks it |

## Compile errors

An error names its line and column, and often what to write instead. A file reports one error for each
function that does not compile.

```bs
pub fn f() -> int {
    let x = 1;
    x + true
}
fn g() { let s: str = 3; }
fn h() { nope(); }

// error: 3:7: cannot combine int and bool
// error: 5:23: expected str, got int
// error: 6:10: unknown function `nope`
```

Every engine call is typed too, so a misspelled one stops at compile time rather than on the frame it runs.

## Traps

A trap stops the running call at once. The line goes to the log, and the rest of the game goes on. The
object keeps its fields as they were when the call stopped, and its next call runs as usual.

| What traps | Example |
| --- | --- |
| An index past either end of a list | `xs[9]` |
| `pop` on an empty list, `remove` out of range | `xs.pop()` |
| `unwrap` on nil | `x.unwrap()` |
| An int divided by zero, `/` or `%` | `n / 0` |
| The smallest int divided by `-1` | |
| `+=` on a missing map key | `ages["nobody"] += 1` |
| A failed `assert` or `assert_eq` | `assert(n > 0, "empty")` |
| Too much memory, too deep a recursion | |

```bs
pub fn first(xs: [int]) -> int { xs[0] }
pub fn must(x: int?) -> int { x.unwrap() }
pub fn split(n: int) -> int { 100 / n }

// first([]) traps
// must(nil) traps
// split(0) traps
// first([3]) == 3
```

A trap is a bug to fix, and nothing in a script catches one. In the editor, break on error stops at the
line with every variable as it was. See [Debugging](../manual/scripting.md#debugging).

## Assertions

`assert(condition, message)` traps when the condition is false. The trap says
`assertion failed at` the line and column, then the message. `assert_eq(left,
right, message)` reads each side once and traps when they differ, saying both.
The message is optional, and it is built only when the assertion fails.

```bs
pub fn half(n: int) -> int {
    assert(n % 2 == 0, "{n} is odd");
    n / 2
}

pub fn quarter(n: int) -> int {
    assert_eq(half(n) * 2, n);
    half(half(n))
}

// half(8) == 4
// half(3) traps
// quarter(8) == 2
```

`balaur test` fails a test whose call traps, so an assertion is how a test
says what it expects.

## Checking for traps

Run `balaur check --audit-scripts .` to see script failure diagnostics
without counting them against `--strict`. Enable the rules a project checks
in `project.toml`.

```toml
[check]
script_lints = ["optional-unwrap", "missing-map-key"]
```

Enabled rules appear in the editor and language server. In a strict check,
their warnings fail the run.

Use `balaur check --strict --script-lint-baseline counts.json .` to check
all rules while working through existing findings. The JSON maps project
names to project-relative file paths, then rule IDs to counts. A proven
trap, stale expectation, or count above its limit fails the check.

| Rule | What the caller checks |
| --- | --- |
| `optional-unwrap` | The typed optional holds a value. |
| `missing-map-key` | The key exists before a compound assignment. |
| `list-bounds` | The index is in range or the list is nonempty for `pop()`. |
| `integer-division` | The divisor is nonzero and the quotient fits in an int. |
| `invalid-node` | The handle is not nil, and valid where the operation needs a live node. |
| `ignored-failure-result` | The caller uses the result of `scene::patch_components` or `scene::try_patch_components`. |
| `plain-node-path` | A spelled node path steps by `%Name` alone, never by a plain name or `..`. |

Each engine function declares what it does besides answering, shown as its
effect in the script API reference. A guard survives a call that only reads,
draws or changes nodes. A call that frees nodes ends what was known about
liveness, and one that runs scripts ends everything.

A local or a field assigned a value whose type is never nil holds one
afterwards: a struct literal, or a call to a function returning `Rows` rather
than `Rows?` or `any`. So a field filled when empty needs no check before
`unwrap()`:

```bs
pub class Rows { n: int }
pub class Store { internal held: Rows? }

impl Store {
    fn rows() -> Rows {
        if self.held == nil {
            self.held = Rows { n: 0 };
        }
        self.held.unwrap()
    }
}
```

A call between the assignment and the `unwrap()` that may write the field,
such as a method on `self` that assigns it, ends what the assignment proved.

A function that uses a `Node` parameter before checking it passes that need
to its callers, so a handle is checked once, where it is looked up. In a
script class, `self.node.get_node("Path")` with a constant path needs no
check when every scene that attaches the script has that node.

`plain-node-path` keeps paths working when a scene is rearranged. It reads
`get_node` with a spelled path, and in scene files a binding row's `target`
and `from`, a component's `node` property and a script's `Node` field. A
plain step counts where it reaches a node a scene writes: from a script, one
a scene binding it holds under the node read from. A node made at run time
has no scene to mark it.

A `%Name` that `self.node` reads and the attaching scene does not mark unique
is an error. Steps into a model's bones are left alone, and so is a `rig`
property, the node a model's tracks or bones hang from (an animation's
`root_node`, a skin's `skeleton`). It is a convention, not a trap:
`--audit-scripts` runs it only for a project that names it.

A finding says when the analysis established a failure. Other findings
name a condition it could not establish. For an invariant the checker
cannot see, put `// expect-lint RULE-ID reason` immediately before the line.
The checker reports an expectation for an enabled rule if it stops matching,
and one naming a rule it does not have.

## Expected failures

Where failure is a normal outcome, the call answers it and the caller decides. An optional is the usual
form: `m[k]` reads nil for a missing key, and `find` answers `-1`.

```bs
fn parse_level(text: str) -> int? {
    let n = text.parse_int();
    if n > 0 { n } else { nil }
}

pub fn level(text: str) -> int {
    parse_level(text).or(1)
}

// level("7") == 7
// level("oops") == 1
```

Your own functions should do the same, with `T?` or an enum for more detail.
For external data, [checked decoding](030-types/conversions.md#decode-external-data)
returns a field error when the input fails validation.

```bs
enum Loaded { Ok(str), Missing, Bad { line: int } }

fn describe(l: Loaded) -> str {
    match l {
        Loaded::Ok(text) => text,
        Loaded::Missing => "no file",
        Loaded::Bad { line } => "bad line {line}",
    }
}

pub fn run() -> str { describe(Loaded::Bad { line: 4 }) }

// run() == "bad line 4"
```

## Engine calls

An engine call that fails ends the script's call and logs the error, like a trap. Where failure is
expected, the engine answers instead: `scene::patch_components` answers `false`, `toml::parse` answers nil.
Check those, and write `log::error` when something is worth reporting.
