# Roadmap

What each milestone carries, and the only record of what a version holds. A
row says `0.1 done` when the thing is built, and the version alone when it does
not exist yet; the `docs/PLAN-*.md` it links to is how it gets there. Nothing
else records what is built: a milestone is built when every row in it is, and
the one being built now is the first that is not.

Every row carries a version; nothing waits in a pile without one. A milestone
in parentheses, `(0.2)`, is in-tree work the public page does not carry, and
`done` goes after either form. A milestone holds about ten rows; past that,
split it rather than letting one grow.

## Milestones

| Milestone | Estimate | What it is |
| --- | :-: | --- |
| **0.1** | September 2026 | Hello Balaur |
| **0.2** | December 2026 | Balaur v2 |
| **0.3** | March 2027 | Balaur Again |
| **0.4** | July 2027 | Balaur Multiplayer |
| **0.5** | November 2027 | Balaur Scripting |
| **0.6** | April 2028 | Balaur Web |
| **0.7** | September 2028 | Big Balaur |
| **0.8** | March 2029 | Balaur Inputs |
| **0.9** | September 2029 | Balaur Physics |
| **1.0** | March 2030 | Balaur Editor |
| **1.1** | July 2030 | Balaur Packages |

The estimate is the month a milestone is aimed at, and every row in it carries
that date rather than one of its own. A milestone that is done keeps its month
as the record of when it landed. It moves when the rows do: an item added
to a milestone pushes the month out rather than crowding it. The gaps widen
with distance, three months to 0.3 and six across 0.8 and 0.9, which carry
consoles, XR and light that bounces.

0.3 is what Polyglot Pirates, the first game made on Balaur, waits on before
its release on Android, iPhone, the Mac and Steam on Windows, macOS and Linux,
in this order:

1. Fewer copies
2. Full frame rate on phones
3. No stall on first launch
4. Phone builds tested in CI
5. Store services run against the stores
6. Smaller native exports
7. One-click deploy
8. Website layout parity
9. Steam Input
10. Full controller support

