//! The prose beside every engine op: one `module_doc` and one `describe` per
//! module, which is what the generated reference and the editor's Docs dock
//! render. Kept apart from the table that names the ops.

use crate::engine::Engine;
use crate::vocabulary::keys;
use crate::vocabulary::words;

pub(crate) fn document_engine(m: &mut balaur_script::Module<Engine>) {
    m.module_doc(
        "The running app: command-line `args`, `user_data_directory`, loaded `plugins` and `quit`. The clock is `time`'s.",
    );
    m.records(&[
        (
            "Target",
            "{ os: string, web: bool, mobile: bool, touchscreen: bool, editor: bool, dev: bool }",
            "Where the app runs: the operating system and the kind of build.",
        ),
        (
            "Stages",
            "{ first: float, pre_update: float, update: float, fixed_update: float, post_update: float, scene_sync: float, render: float, last: float }",
            "Seconds each stage of the last frame cost, one field a stage in the order a frame runs them.",
        ),
        (
            "Timings",
            "{ frame: float, wall: float, cpu: float, cost: float, fixed_steps: int, stages: Stages, spans: [Span] }",
            "What the last frame cost, in seconds, with the spans plugins measured summed by name. `cost` is the whole of the frame before, as `frame_stats` counts it: under a window its render and UI pass are filed after this tick ran, so the newest whole one is a frame back. `cpu` is the time every thread of the process spent since the frame before, 0 where the platform does not say: against `wall`, how many cores it kept busy.",
        ),
        (
            "Memory",
            "{ used: int, peak: int?, left: int?, graphics: int?, files: int? }",
            "What the process holds, in bytes: `used` now (the footprint on Apple, which is what ends an iOS app; the resident set elsewhere), the `peak` since it started, what is `left` before the OS ends it (iOS), the `graphics` part of `used` (Apple), and the part of `used` that is `files` mapped in and memory shared with other processes, which the OS drops and reads again at need (Linux and Android). A field the platform does not say is nil.",
        ),
        (
            "Span",
            "{ name: string, seconds: float }",
            "What one named span a plugin measured cost: in the last frame, or summed over a stretch of them.",
        ),
        (
            "FrameStats",
            "{ frames: int, periods: int, seconds: float, total: float, longest: float, buckets: [int], bounds: [float], cpu: float, fixed_steps: int, stages: Stages, spans: [Span], asked: [Asked] }",
            "The frames since the last read: how many, the `periods` of frames drawn back to back, the wall `seconds` the stretch covered, their `total` and `longest` cost in seconds, and how many fell into each bucket of `bounds`. Then what they were made of, each summed over the stretch as `timings` says it for one frame: the process's `cpu`, the `fixed_steps` run, every stage and every span by name. Those four count from the first read on, so the first stretch read has none. `asked` is why the frames ran, under `[window] low_processor`.",
        ),
        (
            "Asked",
            "{ name: string, frames: int }",
            "How many frames of a stretch one reason asked for; a frame several asked for counts under each. `input` is the window's, `wake` work finished on another thread or a line logged, `always` a loop that never sleeps, `settle` the step after the last thing pending, a name starting `ui` the UI's (`ui request`, `ui written`, `ui theme`, `ui repaint`), and any other the subsystem with work only frames finish: `task`, `timer`, `animation`, `audio`, `physics`, `particles`, `multiplayer`, `replay`, `preload`.",
        ),
        (
            "BootPhase",
            "{ name: string, seconds: float }",
            "One phase of the boot and the seconds it took.",
        ),
        (
            "Device",
            "{ os_version: string?, model: string?, arch: string, cores: int?, performance_cores: int?, memory: int? }",
            "The machine the run is on, as its OS says; a field it does not say is nil.",
        ),
        (
            "Build",
            "{ version: string, build: string?, commit: string?, target: string?, scripts: string? }",
            "The engine build that is running and the export target of the game it plays; each field it does not know is nil.",
        ),
        (
            "ScriptCost",
            "{ path: string, calls: int, instructions: int }",
            "What one script has cost since profiling started, in calls and statements run.",
        ),
        (
            "FunctionCost",
            "{ function: string, calls: int, instructions: int }",
            "What one function has cost since profiling started, in calls and its own statements.",
        ),
    ]);
    m.describe(&[
        ("timings", &[], "() -> Timings?", "What the last frame cost, in seconds: `{ frame, wall, cpu, cost, fixed_steps, stages, spans }`. Presentation only: branching a `fixed_update` on wall time desyncs, and nothing records it."),
        ("memory", &[], "() -> Memory?", "What the process holds now, in bytes, read from the OS at the call: a system call, so read it every few seconds, not every frame. Nil on the web. Presentation only, like `timings`: nothing records it."),
        ("frame_stats", &[], "() -> FrameStats?", "What the frames since the last call cost, then a fresh count: read it once a stretch, not every frame. A frame's cost is the loop's own work for it, from the tick through the scene mirrored, the UI pass and the render call, the wait for a free swapchain image included; a run with no window counts the tick. `buckets` has one more entry than `bounds`, the upper edge of each in seconds but the last's: 1/120, 1/60, 1/30, 0.05, 0.1, 0.25 and 0.5. A period ends at an idle wait over 50 ms, and one still running when read counts in the next stretch too. Presentation only, like `timings`."),
        ("frame_cost", &[], "() -> float?", "The last frame's whole cost in seconds, as `frame_stats` counts it, or nil in a run that counts no frames: what a script reads every frame without building `timings`. Presentation only, like `timings`."),
        ("frame_wall", &[], "() -> float", "The wall time from the frame before the last to it, in seconds, as the window's loop measured it; zero under a driver that reports none. Presentation only, like `timings`."),
        (crate::outside::BOOT_PHASES, &[], "() -> [BootPhase]", "The boot by phase, in the order they ran, each `{ name, seconds }`: what `--timings` prints under `boot`. A run that draws ends with `to first frame`, the process's start to its first picture, once that is on the screen; empty where the tool that started the run timed nothing. A replay answers the boot its recording read."),
        (crate::outside::DEVICE, &[], "() -> Device", "The machine: `os_version` (`15.2` on macOS and iOS, `10.0.26100` on Windows, `14` on Android, the distribution's name and version on Linux), the `model` id (`Mac15,8`, `iPhone16,1`, `Google Pixel 8`, a PC's firmware product name), the CPU `arch` this build runs as, its logical `cores` and `performance_cores`, and its physical `memory` in bytes. A page says only its cores and the browser's rounded memory. Read from the OS at the call; a replay answers the machine its recording read. The GPU is `window::gpu`."),
        (keys::BUILD, &[], "() -> Build", "The running engine and what it plays: its `version`, the `build` id (`v0.1.0`, `nightly-<sha>`) and the `commit` hash it was packaged from, nil for an engine built from source; and the `target` the game was exported for (`macos-universal`, `windows-x64`, `ios`, `android`, `web`), nil for a run from the sources; and what runs its `scripts` (`native`, `wasmtime`, `wasmi`, `browser`), nil before they first run."),
        ("set_script_profiling", &[], "(on: bool)", "Start or stop counting what each script costs. Turning it on clears the tally; on from off, or off from on, rebuilds every Balaur Script file between frames, with counters or without, carrying its fields across."),
        ("script_costs", &[], "() -> [ScriptCost]", "What each script has cost since `set_script_profiling(true)`, dearest first: a list of `{ path, calls, instructions }`, `calls` the engine's calls into it. A file counts the statements it ran: not seconds, so the number is the same on every machine."),
        ("function_costs", &[], "() -> [FunctionCost]", "What each function has cost since `set_script_profiling(true)`, dearest first: a list of `{ function, calls, instructions }`, a function's own statements without its callees'. A function of a module two files use counts once for the two. Each engine function the scripts called is a row too, named by its key (`node.set_visible`), with its calls and no instructions."),
        ("set_paused", &[], "(on: bool)", "Pause or resume the game. Every node whose `process` mode is `pausable` stops ticking, physics holds both worlds, and the frame loop keeps drawing; an `always` subtree is what a pause menu runs in. Every script's `on_paused_changed(bool)` follows, the ones the pause just stopped included."),
        (words::functions::PAUSED, &[], "() -> bool", "Whether the game is paused."),
        (words::functions::QUIT, &[], "(code: int?)", "Ask the app to shut down; the frame in flight still finishes, and the process exits with `code`, 0 when left out."),
        (words::functions::HOLD_QUIT, &[], "()", "Keep the app open through the window's close being asked for now: called from `on_quit_requested`, so a script can ask about unsaved work and call `quit` once it has the answer. Anywhere else it does nothing."),
        ("args", &[], "() -> [string]", "The command-line arguments the app was started with, empty when it was given none."),
        (words::functions::SET_CONTENT_ROOT, &[], "(root: string)", "Play the content of the project at `root`: its `strings/` catalogues and its `fonts/` are read from there, and the subtree `debugger.set_scope` names draws in them. For a host running a project other than its own: the editor, whose own root has neither. An empty string plays the project's own again."),
        ("environment", &[], "(name: string) -> string?", "An environment variable's value, nil when it is unset. Nil on the web, which has none. Outside the simulation, like `args`: a replay does not record it."),
        (words::functions::RELOAD_SCRIPTS, &[], "(keys: [string]) -> string", "Recompile scripts by their project-relative keys in one build, however many there are, for a tool editing files outside the watched root; answers what kept them from compiling, empty when they did."),
        (words::functions::WATCH, &[], "(directory: string, extensions: [string]) -> bool", "Follow a directory outside the project the way a run follows the project: a script loaded from it hot reloads when its file changes, and with no `extensions` every other file reloads as the project's own content does. A script hears each burst of changes once with `events::listen(this.node, \"files_changed\")`, as `on_files_changed(paths)`, each path spelled from `directory` and with one of `extensions`, or any file when that is empty. A run hears its own project's files the same way, by project-relative path, every file but its scripts and those under a dot folder. An empty list is more than the watcher could name, so what is held has to be checked again. Answers false where nothing can be followed: a pack, a browser, a run with watching off, as `balaur run --headless` and `--offscreen` are without `--watch`. The directory has to be one `fs` may reach."),
        ("user_data_directory", &[], "() -> string", "A writable per-user directory for saves and settings, created on first call and named after the project. A game the editor plays answers with its own, the folder it has when run alone."),
        (words::functions::USER_DATA_DIRECTORY_OF, &[], "(project: string) -> string", "The user data directory a project of that name has, not created: where a tool finds another game's saves and logs."),
        ("open_url", &[], "(url: string)", "Open an http, https or mailto URL in whatever the player browses with: an opener on a desktop, a new tab on the web, the browser on a phone. An effect on the world outside the game: never recorded, and it does nothing while a recording plays."),
        ("reveal", &[], "(path: string)", "Show a file or directory in the system file manager, selected where the platform can. Desktops only: neither a browser tab nor a phone has a file manager to ask. Never recorded, like `open_url`."),
        ("plugins", &[], "() -> [string]", "Every plugin this build loaded, named, in load order."),
        ("plugin_version", &[], "(name: string) -> string?", "The version of one loaded plugin, or nil when it did not load: how a game shipped without `http` says so rather than call into a module that is not there."),
        (words::TARGET, &[], "() -> Target", "Where this runs: `{ os, web, mobile, touchscreen, editor, dev }`, `dev` being a run from the sources rather than an exported pack. Recorded in a session's header, so a replay on another machine answers as the original did."),
        (words::functions::DEVICE_ID, &[], "() -> string", "One id per install, made on first use and kept in the user directory: what a device login sends. Recorded with the session."),
        ("focused", &[], "() -> bool", "Whether the window is in front of the player this tick; every script's `on_focused_changed(bool)` is called when it changes. True with no window."),
        ("dark_mode", &[], "() -> bool", "Whether the system is in dark mode this tick; every script's `on_dark_mode_changed(bool)` is called when it changes. False where nothing says."),
        (crate::facts::PREFERS_REDUCED_MOTION, &[], "() -> bool", "Whether the player asked the system to reduce motion this tick, as CSS's `prefers-reduced-motion: reduce`: macOS's and iOS's Reduce Motion, Android's Remove animations, Windows' Show animations off, GNOME's animations off, a browser's media query. Every script's `on_prefers_reduced_motion_changed(bool)` is called when it changes. False where nothing says; a test names it in the file `BALAUR_STAND_INS` names, `\"engine.prefers_reduced_motion\": \"reduce\"` or `\"no-preference\"`."),
    ]);
}

