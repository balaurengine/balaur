# Plan: the script API

A review of the script API against Polyglot Pirates found its calls generic.
The game shows through in a few calls, a few jobs have two routes, and some
basics are missing, so scripts write them by hand. What is left is the
cleanup, and what a call copies (step 2). Vector operators are step 4 of
[PLAN-balaur-script.md](PLAN-balaur-script.md).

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

## Steps

1. **`ui::write` and `ui::patch` go.** `scene::set_components` and
   `scene::patch_components` write a list of `{ node, component, values }`, and
   leave a value already held alone. `ui::write` does more than write: it maps
   a `ui::Control` record onto a widget's components and calls a script's
   method on `on_click`, `on_change` and `on_submit`
   (`crates/balaur_ui/src/widget/write.rs`, 693 lines). The editor's forms are
   built on it (`editor/scripts/form.bs`) and pass `data` to 151 handlers,
   which `events::listen` now carries. Two gaps stay: `ui::write` calls a
   handler in the frame the edit happens, and `events::listen` hears it at
   the next frame's top; and `set_components` finds a value already held by
   building the component's whole table, which `ui::write`'s memo skips. Done: the forms write through
   the batch calls and hear their widgets through `events::listen`, and both
   calls are gone. `ui::edit` stays: it acts as the reader would. A widget that acts
   on the same value written again, as `scroll_offset` or a menu's `showing`
   may, is tested and given its own call if it needs one.
2. **The other lists read where they lie.** `toml::encode`, the
   `render::draw_*` lists and `scene::repeat`'s items each build a copy of a
   list or map. A draw call is marked `draws`, and some `draws` calls change a
   node and announce it, so a draw list needs a mark of its own saying the
   call runs no script. `toml::encode` turns nodes into paths as it builds its
   table, so it would walk into that table rather than into text. Done: those
   calls walk their list, and `lent_lists.rs` holds each to what a number
   costs.

## Open questions

- **`node.call` has four `any` slots.** One list of arguments would hold any
  number; every caller moves.
