# One-click deploy

From a project to a plugged-in phone with the game on it, in one command.
`docs/PLAN-release.md` ships the engine; this ships a game.

[Forge](https://balaurengine.org/docs/forge) does the stores. It builds every
target from a push, signs each, and uploads to Google Play on the track a
project picks, App Store Connect and so TestFlight, Steam, and itch.io, from a
button per store or **Publish all**. It also hosts a web build at an address
the project claims. The uploads run `balaur-publish` (`docker/publish.sh`) in
the signing image. The engine gets no uploader, credential store or
`[deploy]` table of its own: a second one would be a second place to hold a
key. What Forge has left, its live store runs and the hosting domain, is in
its own `PLAN.md`.

## Steps

1. **A phone on the cable.** The debug export installed and started on a
   plugged-in phone: `adb install -r` for Android, `xcrun devicectl device
   install app` for an iPhone, and the emulator and the simulator the same
   way. A missing tool is named, with how to install it. The game's log comes
   back to the terminal and the Output panel. Done: an edit reaches a
   plugged-in Android phone and an iPhone in one command, and from the
   editor's Export sheet.

Not planned:

- Starting or publishing a Forge build from the engine or the editor. It would
  tie an MIT engine to a commercial service; Forge's `bin/forge-ship` starts a
  build from a shell, and its build page publishes one.
- App Store and Play production review, since a submission is a decision with
  a form attached. Consoles wait on the roadmap's console row.