pub(crate) fn document_time(m: &mut balaur_script::Module<Engine>) {
    m.module_doc(
        "The clock: the game's own seconds and frames, how fast they run, the wall clock with the player's time zone, and calendar dates.",
    );
    m.records(&[(
        "Date",
        "{ year: int, month: int, day: int, weekday: int, hour: int, minute: int, second: int, offset: int }",
        "A moment on a calendar: `month` from 1, `weekday` from 1 for Monday to 7 for Sunday, and `offset` the seconds its zone is east of UTC.",
    )]);
    m.describe(&[
        (words::functions::ELAPSED, &[], "() -> float", "Seconds of engine time since the app started, accumulated as a float."),
        ("delta", &[], "() -> float", "Seconds the frame in progress covers, the same number a system is handed."),
        (keys::TICK, &[], "() -> int", "Which frame this is, counted whole: what simulation code branches on instead of `elapsed`."),
        ("tick_hz", &[], "() -> int", "How many fixed steps a second this run takes, from `[time] tick_hz`. 60 unless the project says otherwise."),
        (words::functions::SET_SCALE, &[], "(scale: float)", "Multiply wall-clock time before the simulation is owed it: 0.5 is slow motion, 2.0 fast forward, each still whole fixed steps. Zero stops time without stopping a single node. A replay and a networked session drive by tick and ignore it."),
        (words::functions::SCALE, &[], "() -> float", "What time is being multiplied by; 1.0 is real time."),
        ("unix_time", &[], "() -> float", "The wall clock at the top of this tick, in seconds since 1970. Read once per frame and recorded, so a replay sees the time the recording saw. A tool's own script, on a node outside the subtree `debugger::set_scope` names, reads the machine's clock, which a replay does not feed."),
        ("utc_offset", &[], "(at: float) -> int", "How far the player's time zone is from UTC at `at` (seconds since 1970), in seconds east, daylight saving included: `unix_time() + utc_offset(t)` is what their clock says of `t`. 0 where the platform says nothing. Read from the system, never recorded."),
        (words::functions::DATE, &[], "(at: float) -> Date", "The date and time `at` (seconds since 1970) falls on in the player's zone, daylight saving included, as `utc_offset(at)` puts it."),
        (words::functions::UTC_DATE, &[], "(at: float) -> Date", "The date and time `at` (seconds since 1970) falls on in UTC, its `offset` 0."),
        (words::functions::FROM_DATE, &[], "(date: Date) -> float", "The seconds since 1970 of `date` in the zone its `offset` names; `weekday` is not read. A month or a day past its end rolls over, so `month + 1` with `day` 1 is the next month's first."),
        (words::functions::ISO, &[], "(at: float) -> string", "`at` (seconds since 1970) as an ISO 8601 time in UTC, to the second: `2026-12-13T14:42:32Z`."),
        (words::functions::FROM_ISO, &[], "(text: string) -> float?", "The seconds since 1970 of an ISO 8601 date (`2026-12-13`) or date and time, with a fraction and a zone if it has them; a time without a zone is UTC. Nil for anything else."),
        (crate::facts::TIME_ZONE, &[], "() -> string?", "The player's time zone by its IANA name, as `Europe/Madrid`: what a server that keeps a zone by name is sent. macOS's and iOS's system zone, Android's setting, Windows' zone as CLDR names it, a Linux's `TZ` or `/etc/localtime`, a page's `Intl` zone. Nil where the platform names none. Read from the system on each call, never recorded, and no hook says it changed: read it when it is needed. A test names it in the file `BALAUR_STAND_INS` names, `\"time.time_zone\": \"Europe/Madrid\"`."),
    ]);
}

