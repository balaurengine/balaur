---
title: Sealed packs
description: "Build a sealed Balaur export pack and a matching runtime. Learn what AES-SIV protects and what opening a sealed pack costs."
---

# Sealed packs

A sealed export pack encrypts the project manifest, scene files, compiled
script units, and assets. Enable sealing in `project.toml`. Plain exports
are the default.

```toml
[export]
seal = true
```

## Leave a pack plain

A sealed pack does not compress, so sealing large text costs download size.
Put content you do not mind being read in a pack of its own and leave that
one plain:

```toml
[export]
seal = true

[export.packs.words]
files = ["packs/words/**"]
seal = false
```

- `seal` on a pack decides for that pack. Without it the pack follows
  `[export] seal`.
- The default pack holds a digest of every other pack. A pack from another
  export is refused when it opens. A changed file in a plain pack is refused
  when the game reads it.
- A plain pack's bytes do not depend on the key, so a new key changes the
  default pack and the runtime and leaves a plain pack as it was.

## Generate the project key

Run these examples from the Balaur checkout, with your project at
`../my-game`. The first standalone pack export generates a random key in
`../my-game/pack.key` and adds that path to the project's `.gitignore`.

```sh
cargo run -p balaur_cli -- export ../my-game -o ../my-game.bpak
```

Set `[export] pack_key` to use another project-relative path. The file
contains 128 hexadecimal digits encoding 64 bytes. CI can supply the same
hexadecimal text in `BALAUR_PACK_KEY`, which takes precedence over the file.
Keep the key in private storage and reuse it across builds. Rotating it
requires rebuilding the runtime and re-exporting the pack.

## Build the matching runtime

Build with `BALAUR_PACK_KEY` set. The build embeds the key in the runtime.
The exporter checks the runtime's key fingerprint and rejects stock or
mismatched templates.

```sh
BALAUR_PACK_KEY="$(cat ../my-game/pack.key)" cargo build --release -p balaur_cli
cargo run -p balaur_cli -- export ../my-game --runtime target/release/balaur
```

On Windows, pass the built `balaur.exe`. To play the standalone pack, run
`target/release/balaur play ../my-game.bpak` with that keyed executable.

For web, build the template with the same key. Extract the archive before
passing its directory to `--runtime`.

```sh
BALAUR_PACK_KEY="$(cat ../my-game/pack.key)" scripts/package_runtime.sh web
tar -xzf dist/balaur-runtime-web.tar.gz -C dist
cargo run -p balaur_cli -- export ../my-game --target web --runtime dist/balaur-runtime-web
```

For mobile, run the matching commands on a host with the platform SDK.

```sh
BALAUR_PACK_KEY="$(cat ../my-game/pack.key)" scripts/package_runtime.sh ios
tar -xzf dist/balaur-runtime-ios.tar.gz -C dist
cargo run -p balaur_cli -- export ../my-game --target ios --runtime dist/Balaur.app

BALAUR_PACK_KEY="$(cat ../my-game/pack.key)" scripts/package_runtime.sh android
tar -xzf dist/balaur-runtime-android.tar.gz -C dist
cargo run -p balaur_cli -- export ../my-game --target android --runtime dist/balaur-runtime-android
```

The browser editor needs a provisioned key
file and a matching template for a sealed web bundle.

## Balaur Cloud

On a Cloud deployment with matching templates, open the project's Targets
settings and choose pack encryption. Cloud supports Linux and Windows on x64 and
ARM64, universal macOS, iOS, Android and web. Android APK and AAB builds
use the same key when they belong to the same build. Off keeps exports plain. If the project explicitly
requests sealing, select a key or remove that request.

A key seals the default pack and every named pack that does not say
`seal = false`.

Custom key takes 128 hexadecimal digits. Leave the field blank to keep a
saved key. Random key generates one key per build, shared by its targets.
Cloud prepares a runtime copy for each export without compiling the engine.
Fresh masks change executable bytes even when a fixed key produces identical
pack bytes. Local exports still require the matching runtime described above.

Cloud reads saved settings when it queues a build. Sealed builds require a
complete runtime set and keep that set through retries. To play a sealed
web build, download it or publish it. The shared dashboard preview uses a
runtime without your key.

Use a separate key for each game. A player can compare a shipped game with
the stock template and recover the key. Never reuse a password or service
credential as a game key.

## How AES-SIV works

AES-SIV splits the project key into two 256-bit AES keys. The first computes a
16-byte authentication tag from the plaintext and its context. That tag is the
synthetic initialization vector used by the second key to encrypt the data.
On decryption, the runtime recomputes the tag and checks it before handing out
plaintext. [RFC 5297](https://www.rfc-editor.org/rfc/rfc5297.html#section-2.2)

Balaur opens one encrypted index at boot. It contains filenames, scene files,
the manifest, and script units. The runtime opens each regular asset on first
read. The pack version and asset path are inputs to its tag, so moving an
encrypted asset to a different path fails verification. The encrypted index
also records the expected tag, which rejects older versions at the same path.

The same key, content, and context produce identical ciphertext. That makes
sealed exports reproducible and lets someone comparing releases spot repeated
encrypted entries. Pack size stays visible.

## What sealing protects

Someone with only the `.bpak` needs the project key to list filenames or read
its contents. The runtime carries the key so the game can start offline.
Someone who controls the running game can recover decrypted content.
Files shipped beside the pack, including native-script libraries and web
shell files, sit outside pack encryption.

## Performance

Sealing adds work at export, at startup, and when each sealed asset is opened.
After its first verified read, a mapped asset's decrypted bytes stay cached in
memory and later reads skip decryption.

These are medians of 31 in-memory reads on an Apple Silicon development build.
Index times measure pack decoding. First asset reads include verification.
The measurements exclude disk I/O, full game startup, and browser delivery.

| Example | Plain index | Sealed index | Plain largest asset | Sealed largest asset |
| --- | ---: | ---: | ---: | ---: |
| `angrynerds` | 0.094 ms | 0.783 ms | | |
| `interface` | 0.115 ms | 1.161 ms | 0.319 ms | 2.475 ms |

`angrynerds` had no separately sealed asset in this comparison. See
[benchmark notes](../PLAN-protection.md#native-codec-measurements) for pack
sizes and the measurement setup.
