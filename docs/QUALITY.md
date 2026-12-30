# Quality

Every check that holds the engine, and what enforces it. `CONTRIBUTING.md`
says how to run them locally and what each costs.

## CI

`runner.yml` is the one push and pull-request trigger, and calls the rest but
`fuzz.yml` and `nightly.yml`. A newer push cancels the run before it, on main too, so only the
latest commit's run finishes.

| Workflow | Covers |
| --- | --- |
| `lint.yml` | format, every clippy shape, the house, comment, string, prose and API lints, the notices, cargo-deny |
| `docs.yml` | rustdoc, and `docs/generated/` against a booted engine |
| `test.yml` | the tests, the live Gamend suites, the determinism traces, the reproducible build |
| `fuzz.yml` | each night on main: every target in `fuzz/`, two hours each |
| `nightly.yml` | each night, on the published `nightly` release build and Mesa's software Vulkan: the monkey in the editor on `interface`, `hello` and `objects` (two seeds, its memory kept from night to night), `scripts/e2e.sh` and `scripts/soak.sh`, each under a job time limit |
| `build.yml` | every platform's build, templates, exports and signing check |
| `container.yml`, `container-signer.yml` | the engine's and the signing toolchain's container images (`docker/README.md`) |

## The compiler

`rust-toolchain.toml` pins the toolchain, with `rustfmt` and `clippy`, so every
machine runs one linter version. `cargo fmt --all --check`, then
`cargo clippy --all-targets -- -D warnings` over each shape:

- the workspace, then once each for `extensions` and `apple`
- the templates `scripts/package.sh` builds: `2d`, `3d` and `bare` with a
  window, and `server` without one
- `wasm32-unknown-unknown` twice: the web runtime's features, and the defaults
- `aarch64-linux-android` and `aarch64-apple-ios` over the workspace, then the
  iOS template's `apple`: the code no host build compiles.
  `scripts/precommit.sh` skips either without its target, and Android without
  the NDK, whose clang builds the C and C++ under `ring` and HarfBuzz.
- `examples/extension_greeter`, outside the workspace on purpose: the only
  thing proving an extension builds without the engine's build tree.
- `fuzz/`, a workspace of its own: `cargo check` with the `fuzzing` cfg that
  `cargo fuzz` sets, so a type the targets match on fails a push, not a night.

## House rules

`scripts/house_lints.py` walks every `.rs`, every `.bs` for the three size
rules and `editor-warning`, and reads `scripts/showcase.sh` and `scripts/features.sh`. **ERROR**
fails CI; **REPORT** prints only. `--stats FILE` appends what the size rules
measured to `FILE`: per crate or top folder, the files, lines, test lines,
functions, function length and branches, then the functions and files nearest
a limit. CI writes it to the house-rules job's summary, and gates on none of it. `scripts/house_lints_fixtures.py` holds the file-writing rules, `in-place-write` and `hand-made-partial`, and the ordering rules, `nondeterministic-iteration` and `storage-order`, `freed-port`, and `gpu-per-thread`, a pipeline or a texture held in a thread's own cell rather than by `Context::shared`, to a fixture of the spellings each catches and the ones it lets pass.