pub(crate) fn document_hash(m: &mut balaur_script::Module<Engine>) {
    m.module_doc("SHA-256 content hashes of files and strings.");
    m.describe(&[
        (words::functions::SHA256_FILE, &[], "(path: string) -> string", "The SHA-256 of a file as lowercase hex, read through the project's file roots; an absolute path is read as given."),
        (words::functions::SHA256_FILE_ASYNC, &[], "(path: string) -> int", "`sha256_file` on a worker where the files are the disk, and `task::wait` on the token answers it on the first tick after it is done, as for `json::parse_async`. A file that cannot be read answers `{ kind: \"error\", error }`."),
        (words::functions::SHA256_TEXT, &[], "(text: string) -> string", "The SHA-256 of a string as lowercase hex."),
        (words::functions::SHA256_TEXT_ASYNC, &[], "(text: string) -> int", "`sha256_text` on a worker, and `task::wait` on the token answers it on the first tick after it is done, as for `json::parse_async`."),
    ]);
}

pub(crate) fn document_scene(m: &mut balaur_script::Module<Engine>) {
    m.module_doc(
        "The node tree: its root, lookup by path and instancing, plus the component vocabulary an editor's palette lists.",
    );
    m.records(&[
        (
            "Warning",
            "{ component: string, property: string?, message: string }",
            "Something off about a node's component, or about one of its properties.",
        ),
        (
            "Variable",
            "{ name: string, type: string, value: any }",
            "A scene variable: its name, declared type and current value.",
        ),
        (
            "ComponentWrite",
            "{ node: node, component: string, values: any }",
            "One write `set_components`, `patch_components` or `try_patch_components` makes: the node, the component, and its values by property name.",
        ),
        (
            "InstantiateOptions",
            "{ scripts: bool?, root: string? }",
            "How the `instantiate` calls build: `scripts: false` names each node's script without running it, and `root` is the project a table or text names its files from.",
        ),
        (
            "RepeatItem",
            "{ key: string, scene: string }",
            "One item `repeat` keeps a node for: the key that tells it from the others, and the scene file its node is an instance of.",
        ),
        (
            "ToTomlOptions",
            "{ root: string? }",
            "The project whose root `to_toml` and `to_table` write every path under, as it spells it.",
        ),
        (
            "SwitchOptions",
            "{ fade: float?, under: node? }",
            "Seconds of crossover a `switch` fades through, and the node it switches the scene under: the tree's root when nil.",
        ),
        (
            "Change",
            "{ node: node, kind: string, id: string, component: string?, properties: any, parent: string?, place: int?, was: any }",
            "One kept change: the node, its stable id and the `kind` of change, the `component` and `properties` written or the `parent` and `place` moved to, and `was`, what it replaced.",
        ),
    ]);
    m.describe(&[
        (words::functions::ROOT, &[], "() -> node", "The tree's root node."),
        ("node_by_id", &[], "(id: string, under: node?) -> node?", "The node carrying a stable id, which survives the rename and the reparent a path does not; nil when nothing carries it. `under` bounds the search to one subtree, for a tool holding more than one tree."),
        ("with_component", &[], "(component: string) -> [node]", "Every node carrying the named component, in tree order. What a script asks instead of walking the tree itself."),
        ("tagged", &[], "(tag: string) -> [node]", "Every node filed under a tag, in tree order; what a scene's `tags` key and `node.add_tag` feed."),
        ("node_count", &[], "() -> int", "How many nodes are alive, every scene's: what a page's size costs, read without walking the tree."),
        (words::functions::INSTANTIATE, &[], "(table: any, parent: node?, opts: InstantiateOptions?)", "Build a scene document under a parent from its table, as `toml::read` reads a scene file, with no text written or parsed on the way. `scripts: false` names each node's script without running it; `root` is the project the table names its files from, when it is not this one, and every path is made absolute against it; under a node of the content the engine plays, that project is the default."),
        (words::functions::INSTANTIATE_TEXT, &[], "(text: string, parent: node?, opts: InstantiateOptions?)", "`instantiate` from a scene document's TOML text."),
        (words::functions::INSTANTIATE_TEXT_ASYNC, &[], "(text: string, parent: node?, opts: InstantiateOptions?) -> int", "`instantiate_text` with the text parsed on a worker: `task::wait` on the token answers nil on the first tick after it is built, or `{ kind: \"error\", error }`. A replay builds it on the tick the recording did."),
        (words::functions::INSTANTIATE_FILE, &[], "(path: string, parent: node?, opts: InstantiateOptions?)", "`instantiate` from a scene file, read as a prefab is: from the pack in a packed run, and its paths named from the root it lies under, so it takes no `root`."),
        (words::functions::INSTANTIATE_FILE_ASYNC, &[], "(path: string, parent: node?, opts: InstantiateOptions?) -> int", "`instantiate_file` with the file read and parsed on a worker, as for `instantiate_text_async`."),
        (words::functions::TO_TOML, &[], "(root: node, opts: ToTomlOptions?) -> string", "The scene under a node, that node its root, as a scene file's text: what `instantiate_text` builds again. Each component is what was asked of it, a prefab's nodes are their instance's `overrides`, and `root` writes every path under that project's root as it spells it."),
        (words::functions::TO_TABLE, &[], "(root: node, opts: ToTomlOptions?) -> map", "What `to_toml` writes, as the table `instantiate` builds again, with no text written on the way."),
        (words::functions::SET_COMPONENTS, &[], "(writes: [ComponentWrite])", "Give each write's node its component whole, in the list's order: the values over the component's schema defaults, every property left out back at its default, the component added where the node lacks it. A component already holding all of it is left alone. A script keeping its list in a field changes the `values` maps in place and passes the same list again. A script hears every write to the scene with `events::listen(this.node, \"changed\")`, as `on_changed(entries)` at the top of the next frame."),
        (words::functions::PATCH_COMPONENTS, &[], "(writes: [ComponentWrite]) -> bool", "Change the properties each write names, in the list's order, and leave the rest where they were; a property already holding its value is left alone. On a node without the component this adds it, the schema defaults being what it holds. Answers whether every component took its values: one it refuses goes to the log with its reason, and the rest are still written. A component or property nothing has, or a node that is gone, is an error."),
        (words::functions::TRY_PATCH_COMPONENTS, &[], "(writes: [ComponentWrite]) -> bool", "`patch_components` for values a person is still typing: one a component refuses is not logged. Its reason is among the node's `warnings` until a write to that component lands, for the caller to show."),
        (words::functions::REPEAT, &[], "(host: node, items: [RepeatItem]) -> [node]", "One instance of each item's scene file under `host`, in the items' order after the host's other children, and the instance's root for each. An instance is kept from call to call: the same key keeps its node, a new key takes a spare of the same scene, and an instance no item asks for is hidden, not freed, so a list asked for every pass builds only when it grows. Each root is named for its item's `key`, so a binding row handing over the node says which item it is; a spare is named `spare0`, `spare1` and on. An instance's stable ids are the file's under `<host id>/<n>/`, as a prefab instance's are. A scene file with more than one root is an error, as are two items sharing a key and a key that is empty or holds a `/`."),
        (words::functions::REPEAT_ASYNC, &[], "(host: node, items: [RepeatItem]) -> int", "`repeat` a slice a tick: the instances the host lacks are built hidden, as many a tick as fit in half of one, and `task::wait` on the token answers the nodes `repeat` answers once the last is built. A list `repeat` refuses is an error in the call; a replay builds as many each tick as the recording did."),
        ("attach_scripts", &[], "(root: node)", "Run every script the nodes under a node name, children first: what starts a scene built with `scripts: false`."),
        ("keep_changes", &[], "(root: node?)", "Keep every change under a node as it happens, each with what it replaced, until `take_changes` hands them over; nil stops, and what was kept goes. An editor's undo, which the `changed` event serves a frame late and merged."),
        ("take_changes", &[], "() -> [Change]", "The changes kept since the last take, oldest first, emptying the list: `{ node, kind, id }` with `kind` one of `component` (`component`, `properties`, `was`: the table asked before), `attached`, `removed` (`was`), `added` (`parent`), `freed` (`parent`, `place`, `was`: the subtree as scene text), `renamed` (`was`), `moved` (`parent`, `was`: `{ parent, place }`), `script` (`was`: `{ source, props }`, nil for none) and `keys` (`was`: every one of the node's own keys, `visible` to `tags`). Parents are stable ids, so a change outlives the nodes it names."),
        ("component_types", &[], "() -> [string]", "The names of every registered component type, not the components on any node."),
        ("component_tags", &[], "(name: string) -> [string]?", "The facets a component type is filed under, for filtering a palette; nil for a name nothing registered."),
        ("component_expects", &[], "(name: string) -> [string]?", "The components a component type needs something from, for ordering or grouping its sections; nil for a name nothing registered."),
        ("component_schema", &[], "(name: string) -> map?", "A component type's property schema as a table, its properties in the order it writes them; nil for a name nothing registered."),
        ("component_properties", &[], "(name: string, params: any) -> map?", "What a component's `apply` would receive for `params`: the schema's defaults with a partial table merged over them. This is how a tool compares two spellings of the same component."),
        ("warnings", &[], "(node: node) -> [Warning]", "What is off about the node, as `{ component, property, message }`: a component missing one it expects, a write its component refused, and what a component says of itself. `property` is nil for the whole component; advisory only."),
        ("variable", &[], "(name: string) -> any", "A scene variable's value, or nil for a name nothing declared. A scene declares them under `[variables]`."),
        ("set_variable", &[], "(name: string, value: any)", "Write a scene variable, coerced to the type it was declared with. Every node declaring `on_variable_changed` hears about it at the end of the tick; writing the value it already holds says nothing."),
        ("variables", &[], "() -> [Variable]", "Every declared variable as `{ name, type, value }`, in name order."),
        ("switch", &[], "(path: string, options: SwitchOptions?)", "Go to another scene at the end of this tick, so a script asking inside `update` is not moving the tree it runs in. The scene the last switch built under `under` is freed, each of its scripts' `on_free` running, and `path` is built there new, every `init` running: a visit always starts fresh, and a switch to the file already there is a reset. `under` is the tree's root when nil, where the main scene stands; only that scene's own root goes, so a node a script made beside it under the same parent stays and keeps running. `fade` is seconds of crossover: the old scene's root fades out to the clear colour over the first half, the switch happens, and the new one fades in over the second. A scene `preload` warmed builds from its caches; one it did not is read on the frame."),
        (words::CURRENT, &[], "(under: node?) -> node", "The root of the scene the last `switch`, or the run's start, built under a node, the tree's root when nil; no node while none stands there."),
        (words::functions::PRELOAD, &[], "(path: string)", "Ready a scene before a switch to it: its file and every prefab under it read and parsed now, the pictures they name decoding on a worker thread, and the script files they attach built or read one a frame. No node is built and nothing in the world changes, so a replay that never preloaded builds the same world. An error when a file does not read or parse, said now rather than at the switch."),
        (words::functions::PRELOADED, &[], "(path: string) -> bool", "Whether a scene `preload` readied is ready to show: its file and every prefab under it read, every picture they name decoded and on the GPU, and every script file a readied scene attaches built or read, so the switch builds it from what is held and its first frame draws it whole. Ask it after `preload` until it answers true, a frame or a `task::frames` apart. An error when a file does not read or parse."),
        (words::functions::UNLOAD, &[], "(path: string)", "Let go of what `preload`, or a pack warming its scenes, readied: the parsed text of the file and its prefabs, and the pictures they name. A scene standing stays where it is, and a picture something still draws is read again when it next asks."),
        ("bindable_events", &[], "(node: node?) -> [string]", "Every event a `[[nodes.bindings.rows]]` row may answer, in the order an editor offers them: the core hooks, and on a node the `emitted:` events it, its components and its script announce."),
        ("binding_actions", &[], "() -> [string]", "Every action a binding row may do, in the order an editor offers them."),
    ]);
}

