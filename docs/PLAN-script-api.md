# Plan: the script API

A review of the script API against Polyglot Pirates found its calls generic.
The game shows through in a few calls, a few jobs have two routes, and some
basics are missing, so scripts write them by hand. What is left is the
cleanup, what a call copies (steps 2 and 3), and two pieces that wait on a
choice. Vector operators are step 4 of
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
them, and `engine::function_costs` counts each engine call.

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
   built on it (`editor/scripts/form.bs`). Done: the forms write through the
   batch calls and hear their widgets through `events::listen`, and both calls
   are gone. `ui::edit` stays: it acts as the reader would. A widget that acts
   on the same value written again, as `scroll_offset` or a menu's `showing`
   may, is tested and given its own call if it needs one.
2. **Lists and maps read where they lie.** A call marked `reads` or
   `external` reads its strings in the script's memory; every other argument
   is still copied out before the call. `json::encode`, `toml::encode`, the
   `render::draw_*` lists and `scene::repeat`'s items each build a copy of a
   list or map. A call that changes a node is no candidate: it may announce
   the change, and the hook runs before the call returns. Done: those calls
   walk the list or map in place, and a budget test holds a list argument to
   what a number costs.
3. **A value passed between scripts as it is.** `node.call` and `node.emit`
   hand their values to the engine, which makes its own of them and writes
   those back for the script that hears: 296 and 189 call sites, most in
   Polyglot Pirates. Every unit of a project lives in one memory
   (`ARCHITECTURE.md`). Done: a value one script passes to another of the same
   instance is the same counted value, as it is in a direct call, so a list the
   hearer changes is the sender's list. A value that leaves the instance is
   still copied: into a recording, or between the editor's scripts and a
   game's.
4. **Numbers and dates in the locale's format.** `strings::tr` picks a plural
   form, but nothing writes a number or a date for a locale. Polyglot Pirates'
   `grouped` (`scripts/numbers.bs`) always puts a comma between thousands.
   Done: `strings` writes a number, a percentage and a date as the current
   locale writes them, from CLDR's data for the project's locales.
5. **The window as the game runs.** `[window] width`, `height` and `max_fps`
   apply on the next run, and nothing sets the title, the position or the
   monitor. An options screen cannot apply a resolution or a frame cap. Done:
   each changes while the game runs, through one route. `set_window_mode`
   follows the same route.

## Open questions

- **How a form hears its widgets** (step 1). `ui::write` calls
  `on_click(data, edit, node)` on a `target` it names, and the editor's forms
  pass `data` in 151 handlers. `events::listen` calls `on_<event>(payload,
  source)` and carries no `data`. Either a listen row takes `data`, or each
  handler reads what it needs from the source node.
- **Which route changes the window** (step 5): `settings::set` applied at
  once, or calls in `window`, but never both.
- **Whether a queued event shares its value** (step 3). A sender that
  changes a list after `emit` and before the event is heard would change
  what is heard. Copy a queued value once, or say that it is shared.
- **`node.call` has four `any` slots.** One list of arguments would hold any
  number; every caller moves.
- **Which crate holds the locale data** (step 4). ICU4X's formatters carry
  more than a phone or a page wants. A cut of CLDR for the project's locales
  may be enough. Measure both against `docs/PLAN-build-size.md`.