| Rule | Fails on |
| --- | --- |
| `editor-warning` | a `log::warn("..")` in `editor/scripts` that does not open with its script's name: a warning is a fault some script met; a press that can't do anything is a `log::info` |
| `freed-port` | a port bound and let go in one expression, for an address nobody answers: another test's listener can be given it. That address is `127.0.0.1:1` |
| `platform-float-math` | `.sin()`, `f32::sin(x)`, `.powf()` and the rest of the inexact list |
| `nondeterministic-iteration` | a walk over a `HashMap`/`HashSet`: a `for`, `iter`, `keys`, `values`, `drain`, `retain` and the like, on the type or on a name the file gives one. A name spelled bare or on `self` is read from the file's own declarations; a field reached through another value counts where the tree types that name as a hash map and as nothing else. `DetHashMap`/`DetHashSet` are the substitutes; a site says `// order:` where what it took is sorted, or why no order can be seen |
| `storage-order` | a `world.query`, or a typed `Query`'s `_unordered` call, outside the renderer that does not say `// order:` why no order can be seen; a system whose order shows finds its nodes with `scene::query_in_tree_order` or `Query::in_tree_order` |
| `channel-outside-external-io` | an `mpsc` channel in a file naming neither `ExternalIo` nor `replay::suppressed` |
| `world-write` | `.world_mut()` outside `balaur_core` and tests; `Engine`'s spawn, insert, remove, reparent and despawn are the door |
| `borrow-across-reentry` | a `RefCell` borrow still held across a call that can re-enter the engine |
| `placement-unstamped` | a `&mut Transform` or `&mut Appearance` in a file that never stamps it with `transform::written` or `scene::appearance_written`, nor walks or restores the whole tree, and a `&mut GlobalTransform` or `&mut GlobalAppearance` outside the scene sync; a site says on its line or the one above why no stamp is owed |
| `epaint-outside-paint` | egui's painter, a `Shape` or `epaint` named in `balaur_ui` outside `widget/paint.rs` and the pass in `lib.rs` |
| `allow-without-reason` | `#[allow(..)]` with no `reason = ".."` and no comment |
| `unjustified-unwrap` | `unwrap`/`expect` outside tests with no justification and no descriptive message |
| `timed-wait` | a `thread::sleep`, a socket timeout, a `recv_timeout`, `wait_timeout` or `park_timeout`, or a `tokio::time::sleep` or `interval`, outside tests with no comment saying why (`AGENTS.md`, "Threads") |
| `log-instead-of-tracing` | `log::*` in our own code; its records carry no fields to filter on |
| `todo-without-issue` | a TODO or FIXME with no issue |
| `fn-too-long`, `file-too-long` | a function over 120 lines, a file over 1200, in `.rs` and `.bs` |
| `fn-too-many-branches` | a function over 20 written branches, in `.rs` and `.bs`: each `if`, `match`, `for`, `while` and `let`-`else`. Clippy's `cognitive_complexity` stays off, since it counts what `assert_eq!` expands to |
| `comment-too-long` | a plain-comment block over twelve lines |
| `unit-test-target` | a target that holds no unit tests and does not say `test = false`, or one that says it and holds some |
| `showcase-milestone` | a picture `scripts/showcase.sh` takes and files under no milestone, or a milestone naming a take that is gone |
| `vocabulary-literal` | a params key spelled at a call site in a crate that keeps a `vocabulary.rs` |
| `det-prefix-misuse`, `dimension-casing`, `dimension-snake`, `install-verb`, `system-verb`, `engine-param-name`, `resource-suffix`, `new-resource-type`, `fn-suffix-on-struct`, `pub-inner`, `component-registration-doc` | the Rust names in `CONTRIBUTING.md` |
| `std-fs`, `is-absolute` | `std::fs` and `Path::is_absolute` in engine crates, which the web build has no disk for; `files::backend` and `files::rooted` are the substitutes |
| `in-place-write` | a file written where it stands, a `fs::write` or a `fs::copy` (by path, or brought in with `use std::fs::{write, copy}` and called bare), a `File::create`, an `OpenOptions` chain that writes with neither `append` nor `create_new` or is built in a variable, or a files backend's `write_in_place`, outside `balaur_core::whole`, the files backend, build scripts, the bench and testkit crates, and tests: `whole::write`, `write_cached` or `copy_cached` (for a cache or an output a run rebuilds), `Whole::create` for a stream, `whole::Batch` or a backend's `write_each` for files written in one step, or a backend's `write`/`write_cached`; a file appended to after, or a backend's own commit, says why with `// whole:` on the line |
| `hand-made-partial` | a file written beside its target and moved over it by hand outside `balaur_core::whole`, the files backend and tests: a `fs::rename`, a `tempfile` `persist`, `with_extension("part")`, `"partial"`, `"tmp"` or `"temp"`, or a `.part` spelled in a string. `Whole::create`/`Whole::private` then `finish` (or `finish_cached` for a cache that checks what it reads), `whole::write`, or a backend's `write` write each writer's own file, synced with its folder and removed on failure; a move that is no such write, a folder's or a file another program made, says why with `// whole:` on the line |
| `setting-unit` | a setting or option that measures time, rate or distance and names no unit (`NAMING.md` N21) |
| `theme-token`, `theme-key` | a colour token that names a hue or a family suffix outside the set, and a theme key that is no widget property (N18, N19) |
| `template-features` | `balaur_android`'s default features differing from `GAME_FEATURES` in `scripts/features.sh`, the set every game template is built with |