pub(crate) fn document_skeleton(m: &mut balaur_script::Module<Engine>) {
    m.module_doc(
        "Bones under a rig node, in the order a skin numbers joints in. A bone is any node carrying `bone2d` or `bone3d`, which holds its rest pose.",
    );
    m.describe(&[
        ("bones", &[], "(node: node) -> [node]", "The bones under the node in tree order, the order a skin numbers them in, the node itself first when it is one."),
    ]);
}

pub(crate) fn document_assets(m: &mut balaur_script::Module<Engine>) {
    m.module_doc(
        "Asset definitions by reference: a project path, `file#entry` for one entry, `#id` for a scene block, or `id://<id>` from `assets/index.toml`. A script gets the definition table.",
    );
    m.records(&[(
        "AssetType",
        "{ name: string, directory: string, record: bool }",
        "A registered asset type: its name, the project-relative directory its files belong in (empty for none), and whether a schema describes it.",
    )]);
    m.describe(&[
        (words::functions::LOAD, &[], "(reference: string) -> map", "The definition table behind a reference, from the cache: the script's own copy, so editing it disturbs no other holder. An error when the reference resolves to nothing; `reload` first for a fresh read of the file."),
        (words::functions::EXISTS, &[], "(reference: string) -> bool", "Whether a reference resolves to a definition that is really there; false rather than an error when it does not."),
        ("reload", &[], "(reference: string)", "Forget a reference so the next load re-reads its file, along with every entry cut from that same file."),
        ("invalidate", &[], "()", "Declare everything derived from project files stale (a shader a material links, say) so it is rebuilt from disk; for a file the watcher does not cover. A script hears this and every reload with `events::listen(this.node, \"assets_reloaded\")`, as `on_assets_reloaded(generation)`."),
        (words::modules::SAVE, &[], "(reference: string, definition: any)", "Write a definition table to the project-relative file a reference names; an error unless it names a whole file."),
        (words::functions::DIRECTORY, &[], "(type_name: string) -> string", "The project-relative directory files of an asset type belong in; empty when the type is unknown or declared none."),
        ("schema", &[], "(type_name: string) -> map?", "The properties a record asset type holds, in the order it writes them; nil for a type that is not a record."),
        ("types", &[], "() -> [AssetType]", "Every registered asset type, in the order the build registered them: what an editor offers to make a new one of."),
        ("kind_of", &[], "(path: string) -> string", "Which importer kind a file is by its extension — `texture`, `audio`, `font` or `model` — or empty for one none claims. A `.ttf`, `.otf`, `.ttc` or `.fnt` is a font."),
        (words::functions::RENAME, &[], "(from: string, to: string) -> [string]", "Move a file or directory and rewrite every reference to it in the project's `.toml` files, comments kept; answers the files rewritten. Paths as `fs.*` takes them, so an editor refactors the game it has open by absolute path. Script sources are not rewritten: a path in a `.bs` is the script's own value, and `id://` is the reference that survives a move."),
    ]);
}

