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
     Apply the same binding to assets delivered in a named pack.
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
     requires rebuilding these custom templates and export packs. For
     stock templates see [Balaur Cloud](#balaur-cloud).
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

## Balaur Cloud

The release handoff covers Linux and Windows on x64 and ARM64, universal
macOS, iOS devices, Android and web. Each target has full, 2d, 3d and
bare templates. The simulator, threaded web editor and servers stay out.

GitHub Actions builds each game template once per engine release.
The same bytes serve plain exports and every project's sealed exports.
Forge supplies the key when exporting a game. No game key reaches GitHub.
Forge handles key insertion into stock templates.

For local sealed exports, compile a matching runtime with
`BALAUR_PACK_KEY` and pass it to `--runtime`. Keep the stock template
rejection for local sealed bundles. Plain exports remain the default.

### Stock runtime

1. Keep the existing compiled provider in `balaur_core/build.rs` for custom
   builds. For stock game templates, reserve three separate initialized
   data regions per executable slice. Store a 64-byte mask, 64 masked
   key bytes and a 32-byte SHA-256 fingerprint in different locations.
   Reserve the existing text marker for locally compiled keyed runtimes.
2. Runtime code reads the regions through compiled references. A fingerprint
   matching the mask hash returns `None`. Otherwise reconstruct the key with XOR
   and check its fingerprint before opening a sealed pack. Reject invalid
   data. Test that optimized code reads the final bytes after linking.
3. Find each region by the random bytes generated for that job.
   Reject missing or duplicate matches in the final file. Track layout changes through stripping, universal assembly and
   Wasm processing. Verify distinct, non-overlapping regions in each final
   binary, including both macOS slices, every Android `libmain.so`, the
   iOS executable and the web module. Block sealing for unsupported layouts.
4. Ship no offset table, slot locator, discovery command or patcher in
   Balaur. Exclude layout symbols from public debug files. The engine
   needs memory references for playback, never the build's file offsets.

### Private release handoff

Use synthetic offsets and dummy credentials in public contract fixtures.
Both repositories use this interface.

- Send `POST /api/v1/forge/runtimes` over HTTPS with bearer authentication.
  The body is `application/octet-stream`. Prefix the encrypted envelope
  with its four-byte big-endian length. Append the runtime bytes and
  then the matching Steam library or web template archive.
- Each template job signs the JSON with Ed25519. Encrypt the signature
  and JSON with a fresh X25519 exchange and AES-256-GCM. The envelope
  carries the ephemeral public key, nonce, ciphertext and tag.
- Schema 1 binds `build_id`, `commit`, `target`, `variant`, runtime `size`
  and `sha256`, and the companion hash in `steam` or `archive`.
  Each entry in `slots` gives the role, file offset, length and SHA-256
  of the original bytes. Offsets refer to the final executable or Wasm.
- Schema 2 uses the same identity fields. For macOS, the runtime is
  the universal binary. For iOS and Android it is the release archive.
  Each entry in `parts` binds a slice or library by size, SHA-256 and
  three offsets relative to that image. Android covers arm64-v8a,
  armeabi-v7a, x86 and x86_64. The game can select a subset.
- Expect 201 on first upload, 200 on identical retry and 409 for conflicting
  metadata for the same checksum list, target and variant. Retrying
  encryption changes the envelope but preserves the signed metadata.
- Forge groups uploads by build id and the SHA-256 of `SHA256SUMS`.
  Only a complete set of 32 templates becomes active. A replacement for
  the same version gets its own cache directory. Queued builds keep
  their original set.

In `.github/workflows/build.yml`, create the signed, encrypted envelope
in each trusted template job before discarding its build data. Use the same
build id calculation as `scripts/release.sh`. Keep raw offsets, maps and
unstripped intermediates out of logs, caches, artifacts and release files.

Pass only the encrypted envelope between jobs, outside the `balaur-*`
release glob. After `released=true`, match its template against the final
release hashes and upload the pair. Keep `BALAUR_RUNTIME_UPLOAD_TOKEN` in
GitHub Actions secrets, scoped to this upload step. Pull requests get no
production credentials. Retain the encrypted envelope for bounded retries.
A public download alone cannot restore a lost private manifest through
this workflow.

### Export in stages

1. In `docker/export.sh` and `balaur_export`, keep Off on the plain path.
   Fail on a conflicting explicit request to seal. For Cloud sealing,
   prepare the pack and native side files in the source sandbox. Resolve
   the runtime variant and describe the expected outputs. Skip key lookup
   and generation. No offset map or game key enters this sandbox.
2. Expose pack sealing separately from runtime preparation. Reuse
   AES-256-SIV in `seal-pack` for the index, assets and named packs.
   The private Forge worker calls this code and patches a runtime copy.
   Only Forge interprets the private manifest or writes the key regions.
3. Assemble the verified pair with expected side files before compression,
   checksums and signing. Pass no key or manifest to assembly. Discard
   staging on failure. Never substitute a plain pack.

### Acceptance

- Prove the flow on `linux-x64` first. Run two games with different keys
  from one template with downloads and compilation disabled. Boot plain
  and sealed outputs. Swapping packs must fail before reading scenes.
- Repeat a fixed input and key. Pack bytes match, masked bytes differ
  and the stock template hash stays fixed. Reject stale hashes, wrong
  architectures, truncated or overlapping regions and already filled slots.
- Check that release downloads and public CI outputs omit readable maps.
  Test local sealing with a compiled key. A stock runtime must reject
  that sealed pack and continue to boot plain games.
- Gate each remaining target on packaged boot tests. Check both macOS
  slices and signatures, Windows and Linux executables, iOS on device,
  Android APK and AAB per ABI, and browser startup and deferred reads.
  Keep the existing compiled-key and plain fixtures in CI.
- Document both workflows in [Sealed packs](manual/sealed-packs.md) before
  rollout. Comparing the public template with a shipped game can reveal
  the regions. Anyone who obtains both halves can recover the key. Private
  offsets and fresh masks provide no cryptographic protection.

## Exporting with a project key

See [Sealed packs](manual/sealed-packs.md) for key setup, runtime builds,
and the protection limits. Rust games that embed the engine can supply the key
through `Pack::decode_sealed` or `Pack::decode_sealed_in_place`.

## Release checks

The RFC vector, pack corruption tests and exporter integration test pass.
Keyed macOS exports of `angrynerds` and `interface` passed
`codesign --verify --deep` and ran five headless frames each. The web
runtime and browser export code compile for wasm32.


- Boot the existing plain fixtures and both example games in plain and sealed
  form. A keyed template opens its own sealed export. Missing and wrong keys
  fail before filenames or scene data are returned.
- Search the sealed export and its sealed packs for known fixture filenames, scene
  text, asset signatures and key bytes. Corrupt the index and verify boot
  fails. Corrupt one asset and verify its first read fails. Swap entries and
  check that the runtime rejects them.
- Compare native and web boot time, largest-asset read time, web download
  size and bare Wasm size against the plain build. Check the existing 12 MB
  web warning and macOS signing with `codesign --verify --deep`.
- Benchmark zstd before encryption on the startup block and individual assets.
  Keep compression a separate decision based on download size and read cost.

## Native codec measurements

Apple Silicon development build, median of 31 in-memory reads. The plain
column verifies SHA-256 on first asset read. Index time excludes game boot.
The benchmark used the existing plain example exports as input to sealing.

| Example | Plain bytes | Sealed bytes | Plain index | Sealed index | Plain largest asset | Sealed largest asset |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `angrynerds` | 161,688 | 161,717 | 94 µs | 783 µs | | |
| `interface` | 1,810,700 | 1,810,569 | 115 µs | 1,161 µs | 319 µs | 2,475 µs |

## Protection limits

Someone with only the sealed export needs the project key to read its
contents. Each project generates its own key. A player running the game can
recover decrypted assets on native or web. The manual should explain this
beside the setting. Projects that support file-swapping mods can use plain
exports.

## Outside this plan

Executable packers, GPU texture compression, anti-debugging, encrypted saves,
licence keys and Subresource Integrity for the web shell are outside this work.