## Comments

`scripts/comment_lints.py` covers `.rs`, `.bs`, `.py`, `.sh`, `.yml` and
`.toml`. Generated files skip themselves by their banner.

| Rule | Fails on |
| --- | --- |
| `essay` | more than three consecutive plain-comment lines; a shell script's leading block gets eight |
| `restates-code` | a comment whose words add nothing to the line below |
| `banner` | a divider; the code's own structure is the divider |
| `commented-out-code` | code in a comment; git remembers it |
| `test-doc` | a `///` on a `#[test]`: the name says what it checks, a plain `//` says why |
| `doc-restates-signature` | a `///` on an item, in `.rs` or `.bs`, whose words are 70% its signature's |
| `doc-essay` (report) | more than three doc lines on an item that is not `pub`; fields and variants are left out, since a component's become its schema |

## Strings

`scripts/string_lints.py` covers shipped `.rs` and `.bs`, by crate or script
package. It leaves out tests, the editor's `selftest.bs` and `showcase.bs`,
generated files and `const` items. It also leaves out a callback's method name
(`on_click: "handle"`, `.call("step")`), a reader's text (`text: "reset"`),
and what must stay a literal: a class field's default, `cfg`, `quote!`,
`toml!`, `json!`, a file's own `macro_rules!`. A word is lower-case, snake or kebab, two
characters or more. `--project <path>` lints a game's own scripts, without its
`addons/`, which answer where they are written.

| Rule | Fails on |
| --- | --- |
| `constant-respelled` | a literal equal to a constant of its own name in the file, to an engine constant holding an underscore, to a `kind:` widget constant, or to a package constant holding an underscore |
| `word-compared` | a word on one side of `==` or `!=`, or a match arm |
| `word-repeated` | a word spelled twice in one file or three times in one package |

Every finding fails. `--summary` prints findings per package with its
most-spelled words.

## Copies

A value is read through a reference and copied only where the copy is the
point. A function that only reads takes `&T`, `&str` or `&[T]`. A value its
holder is done with is moved. Data many hold and nobody writes sits behind
`Rc` or `Arc`, and a writer gets its own with `Rc::make_mut`. Before a copy
becomes a shared handle, check who else holds it and who writes it, since a
write through it is seen by every holder.

A copy that stays says why on the line above, starting `// copy:`. The value
outlives what it was read from, or a snapshot is wanted, or a borrow must end
before code takes the same cell. Cheap handles are not copies in this sense:
`Rc`, `Arc`, `SmolStr`, `Entity`, an id, a `Copy` type.

`scripts/copy_lints.py` fails on each shape below unless the line above says
`// copy:`. It cannot see a type, so a cheap handle cloned in a closure is a
finding too: `// copy: a handle`, or `.map(Rc::clone)`.

| Rule | Fails on |
| --- | --- |
| `copy-per-item` | `.clone()`, `.to_vec()`, `.to_owned()` or `.to_string()` in the closure of a `map`, `for_each`, `filter_map` or `flat_map`, or `.cloned()` before a `collect` |
| `copy-to-iterate` | `for x in y.clone()`, `for x in y.to_vec()` |
| `copy-to-borrow` | `&x.clone()`, `&x.to_vec()`, `&x.to_owned()` |
| `copy-out-of-a-cell` | `.borrow().<...>.get(k).cloned()` and `.borrow().clone()` |
| `convert-by-reference` (report) | a `from_*`, `to_*` or `dynamic` converter called on `&local`, a second copy where `local` is not read again |

