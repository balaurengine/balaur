# Protecting a shipped game

How much harder each step makes it to take textures, scenes, scripts and the
engine's symbols out of an exported game. A shipped game holds the key that
opens it, so every step stops casual extraction and nothing more, and the
manual says so beside each setting. Not anti-cheat and not DRM: a score that
matters is written by a server.

## Where it stands

Measured on 2026-12-07 with `balaur export` of two examples, no `--target`.

| Pack | Whole | Scenes and manifest | Comment lines in them | Script code | Script names and metadata | Assets |
| --- | --- | --- | --- | --- | --- | --- |
| `angrynerds` | 161,658 B | 9,837 B | 490 B | 13,313 B | 4,374 B | 132,360 B |
| `interface` | 1,810,670 B | 25,185 B | 3,624 B | 41,758 B | 8,087 B | 1,733,840 B |

- Every asset is its original bytes beside a hex SHA-256, so a short script
  that walks `crates/balaur_core/src/pack.rs`'s format lists and copies them.
- `strings` prints the manifest and every scene whole, comments included.
- The doc comment of every `pub` field ships: both sentences from
  `examples/interface/scripts/rows.bs` and `screen.bs` print from the pack.
  `exports()` hands them to the editor's inspector as a description.
- A unit's wasm has no name section. Its import and export sections, and the
  metadata `stored.rs` writes beside it, name functions, structs and fields.
- Desktop and mobile templates are stripped in CI already:
  `strip_template` in `scripts/features.sh`, `strip = true` in
  `[profile.web]`. The arm64 slice of nightly `6dc30bf`'s
  `balaur-runtime-macos-universal-bare` has 117 defined symbols, and
  `strip -x` takes 24 bytes more. The symbols are thrown away, so a crash a
  player reports has no function names.
- `[export] strip` already means "drop unreferenced assets", so nothing here
  takes that name.

## Steps

In build order: cheapest and always on first, then the settings.

1. **Text a game never reads stays out.** On by default with no setting, as
   debug info is today; `--keep-sources` keeps it. The exporter drops each
   `pub` field's doc, so a shipped game's `exports()` has no description. It
   drops `func_names`, which only the debugger and profiler read, and neither
   is in a template. It drops comments from `project.toml` and every scene
   through `toml_edit`, keeping every value. Done: no doc sentence and no
   `#` line prints from either example's pack, both still run their
   self-tests from the pack, and the table above is measured again.
2. **The seal.** `[export] seal = true`, off by default. A sealed pack has
   its own magic beside `BPAK\x03`, under ChaCha20-Poly1305 from the
   `chacha20poly1305` crate, which builds for wasm32. Each asset is sealed on
   its own, because a pack is mapped and an asset is read on first use
   (`Pack::decode_in_place`). `ProjectFiles::read` copies the bytes already,
   so opening on read costs no copy. The manifest, scenes, scripts, the
   engine's entries and the asset table, names included, are one sealed
   block opened at boot. The 16-byte tag replaces the 64-byte hex hash. A
   web tail is sealed under the same key.
   - The key is 32 bytes. `BALAUR_PACK_KEY`, 64 hex digits, wins, for CI.
     Otherwise `[export] pack_key` names a project-relative file, `pack.key`
     by default. A sealed export with neither writes that file and adds it to
     `.gitignore`.
   - Each nonce is the first 12 bytes of SHA-256 over key, path and bytes,
     stored beside its entry. Two exports of one tree stay byte-identical.
   - The exporter writes the key ahead of the sealed body, so any runtime
     opens the pack. A per-target override seals one target and not another.
   - Measure: boot of each example sealed against plain, native and web; read
     time of the largest asset; the bare web template's size against its
     12 MB warning.
   - Done: `strings game.bpak` prints the magic alone, a wrong key fails with
     a named error, an `.app` holding a sealed pack passes
     `codesign --verify --deep`, and the matrix diff still holds.
3. **The key in the template.** A template built with `BALAUR_PACK_KEY` set
   holds the key, split into two halves joined at run time, so a scan of
   every 32-byte window of the binary does not find it. It also holds the
   key's SHA-256 prefix. An export onto such a template (`--runtime`) writes
   no key, and fails naming both prefixes when the project's key differs.
   This step needs a developer who builds their own template: the published
   ones hold no key. Done: a sealed game whose pack holds no key runs on its
   template and fails on the published one with a named error.
4. **Names the host never looks up.** Measure first which names a shipped
   unit carries that `balaur_script_bs` never reads: private function keys
   in the export section and `fns`, private struct and field names. The
   exporter renames those to ordinals in the unit and in the C an iOS or
   Android export compiles, whose `{p}_fnames` table is the same list. The
   native scripts library links with `--strip-all`, `-x` on Mach-O.
   String literals stay, being data. Done: a test that a shipped unit holds
   no name the host never looks up, `nm` on `libBalaurScripts.so` prints no
   script name, and a script error in a shipped game still names its file.
5. **Symbols kept apart.** CI writes each template's symbols before
   `strip_template` runs: `dsymutil` on Apple, `objcopy --only-keep-debug` on
   Linux and Android, the `.pdb` on Windows. A release carries them as one
   asset per target, named by build id, and `scripts/symbolicate.sh` reads a
   backtrace from a run log against them. Done: a panic in a stripped
   nightly's run log resolves to function names.

## What each step stops

| Who | Today | After 1 | After 2 | After 3 | After 4 |
| --- | --- | --- | --- | --- | --- |
| A player with `strings` or a hex editor | reads scenes, comments and docs | reads scenes | reads nothing | reads nothing | reads nothing |
| Someone running a public unpacker | every asset | every asset | every asset, once a Balaur unpacker exists | no generic tool works | no generic tool works |
| Someone with a debugger and an afternoon | everything | everything | everything | everything | everything, with script logic harder to follow |

The engine is MIT and public, so a sealed pack with its key beside it opens
with the engine's own decode: step 2 holds only until somebody writes that
tool. Step 3 makes each game its own job. Step 5 protects nothing: it keeps a
player's crash report readable from a stripped binary.

A sealed game cannot be modded by swapping files, which is why `seal` stays
off by default.

## Not planned

Compression on its own, since zstd goes under the seal if web size asks.
Packers and virtualisers such as Denuvo or VMProtect rewrite the executable a
pack is appended to. GPU-compressed textures at export, anti-debugging,
encrypted saves, licence keys and Subresource Integrity on the web shell are
out too.

## Open questions

1. **A Rust game that embeds the engine** decodes its own pack from
   `include_bytes!`. Does the facade offer `Pack::open_sealed(bytes, key)`,
   or read the same `option_env!` the template does?
2. **One key per project or per release?** Per project keeps every export
   diffable against the last. Per project, unless a game asks.
