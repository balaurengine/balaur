# Plan for Balaur Script traps and unchecked failures

Extend `balaur check` to report where a script call will trap or where it can
trap on some inputs. Also report selected mistakes that let a call finish
with bad data, such as discarding a failure result. The rules apply to
`.bs` sources, including the editor, games and their addons.

A typed map lookup returns `T?`. Reading a missing key is safe. Unwrapping
that result or updating a missing key with `+=` can trap. An `any`
lookup can also return nil, and a conversion such as `.as_int()` can
turn it into a valid zero. The right fix depends on what that zero means
to the caller. [Maps](language/030-types/maps.md) · [Errors and traps](language/100-errors.md)

## Steps

1. **Inventory call-ending operations.** Start with the documented traps.
   Check compiler emission, runtime limits and engine bindings for other
   ways a call stops. For each operation, record the condition that makes it
   safe, where its diagnostic should point, and how to verify it. Use a
   compiler check where the condition is known, a lint where a reachable path
   lacks a guarantee, and runtime tests where only the engine has the answer.
   Include list bounds, empty `pop()`, integer division, invalid nodes,
   host errors, recursion and memory limits.
2. **Check types and control flow.** Start with typed optional unwraps and
   compound assignments on typed maps, then cover list bounds and integer
   divisors. Use the compiler's resolved types and source positions. Track
   nil checks, same-key membership, bounds and simple assignments through
   branches, short-circuit conditions and early returns. Drop facts at
   relevant mutations and across calls or `await` when shared state can
   change. Test both outcomes of a guard, a guard invalidated by mutation,
   and safe dynamic map reads. A finding should name the operation and the
   condition the caller needs to check. When many callers need the same
   guard, check whether a safe language operation would express it directly.
   Typed list `get` lets callers choose a fallback for an absent element.
   String `char_at` reads one Unicode code point with the same fallback.
3. **Carry rule IDs through existing diagnostics.** Reuse
   [compiler lints](../crates/balaur_bs/src/lib.rs) for
   [project checks](../crates/balaur/src/lib.rs) and
   [language tools](../crates/balaur_script_bs/src/host/tools.rs).
   Separate failures the analysis proves from paths that still need review.
   Start with opt-in reporting so existing `balaur check --strict` runs can
   adopt rules individually. Add narrow exceptions for deliberate invariants
   and report an exception once its rule no longer fires there. Verify the
   rule ID, location and severity in CLI, editor and LSP output.
4. **Check failure results at script boundaries.** Record the failure
   contract for bindings where an invalid handle can end a call or a returned
   status matters. Flag discarded results for selected APIs whose callers
   need to act on failure. Use required fields in known payload contracts
   to catch silent defaults. For other dynamic input, test validation at the
   boundary with missing fields and wrong types. A caller that legitimately
   accepts a default should pass.
5. **Audit Polyglot Pirates and enable proven rules.** Run the checks over
   scripts and addons with a Balaur build that contains the new diagnostics.
   Start with pack loading, country map lookups and Gamend replies. Review
   each finding against the caller's invariant before adding a default or
   an early return. Fix SDK findings at their source where the app carries
   a generated copy. Add fixtures for missing fields, empty payloads and
   mismatched map IDs. Run the game's `tests/lint.sh` and relevant offline
   tests, then enable strict enforcement for rules that held up in the audit.

## Verification

Exercise each rule with a failing case and a safe case in the
[Balaur Script test suite](../crates/balaur_bs/tests). For failures that
depend on runtime state, add a reproducer and check that the trap or host
error names the call site. Run `cargo test -p balaur_bs` and
`scripts/precommit.sh` before landing the engine changes.

The inventory is complete when each known call-ending path has a check or
an explicit entry explaining what must be verified at runtime. A clean lint
run means the enabled rules found no issues. Fixtures for game behavior
cover cases where a script can run to completion with the wrong answer.

## Coverage

The first rules are listed in [Errors and traps](language/100-errors.md#checking-for-traps).
Compiler sites distinguish typed operations from dynamic reads. Facts follow
local branches and guards. A counted loop retains facts about locals its
body leaves alone. A nonempty string gives `chars()` at least one entry.
Finding a node's tag or component, or reading its visibility, establishes
that the node is live. Freeing a local handle marks it dead. Component writes
and method calls check the handle captured before evaluating their arguments.
Script heap writes keep liveness facts for local handles. Reading a map's keys or
values, or inspecting an `any`, keeps existing guards in scope.
Local list aliases share length guards. Assigning an element leaves a local
list's length alone, while resizing clears its bounds facts.
An `if` or `match` keeps a list length when every branch returns that length.
Counted loops keep bounds through resolved built-in reads. A user method
may resize a list, even when its name is `len`.
The checker uses the range limits captured at entry and tracks a list length
as the end while the body preserves it.
The compiler rejects redefinitions of built-in call targets.
Calls with unknown effects and suspension clear facts,
so a guard in a helper or an invariant across containers can still produce
a finding.

| Call-ending path | How to check it |
| --- | --- |
| Typed unwrap, map update, list indexing and mutation, integer division | Run the opt-in rules. The language corpus checks runtime behavior. |
| Invalid node or component access | The node rule checks selected methods and typed component accesses. Scene and runtime tests check node lifetimes and component presence. |
| Other engine errors and failed async calls | Test each binding's contract with invalid input. Use break on error for the failing call and its stack. |
| Invalid base64 and unset function values | The [language suite](../crates/balaur_bs/tests) checks these at runtime. Add rules where input or initialization can be traced. |
| Fuel, recursion and allocation limits | Run resource-limit tests on the relevant runtime. |

Polyglot Pirates validates wallet pushes before turning a balance into an
integer. Its ledger fixture covers empty replies, absent and malformed
balances, and a real zero. CI in both repositories checks all six rules against per-file counts.
A proven trap, growing count, or stale expectation fails the check. Review
and reduce the counts as script fixes and analysis improvements land.