Clippy holds the rest: `needless_pass_by_value`, `implicit_clone`,
`unnecessary_to_owned`, `assigning_clones` and `large_types_passed_by_value`
come with `pedantic`, and `redundant_clone` is turned on by name. The `json`
and `controls` benches in `crates/balaur_bench/benches/` time a megabyte
document handed to a script and a hundred form controls filled by their
control script.

## The script API

`scripts/api_lints.py` checks the names in `docs/NAMING.md` against what a
**booted engine** reports through `balaur api`: derived constants like
`input.KEY_SPACE` exist only at registration time, and a name scripts cannot
reach is not API. CI and `precommit.sh` read the committed
`docs/generated/api.json`; `gen_docs.py --check` boots the engine and fails if
that file is stale.

| Check | Fails on |
| --- | --- |
| `getter-prefix` | a reader named `get_x` |
| `is-prefix-nonboolean` | `is_` on a non-boolean |
| `abbreviation` | `str`, `cfg`, `buf`, `idx`, `pos`, or an `h`+noun like `hslider`, where a user reads them |
| `module-plural` | a plural module that is not a keyed store |
| `schema-vocabulary` | a schema departing from the closed set: the discriminant is `kind`, the meta key is `type` |
| `any` | a function or field typed `any` with no reviewed reason (N25) |
| `hook-name` | a hook the engine tells that does not start with `on_`, or one told a flag's new value that does not end in `_changed` (N22) |
| `module-undocumented`, `function-undocumented`, `component-undocumented`, `asset-undocumented` | anything the generated reference could not describe |
| `describes-nothing` | a doc entry for a function nothing registers |
| `acts-on-unknown` | a function documented as acting on a component nobody registers |
| `handle-method-property` | a handle method spelled as a property of its component (N26) |
| `handle-method-twice` | two functions one handle would call by the same name (N26) |
| `setter-without-reader` (report) | a `set_x` with no `x` reader and no comment saying why |

Every exemption carries its reason inline, so it stops being cited as precedent.

## Documentation

- `cargo doc --workspace --no-deps --lib` with `RUSTDOCFLAGS=-D warnings`:
  mostly intra-doc links, where a rename leaves a dead one.
- `scripts/gen_docs.py --check` regenerates `docs/generated/` from cargo
  metadata and a booted engine, and fails on any diff. The site builds its
  reference from the same `api.json`.
- `scripts/prose_lints.py` fails a roadmap row over one sentence or 25 words,
  and every hand-written `.md` on the mechanical half of the `avoid-ai-writing`
  skill. On `docs/ROADMAP.md` it reports sentence length, filler and em dashes
  without failing.
- `scripts/third_party_notices.py --check`. Licence checking is off in
  `deny.toml`, so `THIRD-PARTY-NOTICES.md` is the only record of what a built
  binary combines.
- `scripts/gen_steam.py --check` regenerates `crates/balaur_steam/src/sdk/`
  and `sdk/unmapped.md` from Valve's `steam_api.json`, and fails on any diff.
  The generator itself fails when its packing rule and the recorded
  `sdk/layouts.json` disagree, and `layout.rs` asserts the same per platform
  at compile time.
- `scripts/play_libraries.py --check` holds `crates/balaur_google/play/libraries.json`
  to its roots: every artifact a locked POM needs is locked, at the highest
  version asked for, and nothing else is. Building the template downloads each
  file and fails on a SHA-256 the lock does not pin.

## Determinism

- `clippy.toml` disallows `Instant::now`, `SystemTime::now`, `rand::random` and
  `RandomState`. A call outside the simulation carries
  `#[allow(clippy::disallowed_methods, reason = "..")]`.
