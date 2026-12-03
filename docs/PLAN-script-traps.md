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

## Design and rollout

Use ordinary operators where a caller guarantees their inputs. Use an
optional or a typed result where absence or rejection is part of the call.
This section marks proposed APIs and records the parts already in use.

### 1. Check external data once

Pilot typed boundaries in the Polyglot wallet and map packs, Gamend event
decoding, and one editor asset loader. Start with shared script decoders
and typed parameters. Fix Gamend's generator or templates at the source.
These pilots now pass typed wallets, map points, socket envelopes and
voxel coordinates to their callers.

Balaur checks required fields and defaults in struct literals.
`types::decode(Type, value)` applies those rules to dynamic input.
Gamend generates named models from its existing OpenAPI document.
Generated REST operations validate successful JSON bodies before callers read
them. The SDK also checks saved sessions and socket messages. The editor uses
checked decoding for font catalogue data and node presets.

```rust
struct Wallet {
    coins: int,
    pending_bonus: int = 0,
}

fn display_wallet(wallet: Wallet) {
    show_coins(wallet.coins);
}

let decoded = types::decode(Wallet, payload);
let wallet = decoded.value;
if wallet != nil {
    display_wallet(wallet.unwrap());
} else {
    for error in decoded.errors { show_load_error(error); }
}
```

A missing required field fails. Apply declared defaults to absent fields.
Reject a present value of the wrong kind even when the field has a default.
Accept nil for optional fields. Report the field path or list index,
expected type and received kind for each failure. The decoder ignores unknown
fields. `json::decode(Type, text)` parses with Serde and uses the same checker.

### 2. Add optional component reads and shared constants

Registered component schemas provide script constants such as
`component::SPRITE` and `component::BODY3D`. Completion, hover,
`balaur api` and the generated reference show them. The editor uses the
engine's `component::SPRITE`. Keep string arguments for component names
chosen at runtime.

```rust
if target.is_valid() && target.has_component(component::SPRITE) {
    target.sprite.offset = offset;
}
```

Check liveness after suspension. Cancel node-owned timers and animations
when their owner leaves. Use optional access for reads that are allowed
to outlive a node or where a component may be absent.

```rust
let offset = (target?.sprite?.offset).or(Vec2::ZERO);
```

The first `?.` handles a missing or stale node.
The second handles an absent component. Evaluate the receiver once and
skip the rest of the chain when a step yields nil. Resolve component and
property names at compile time. Use explicit guards for writes.
Use `Vec2::ZERO` for fields where zero has meaning, such as an offset.
Test live, missing and freed nodes, absent components, evaluation order
and misspelled members.

### 3. Prove common list and node invariants

Extend the [compiler lint](../crates/balaur_bs/src/trap_lint.rs) for the
editor, language server, CLI and CI. Start with helpers that preserve
list shape or node lifetime. Infer effects from resolved calls where
possible. Keep facts only while they survive a write, resize, free or
suspension. Track liveness and component presence separately. Preserve
runtime checks where proof is unavailable.

Keep `items[i]` for a guaranteed index, `items.get(i).or(fallback)` for
expected absence, and `text.char_at(i)` for one Unicode code point. A list
index is evaluated before `.or()` can run. Validate fixed coordinate shapes
at the boundary and pass vectors to callers.

Use structs for fixed fields and typed maps for runtime keys. Keep
`map[key] += value` for a key that must exist. Where absence means zero,
use `map[key] = map[key].or(0) + value`. Review a dedicated
insert-and-update operation if callers repeat this pattern.

Keep integer `/` and `%`. Validate positive board dimensions when building
the board. If repeated callers need a fallible quotient, add the proposed
`math::checked_div(total, count) -> int?` for zero divisors and signed
overflow. The caller chooses whether to keep absence or use
`math::checked_div(total, count).or(0)`.

Underline the operation that may fail. When a call or suspension invalidates
a guard, show where it happened as a related location. Use the same rule ID
and message across tools. Example editor messages follow.

- "This list can shrink in `trim_rows()` before this access."
- "`target` may have been freed during `await`. Check validity after it resumes."
- "This node may lack `sprite`. Check for the component or use optional access."

Offer a quick fix when it preserves behavior. The caller chooses the
fallback, whether a write can be skipped, and which work a node owns.

### 4. Handle rejected inspector writes

`patch_component()` currently returns true when a change applies and false
when a component refuses a value. The reason is logged. A stale node or
unknown component or property can end the call. The single-property edit
path checks the result and records only applied writes in undo history.

If the field needs the reason, add a structured result for the editor.
Proposed syntax follows.

```rust
match node.try_patch_component(component::BODY3D, { "mass": draft }) {
    Patch::Applied => record_undo(),
    Patch::Rejected(error) => show_field_error(error),
}
```

A rejected edit keeps the draft in the field and the last applied value on
the node. The inspector reads the engine's recorded warning and shows it
beside the field. Test that a refused multi-property patch leaves every
prior value intact. The inspector adds an undo entry only for applied edits.

### 5. Check other call-ending paths

Test host contracts with invalid input. For dynamic async dispatch, test
both a missing method and a method that returns nil. Prefer typed calls
where the receiver class is known.

Use the language suite to check invalid base64 and unset callbacks. Add a
fallible decoder if a caller needs to decode untrusted base64. Require a
typed callback at setup or validate a dynamic callback before invoking it.
Keep resource-limit tests for fuel, recursion and allocation on the
runtimes that enforce them.

## Verification

Test safe and failing cases in the [language suite](../crates/balaur_bs/tests).
Include helper calls that preserve a fact, aliased resizes, freed nodes and
receivers captured before argument side effects. Check the rule ID,
location and message in the CLI and editor. Reproduce runtime-only
failures and check that their diagnostics name the call site.

Run `cargo test -p balaur_bs`, `scripts/precommit.sh`, the engine script
audit, the Gamend source SDK audit and the game's `tests/lint.sh`. Run
focused offline and editor tests for changed behavior. Compare rule counts
by file after each change and lower CI baselines as findings clear.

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
Typed list iteration keeps facts the body preserves.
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