pub(crate) fn document_regex(m: &mut balaur_script::Module<Engine>) {
    m.module_doc(
        "Regular expressions, the `regex-lite` dialect: no look-around or back-references. A pattern is compiled on every call; a match is a `Match`, with byte offsets and one string per capture group, nil for a group that took no part.",
    );
    m.records(&[(
        "Match",
        "{ start: int, end: int, text: string, groups: [string?] }",
        "One match: its byte offsets, its text and one string per capture group, nil for a group that took no part.",
    )]);
    m.describe(&[
        ("matches", &[], "(pattern: string, text: string) -> bool", "Whether the pattern matches anywhere in `text`."),
        ("search", &[], "(pattern: string, text: string) -> Match?", "The first match, or nil."),
        (words::functions::SEARCH_ALL, &[], "(pattern: string, text: string) -> [Match]", "Every non-overlapping match, in order."),
        (words::functions::SEARCH_ALL_ASYNC, &[], "(pattern: string, text: string) -> int", "`search_all` over a long text: the pattern is compiled in the call, so a bad one is an error there, and the search runs on a worker, and `task::wait` on the token answers it on the first tick after it is done, as for `json::parse_async`."),
        (words::functions::REPLACE, &[], "(pattern: string, text: string, with: string, all: bool?) -> string", "`text` with the first match replaced, or every match when `all` is true; `$1` and `${name}` in `with` stand for groups."),
        (words::functions::REPLACE_ASYNC, &[], "(pattern: string, text: string, with: string, all: bool?) -> int", "`replace` over a long text: the pattern is compiled in the call, and the replacing runs on a worker, and `task::wait` on the token answers it on the first tick after it is done, as for `json::parse_async`."),
        ("split", &[], "(pattern: string, text: string) -> [string]", "The pieces of `text` between matches."),
        ("escape", &[], "(text: string) -> string", "`text` with every metacharacter escaped, so it matches itself."),
    ]);
}

