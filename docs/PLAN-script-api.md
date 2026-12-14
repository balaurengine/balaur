# Plan: the script API

A review of the script API against Polyglot Pirates found its calls generic.
The game shows through in a few calls, a few jobs have two routes, and some
basics are missing, so scripts write them by hand. What is left is the one
step below. Vector operators are step 4 of
[PLAN-balaur-script.md](PLAN-balaur-script.md), and a `const` list its step 8.

One rule holds every step: a call takes one shape. Where a call would take two
kinds of argument, another function turns one into the other, as
`toml::parse` makes the table `scene::instantiate` takes.

Built so far: `device::set_network`; `toml::read`, `write` and `patch_file`
and `json::read` and `write`; `scene::instantiate_text`, `instantiate_file`
and `to_table`; `settings::merge`, `load` and `save`; JSON bodies and frames
in `http` and `websocket`; `encoding::url` and `from_url`; `random::order`
and `random::weighted`. The `bytes` type, and `fs::read_bytes` and
`write_bytes` with `append`. `time::date`, `utc_date`, `from_date`, `iso` and
`from_iso`. `image::decode`, `crop`, `resize`, `encode` and `free`, whose
pictures a sprite and `render::draw_texture_2d` draw. A transform's
`to_global`, `to_local`, `global_2d`, `global_3d`, `global_rotation` and
`set_global_rotation`, and `render::screen_ray`,
`world_to_screen`, `screen_to_world_2d` and `world_to_screen_2d`. A call
marked `reads` or `external` reads its string arguments where the script left
them, and `engine::function_costs` counts each engine call. A value one script
passes to another of the same instance through `node.call` is the same
counted value; `emit` copies it once as it queues it. `json::encode` writes
a list or map from where the script holds it: a 1000-row list allocates no
more than a number does. `strings::number`,
`percent` and `date` write as the locale in force does, from a CLDR 47 table
of 266 locales that `scripts/locale_formats.mjs` reads out of Node's ICU: it
adds 66 KB to a wasm where ICU4X's `icu_decimal` and `icu_datetime` added
748 KB. `events::listen` takes a `data` value it hands the handler.
`window::set_title`, `set_max_fps`, `set_size`, `set_position` and
`set_monitor` change the window from the next frame, and `window::monitors`
lists where it may go, over calls the kiss3d fork gained for them.

The editor and Polyglot Pirates were profiled over 100 frames at rest. The
editor made 20,991 `node.is_valid` and 20,592 `node.has_component` calls,
all from one loop; `scene::with_component` took them to 696 and 297. The game
made about two engine calls a frame on its home, map and language screens.
No call runs hundreds of times a frame, so none takes a list form yet.

A `call` row in `bindings` says whose method it calls. With no `target` it is
the row's own node, `%` is the root of the scene holding that node, and `^` is
the nearest node above whose script has the method. A row whose node has no
such method logs a warning, and `balaur check` reports it as
`row-calls-nothing`.

A script writes a form's controls. `Control` in
`editor/scripts/items/control.bs` runs on every control node of a form.
`write` lays a `ui::Control` record onto the widget's components with typed
property writes, and skips a record equal to the last one it wrote. `patch`
writes the rows it names and keeps them. `bind` writes the `call` rows for
`on_click`, `on_change` and `on_submit`. A handler is `method(value, control)`
with `control` typed as that class, and `control.data()` answers what the form
attached. `ui::write`, `ui::patch` and `widget/write.rs` are gone. `ui::Control`
stays an engine record of 77 fields, so every unit spells one type, and
`ui::edit` stays, since it acts as the reader would. Polyglot Pirates carries
the same file as `scripts/parts/control.bs`, which its `tools/sync_control.py`
writes from the editor's and checks against it.

`balaur check` warns with `untyped-call` on a `node.call("name", ...)` whose
target's script it can tell. That is a node at a path the caller reads, which
runs one script in every scene carrying the caller, or a method one script
alone in the project declares. The typed read, `let held: file::Class? =
node.script;`, reaches the same method with its types checked. Four calls by
name stay: one on the script's own node, which runs as a call of its own; an
`async` method, which a plain method can only start by name; a name several
classes share, on a node read out of a variable; and one made by a file under
`addons/` or `deps/`, which the project copies and does not edit.

Three changes under it hold for every script:

- `==` and `!=` on two optionals, or on two structs made of numbers, bools,
  nodes, strings and bytes, compare slot by slot and box nothing. One unchanged
  `write` ran 16 `any::#box`, 10 `any::#same` and 5 `any::#equals` calls before.
- `scene::set_components` puts a key it does not name back at its default when
  the keys it names already match. It left such a key in place before.
- A `patch_components` write of several keys is one write, so a component that
  checks two keys together reads both. A soft body's `kind` and `mesh` in one
  write were refused before, each key having been applied alone.

The list calls were profiled with `engine::function_costs` over the editor's
self-tests. At rest no frame makes one, and `toml::encode` ran 0 times. The
peak in a 20-frame window was 540 to 772 `render::draw_polyline_2d` calls and
335 to 346 `scene::repeat` calls. A `draw_polyline_2d` call took 1026 ns at 5
points, 6827 ns at 64 and 52092 ns at 512; a `scene::repeat` call took 4155 ns
at 8 items and 26916 ns at 64. Those time the whole call, the work and the
copy together, so no list call was rebuilt.

## Steps

1. **Time the control script on a quiet machine.**
   `crates/balaur_bench/benches/controls.rs` fills 100 controls through the
   script, once with nothing moved and once with a value moved in ten. At a load
   average of 12 to 15, before the comparison above, the script took 1.88 ms
   and 1.95 ms where `ui::write` took 0.73 ms and 0.54 ms. Every run since
   was at a load average above 80 and ranks nothing. Done: both rows timed at
   a load average under 4, and a fill slower than 0.73 ms profiled with
   `engine::function_costs`.

## Not planned

- **An addon for the control script.** It is one file with nothing private to
  it and no editor plugin, so a folder under `addons/` holds nothing more than
  the file does. An export compiles a project's own scripts and ships a nested
  project's as source, so the editor would run a second copy of a file kept
  under `editor/library`.

## Open questions

- **`node.call` has four `any` slots.** One list of arguments would hold any
  number; every caller moves.
