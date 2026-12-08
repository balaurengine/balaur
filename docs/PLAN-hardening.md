# Plan: hardening

The engine promises that the same inputs give the same bits everywhere, that
a bad file is an error and never a crash, and that CI proves both. These are
the gaps in that proof that were open, and the faults a run of every
example and editor state leaves.

All eight steps are done, which closes 0.2's last row. What stays out of
the plan on purpose is under "Not planned here".

## Steps

1. **Both halves of the C ABI.** `sizeof(BalaurApi)` is asserted in neither
   `crates/balaur_plugin/include/balaur_extension.h` nor
   `the_rust_types_match_the_committed_header` in
   `crates/balaur_plugin/tests/suite/c_extension.rs`, and the Rust side does
   not assert `BalaurMapRef` or `BalaurPayload`. Done: every struct the header
   declares is pinned on both sides.
2. **Behaviours no test holds.** A desync detected: every test in
   `crates/balaur_net/tests/suite/` and `crates/balaur_multiplayer/tests/`
   asserts `desync() == None`. Also `presets.toml` in a packed run, a second
   `scene.instantiate` of one file, and `settings::faults` with integer
   values. Done: a test for each.
3. **A WebSocket handshake with a deadline.** The client already gives up:
   `Deadline` in `crates/balaur_websocket/src/frames.rs` bounds the dial, the
   TLS and the upgrade, and `api.rs` tests a server that never answers. It
   does so with socket timeouts, a timed wait, where the deadline belongs to
   the main loop as a `balaur_core::wake::at` checked in `Connection::receive`
   and `pump_websocket_system`. `listener.rs` bounds nothing: a client that
   never sends its upgrade request holds its thread. Done: no timed wait in
   the handshake, a test whose server never answers sees `Connection` close
   with a reason, and a listener lets a silent client go.
4. **A bitmap font's page through an atlas grow.** A page's `region` in
   `balaur_text/src/lib.rs` is a fraction of the atlas side, and the atlas's
   `grow` halves every glyph slot's `uv` but no page's region, so a `.fnt`
   face drawn after the atlas doubles samples the wrong box. Done: a test
   grows the atlas under a placed page and draws its glyphs from the same
   pixels.
5. **The film by the sRGB curve.** The fork's resolve encodes the film with
   a 2.2 power (`balaur_render::film`'s `ENCODE_POWER`, `tonemap_ops.wgsl`)
   where a sampler decodes a texture by the sRGB curve, so a texel of 60 is
   drawn 62. A shader's `[params]` pass as written, never decoded; a hex
   colour there is an authored colour and is decoded as one, while a list of
   numbers stays numbers. Done: a texel and a hex param come back from the
   film as the bytes they hold. The committed pictures predate this and are
   kept as they are; `shaders` is the one this step moves.
6. **A phone's device facts by event.** `unheard` in
   `balaur_render/src/device.rs` asks every frame for iOS's dark mode, safe
   area and keyboard, and for Android's safe area and keyboard: winit drops
   `ContentRectChanged`, kiss3d keeps iOS's keyboard notification to
   itself, and only a view's own overrides hear iOS's safe area and dark
   mode. Done: each is asked only after the platform says it moved, as on a
   desktop.
7. **The monkey clicks widgets.** `scripts/plugins/monkey.bs` feeds the
   pointer through `input::set_mouse_down`, which reaches the viewport and
   the keys and no widget, since egui reads the window's own events. Done:
   it also calls `ui::click` on a random widget, with a link, a native file
   dialog and an export held back in such a run.
8. **The focus verbs tested.** `ui::focus_next`, `focus_previous`,
   `focus_up`, `focus_down`, `focus_left`, `focus_right`, `set_focus` and
   `clear_focus` are the only reach a script has to focus, and no test calls
   them from a script. Done: a test drives each from a script and reads
   `ui::focused_widget`.

## Not planned here

- **A GPU job.** CI runners have no adapter to render on, so a frame check
  would turn `main` red for no fault of the commit. `scripts/pictures.py`
  stays a run on the release Mac.
- **The night's runs on a schedule.** `scripts/e2e.sh`, `scripts/monkey.sh`
  and `scripts/soak.sh` stay runs by hand; `fuzz.yml` is the one scheduled
  workflow.
- **⌘Q on macOS asking first.** It leaves through AppKit's `terminate:`,
  which closes the windows without a close request, so `on_quit_requested`
  does not run. Routing it needs AppKit bindings beside winit's own; winit
  offers only turning its menu off, which takes Hide and Quit with it.