pub(crate) fn document_strings(m: &mut balaur_script::Module<Engine>) {
    use crate::vocabulary::words::date_styles;
    m.constant(
        "SHORT",
        balaur_script::Value::Str(date_styles::SHORT.into()),
    );
    m.constant("LONG", balaur_script::Value::Str(date_styles::LONG.into()));
    m.module_doc(
        "Localization: one `strings/<locale>.toml` per language, keys to strings. `[locale]` in `project.toml` sets the starting locale, the fallback and the locales written right to left (`right_to_left`); a key neither has comes back as itself.",
    );
    m.describe(&[
        ("tr", &[], "(key: string, args: table?) -> string", "The string for a key in the current locale. `{name}` in it is replaced by the argument called `name`, and an `n` argument also picks the plural form the locale's language calls for."),
        (words::functions::LOCALE, &[], "() -> string", "The locale in force."),
        ("set_locale", &[], "(locale: string)", "Switch locale; the next `tr` answers in it, which for a widget showing a key is the next frame."),
        ("locales", &[], "() -> [string]", "Every locale the project ships a `strings/<locale>.toml` for, in name order."),
        ("number", &[], "(value: float, decimals: int?) -> string", "`value` as the locale in force writes it: its decimal mark, its thousands grouped, and `decimals` places after the mark, none when left out. A region CLDR has no data for writes as its language, and a language it has none for writes as English."),
        ("percent", &[], "(ratio: float, decimals: int?) -> string", "`ratio` as a percentage the way the locale in force writes one, 0.5 being 50 %, with `decimals` places."),
        ("date", &[], "(date: time::Date, style: string) -> string", "The day of `date` as the locale in force writes it: `strings::SHORT` in numbers, 05/01/2026 in `en_GB`, or `strings::LONG` with its month named, 5 January 2026."),
        ("system_locale", &[], "() -> string?", "The locale the operating system reports, like `en-US`, or nil when it says nothing; recorded with the session. A run starts in the shipped locale nearest it unless `[locale] initial` says."),
        ("right_to_left", &[], "() -> bool", "Whether the locale in force is written right to left: its language is in `[locale] right_to_left`, which starts as Arabic, Sorani, Dhivehi, Persian, Hebrew, Pashto, Sindhi, Uyghur, Urdu and Yiddish. A UI in one lays out mirrored: rows run from the right, start and end swap, and an icon its theme lists under `[icons] mirrored` turns round."),
    ]);
}