- `platform-float-math`, `nondeterministic-iteration` and `storage-order`
  catch what clippy cannot see.
- `.gitattributes` pins LF: a CRLF checkout on Windows exports different pack
  bytes from the same sources.
- **Every platform steps the same simulation.** `scripts/determinism_trace.sh`
  records one digest per tick for 600 frames over five examples on Linux,
  macOS and Windows, and `compare` diffs them. A platform that recorded none
  fails it.
- **The same sources build the same binary.** `scripts/reproducible_build.sh`
  builds twice and compares, so a divergence can be bisected.
- `scripts/e2e.sh` exports every example twice in separate processes, and the
  packs must be byte-identical.

A change that alters a recorded digest says why.

## Tests

`cargo suite --profile ci` runs on all three desktop platforms: nextest, a
process per test, and a JUnit report uploaded beside the run. Beyond it:

- A test that needs what a machine may lack skips off CI and fails on it: a
  hardware GPU (`film`, `mirror`, `no_present` in `balaur_render`), a font
  for the script it shapes, a Gamend server. CI leaves a test out by name
  where its runner lacks the thing, so the run counts it skipped: the drawing
  tests on Linux and Windows, the live Gamend suites on Windows. Linux CI
  installs `fonts-noto-core` and `fonts-droid-fallback` for the text tests.
- The extension tests, `cargo nextest run -p balaur_plugin -p balaur --features
  balaur/extensions`: the dlopen path, the cdylib, and loading one at run time.
- On Linux, `cargo build -p balaur_cli --no-default-features`, with core and
  physics tested without them: nothing else exercises a subsystem switched off.
- **The Balaur Script corpus**: `crates/balaur_bs/tests/programs/`, `.bs` files
  whose `// expect:` lines are calls and their answers and whose `// error:`
  lines are their compile errors, written out whole; a file holds one kind or
  the other. A trap is written with its kind, `traps unreachable`. Each runs on
  every engine the build has (wasmi, wasmtime, native code through C), which
  must agree to the bit and on the kind of trap; `cargo suite` turns all three
  on, and on CI the test fails with fewer. wasmi runs first under fuel, so an
  endless loop fails there; the others run unmetered, as a game runs them.
  There is one test per folder. The C is built in libraries side by side and
  cached by its hash under `CARGO_TARGET_TMPDIR`, so a rerun skips the
  compiler. CI also runs it on the browser's engine in Node (`--test web`,
  wasm32). `BLESS=1` rewrites the answers from what ran, and fails the run.
- **The language chapter**: every ```` ```bs ```` fence in `docs/language/`
  says what it does in its comments. `// f(x) == v` runs the call,
  `// f(x) traps` expects a trap, and `// error: L:C: message` is the compile
  errors written out whole. A first line `// util.bs` names a module other
  fences on the page `use`. A fence with no item at column 0 compiles inside a
  function. `crates/balaur_bs/tests/suite/chapter.rs` holds it to that, and
  `crates/balaur/tests/suite/chapter.rs` compiles the fences that use the
  engine against its real API, warnings included. It lives here so a language
  change and its pages land in one commit.
