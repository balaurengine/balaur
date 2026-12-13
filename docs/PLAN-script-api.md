# Plan: the script API

A review of the script API against Polyglot Pirates found its calls generic.
The game shows through in the `image` module, a few jobs have two routes, and
some basics are missing, so scripts write them by hand. The cleanup comes
first, then what a call copies (steps 2 to 4), then the
missing pieces. Vector operators are step 4 of
[PLAN-balaur-script.md](PLAN-balaur-script.md).

One rule holds every step: a call takes one shape. Where a call would take two
kinds of argument, another function turns one into the other, as
`toml::parse` makes the table `scene::instantiate` takes.

Built so far: `device::set_network`; `toml::read`, `write` and `patch_file`
and `json::read` and `write`; `scene::instantiate_text`, `instantiate_file`
and `to_table`; `settings::merge`, `load` and `save`; JSON bodies and frames
in `http` and `websocket`; `encoding::url` and `from_url`; `random::order`
and `random::weighted`.

## Steps

1. **`ui::write` and `ui::patch` go.** `scene::set_components` and
   `scene::patch_components` write a list of `{ node, component, values }`, and
   leave a value already held alone. `ui::write` does more than write: it maps
   a `ui::Control` record onto a widget's components and calls a script's
   method on `on_click`, `on_change` and `on_submit`
   (`crates/balaur_ui/src/widget/write.rs`, 693 lines). The editor's forms are
   built on it (`editor/scripts/form.bs`). Done: the forms write through the
   batch calls and hear their widgets through `events::listen`, and both calls
   are gone. `ui::edit` stays: it acts as the reader would. A widget that acts
   on the same value written again, as `scroll_offset` or a menu's `showing`
   may, is tested and given its own call if it needs one.
2. **Arguments read where they lie.** An engine call copies each string, list
   and map argument out of the script's memory before it runs
   (`crates/balaur_bs/src/runtime/args.rs`), since a call may run script code
   that changes that memory. Most calls run none: `calls` is the one effect
   that may. The commonest copy is a string. `get_node` has 1,271 call sites in
   the editor and Polyglot Pirates, `log::warn` and `log::info` 1,351, and
   `strings::tr` 397. Done: a call that runs no script code reads its strings,
   lists and maps in the script's memory, where the script engine lends that
   memory as one slice (`memory_bytes`). `json::encode`, `toml::encode`,
   `strings::tr`, the `render::draw_*` lists and `scene::repeat`'s items are
   read this way. A budget test holds what a call with a string argument costs.
3. **A value passed between scripts as it is.** `node.call` and `node.emit`
   hand their values to the engine, which makes its own of them and writes
   those back for the script that hears: 296 and 189 call sites, most in
   Polyglot Pirates. Every unit of a project lives in one memory
   (`ARCHITECTURE.md`). Done: a value one script passes to another of the same
   instance is the same counted value, as it is in a direct call, so a list the
   hearer changes is the sender's list. A value that leaves the instance is
   still copied: into a recording, or between the editor's scripts and a
   game's.
4. **A packed byte type.** Bytes are an `[int]` in `ui::picture`,
   `image::encode`, `encoding::base64`, `websocket::send_bytes` and `http`'s
   `body_bytes`. A list holds 8 bytes an element, and the engine makes one
   value of each. A 3 MB photo is 24 MB in the script, and a file of about 32
   MB is the whole 256 MiB a script may hold. Done: a `bytes` type holds one
   byte an element, and the engine reads and writes one as a block. Every call
   that takes or gives bytes takes or gives `bytes`, `[int]` stays a list of
   ints, and `docs/language/` has the type's page.
5. **Bytes in files.** `fs::read` answers text and `fs::write` takes text, so
    a binary save or a picked photo cannot be read or written. Done:
    `fs::read_bytes` and `fs::write_bytes` over step 4's `bytes`, each with an
    `_async` twin, and an append option on the writes.
6. **Dates.** The engine gives `unix_time`, `utc_offset` and `time_zone`.
    Polyglot Pirates' `calendar.bs` builds about 25 functions over them:
    `parse_iso`, `iso_date`, `day_of`, `monday_of`. Done: `time` answers a unix
    time's date in the player's zone (year, month, day, weekday, hour, minute,
    second) and turns a date back into a unix time. It reads and writes ISO
    8601, and the game's own copies go.
7. **Numbers and dates in the locale's format.** `strings::tr` picks a plural
    form, but nothing writes a number or a date for a locale. Polyglot Pirates'
    `grouped` (`scripts/numbers.bs`) always puts a comma between thousands.
    Done: `strings` writes a number, a percentage and a date as the current
    locale writes them, from CLDR's data for the project's locales.
8. **Images, step by step.** `image::encode` and `ui::picture` do one job:
    they prepare a picked photo for an upload. Done: `image` decodes bytes to a
    picture with its `width` and `height`, and crops, resizes and encodes it,
    each its own call. A picture made from bytes is drawn by a `sprite` and
    `render::draw_texture_2d` as well as by a widget.
9. **The window as the game runs.** `[window] width`, `height` and `max_fps`
    apply on the next run, and nothing sets the title, the position or the
    monitor. An options screen cannot apply a resolution or a frame cap. Done:
    each changes while the game runs, through one route. `set_window_mode`
    follows the same route.
10. **Points between spaces.** A transform answers `global_position`,
    `global_rotation_euler`, `global_scale`, `look_at` and
    `set_global_position`. Only the mouse has a point in the world
    (`render::mouse_world_2d`, `render::mouse_ray`). Done: a transform turns a
    point between local and world space, reads its world transform as a
    `Transform2d` or `Transform3d`, and reads and sets its world rotation as a
    `quat::Quat`. The component keeps `rotation_euler` as its one key. `render`
    turns any screen point into the world, 2D and 3D, and a world point back
    onto the screen. The two mouse calls go: the general ones take
    `input::mouse_position()`.
11. **Batches where scripts call in a loop.** `engine::function_costs` counts
    each engine call a run makes. Candidates are the per-node writes and reads
    a script makes for every row or every body each frame: `set_visible`,
    `set_tint`, `set_z_index`, the transform's methods, `component_property`
    and a body's velocities. Done: the editor and Polyglot Pirates are each
    profiled on a busy screen. A call made hundreds of times a frame takes a
    list in place of its single form, as `scene::set_components` does, and the
    single form goes.

## Open questions

- **How a form hears its widgets** (step 1). `ui::write` calls
  `on_click(data, edit, node)` on a `target` it names, and the editor's forms
  pass `data` in 151 handlers. `events::listen` calls `on_<event>(payload,
  source)` and carries no `data`. Either a listen row takes `data`, or each
  handler reads what it needs from the source node.
- **Which route changes the window** (step 9): `settings::set` applied at
  once, or calls in `window`, but never both.
- **Whether a queued event shares its value** (step 3). A sender that
  changes a list after `emit` and before the event is heard would change
  what is heard. Copy a queued value once, or say that it is shared.
- **`node.call` has four `any` slots.** One list of arguments would hold any
  number; every caller moves.
- **Which crate holds the locale data** (step 7). ICU4X's formatters carry
  more than a phone or a page wants. A cut of CLDR for the project's locales
  may be enough. Measure both against `docs/PLAN-build-size.md`.