pub(crate) fn document_log(m: &mut balaur_script::Module<Engine>) {
    m.module_doc(
        "The `info`, `warn` and `error` levels a script writes at, and the buffer behind them. Lines go through the engine's own `tracing` stream.",
    );
    m.records(&[
        (
            "Field",
            "{ name: string, value: string }",
            "One structured field a log line carries.",
        ),
        (
            "Entry",
            "{ seq: int, time: float, level: string, tag: string, message: string, fields: [Field] }",
            "One buffered log line.",
        ),
        (
            "Batch",
            "{ entries: [Entry], cursor: int, missed: int }",
            "The log lines written after a cursor, the cursor to pass back and how many lines the buffer dropped unread.",
        ),
    ]);
    m.describe(&[
        (words::functions::INFO, &[], "(message: string)", "Write a line at info level, tagged as coming from a script."),
        ("warn", &[], "(message: string)", "Write a line at warning level, tagged as coming from a script."),
        ("error", &[], "(message: string)", "Write a line at error level, tagged as coming from a script."),
        ("print", &[], "(line: string)", "Write a line to standard output as it stands, with no level or tag and not into the buffer: what a headless run prints for a tool to read."),
        ("since", &[], "(cursor: int?) -> Batch", "What was logged after `cursor` (a `seq`, 0 for all the buffer holds), as `{ entries, cursor, missed }`: pass `cursor` back next time, and `missed` counts lines the buffer dropped before they were read. A script hears that there is more with `events::listen(this.node, \"logged\")`, as `on_logged(total)`, rather than asking every frame."),
        ("file", &[], "() -> string?", "The file this run's log is written to, or nil when it keeps none. `[log] file` turns it off and `[log] keep` says how many past runs stay beside it."),
        (words::functions::CLEAR, &[], "()", "Empty the buffer, so a console reading it starts again from nothing."),
    ]);
}

pub(crate) fn document_random(m: &mut balaur_script::Module<Engine>) {
    m.module_doc(
        "The engine's one deterministic PCG32 stream: the same seed draws the same numbers on every platform, and a replay reproduces every draw.",
    );
    m.describe(&[
        ("seed", &[], "(seed: int)", "Restart the deterministic engine stream at the given seed, so every draw after it repeats."),
        (words::datatypes::FLOAT, &[], "() -> float", "A float from the deterministic engine stream, uniform in `[0, 1)`."),
        ("range", &[], "(low: float, high: float) -> float", "A float from the deterministic engine stream, uniform in `[low, high)`: the two arguments."),
        (words::datatypes::INT, &[], "(low: int, high: int) -> int", "A whole number from the deterministic engine stream, uniform in `[low, high]`, both ends included."),
    ]);
}

pub(crate) fn document_fs(m: &mut balaur_script::Module<Engine>) {
    m.module_doc(
        "Files on disk, project-relative unless the path is absolute. In a packed build `read`, `exists` and `list` reach what the pack holds.",
    );
    m.records(&[
        (
            "Entry",
            "{ name: string, is_dir: bool }",
            "One entry of a directory listing.",
        ),
        (
            "WriteOptions",
            "{ cached: bool?, append: bool? }",
            "`cached` writes a file a cache keeps, which checks what it reads: whole, but unsynced, so a power cut may cost it, where a synced write waits for the disk, ten milliseconds on a Mac against a fifth of one. `append` adds to the end of the file where it stands, making it when it is not there; a crash mid-write may cut the addition short, and `cached` then changes nothing.",
        ),
    ]);
    m.describe(&[
        (words::functions::READ, &[], "(path: string) -> string?", "A whole file as text, project-relative unless absolute and found inside the pack in a packed run; nil when it cannot be read."),
        (words::functions::READ_ASYNC, &[], "(path: string) -> int", "`read` on a worker where the files are the disk, and `task::wait` on the token answers it on the first tick after it is done, as for `json::parse_async`. A file a pack holds is read in the call, from memory."),
        (words::functions::WRITE, &[], "(path: string, text: string, opts: WriteOptions?)", "Write text to a project-relative file, creating the directory it goes in. The text lands in a file of this write's own beside it, synced, then renamed over it and its folder synced, so a crash, a power cut or a second writer mid-write keeps the old file whole; `cached` skips both syncs."),
        (words::functions::WRITE_ASYNC, &[], "(path: string, text: string, opts: WriteOptions?) -> int", "`write` on a worker where the files are the disk, and `task::wait` on the token answers it on the first tick after it is done, as for `json::parse_async`. The token answers nil once the file is whole, or `{ kind: \"error\", error }`."),
        (words::functions::READ_BYTES, &[], "(path: string) -> bytes?", "A whole file's bytes as they are, found as `read` finds it; nil when it cannot be read."),
        (words::functions::READ_BYTES_ASYNC, &[], "(path: string) -> int", "`read_bytes` on a worker where the files are the disk, and `task::wait` on the token answers it on the first tick after it is done, as for `json::parse_async`. A file a pack holds is read in the call, from memory."),
        (words::functions::WRITE_BYTES, &[], "(path: string, data: bytes, opts: WriteOptions?)", "Write bytes to a project-relative file as `write` writes text: the directory made, the file whole after a crash."),
        (words::functions::WRITE_BYTES_ASYNC, &[], "(path: string, data: bytes, opts: WriteOptions?) -> int", "`write_bytes` on a worker where the files are the disk, and `task::wait` on the token answers it on the first tick after it is done. The token answers nil once the file is whole, or `{ kind: \"error\", error }`."),
        (words::functions::EXISTS, &[], "(path: string) -> bool", "Whether a project-relative path has anything at it, file or directory."),
        (words::datatypes::LIST, &[], "(path: string) -> [Entry]", "A directory's entries as `{ name, is_dir }`, sorted, dotfiles skipped; empty for a directory that is not there."),
        (words::functions::LIST_ASYNC, &[], "(path: string) -> int", "`list` on a worker where the files are the disk, and `task::wait` on the token answers it on the first tick after it is done, as for `json::parse_async`."),
        (words::functions::REMOVE, &[], "(path: string) -> bool", "Delete a project-relative file, or a directory and everything under it; false when there was nothing there."),
        ("create_directory", &[], "(path: string)", "Create a project-relative directory and every parent it needs."),
        (words::functions::RENAME, &[], "(from: string, to: string)", "Move a project-relative file or directory, creating the destination's parent first."),
        (words::functions::COPY, &[], "(from: string, to: string)", "Copy a file byte for byte, creating the destination's parent first."),
        (words::functions::COPY_ASYNC, &[], "(from: string, to: string) -> int", "`copy` on a worker where the files are the disk, and `task::wait` on the token answers it on the first tick after it is done, as for `json::parse_async`. The token answers nil once it is copied, or `{ kind: \"error\", error }`."),
        ("modified_time", &[], "(path: string) -> float?", "When a file last changed, in seconds since the Unix epoch; nil for one that is not there."),
        ("size", &[], "(path: string) -> int?", "How many bytes a file holds, as a cache's \"free up space\" counts them; nil for one that is not there and for a directory."),
    ]);
}