- **Broken programs**: `tests/suite/mutants.rs` cuts, splices and seeds tokens
  into every corpus program, then reads, formats, analyses, compiles and runs
  each under fuel. Nothing may panic, and every module written validates.
  `BS_FUZZ_SEED` and `BS_FUZZ_MUTANTS` (12 a program by default) widen a run.
  `fuzz/` holds the same two checks as the `cargo fuzz` targets
  `script_compile` and `script_run`, under [Fuzzing](#fuzzing).
- **Random programs**: `tests/suite/random.rs` generates well-typed programs
  and runs each on every engine and on a small interpreter kept for the test,
  which must agree. The engines share one compiler, so only this catches it
  writing the wrong code. 60 a push, in four tests; `BS_RANDOM_PROGRAMS` sets
  more. A disagreement is shrunk, printed and saved under
  `target/tmp/bs-random/`.
- `scripts/check_scripts.sh`: `balaur check --strict` over the editor, its
  library and templates, and every example, on Linux after the tests and in
  `precommit.sh`. `scripts/editor_native.sh` runs the editor's states on its
  scripts built to C, on Linux after the tests and in `precommit.sh --e2e`.
- `scripts/e2e_tests.sh`: the library's Gamend addon against a live server,
  the tests under `gamend::live` in `balaur`. nextest's default profile leaves
  them out and counts them skipped; `--profile ci` runs them one at a time,
  and they skip unless `BALAUR_E2E=1`. They talk to a local Gamend on port
  4000 (`GAMEND_URL` overrides): CI starts one with Gamend's `setup-gamend`
  action, pinned to a commit, and locally `gamend daemon` serves one.

What keeps a run short:

- The editor and the tests build on one feature set, `cargo editor` and
  `cargo suite` (`.cargo/config.toml`), so an edit compiles each crate once
  for both; `-p balaur_cli` would compile every engine crate a second time.
- A target whose sources hold no unit tests says `test = false`
  (`unit-test-target`), so no empty test binary is linked.
- A dev build carries no debug info, so no link goes through `dsymutil`;
  `--profile debugging` keeps it for a debugger.
- A long test does its work on every core, and nextest starts it first
  (`.config/nextest.toml`).
- A dependency's heavy generic is called through a concrete type the
  dependency compiles itself at opt 3 (`image`'s `DynamicImage`), not
  instantiated in a crate built at opt 0.

## Fuzzing

`fuzz/` is one `cargo fuzz` crate with a target for each place the engine
reads bytes it did not write. `fuzz.yml` runs each for two hours a night on
every core, from the corpus the last night grew, and uploads any input that
crashed or hung. From the repository root:

```bash
./fuzz/seed.sh scene fuzz/corpus/scene
cargo +nightly fuzz run scene
```

| Target | What it reads |
| --- | --- |
| `script_compile` | any text as Balaur Script: read, formatted, analysed, compiled; every module written validates |
| `script_run` | a program that compiles, each public function called under fuel and a memory cap |
| `script_unit` | a compiled unit as a pack carries it, damaged byte by byte |
| `pack` | any bytes as a `.bpak`, and one built from the input then damaged; one that reads writes itself back unchanged |
| `standalone` | any bytes as an executable carrying a pack, PE certificate table included |
| `ignore` | a `project.toml`'s ignore patterns, matched against a path |
| `obj`, `gltf` | any bytes as an OBJ, glTF or GLB model, and its import |
| `scene` | any text as a scene file on an app with physics and animation, then three frames |
| `net_peer` | a peer's messages to a host in a two-player match, and the ticks after each |
| `websocket` | a handshake, a close frame, and a permessage-deflate stream |

`fuzz/seed.sh` starts each target from the files the repository holds of its
input, and `fuzz/seeds/` from hand-written ones where it holds none. The crate
is its own workspace, so the root's `[patch]` forks do not reach it, and
`balaur` and `balaur_import`, which need them, stay out. A target reaches a
crate's internals through that crate's `#[cfg(fuzzing)] pub mod fuzzing`,
which only `cargo fuzz` compiles.

## End to end, over every example

`scripts/e2e.sh` runs each of the sixteen examples these ways. CI does not run
it; `scripts/precommit.sh --e2e` does.

- **check**: every script a scene attaches, compiled, plus the handle calls no
  compiler can see, and each handler, listener and row naming an event nothing
  announces. Run `--strict`, so a warning fails. The editor, its library and
  each template are checked first, each from its own root.
- **run**: dev mode from sources.
- **export**, twice: the packs must be identical.
- **play**: the export pack, no sources, no compiler.
- **edit**: the editor booted headless against every example. The per-project
  self-test states (`EXAMPLE_STATES`) run on `angrynerds`, `hello`, `objects`
  and `rig`, which between them hold what every state needs. The editor's own
  states run once. Each frame of a state compares the Inspector's form with a
  walk made then, so a change that told the Inspector nothing fails.
- **render**, twice: the game and the editor surface-less on a real GPU, where
  a texture the backend cannot bind or a shader it rejects warns. The step
  reads the `rendering ... offscreen` line back, so a binary built with no
  `window` feature fails.

Two bars: **a clean exit and a clean log.** A logged `ERROR` or `WARN` fails,
bar a warning a self-test names first with `expect_warning`.
`scripts/web_smoke.mjs` holds a web pack to the same log in a browser.

`BALAUR_E2E_KEEP_GOING=1` lists a failure and goes on, so one broken example
does not hide the ones after it. A game checked out beside the engine is
checked and run too: `../polyglot-pirates-app`, or the folders
`BALAUR_E2E_PROJECTS` names. Every run keeps its saves, logs and editor
preferences under the output folder, through `BALAUR_DATA_DIR`. Cargo sets it
to `target/test-data` for what it runs, so a `cargo test` boot writes there
too.
`BALAUR_NO_PRESENT=1` runs every window as one whose display is asleep: its
surface hands out no frame, and every state still has to pass.

Three more runs look where a log does not. None runs on a push; `nightly.yml`
runs all three each night:

- `scripts/monkey.sh` feeds the editor or a game seeded random widget clicks,
  pointer moves, clicks, drags, scrolls and keys from
  `scripts/plugins/monkey.bs`, and fails on a crash, a hang, an `ERROR` or a
  `WARN`. Every press is the pointer's (moved there, the button down, up the
  next frame), so what is on top at that point takes it, and each is logged by
  path so a seed replays. `--game <project>` runs a copy of a game under the
  same script, from a scene that instances its main scene, under its own
  root's name, with a `Monkey` node in it. Every run passes `--monkey` (or
  `BALAUR_MONKEY=1`): a link, a folder, a file dialog, an export, the photo
  picker and opening another project answer as cancelled and log it at debug.
  It aims only at what a pointer could reach: a widget's box cut by the window
  and by every box above it that clips, and while a dialog is open, what is in
  it, or now and then the dim beside it, which shuts it; while a menu is open,
  its rows, or now and then its own button, which shuts it. One out of view is
  scrolled to with the wheel over what holds it, and one no scrolling brings
  in is `out of reach`. It presses widgets it has not pressed yet first, and
  aims a press 8 frames before making it, so what moves on its own then (a
  clock, an animation) is not taken for the press's answer; only a change
  beside that counts, and a label's words alone changing late is a clock
  ticking. In a game it waits beside the game's root, under the tree's, so a
  scene switch does not free it. Each run has a data folder
  of its own and keeps secrets in a file there (`BALAUR_STAND_INS`), never in
  the developer's keychain. Nothing to press for 600 frames, or 30 presses in
  a row that changed nothing at all, is a dead end and fails the run. It
  remembers what it saw and pressed, each screen's widgets and which press led
  where, in `target/monkey/memory/<name>.json` from run to run (a numbered row
  such as `word_7` counts once), and where a screen holds nothing new it takes
  the known way to the nearest screen that does. Each run ends with its
  coverage, the share of the widgets seen that were pressed;
  `BALAUR_MONKEY_UNTIL_DONE=1` runs seed after seed until that is 100% or
  three runs press nothing new, and `BALAUR_MONKEY_FRESH=1` forgets. A press
  that must answer (not the tab already picked, not the field already focused)
  and changed nothing in 180 frames, one answered after 12 frames while its
  widget never went disabled or loading, and one out of reach go to
  `target/monkey/<tag>.alerts`; `BALAUR_MONKEY_STRICT=1` fails on them. A
  game's run is recorded at a fixed tick to `target/monkey/<tag>.replay` for
  `balaur replay`, its copy kept on a failure or under `BALAUR_MONKEY_KEEP=1`;
  `BALAUR_MONKEY_CLIP=1` makes `target/monkey/<tag>.mp4` from every fourth
  frame, read against the log's frame numbers. A failed run prints its first error with the
  press and the scene it came after.
