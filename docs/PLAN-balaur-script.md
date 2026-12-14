# Plan: Balaur Script

Balaur Script is the engine's one language, compiled to WebAssembly;
`ARCHITECTURE.md` "Scripting" and `docs/language/` describe it. What is left
is native code proven on two more targets, two editor tools, what an `any`
read and a string search cost, four additions that clearing the trap lint
showed scripts writing by hand, and a `const` list.

## Steps

1. **Native code on Windows and on a phone.** `scripts/editor_native.sh` runs
   the editor's scripts as native code on Linux in `test.yml`. A Windows
   export writes `BalaurScripts.dll` beside the executable but has never run
   it, and an APK's `libBalaurScripts.so` has not been seen running on a
   device. Done: a Windows job runs an exported game's scripts natively,
   and an APK on a device or an emulator logs "the scripts run as native
   code" (`crates/balaur_script_bs/src/native.rs`).
2. **Hover in the editor, and references across files.** `script::hover`
   answers, but only `editor/scripts/tests/project_checks.bs` calls it, so the code pane
   draws no hover. `script::references` and `script::rename`
   (`editor/scripts/refactor.bs`) stay inside the file asked about, though a
   `use` links others. Where: `crates/balaur_bs/src/analysis/` and the code
   pane. Done: a hover over a name shows its type, and renaming a `pub` item
   edits every file that uses it.
3. **An `any` read and a string search near native.** The target is about 50
   instructions for `a["k"]` and tens for `s.contains(t)`; neither is met.
   The work is in the prelude (`crates/balaur_bs/src/prelude/`) and the code
   it is called with. Done: `crates/balaur_bs/tests/suite/budgets.rs` holds
   both at the target.
4. **Vector arithmetic.** `Vec2` and `Vec3` take no operators, so the
   editor and Polyglot Pirates hold 79 small helpers. `add`, `sub`, `times`,
   `cross` and `length` each appear in four editor files, and so does
   `lerp`. The types are already Balaur Script structs
   (`crates/balaur_bs/src/prelude/core.bs`), so the operators and methods
   are prelude functions the compiler routes to, as `s.contains(t)` routes to
   `prelude/str.bs`. Done: `+`, `-`, unary `-` and `*` and `/` by a float
   apply to them, with `dot`, `cross`, `length`, `normalized`, `lerp` and
   `distance` as methods, and the helpers are deleted.
5. **Vectors from data.** Components and TOML give a vector as
   `[x, y, z]`. `types::decode(Vec3, ..)` wants `{x, y, z}`, so about ten
   files convert lists by hand. Done: decoding takes the list form for
   `Vec2`, `Vec3` and `Color`, and the converters are gone.
6. **A loop's index.** About 105 loops keep a counter beside `for x in list`.
   Done: one form gives a loop its index, chosen with the language page,
   and those counters go.
7. **Fields that `init` assigns.** A script class's fields are empty until
   `init`, so panels hold `editor: Editor?` and check it for nil 114 times.
   Done: a field without a default may be non-optional when `init` assigns
   it on every path. The compiler holds that, and the panels drop the check.
8. **A `const` list.** A `const` is a literal the compiler pastes at each
   use, and a unit holds no storage of its own, so a list cannot be one. A
   file's word list is a function that builds the list again on every call,
   as `docks::sides()` does. Done: a `const` may be a list or a map of
   literals, held once in the unit's static data and never changed.

## Not planned

- **Operators a script declares.** `+` on a script's own struct would call a
  different function for each type: an overload, which the API avoids.
  Operators stay on the numbers, strings and the engine's maths types.

## Open questions

- **What an engine call can cost.** The target is about 50 instructions a
  call and 150 a property write, but wasmtime's own call into a host
  function that does nothing is 144 to 171 here. Set the targets from that
  floor, or keep more of the hot calls inside the module.
- **Integer overflow.** It wraps; a trap would cost a compare per arithmetic
  operation.
- **Reference structs.** A `Node` is a handle; whether scripts need
  reference structs of their own.