pub(crate) fn document_toml(m: &mut balaur_script::Module<Engine>) {
    m.module_doc(
        "TOML text to and from script tables, the format of scene files, asset definitions and component properties.",
    );
    m.describe(&[
        (words::functions::PARSE, &[], "(text: string) -> map", "The table a TOML document describes; nil for text that does not parse."),
        (words::functions::PARSE_ASYNC, &[], "(text: string) -> int", "`parse` on a worker, and `task::wait` on the token answers it on the first tick after it is done, as for `json::parse_async`."),
        (words::functions::ENCODE, &[], "(value: any) -> string", "A table written back out as TOML text; a node or callback in it is not data and is an error."),
        (words::functions::ENCODE_ASYNC, &[], "(value: any) -> int", "`encode` with the text written on a worker, and `task::wait` on the token answers it on the first tick after it is done, as for `json::parse_async`. A node in the value is read in the call; one the format cannot hold answers `{ kind: \"error\", error }`."),
        (words::functions::PATCH_ASYNC, &[], "(existing: string, table: any) -> int", "`patch` with the document parsed and written on a worker, and `task::wait` on the token answers it on the first tick after it is done, as for `json::parse_async`. A document that does not parse answers `{ kind: \"error\", error }`."),
        (words::functions::PATCH, &[], "(existing: string, table: any) -> string", "The document's text with this table's keys written into it, keeping every comment, the key order and any table the value does not name. What a tool saving a hand-written file uses instead of `encode`."),
        (words::functions::READ, &[], "(path: string) -> map", "The table a TOML file describes, read as `fs::read` reads it; nil where the file is missing or does not parse."),
        (words::functions::READ_ASYNC, &[], "(path: string) -> int", "`read` with the file read and parsed on a worker, and `task::wait` on the token answers it on the first tick after it is done, as for `json::parse_async`."),
        (words::functions::WRITE, &[], "(path: string, value: any, opts: fs::WriteOptions?)", "A table written to a file as TOML, as `fs::write` writes text; a node in it is written as its path."),
        (words::functions::WRITE_ASYNC, &[], "(path: string, value: any, opts: fs::WriteOptions?) -> int", "`write` with the text written out and saved on a worker. The token answers nil once the file is whole, or `{ kind: \"error\", error }`."),
        (words::functions::PATCH_FILE, &[], "(path: string, table: any)", "`patch` over a file: its comments, key order and every table the value does not name stay. A file not there yet is an empty document; one that does not parse is an error."),
        (words::functions::PATCH_FILE_ASYNC, &[], "(path: string, table: any) -> int", "`patch_file` with the file read, patched and written on a worker. The token answers nil once the file is whole, or `{ kind: \"error\", error }`."),
    ]);
}

pub(crate) fn document_json(m: &mut balaur_script::Module<Engine>) {
    m.module_doc("JSON text to and from script values. Its `null` keeps nil through a round trip.");
    m.records(&[(
        "ParseResult",
        "{ value: any, message: string?, line: int?, column: int? }",
        "The parsed value or a diagnostic with the line and column where parsing failed.",
    )]);
    m.describe(&[
        (words::functions::PARSE, &[], "(text: string) -> any", "The value a JSON document describes; nil for text that does not parse, as for `null`."),
        (words::functions::PARSE_CHECKED, &[], "(text: string) -> ParseResult", "Parse JSON with a diagnostic for malformed text."),
        (words::functions::PARSE_ASYNC, &[], "(text: string) -> int", "`parse` off the frame: the text is parsed on a worker, and `task::wait` on the token answers its value on the first tick after it is done; a replay wakes it on the tick the recording did, a rollback session on the next tick: `let pack = await task::wait(json::parse_async(text));`."),
        (words::functions::ENCODE, &[], "(value: any) -> string", "A value written back out as JSON text; NaN, infinity, a node or a callback has no JSON form and is an error."),
        (words::functions::ENCODE_ASYNC, &[], "(value: any) -> int", "`encode` on a worker, and `task::wait` on the token answers it on the first tick after it is done, as for `json::parse_async`. A value with no JSON form answers `{ kind: \"error\", error }` instead of ending the script."),
        (words::functions::READ, &[], "(path: string) -> any", "The value a JSON file describes, read as `fs::read` reads it; nil where the file is missing or does not parse."),
        (words::functions::READ_ASYNC, &[], "(path: string) -> int", "`read` with the file read and parsed on a worker, and `task::wait` on the token answers it on the first tick after it is done, as for `parse_async`."),
        (words::functions::WRITE, &[], "(path: string, value: any, opts: fs::WriteOptions?)", "A value written to a file as JSON, as `fs::write` writes text; one with no JSON form is an error."),
        (words::functions::WRITE_ASYNC, &[], "(path: string, value: any, opts: fs::WriteOptions?) -> int", "`write` with the text written out and saved on a worker. The token answers nil once the file is whole, or `{ kind: \"error\", error }`."),
    ]);
}
