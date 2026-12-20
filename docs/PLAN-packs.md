# Plan: named export packs

An export writes one default pack and any number of named ones, each under
`[export.packs.<name>]`. They are built for every target: what each key does is
in the site's shipping page and in [sealed-packs.md](manual/sealed-packs.md),
a pack's states are in [LIFECYCLE.md](LIFECYCLE.md#a-named-pack), and the code
is `balaur_core::packs` and `balaur_project::packing::split`. This is what is
left.

## Still to do

1. **A Cloud build of every target.** Balaur Cloud seals and moves every pack
   the default one lists (`Forge.SealedExport`). It builds with a released
   engine, so this runs after the first one that has `[export.packs]`. Ends
   with: one sealed and one plain pack in a Cloud build of each target.
2. **What the stores send.** Google Play patches file by file. Apple says an
   update holds only what changed, and not whether a changed file is sent
   whole. Ends with: the size a store reports for Polyglot Pirates with one
   pack and with two, and for an update that changes one script.
3. **A script's literal path.** An asset a script names can sit in a pack that
   is not `"start"`, and the read is then nil with an error in the log.
   `balaur check` could warn where no `packs::load` comes before it, if that
   can be told without false alarms.

## What it saves

Polyglot Pirates on 2026-12-20, its scripts and scenes sealed, each file
through `gzip`:

| | Default pack | Content pack | Together |
| --- | --- | --- | --- |
| One pack, sealed | 182,182,266 B | none | 182,182,266 B |
| Two, the content plain | 39,443,036 B | 31,305,531 B | 70,748,567 B |

An update that changes one script changes the default pack, and the content
pack stays the same file to the byte, with the same project key or a new one.

## Not planned here

- **Scripts and scenes in a named pack.** They share the project unit. A game
  that adds levels after release needs it, and it is a plan of its own.
- **Packs that are not in the install.** Google's asset packs are step 5 of
  [PLAN-google.md](PLAN-google.md), and Apple has its own. Each would be one
  more place a pack's file comes from, behind the same `load`.
- **Letting a pack go.** On a device a pack is mapped, so what the game does
  not read is not in memory. The web holds what it fetched.
- **Compression before sealing.** It would shrink a sealed download and end
  reading a file in place. Leaving large content plain costs neither.
- **Mods and patches.** Neither replaces a file another pack holds.