- `scripts/soak.sh` runs each example headless for 600 frames and for 12,000,
  and fails one whose peak memory grew by more than 32 MB between them.
- `scripts/pictures.py` runs each example offscreen at a fixed tick for 200
  frames and compares the last one with the PNG in `scripts/pictures/`. It
  fails when over 0.5% of the pixels moved, and `--update` writes the set,
  which is the release Mac's GPU's.

What a screen looks like is `scripts/uiaudit.sh`: one PNG per editor screen,
offscreen, catalogued in `docs/EDITOR-SCREENS.md`. Regenerate and diff before
reviewing a shell change.

## Performance

Readings live in `crates/balaur_bench/budgets.toml`, one per benchmark, written
by `scripts/bench.py --record` with a `[machine]` table naming the CPU, core
count, OS, toolchain and commit they came off.

`scripts/bench.py --compare`, on the machine that recorded them, prints every
benchmark's shift, worst first, and fails on anything a fifth slower.
`scripts/bench.py --check` is the loose one, against a ceiling ten times each
reading, for any other machine. Nothing in CI gates on either: a shared,
throttled runner times a benchmark badly.

CI gates on counts instead. `crates/balaur_bs/tests/suite/budgets.rs` holds
each script operation to the fuel wasmi charges for it and the host calls it
makes, the same on every machine.

