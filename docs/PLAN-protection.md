# Protecting a shipped game

Plain export packs stay the default. With `[export] seal = true`, listing
filenames or reading assets from the export pack requires the project's key.
The matching runtime can open it offline. Someone controlling that runtime
can recover the assets it reads.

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
   Test one scene with a comment and a quoted value containing `#`. Check
   the value after boot and check that `--keep-sources` preserves the comment.
2. **Deterministic sealing.** Prototype AES-SIV from [RFC 5297](https://www.rfc-editor.org/rfc/rfc5297.html)
   with a maintained library on native and wasm32. Verify against the RFC test
   vectors before fixing the on-disk format. Keep existing plain readers.
   - Give sealed exports a distinct, versioned header. Encrypt and authenticate
     the manifest, scenes, scripts, engine entries and asset index together.
     The index holds paths, offsets and lengths. Check bounds before slicing.
   - Seal each asset independently. Bind its ciphertext to the format version,
     entry kind and canonical project path using separately encoded associated
     data. Read the path from the sealed index. Include each asset's authentication
     tag in that index so swapping in an older asset at the same path also fails.
     Apply the same binding to assets delivered in the web tail.
   - Authenticate the index at boot and mapped assets on first read. Return
     plaintext only after verification. Cover eager decode, mapped reads,
     virtual filesystem reads and web delivery. Rust embedders pass the key
     explicitly to keyed decode entry points before calling `boot_pack`.
   - With the same key and inputs, two exports must match byte for byte.
     Change one asset and verify that the index and that entry change while
     other asset ciphertext stays identical. Renaming an asset must change
     its ciphertext. Document that sizes and repeated ciphertext are visible.
3. **Project key and runtime template.** Generate a random project key with
   the OS random source before building the first keyed template. Use the
   chosen AES-SIV variant's full key size. Take `BALAUR_PACK_KEY` first,
   otherwise read the project-relative `[export] pack_key` file, default
   `pack.key`. Generate only a missing file and add its path to `.gitignore`.
   A malformed key fails with an error. Reuse the key across builds.
   - Exclude the key file from every asset and source collection path,
     including plain exports and `--keep-sources`. Keep key material out of
     logs, published templates and export pack headers.
   - Build a project template with the key. Keep reconstruction behind one
     replaceable `key()` function. The default scatters masked bytes at build
     time. Check that the complete key does not appear verbatim in the
     template. The running game can still reconstruct it.
   - When packaging a sealed game, check the selected template's key
     fingerprint before writing output. Report a stock or mismatched template
     by name. Support per-target sealing and key overrides. Rotating a key
     requires rebuilding the affected templates and export packs.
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

## Release checks

- Boot the existing plain fixtures and both example games in plain and sealed
  form. A keyed template opens its own sealed export. Missing and wrong keys
  fail before filenames or scene data are returned.
- Search the sealed export and web tail for known fixture filenames, scene
  text, asset signatures and key bytes. Corrupt the index and verify boot
  fails. Corrupt one asset and verify its first read fails. Swap entries and
  check that the runtime rejects them.
- Compare native and web boot time, largest-asset read time, web download
  size and bare Wasm size against the plain build. Check the existing 12 MB
  web warning and macOS signing with `codesign --verify --deep`.
- Benchmark zstd before encryption on the startup block and individual assets.
  Keep compression a separate decision based on download size and read cost.

## Protection limits

Someone with only the sealed export needs the project key to read its
contents. Each project generates its own key. A player running the game can
recover decrypted assets on native or web. The manual should explain this
beside the setting. Projects that support file-swapping mods can use plain
exports.

## Outside this plan

Executable packers, GPU texture compression, anti-debugging, encrypted saves,
licence keys and Subresource Integrity for the web shell are outside this work.