**This file is the source for the site's
[roadmap page](https://balaurengine.org/docs/roadmap)**: forge's
`mix forge.site.roadmap` reads the table above for the tabs and the tables
below for the groups, titles, milestones, plans and the text on each card. So
keep the shape — one row per item, `**Title** — one line`, a milestone from the
table above, and a link to a plan or `no plan` — and keep a title stable once
the site has it.

A row is **one sentence and at most 25 words**, and `scripts/prose_lints.py`
fails over either. It says what the thing is, not how it is built: that is the plan it
links to, and for a built row the posts the site pairs with it.

A row is also a feature big enough for a devlog post of its own. A smaller
change, an icon format or one more module, belongs to the row it serves, or to
no row: the page is a list of what the engine can do, not of every commit.

The engine is at **0.3.0**, one version for the workspace; `v0.1.0`,
`v0.2.0-alpha.1`, `v0.2.0` and `v0.2.1` are published. A release is published on GitHub with its
`v*` tag: bump `[workspace.package] version`, and rewrite that milestone's rows
as what landed rather than striking them, so a shipped tab keeps its history
and the release's notes are the rows themselves. A
tagged milestone is closed: something built after it lands in the milestone
being built, marked `done`, never back in the shipped one.

## Editor

| Item | Milestone | Plan |
| --- | :-: | --- |
| **The editor** — built from the engine's own widgets: undo, prefabs, ray picking, multi-select, align and distribute, a Pen tool, a library and a Bindings view. | 0.1 done | no plan |
| **Tile maps** — a tileset that says what each tile is, with voxel collision, autotiling, animated tiles, isometric and hexagonal layouts, and Tiled and LDtk import. | 0.1 done | no plan |
| **Script completion and hover** — completion, hover, go-to-definition, rename and formatting. | 0.1 done | no plan |
| **Semantic tokens, inlay hints and code actions** — colouring from the compiler, inferred types shown inline, and a quick fix on a diagnostic, held until the gaps in completion are known. | 0.5 | no plan |
| **Focused script editing** — the code pane takes the whole window beside its hooks list, with the docks folded away and put back as they were. | 0.2 done | no plan |
| **Project manager** — the screen the editor starts on: recent projects, new from a template, open a folder. | 0.2 done | [PLAN-project-manager.md](PLAN-project-manager.md) |
| **Editor themes** — seven source colours and four sizes derive every token; a person's copy states only what changes, and a window edits every role. | 0.2 done | no plan |
| **Theme pairs that follow the system** — Solarized, Gruvbox, Catppuccin and seven more bundled, each a dark and a light half, worn as the system says by default. | 0.2 done | no plan |
| **An import that does not stop the editor** — a job that writes a few files a frame, a list of what is importing, and an Import button. | 0.2 done | no plan |
| **The User data dock** — the files a game keeps for its player, saves and prefs among them, opened as trees and edited in place. | 0.2 done | no plan |
| **Curve editor and onion skin** — tangent handles on keys, and ghosted neighbouring frames in the timeline. | 0.2 done | no plan |
| **The Physics panel** — every physics component on one panel, and a mesh turned into a hull, convex pieces, voxels or a soft body in one click. | 0.2 done | no plan |
| **Multiplayer dock and Play as two** — a second instance of the game started from the editor, with each link and its stats in a dock. | 0.4 | [PLAN-multiplayer.md#3-steps](PLAN-multiplayer.md#3-steps) |
| **The editor in a browser** — native targets exported from a tab, a folder on disk edited in place, and a debugger outside the tab. | 0.6 | [PLAN-web-editor.md](PLAN-web-editor.md) |
| **A green `main`** — the same outputs on every machine, a bad file an error rather than a crash, and documents that match the code. | (0.2) done | no plan |
| **Fewer copies** — a value is read through a reference, a lint holds the shapes of a needless copy, and the 300 found are taken down. | 0.3 done | no plan |
| **What the editor's frame costs** — the shell restates only what changed, and `[window] low_processor` draws no frame while nothing moves. | (0.2) done | no plan |
| **Node conversions** — reparent, make scene root, save a branch as a scene, fit a collider to what is drawn, and bake a boolean. | (0.4) | [PLAN-node-conversions.md](PLAN-node-conversions.md) |
| **The editor on a tablet and a phone** — the docks fold away on a small screen and open one at a time, and every control clears a finger. | 0.8 | [PLAN-responsive.md](PLAN-responsive.md) |
| **More than one window** — a second OS window: a dock torn off the editor, or a game on a second display. | 1.0 | no plan |
| **A shader graph** — the canvas the script graph brings, emitting WESL instead of a script, with `[params]` still read off the linked shader. | 1.0 | [PLAN-shaders.md](PLAN-shaders.md) |
| **Modelling in the viewport** — push and pull a face, bevel an edge, subdivide and unwrap with `xatlas`, editing the `mesh` asset every shape already is. | 1.0 | no plan |
| **A graph that writes a script** — a `graphs/*.toml` asset whose save emits the `.bs` beside it, over a node palette generated from `api.json`. | 0.5 | [PLAN-authoring-without-code.md](PLAN-authoring-without-code.md) |
| **Golden editor screens** — every editor screen kept as a committed picture, and a change that moves a panel fails until the set is updated. | (0.4) | [PLAN-editor-redesign.md](PLAN-editor-redesign.md) |

## Scripts and assets

| Item | Milestone | Plan |
| --- | :-: | --- |
| **Balaur Script** — a `math` module, hot reload, a DAP debugger and a self-documenting API. | 0.1 done | no plan |
| **Scenes, assets and export packs** — prefabs with per-path overrides, `id://` references that survive a rename, import settings beside each file, and sha256-verified binary export packs. | 0.1 done | no plan |
| **A bad call caught before it runs** — `balaur check` reads the scene beside the script and resolves a component's method against the table the run time uses. | 0.2 done | [PLAN-script-analysis.md](PLAN-script-analysis.md) |
| **Addons as modules** — `use addons::<name>::<file>;` reaches an addon's file from any script, and `balaur add` imports a Forge project whole into `deps/<alias>/`. | 0.2 done | [PLAN-dependencies.md](PLAN-dependencies.md) |
| **FBX import** — `balaur import` over the `ufbx` crate, for the meshes, rigs and clips that never ship as glTF. | 0.7 | no plan |
| **Asset streaming** — a load that runs off the tick, a scene added to one already running, and an asset dropped when nothing names it. | 0.6 | no plan |
| **Named export packs** — a game splits its assets into packs by name, each loaded at the start, in the background or when asked, and sealed or plain. | 0.3 done | [PLAN-packs.md](PLAN-packs.md) |
| **Custom file formats** — a reader for a file extension, in Rust or script, so `balaur_core` loads, hot reloads and ships it like a texture. | 0.5 | [PLAN-assets.md](PLAN-assets.md) |
| **Scripts you can take** — fifteen small scripts with `exports()` in the library dock, dropped onto a node and edited in place. | 0.5 | [PLAN-authoring-without-code.md](PLAN-authoring-without-code.md) |
| **Extensions, tier two** — components, systems and calling back into scripts, across the C boundary. | 0.5 | [PLAN-c-api.md#what-tier-1-does-not-do](PLAN-c-api.md#what-tier-1-does-not-do) |
| **More importers** — Spine and DragonBones for 2D bone animation, layered PSD, and `.blend` read by calling Blender. | 1.1 | no plan |
| **Procedural noise** — a `noise` module of value, perlin, simplex and worley with fbm over them, seeded like `rng` and computed on `libm`. | 0.9 | no plan |
| **A world bigger than a float** — origin rebasing on the fixed step, so a world runs past the precision `f32` has left, with the scene streamed in chunks. | 0.9 | no plan |
| **Enums and `match`** — `enum` variants carrying nothing, values by position or named fields, matched exhaustively, the same on every script engine. | 0.2 done | [PLAN-script-tests.md](PLAN-script-tests.md) |
| **Scripts compiled to WebAssembly** — Balaur Script, a typed language built to `.wasm` over the same host calls; the editor and examples run on it, each module compiled once. | 0.7 done | no plan |
| **One way to do each thing** — one name per concept and one call per job across the script API, scenes, settings and the CLI, held by lints and the compiler. | 0.7 done | no plan |
| **Extensions in WebAssembly** — a third tier beside the Rust and C ones: a `.wasm` module over `wasmtime` natively and the browser's own engine on the web. | 1.1 | [PLAN-wasm-extensions.md](PLAN-wasm-extensions.md) |
| **Properties that hold properties** — a `list`, a `map` and a `record` a component or a script exports, drawn a row an entry in the inspector. | 0.2 done | no plan |
| **Balaur Script, filled in** — vector operators, a loop index, vectors decoded from lists, fields `init` assigns, and hover and cross-file rename in the editor. | 0.5 | [PLAN-balaur-script.md](PLAN-balaur-script.md) |
| **Dates and local formats** — a `time` module of calendar dates in the player's zone and ISO 8601, and numbers and dates written from CLDR's data. | 0.5 | [PLAN-script-api.md](PLAN-script-api.md) |
| **Bytes, pictures and URLs** — files read and written as bytes, pictures decoded, cropped and resized and drawn by a sprite, and `encoding::url`. | 0.5 | [PLAN-script-api.md](PLAN-script-api.md) |
| **Points between spaces** — a node's point, rotation and transform in world or local space, and any screen point turned into the world and back. | 0.5 | [PLAN-script-api.md](PLAN-script-api.md) |
| **Traps proved across files** — `balaur check` follows a node's need into other modules, fields, `%Name` lookups and `node.call`, so fewer guards stay. | (0.5) | [PLAN-script-traps.md](PLAN-script-traps.md) |
| **Switching a component off** — `components::set_enabled` keeps a component's data while every system skips it, saved as `disabled` and toggled in the inspector. | 0.7 | [PLAN-component-enabled.md](PLAN-component-enabled.md) |
| **Appearance as a component** — `visible`, `tint`, `overlay`, `z_index` and `z_as_relative` move from the node into a component's table, if they move at all. | (0.7) | [PLAN-transform-component.md](PLAN-transform-component.md) |

## Physics and animation

| Item | Milestone | Plan |
| --- | :-: | --- |
| **Rapier in 2D and 3D** — bodies, joints, character controllers, the query pipeline, collision events, ray-cast vehicles, and every collider shape including editable voxels. | 0.1 done | no plan |
| **Follow controllers** — `follow3d` and `follow2d` pull a body to a node's pose with rapier's PD or PID controller, and a ragdoll can chase its clip. | 0.2 done | no plan |
| **Concave 2D colliders** — a concave polygon cut into overlapping convex pieces, so nothing wedges into a seam. | 0.2 done | no plan |
| **Rigs and animation** — 2D and 3D skeletons with five modifiers each, GPU skinning, deform and morph tracks, retargeting through a `bone_map`, ragdolls, tweens, crossfades and state machines. | 0.1 done | no plan |
| **Soft bodies** — `softbody2d` and `softbody3d`: particles and elastic cells from a mesh, a traced sprite or a generator, with plasticity, drawn from the solver. | 0.7 done | no plan |
| **Cloth and rope** — `cloth`, `cloth_tube` and `rope` layouts of a soft body, held in place by the particle indices `pinned_particles` names. | 0.7 done | no plan |
| **Tearing** — `tear_strain` and `tear_force` on a soft body: past either, its elements break mid-step, and the node's `on_torn` runs. | 0.9 done | no plan |
| **Falling sand** — a 2D cellular grid of sand, water, lava and fire, in a `balaur_cells` plugin on the fixed step and in the digest. | 0.9 | no plan |
| **Fluids** — `fluid2d` and `fluid3d`: particles with a rest density and a viscosity, with emitters and drains, drawn as points before a surface. | 0.9 | [PLAN-physics.md#fluids](PLAN-physics.md#fluids) |
| **Gases and smoke** — a buoyant volume that rises, spreads and cools, read by the renderer as a density field rather than as particles. | 1.0 | [PLAN-physics.md#gases-and-smoke](PLAN-physics.md#gases-and-smoke) |
| **Granular materials** — sand, mud and snow as a fluid with friction and a yield stress, in 2D and 3D, on the fixed step. | 1.0 | [PLAN-physics.md#granular-materials](PLAN-physics.md#granular-materials) |
| **A sequencer** — cutscenes and cameras on a timeline, with tracks that call something rather than only move it. | 0.7 | no plan |
| **Root motion** — a clip that moves the character rather than sliding under it, its root delta handed to `character2d` and `character3d` per tick. | 0.7 | no plan |
| **Pause, time scale and smooth frames** — a `process` mode per subtree, time scale, interpolation between fixed steps, `max_fps`, vsync, and a tick rate setting. | 0.2 done | no plan |
| **Named collision layers** — layer names set once in the project, and the inspector's layer checkboxes labelled with them. | (0.4) | [PLAN-rapier.md](PLAN-rapier.md) |
| **Node destruction that is not quadratic in siblings** — and a sibling reorder, where freeing one child still scans its parent's whole child list. | (0.4) | no plan |
| **Every setting rapier has** — wheel roll influence, skid info and friction factors, and the character controller's sweep settings, once a rapier release makes them public. | (0.9) | [PLAN-wrapped-surface.md](PLAN-wrapped-surface.md) |

## Gameplay and audio

| Item | Milestone | Plan |
| --- | :-: | --- |
| **One way to hear every event** — `events::announce` reaches hooks, rows, listeners and awaits alike, for physics, animation, widgets, the tree, the app and the network. | 0.2 done | no plan |
| **Event map** — `balaur events` and the editor's Event map dock show who sends and hears each event, flagging unheard, unsent and looping ones. | 0.2 done | no plan |
| **Navigation** — a `navmesh` asset, paths over it, and `agent2d` and `agent3d` with avoidance, all on the fixed step and in the digest. | 0.5 | [PLAN-navigation.md](PLAN-navigation.md) |
| **Microphone** — `microphone::start` records Ogg Opus or WAV, whole or in chunks, with a live level, pitch and samples, on desktop, web, iOS and Android. | 0.3 done | [PLAN-voice.md](PLAN-voice.md) |
| **Voice in a match** — Opus over the match's link, a jitter buffer, push-to-talk, echo cancellation and positional voice, never entering the simulation or the digest. | 0.5 | [PLAN-voice.md](PLAN-voice.md) |
| **Speech** — `device` speaks a text in a language's voice, on phones, desktops and the web. | 0.6 | no plan |
| **Motion and haptics beyond one pad** — Switch Pro and Joy-Con gyro, sensor calibration, adaptive triggers, waveform haptics, device motion, and pads on iOS and Android. | 0.8 | [PLAN-input.md](PLAN-input.md) |
| **Behaviour trees** — a tree asset ticked on the fixed step and in the digest, with the navigation agents and the script API as its leaves. | 1.0 | no plan |
| **Dialogue** — a `dialogue` plugin over an ink-shaped script, its lines addressed by key so `strings.tr` translates them. | 1.0 | no plan |
| **Sound that fills a room** — effects on a bus: reverb, EQ, a compressor and a limiter, ducking, HRTF, and long music streamed rather than decoded whole. | 0.9 | no plan |
| **Translations as a pipeline** — import from `.csv` and gettext `.po`, an asset remapped per locale, a dock naming every missing key, and pseudolocalisation. | 1.0 | no plan |

## User interface

| Item | Milestone | Plan |
| --- | :-: | --- |
| **Widgets, text and the batteries** — thirty widget kinds over cosmic-text, containers that hand out rects, text, and the batteries: audio buses, input actions, saves, localisation. | 0.1 done | no plan |
| **Lists, trees and tables** — `list`, `tree` and `table` kinds with many rows selected, columns a drag resizes, and only the rows in view built. | 0.2 done | no plan |
| **Menus, popups and tooltips** — a menu bar with submenus, a context menu a right click or a long press opens, and shortcuts on rows. | 0.2 done | no plan |
| **Text a game can edit** — a `text_area`, a `code` kind with the editor's gutter, a `drag_value` with arrows and units, labels a drag selects, and `[url]` and `[hint]` marks. | 0.2 done | no plan |
| **Theme states and icons** — `disabled` and `focus` tables in a `widget_theme`, and the icons a check, a spin box, a tab and a slider draw. | 0.6 | [PLAN-widgets.md#theme-icons-and-colours](PLAN-widgets.md#theme-icons-and-colours) |
| **Dark mode on every platform** — `dark_mode()` and `on_dark_mode_changed` answer on Windows, Linux, iOS and Android, as on macOS and in a browser. | 0.2 done | no plan |
| **Aspect and camera containers** — an `aspect` box that holds a ratio, and a camera's texture drawn as a widget the layout sizes. | 0.7 | [PLAN-widgets.md#containers](PLAN-widgets.md#containers) |
| **A graph canvas** — a `graph` kind of nodes, ports and links a drag connects, with pan and zoom, under both the script graph and the shader graph. | 0.2 done | [PLAN-widgets.md#containers](PLAN-widgets.md#containers) |
| **Pickers, and drag and drop** — a file chooser as a widget kind, with a payload one widget offers and another takes. | 0.5 | [PLAN-widgets.md#pickers-and-drag](PLAN-widgets.md#pickers-and-drag) |
| **Website layout parity** — width classes a container answers, a child's place set by class, a dim under every popup, and a scroll that fades at an edge. | 0.3 | [PLAN-widgets.md#website-layout-parity](PLAN-widgets.md#website-layout-parity) |
| **Accessibility** — a screen reader on the web and Android to match desktop and iOS, captions, and colour-blind-safe defaults. | 0.6 | no plan |
| **Full controller support** — a pad moves focus in four directions, a text field opens an on-screen keyboard, and button glyphs follow the pad in hand. | 0.3 | [PLAN-input.md#3-full-controller-support](PLAN-input.md#3-full-controller-support) |
| **A layout that fits the screen** — width, height and touch classes that widgets, themes and settings answer to, over one scale that grows a control and its bar together. | 0.6 done | no plan |
| **Rows that fit by giving up detail** — a project's own class words, put in force by a widget's `classes` or a container's measured `fit`. | 0.2 done | no plan |
| **Drawn edge to edge** — `safe_padding` keeps content clear of a notch, a home bar or the Mac title bar, and `--device` previews a phone, tablet or Mac. | 0.2 done | no plan |
| **A project names its engine** — `[application] engine` is the build it is made with, written by `balaur pin`; the Forge builds on it. | 0.2 done | no plan |
| **The window as the game runs** — size, title, position, monitor and frame cap changed without a restart, as an options screen asks. | 0.5 | [PLAN-script-api.md](PLAN-script-api.md) |
| **Title bars drawn under on Windows and the web** — the game draws beneath the window's own buttons, as on the Mac, through `WM_NCCALCSIZE` and Window Controls Overlay. | 0.7 | [PLAN-titlebar.md](PLAN-titlebar.md) |

## Rendering

| Item | Milestone | Plan |
| --- | :-: | --- |
| **What draws today** — sprites, tile maps, 2D lights, `light3d` and an `environment`, PBR, WESL shaders, the finishing passes, sixteen primitives, booleans and particles. | 0.1 done | no plan |
| **The 3D look** — image-based lighting and SSAO bound, glTF keeping its factors and maps, glass, mirrors, probes, finishing passes and layer stacks. | 0.2 done | no plan |
| **A rendered still** — the fork's path tracer behind the editor's Export sheet, with a sample count and a denoise toggle. | 0.7 | [PLAN-3d-rendering.md](PLAN-3d-rendering.md) |
| **Decals and volumetric fog** — a `decal` component projected onto the depth buffer, and fog a light throws shafts through. | 0.4 | [PLAN-3d-rendering.md](PLAN-3d-rendering.md) |
| **Immediate shapes in the draw order** — `z_index` and a texture region on `render.draw_*_2d` put a script's drawing among the sprites, over its own index. | 0.3 done | no plan |
| **Lit normal-mapped sprites** — a `normal_map` on a `sprite` or `shape2d` lights it per pixel from every `light2d`, through kiss3d's `LitMaterial2d`. | 0.2 done | no plan |
| **2D global illumination** — the `gi` pass on `camera2d`: soft light from every `light2d` and soft shadows from `occluder2d` outlines, through kiss3d's `Gi2d`. | 0.2 done | no plan |
| **Particles in 3D** — `particles3d`: a 3D emitter drawn as one instanced quad per particle, facing the camera or lying in the node's plane. | 0.2 done | no plan |
| **Richer particles** — emission shapes, attractors, colliders, trails, sub-emitters, lit particles and a compute stepper, in both dimensions. | 0.7 | [PLAN-particles.md](PLAN-particles.md) |
| **2D batching** — `balaur_render` draws the sprites and shapes that share a texture and a material in one call rather than one each. | 0.2 done | no plan |
| **Culling and level of detail** — frustum culling over bounds in a tree, a `screen_notifier3d`, and levels of detail and draw ranges authored in the mesh asset. | 0.7 | [PLAN-views-and-culling.md](PLAN-views-and-culling.md) |
| **Voxels and terrain** — block types in a `voxel_set`, a greedy chunk mesher, a chunked grid file, a Voxels tool, `.vox` import, and heightfield meshing. | 0.7 | [PLAN-voxels.md](PLAN-voxels.md) |
| **More than one view** — a `viewport` component for split screen, a camera rendered to a texture, and picture-in-picture. | 0.7 | [PLAN-views-and-culling.md](PLAN-views-and-culling.md) |
| **Video playback** — a movie on a texture with its audio on a bus, render-side only. | 0.6 | no plan |
| **WebGL2 beside WebGPU** — a browser without WebGPU falls back to a GL backend picked at boot, minus the compute passes it cannot serve. | 0.6 | [PLAN-web-backends.md](PLAN-web-backends.md) |
| **Post-process materials** — a name in `camera.post` the engine does not know is a `material` drawn over the whole frame, with `tonemap` the boundary. | 0.1 done | no plan |
| **Terrain sculpting and foliage** — brushes over the `heightfield` asset, splat maps for the textures between them, and grass and trees scattered by painting. | 0.9 | [PLAN-voxels.md](PLAN-voxels.md) |
| **Occlusion culling** — what stands behind a wall skipped, over a software depth rasteriser. | 0.9 | [PLAN-views-and-culling.md](PLAN-views-and-culling.md) |
| **Global illumination** — light that bounces, in real time: a screen-space pass or an SDF probe field, since nothing in the kiss3d fork does it. | 0.9 | [PLAN-3d-rendering.md](PLAN-3d-rendering.md) |
| **Baked lightmap layers** — the path tracer bakes each `light3d` into a layer of its own, so a game switches a baked light on and off without rebaking. | 0.9 | [PLAN-3d-rendering.md](PLAN-3d-rendering.md) |

## Networking

| Item | Milestone | Plan |
| --- | :-: | --- |
| **The deterministic core** — a fixed 60 Hz step, a per-tick digest checked across operating systems, record, replay and rollback, and three transports behind one trait. | 0.1 done | no plan |
| **WebTransport in the browser** — a page joins a native host over QUIC datagrams, with binary frames, stable ids and rollback. | 0.4 | [PLAN-networking.md#transports](PLAN-networking.md#transports) |
| **Multiplayer from a script** — a `multiplayer` module to host, join and leave a match from a script, on a player's machine or a headless server. | 0.4 | [PLAN-multiplayer.md](PLAN-multiplayer.md) |
| **Late join, reconnect and host migration** — under lockstep, out of the snapshot ring. | 0.4 | [PLAN-multiplayer.md#3-steps](PLAN-multiplayer.md#3-steps) |
| **State replication and RPC** — deltas generated off the component registry, addressed by `StableId` rather than by path. | 0.4 | [PLAN-networking.md#steps](PLAN-networking.md#steps) |
| **Client prediction and reconciliation** — the client runs ahead and is corrected against the server, with nodes it does not own interpolated a send interval behind. | 0.4 | [PLAN-networking.md#steps](PLAN-networking.md#steps) |
| **Lag compensation and interest management** — a server rewinding to the tick the shooter saw, and a bandwidth budget per observer. | 0.4 | [PLAN-networking.md#steps](PLAN-networking.md#steps) |
| **WebRTC data channels** — for browser peer-to-peer without a relay, never over raw UDP and never over ENet. | 0.7 | [PLAN-networking.md#transports](PLAN-networking.md#transports) |

## Gamend

| Item | Milestone | Plan |
| --- | :-: | --- |
| **The Gamend SDK** — a Balaur Script addon generated in the Gamend repository from its OpenAPI document and realtime protocol, one function per operation, copied into the library. | 0.4 done | no plan |
| **A game server per lobby** — launched and registered by Gamend. | 0.4 | [PLAN-gamend.md#steps](PLAN-gamend.md#steps) |
| **Lobby tokens and rejoin** — lobby-scoped tokens, and a grace period to rejoin. | 0.4 | [PLAN-gamend.md#steps](PLAN-gamend.md#steps) |
| **The match record** — the match recording uploaded as the lobby's record. | 0.4 | [PLAN-gamend.md#steps](PLAN-gamend.md#steps) |
| **A WebRTC relay for browsers** — so a browser peer joins a match through Gamend. | 0.7 | [PLAN-gamend.md#steps](PLAN-gamend.md#steps) |
| **The Gamend client as a script** — session, refresh, the realtime socket and its reconnect over `http` and `websocket`, so a recording replays it. | 0.4 done | no plan |
| **A Gamend dock** — the server target picked from your Gamend Cloud servers, the signed-in user, server data, a tab per feature, every call, shipped logs. | 0.4 done | no plan |
| **Skill matchmaking** — queues and ratings, whose work is in the Gamend server. | 0.7 | [gamend ROADMAP.md](https://github.com/appsinacup/gamend/blob/main/ROADMAP.md) |

Server steps run in the `gamend` repository; `PLAN-gamend.md` marks which
side each step belongs to.

## Tools and services

| Item | Milestone | Plan |
| --- | :-: | --- |
| **Apple and the `platform` module** — sign-in, achievements, leaderboards, cloud saves and purchases behind one module, over Game Center, iCloud and StoreKit, with an export that signs. | 0.1 done | no plan |
| **Store services run against the stores** — Apple's services, Play Games and Billing, and Steam each run on a real device or client against the store itself. | 0.3 | [PLAN-apple.md](PLAN-apple.md) |
| **Log files** — each run's log kept in a file that survives a crash, and read by scripts through `log::since`. | 0.2 done | no plan |
| **An MCP server** — `balaur mcp` over stdio, with the project, `check`, a headless run and a screenshot as tools an agent drives. | 0.5 | [PLAN-mcp.md](PLAN-mcp.md) |
| **Editing together** — a Forge project edited live from the desktop or a browser, with presence, offline changes merged on return, and a commit per version. | 0.7 | [PLAN-collaboration.md](PLAN-collaboration.md) |
| **A crash report that reproduces itself** — the recording, the log and the build id in one file. | 0.5 | no plan |
| **A library others publish to** — a Gamend-hosted catalogue over the manifest `editor/library/` already uses, with a hash per entry and a name saying who published it. | 1.1 | [PLAN-collaboration.md](PLAN-collaboration.md) |
| **Steam** — sign-in, achievements, leaderboards, cloud saves and presence behind `platform`, and Valve's whole flat API in the `steam_*` modules. | 0.2 done | no plan |
| **Google Play** — the same set on Play Games Services, with Play Billing purchases and subscriptions, Sign in with Google and push. | 0.2 done | no plan |
| **Steam Input** — a Steam build reads its pads through Steam Input, with action sets from `[input.actions]` and the glyphs on-screen hints show. | 0.3 | [PLAN-steam.md](PLAN-steam.md) |
| **Steam beyond `platform`** — Auto-Cloud, the Workshop as an asset source, and Steam networking as a transport. | 0.6 | [PLAN-steam.md](PLAN-steam.md) |
| **Play beyond the basics** — Play Integrity, Play Asset Delivery, a friends list, in-app updates and a smaller dex. | 0.6 | [PLAN-google.md](PLAN-google.md) |

Apple, Google Play and Steam are built behind the `platform` module, the
`PlatformBackend` seam, and the rule that a store write waits for its tick to
settle. None has yet run against its store.

## Shipping

| Item | Milestone | Plan |
| --- | :-: | --- |
| **Export, the web and the CLI** — `balaur export` for native and web with a size report, `balaur test`, a browser editor over IndexedDB, and a benchmark suite. | 0.1 done | no plan |
| **A splash while a game loads** — a picture over the first frames on every target, held past its seconds while a script reports what it is loading. | 0.2 done | no plan |
| **A smaller web template** — a game ships without the editor, the script compiler or egui's fonts, and `[export] runtime` leaves out a physics world. | 0.2 done | [PLAN-build-size.md](PLAN-build-size.md) |
| **Full frame rate on phones** — an old Android phone and an iPhone draw at the display's rate, and a tap is answered in the frame after it. | 0.3 | [PLAN-mobile-export.md](PLAN-mobile-export.md) |
| **No stall on first launch** — shader pipelines built off the frame while a gate holds the first tick, and heavy script calls split across frames. | 0.3 | [PLAN-loading.md](PLAN-loading.md) |
| **Phone builds tested in CI** — every push launches an export on the iOS simulator and an Android emulator, beside a run on a real phone of each. | 0.3 | [PLAN-mobile-export.md](PLAN-mobile-export.md) |
| **Smaller native exports** — a size budget per native template, code only an open project calls left out of a game, and the default font a choice. | 0.3 | [PLAN-build-size.md](PLAN-build-size.md) |
| **One-click deploy** — a game installed and started on a plugged-in Android phone or iPhone, from one command or the editor's Export sheet. | 0.3 | [PLAN-deploy.md](PLAN-deploy.md) |
| **What a phone lends a game** — the share sheet, the camera, geolocation, biometrics and the phone's own vibration, behind one `device` module. | 0.8 | [PLAN-mobile-export.md](PLAN-mobile-export.md) |
| **A web module that loads in parts** — a core under 8 MB every game fetches and a part per feature it uses, cut by `wasm-split`, with the export pack arriving in pieces. | 0.6 | [PLAN-build-size.md](PLAN-build-size.md) |
| **A game on a small machine** — `linux-arm64` is an export target that has never run, so a Raspberry Pi wants the GL backend and a measured frame budget. | 0.8 | [PLAN-web-backends.md](PLAN-web-backends.md) |
| **Suspend and resume** — hooks a script answers on a phone call or a console's suspend, sounds held and let go on, and a tick that pauses. | 0.6 done | no plan |
| **Embedding on a page** — an npm runtime with a `<balaur-viewer>` element and a React wrapper, and a typed page API the page calls. | 0.6 | [PLAN-embed.md](PLAN-embed.md) |
| **Sealed export packs and stripped binaries** — web bytecode and optional deterministic pack encryption with a custom runtime or a key supplied by Balaur Cloud. | 0.6 | [PLAN-protection.md](PLAN-protection.md) |
| **Console export** — Switch, PlayStation and Xbox, each an NDA SDK that is not wgpu, winit or gilrs. | 0.8 | no plan |
| **XR** — OpenXR on desktop and standalone headsets, WebXR in the browser, and ARKit and ARCore behind the same seam. | 0.8 | no plan |
| **A progressive web app** — a service worker around the shell and the manifest `balaur export --target web` already writes. | (0.6) | [PLAN-embed.md](PLAN-embed.md) |
| **Signing, checked on every push** — `balaur export` signs on every target, proven with a certificate the runner makes rather than a secret it holds. | (0.2) done | no plan |
| **Parallel system execution** — once profiling demands it, since the gameplay tick is serial by design. | (0.7) | no plan |
| **A Linux AppImage** — each Linux release carries an AppImage that starts the editor with no install step, beside the tarball `balaur update` reads. | (0.4) | [PLAN-release.md](PLAN-release.md) |

Benchmarks are not on the roadmap: `examples/benchmark` and
`scripts/bench_compare.py` write `docs/BENCHMARKS.md` from a run on a real
machine, by hand at a release rather than on a shared runner.