`scripts/bench_compare.py` writes `docs/BENCHMARKS.md` from a real run, case
for case against Godot with Rapier, Box2D v3 and Jolt.

`scripts/bench_load.py` measures what one kind of node, or one shape of script,
costs a frame. Each case is N of one thing under `examples/benchmark`, built
once and measured as it sits, and the table splits the frame into the script,
the mirror, the UI pass and the renderer's two halves. It reports the
statements a node's script ran beside the milliseconds, since that count is
the same on every machine. A case is one entry in `cases_kinds.bs` or
`cases_scripts.bs`; it runs on demand, never in CI.

## Supply chain and releases

- `cargo-deny` on every push: advisories, bans and sources, with
  `all-features` so the audit reaches the windowed tree. A finding warns and
  never fails the run, because advisories land upstream daily. Yanked crates,
  unknown registries and git sources are flagged, bar the four pinned forks
  `deny.toml` allows by name.
- Releases carry `SHA256SUMS`, which `setup`, `balaur export` and `balaur update`
  check every download against.
- `build.yml` builds the engine and exports a game with the published actions
  a player's own repository calls, `build-engine` and `export-game`, so a
  broken action fails here first.
- `build.yml` also exports and runs a new project on each packaged template,
  and runs `scripts/signing_check.sh` (`BALAUR_SIGNING_CHECK`) and
  `scripts/export_check.sh` per platform. It runs `scripts/web_smoke.mjs` over
  every web export pack through `scripts/package_play.sh`, which boots each
  example on the web runtime its `[export] runtime` picked.
- `build.yml` builds a `-2d`, `-3d`, `-bare` and `-server` template of every
  desktop, exports onto each an example that fits only it, and plays 60 frames
  (`VARIANT=... scripts/package.sh`); the mobile and web variants go through
  `scripts/export_check.sh`.
- `scripts/package_runtime.sh web` fails a module under 5 MiB, which has lost
  its entry point, and warns on a `bare` one past 12 MB. Every template it and
  `scripts/package.sh` build writes its code by crate to the job's summary,
  from `scripts/wasm_crates.py` or `scripts/native_crates.py`.
- `scripts/check_web_module.sh` holds both web stagings to what `balaur.js`
  names beside it, wasm-bindgen's `snippets/` included: a static import that
  404s stops the module evaluating while the build stays green.

## What review is left

Everything above is mechanical. Review spends its attention on what a script
cannot check: whether the change serves the principles, whether the name is the
right name, whether the test asserts on behaviour a caller can see.
