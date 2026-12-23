# The editor's screens

Every surface the editor draws: an ASCII mockup, the script that fills it, and
the screenshot that proves what it looks like. The review sheet: read a mockup,
open the PNG, write the complaint in §10.

The shell is a scene, `editor/scenes/main.toml`: each region is a node, and
each panel's node runs one script under `editor/scripts/panels/`, filled when
what it shows moved. `editor/scripts/layout.bs` computes every rect from the
room the screen leaves.

`scripts/uiaudit.sh` shoots whole shells, one a state, into `target/uiaudit/`;
`scripts/uiaudit.sh 03-script` shoots one. `scripts/views.sh` shoots one view
at a time: each dock panel cut out of the shell to its own PNG in
`target/views/`, plus two contact sheets, `_sides.png` and `_bottoms.png`.
Captures are offscreen at 1920 × 1080 device px (`OFFSCREEN_SIZE`) and
`ui_scale` 1.25, so the shell lays out at 1536 × 864 design px, above the
1240 px `COMPACT_WIDTH`. `26`, `27`, `29`, `30` and `38`–`41` change the docks,
the scale or the size on purpose. The screenshots are regenerated; the prose
is not.

---

## 1. The skeleton

A workspace re-fills the three docks and says which panels are open in each; a
tab's close mark takes one away and the mark menu at the head of the bar puts
it back.

```
┌──────────────────────────────────────────────────────────────────────────────┐
│ ● balaur  (Scene Script Animation Physics UI)        ▶ ⏸ ■   ⌕ command   ☾  │ 40
├───────────────┬──┬─────────────────────────────────────────┬─────────────────┤
│ Scene Outline │  │ ◇ main.toml  ‹›spinner.bs  ⚯events       │ Inspector Import│
│               │t │─────────────────────────────────────────│ ◉ NodeName      │
│  World        │o │                                         │ ▾ SECTION ──────│
│   ├ Ground    │o │                                         │  label  [value] │
│   ├ Ball    ‹›│l │        viewport  /  code  /  events      │  label  [value] │
│   └ Player  ‹›│  │                                         │                 │
│     ├ Sprite  │r │                                         │ ▾ EVENTS ───────│
│     └ Hitbox  │a │                                         │  ● hook() →     │
│               │i │                                         │                 │
│               │l │                                         │                 │
├───────────────┴──┴─────────────────────────────────────────┤                 │
│ Output Problems Assets                                      │                 │
│ ─────────────────────────────────────────────────────────  │                 │
│ 0.2 s  project  scene key 'color' has no handler            │ [＋ Add compo.] │ 174
├─────────────────────────────────────────────────────────────────────────────-┤
│ ● editing  16 nodes · 4 scripts  ● Scripts warm          Scene · Select    │ 24
└──────────────────────────────────────────────────────────────────────────────┘
  236               44      central (fills)                    288
```

| Region | Size | Node, script | Resizable |
|---|---|---|---|
| top bar | 40 px | `Head`, `panels/topbar.bs` | no |
| status bar | 24 px | `Status`, `panels/status.bs` | no |
| left dock | 236 px, at least 180 | `LeftSheet`, `panels/dock.bs` | no |
| right dock | 288 px, at least 220 | `RightSheet`, `panels/dock.bs` | no |
| tool rail | 44 px | `RailSlot`, `panels/rail.bs` | no, hides with the viewport |
| bottom dock | 174 px, at least 84 | `Bottom`, `panels/dock.bs` | no |
| hooks column | 136 px, inside the code sheet | `Code/Body/Hooks`, `panels/hooks.bs` | no, hidden from the sheet's head |
| stage | fills, at least 260 | `panels/stage.bs`, `panels/chips.bs` | no |
| code sheet | the stage | `panels/code.bs` | no |

---

## 2. Workspaces

Five, `defs::workspaces()`. Switching resets the tool to Select and opens the
panels `defs::workspace_docks` names, in the docks it names them for. That is
all a workspace does to the docks: what it opens closes again from the tab,
and what it leaves out opens from the mark menu without changing workspace.
Selection is workspace-independent.

| | Scene | Script | Animation | Physics | UI |
|---|---|---|---|---|---|
| tool rail (`defs::tools`) | select move rotate scale pen polygon bone tiles zoom | *(none; the rail hides)* | select move rotate scale bone polygon zoom | select move polygon zoom | select move zoom |
| viewport chips (`defs::chips`) | 3D · Perspective, Snap 0.5, Guides, Lights | none | Motion path, Snap 0.5 | Show colliders, Sleep bodies | Safe area, 1920 × 1080 |
| left · bottom · right | scene outline · output problems assets · inspector import | scene outline · output problems docs debugger · inspector | scene outline · timeline statemachine output library · inspector | scene · output problems profiler · inspector | scene outline · output problems assets · inspector import |
| screenshot | `01-scene-3d`, `02-scene-2d` | `03-script` | `04-animate` | `05-physics` | `06-interface` |

The Scene workspace in other states: `08` is the light theme and `09` a game
playing in the viewport with its HUD. `22` is the same logo drawn plain and
through a material's shader, `23` a 3D skin on three bones, `34` a selected
spot light with its cone, and `35` the pen tool. `21` is the Animation
workspace with the bone tool.

---

## 3. Left dock: `panels/scene_tree.bs`, `panels/outline.bs`

The tree's header carries the search field and a facet chip row (3D, 2D,
Physics, Draws, Interface, Script); a chosen chip flattens the tree to the
nodes carrying a component with that tag. A row shows a lock or a hidden mark
where it has one, and a selected row that is not the active one reads bold.

```
┌──────────────────────────────┐ 236
│ Scene  Outline            ＋ │     tabs, and the add button
├──────────────────────────────┤
│ ▾ ◉ World                    │     depth 0, bold
│ ├─ ▣ Ground                  │     rails are mono ├─ └─ │ glyphs
│ ├─ ○ Ball                 ‹› │     trailing ‹› = has script
│ ├─ ◆ Spinner              ‹› │     selected = solid accent pill
│ ├─ ◐ Platform             ‹› │
│ ├─ ▾ ○ CrateA             ⧉  │     trailing ⧉ = prefab instance
│ │  ├─ ● Crate               │     an instance's children are dimmed
│ │  └─ ◆ Lid                 │
│   … scrolls …                │
└──────────────────────────────┘
```

---

## 4. Centre

### 4a. Viewport: `panels/stage.bs`, `panels/chips.bs` (`01`, `02`, `05`)

```
┌────────────────────────────────────────────────────────┐
│ ┌3D · Perspective┐ ┌Snap 0.5┐ ┌Guides┐ ┌Lights┐       │ chips
│                                                        │
│                    (the game's scene renders here)     │
│                                                        │
│ ┌x → y ↑ z ↓┐                        ┌ − │ 100 % │ ＋ ┐│ axis, zoom
└────────────────────────────────────────────────────────┘
```

Selection, gizmos, colliders, guides and the motion path are 3D lines drawn
by `gizmo.bs`, `gizmo2d.bs`, `overlays.bs`, `rig.bs` and `polygon.bs`, under
the `ViewportLines` node.

### 4b. Code: `panels/code.bs`, `panels/hooks.bs` (`03`, `24`)

```
┌───────────────────────────────────────────────────────────┐
│ scripts/spinner.bs                         ☰  ▥  ⛶  —     │ head
│  1 // Spins in place; the `reverse` action   HOOKS IN FILE│ 136
│  2                                           ┌──────────┐ │
│  4 pub class Spinner {                       │● init    │ │
│  5     pub speed: float = 2.0,               ├──────────┤ │
│  6     pub clockwise: bool = true,           │● reverse │ │
│    breakpoints, problems, warnings and the   │● update  │ │
│    stopped line all live in the gutter       └──────────┘ │
│                                              ● unsaved·⌘S │
└───────────────────────────────────────────────────────────┘
```

One pane for `.bs` and `.wesl`, one sheet with the hooks down its right; a
shader swaps the hooks list for a `SHADER` label and turns gutter clicks into
value previews. The code scrolls both ways, and the line numbers stay put
when it scrolls sideways.

### 4c. Events: `events.bs`, `panels/events.bs` (`16`, `33`)

One row per `[[nodes.bindings.rows]]` entry on the selected node: an event
dropdown, a `when` field, an action, a target picked from the scene's nodes or
its variables, a value, and a delete. *Add row* and *Convert to script* sit in
the header; the scene's variables and the node's own script hooks are listed
below the rows.

### 4d. The code sheet's head (`17`)

The code has the centre to itself; the scene and the code never share it. The
head names the file and carries three buttons: the hooks column, expand
(focus) and minimize, which folds the code back to the scene and leaves its
tab open. Hidden, the hooks column goes and the code takes the sheet's width.
A folded dock's handle sits in the head, at the end the dock folded towards,
since the code covers the stage edge it sits on otherwise.

### 4e. Focus: `shell::toggle_focus` (`37`)

The code pane with the window to itself: `⇧⌘\`, or the code sheet's expand.
The three docks fold and their handles wait in the code's head; the file's
hooks list stays. Leaving puts back the layout focus folded. A panel opened under it,
from `⌘K`, the mark menu or a diagnostic, ends focus rather than being shut
again.

### 4f. Geometry assets: `geometry.bs`, `geobrush.bs`, `pen3d.bs`

```
┌ selftest_ground.toml ─────────────────────────────────────────────┐ scene tab
│ [Raise|Lower|Smooth|Hole]  r 1.5  × 0.10   [Shaded ▾]             │ chip strip
│                                                                   │
│             ╱▔▔╲    the surface, its wireframe, the brush ring    │
│        ____╱    ╲_______                                          │
└───────────────────────────────────────────────────────────────────┘
  inspector: rows × columns, holes · the picked sample's height
```

A `mesh`, `path3d`, `heightfield`, `voxels` or `skeleton_profile` file opened
from the Assets dock (or `open:<path>`) takes the scene tab as a preview. The
preview is built from the file and never written as a scene. The strip's Modes
row carries the asset's chips:

- `mesh`: Wireframe and Normals over the definition's own drawing.
- `path3d`: the Pen in 3D, Closed. A click appends an anchor on the level plane
  through the last one, ⇧ drags a point upright, ⌥ breaks a handle pair, a
  right click removes an anchor.
- `heightfield`: Raise, Lower, Smooth and Hole under a ring, with the reach
  (`r`, in samples) and the strength beside them. A right drag in Hole fills one.
- `voxels`: Add puts a cell on the face under the pointer, Remove takes the
  cell out.
- `skeleton_profile`: the bones at rest down the humanoid's chain, Names.

What is picked shows in the inspector: an anchor's position, a sample's height,
a cell, a bone's rest. Each edit rewrites the file and is one undo
(`history::record_file`). Self-tests `test:mesh_preview`, `test:path3d`,
`test:heightfield`, `test:voxels` and `test:skeleton_profile`.

### 4g. Input map: `inputmap.bs`, `datadoc.bs`, `panels/datadoc.bs`

```
┌ input map  project.toml [input.actions]        [action name] (+ Add action) ┐
├─────────────────────────────────────────────────────────────────────────────┤
│ action           keys, buttons and axes                                     │
│ jump             (Space) (Pad south) (+)                                    │
│ move_x           (A / D) (Stick left_x) (+ press…)                          │
└─────────────────────────────────────────────────────────────────────────────┘
  inspector: the picked action's bindings, each with ×, and Remove action
```

`[input.actions]` as a centre tab, from the mark menu or `Open the input map`
in the palette. A chip is a binding; clicking it takes it off. The plus waits
for the next key, mouse button, pad button or stick pushed past 0.6, and
Escape gives up. Self-test `test:input_map`.

### 4h. Translations: `translations.bs`, `datadoc.bs`

```
┌ translations  12 keys · 2 locales · 3 missing  [Missing only]  [key or locale] (+ Add key) (+ Add locale) ┐
├────────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ key               en                   ro                                                                  │
│ menu.title        [SPINNER]            [⚠ missing]                                                         │
└────────────────────────────────────────────────────────────────────────────────────────────────────────────┘
```

Every `strings/<locale>.toml` as one table, a key a row and a locale a column.
A `strings/*.toml` opened from the Assets dock lands here. An empty cell reads
`⚠ missing`, and Missing only keeps the rows some locale lacks. Add locale
makes `strings/<code>.toml`. A picked key's text in every locale is in the
inspector. Self-test `test:translations`.

### 4i. Rigging: `polygon.bs`, `polygonchips.bs`, `weightview.bs`, `rig.bs`, `boneedit.bs`, `rigsection.bs`

```
┌ [Outline|Polygons|UVs|Weights]  [Root ▾] [px 40] [× 0.5] [Auto] [Normalize] [Smooth] ┐
│                                                                                      │
│        ◆━━━━━━━━━━━━━◆━━━━━━━━━━━━━━━◇  Root, Tip                                     │
│     ▓▓▓▓▓▓▓▓▓▓▒▒▒▒▒░░░░░░░░                                                           │
│     ▓▓▓▓▓▓▓▓▓▒▒▒( ○ )░░░░░░    the picked bone's weights, cold to hot                 │
│     ▓▓▓▓▓▓▓▓▓▓▒▒▒▒▒░░░░░░░░    ○ the brush, at its radius                            │
└──────────────────────────────────────────────────────────────────────────────────────┘
  Inspector, a vertex picked:            Inspector, a bone picked:
  ▾ vertex                               ▾ bone
  Picked     3                           Name    [Tip          ]
  Position   [x -0.17][y -0.36]          Parent  [Root        ▾]
  UV         [x  0.33][y  0.86]          [Add bone][Reset rest][Set rest][Key pose]
  ▸ Weights  Root 0.90 · Tip 0.10        ▾ bone2d …
```

The Polygon tool's modes are strip chips: Outline, Polygons, UVs and Weights.
Outline adds Auto polygon, which traces the texture's alpha
(`render::trace_texture`), with its tolerance beside it. Polygons adds
Triangulate, which fills the mesh from its outline and inner points, and
Clear. Weights adds the bone painted, the brush's radius and strength, and
Auto, Normalize and Smooth, which act on the picked vertices or all of them.
The strip ends in a line saying what a click, a drag and a right click do in
the mode in hand, and what the commands reach.

In Outline a click adds a point on the nearest edge, taking the mean of that
edge's weights, and ⌥-click adds an inner one. A click on a point picks it, ⇧
adds to the pick, a drag moves it, and a right click or Delete removes it.
Triangles Triangulate made are made again when the outline changes;
polygons drawn by hand stay. Entering Weights takes into the skin any bone
the rig has gained.

In Weights the picked bone's weights fill the mesh, blue for none through
green and yellow to red for all of it, each triangle cut four ways a side so
a weight blends across it. The brush is a ring at its radius under the
pointer.

The Inspector shows the first picked point as a `vertex` section. A bone
shows a `bone` section above its `bone2d`: its name, the bone it hangs from,
and Add bone, Reset rest, Set rest and, with a clip armed, Key pose. A rename
or a reparent moves the skins and inline clip tracks naming the bone with it.
Bones draw and pick first in every 2D workspace. The Rig bone tool, on the
Scene and Animation rails, grows a bone with a click on empty ground, turns a
bone with a drag on it, one `pose bone` undo step a drag, and sets a tip
bone's length and angle with a drag on the ring at its tip. A 2D bone's name
stands 18 design px tall at any zoom.

A polygon the engine reports no box for, a skinned one, picks over its own
outline rather than a small box at its origin. In the Scene tab a
double-click on a row renames it, and a tree level indents half a row,
squeezed so all the levels together take at most 40% of a row's width.

`test:rig_sprite` builds all of it on `examples/rig`, a stage a frame, and
`rig_sprite:<stage>` stops at `cut`, `uvs`, `bones`, `weighed` or the posed
rig for a picture. The pictures are in `target/asset-tools-shots/rigging/`.

---

### 4j. Documents: `viewer.bs`, `strip.bs`, `canvas.bs`, `assetdoc.bs`, `preview.bs`

A file tab that is not a scene, code or text shows in one frame. The chip
strip heads it, its groups left to right: modes, toggles, numbers, the view,
then the Text chip and the zoom. A chip is `items/chip.toml` in the `chip`
role, and the viewport's chips are filled by the same `strip::group`. What
the file is, and the part of an asset picked, is the Inspector's.

```
┌──────────────────────────────────────────────────────────────────────┐
│ [Frames|Tags|Slices] [Numbers] [ 8 ][ 8 ] [Cut][+ Tag]  [Text] − Fit + │ strip.bs
├──────────────────────────────────────────────────────────────────────┤
│            the editor's room: a picture on the zoom canvas,  │ TOML   │
│            boxes over it, a sample, a waveform, a sheet      │ beside │
├──────────────────────────────────────────────────────────────────────┤
│ the foot, for what plays                                             │
└──────────────────────────────────────────────────────────────────────┘
```

| File | Editor | Picks into the Inspector |
|---|---|---|
| image | zoom canvas, pixel grid past 8×, RGB, R, G, B, A, Mip | size, scale, pixel and colour under the pointer, the mip level's size, the filter it is read with |
| font | Sample, Glyphs, a chip per OpenType feature | family, style, metrics, features, scripts, faces of the family; a `.fnt` face's pages |
| sound | waveform per channel; a drag sets the loop region, a click seeks; Volume, Clear loop | length, rate, channels |
| model | the preview scene, posed by its own clips; the clip and the play bar under the viewport | meshes and triangles, materials, joints, clips to play |
| `sprite_sheet` | frames boxed and numbered, Tags, Slices dragged with their centre and pivot, Cut by size or By count, with Margin and Spacing | the frame, tag or slice clicked |
| `tileset` | tiles boxed by id, Collision points, Terrains painted, a rules terrain's rules with + Rule, Animation, layout | the tile, terrain or rule clicked; a rule's pattern as a 3×3 grid of chips |
| `material` | Sphere, Cube, Plane or Quad (2D), a Light number dragged to turn the light; Preview opens a read-only scene (`#preview`) | the material's rows |
| `camera_effects` | a chip per pass in `post`, off in the preview alone; Preview over a stock scene | its fields |
| `multimesh` | Preview draws the mesh at its instances | its fields |
| `texture` | its source picture on the zoom canvas | its keys |
| `text_style`, `font` | a sample in the style or the face | its fields |
| `widget_theme` | every kind in rest, hover, pressed, disabled, focus; Open in Theme window | its tokens |
| any other asset | its TOML beside | its fields, by schema or by value |
| `.csv` | `plugins/csvtable.bs`: a row per line, Header | its name |

An edit writes the file and is one step of the document's own undo
(`assetdoc.bs`). New in the Assets dock lists `assets::types()`.
`test:asset_docs` covers the table, and `test:asset_rows` an asset's rows
through their own controls. The material strip, its Quad preview and
the pass chips are in `target/asset-tools-shots/audit/`.

Every editor above is one entry in `asseteditors.bs`: the types and
extensions it opens, whether it draws on the canvas, and its chips, fill,
room, pressed, clicked, gestured and option handlers. A type is matched
before an extension, the last entry to register wins, and a file no entry
claims opens in the generic editor. `asseteditors::built_in` registers the
editor's own.

A plugin registers one from `register()`, naming its methods:

```
{ asset_editors: [{ extensions: ["csv"], types: [], title: "Table",
                    chips: "chips", fill: "fill", pressed: "pressed" }] }
```

Each method hears the file as `file` (project-relative) and `path`. `chips`
answers `{ modes, toggles, view }`, each a list of `{ key, label, on,
tooltip }`. `fill` puts rows on `host` with `kit_rows`, as a dock does.
`pressed` hears a chip's `key` and answers whether it took it. A file
claimed by its extension opens as a document with no Text chip, and the
Inspector shows only its name. `test:plugin_asset_editor` opens a `.csv`
through `plugins/csvtable.bs`.

## 5. Bottom dock: `panels/dock.bs`

Fifteen panels, of nineteen in all; the workspace says which are open, and a
registered plugin's joins the bottom dock. Every tab carries a close mark, and
a dock emptied of tabs gives its room back to the stage.

```
┌────────────────────────────────────────────────────────────────────┐
│ Output Problems 3 Assets                                           │
│                                     [filter…] all warn error clear │
│ ────────────────────────────────────────────────────────────────── │
│ 0.2  s  project     scene key 'color' on 'Lid' has no handler      │ mono
└────────────────────────────────────────────────────────────────────┘
```

| Tab | Script | Content | Shot |
|---|---|---|---|
| Output | `panels/output.bs` | timestamp · tag · message, filtered by level and a query | `01` |
| Problems | `panels/problems.bs` | lint findings, errors first, each a clickable `file:line` | `10` |
| Assets | `panels/assets.bs`, `cards.bs` | cards over a `res://` breadcrumb, an image's the image, a material's, model's and scene's a picture drawn of it; new folder, rename, delete | `11`, `25` |
| Timeline | `panels/timeline.bs` | the clip picker and chips, a lane per track, the curve view, the play bar; §5a | `15` |
| State machine | `panels/statemachine.bs` | the machine's states as a graph or as rows, one nested level at a time | §5c |
| Debugger | `panels/debugger.bs` | continue, over, into, out, the pause reason, frames and locals | `12` |
| Recordings | `panels/recordings.bs`, `panels/lanes.bs` | a row a recording, the verify switch, and the replay's lanes | `13` |
| Profiler | `panels/meter.bs` | the frame's cost, then per-script cost rows | `14` |
| Cost | `panels/meter.bs` | draws and triangles, then a bar per node | `31` |
| Library | `panels/library.bs` | material, lighting and template cards behind chips | `32` |
| Event map | `panels/event_map.bs`, `eventmap.bs` | each event, then who sends it and who hears it, each a clickable `file:line` with its finding; Live lists what the playing game delivered, each under its cause | `45` |
| Docs | `panels/docs.bs` | the script reference, module by module, from the running engine | — |
| Tiles | `panels/tiles.bs` | the tile set's palette, and the layers it paints into | — |
| Weights | `panels/weights.bs` | a polygon's bone weights | — |
| Bone map | `panels/bonemap.bs` | a rig's bones matched to a skeleton's | — |
| *plugin* | `panels/plugin.bs` | whatever the plugin's panel fills | `19` |

### 5a. Timeline: `timeline.bs`, `animedit.bs`, `curves.bs`, `onion.bs`

The clip the selection's player plays, or an `animation_library` file opened
from the Assets dock, played on a preview scene of its own (its × goes back
to the player). A press on a key picks
it, Shift adds, a drag from nothing boxes, and a drag on a picked key moves
every picked one, and a middle drag pans. A press on the ruler scrubs.
Delete, ⌘C and ⌘V act on the picked keys. The wheel over the ruler, or with ⌘
or Ctrl held, zooms time on the pointer; a sideways swipe or Shift and the
wheel pans it, as does the time bar under the lanes once zoomed in. A lane's
lamp is grey while it is held out of the preview and green while soloed.

```
┌ Timeline ───────────────────────────────────────────────────────────────┐
│ [walk ▾] ＋ ⧉ ✎ 🗑  (●)(⌁)(▦)(∿)(👻)   (⚿)(−) 2.00 s [linear ▾] − 100 % ＋ │ icon chips; the row scrolls
├────────────────────────────┬────────────────────────────────────────────┤
│                            │ 0.00    0.50    1.00    1.50    2.00       │ ruler
│ ● rotation_euler       ··· │ ◆───────────────◆───────────────◆          │ ··· mute, solo, move, remove
│ ● position             ··· │ ◆───────────────◆═══════════════◆          │ picked keys in the accent
│ ● call                 ··· │         ▸on_step                           │ a method track by name
│ ＋ track                    │                 │ playhead                 │
├────────────────────────────┼────────────────────────────────────────────┤
│ position · linear          │ ·.·:·.·  curves, a colour a channel  ○     │ Curves on; ○ an ease handle
├────────────────────────────┴────────────────────────────────────────────┤
│ ▶ ⟲  0.42 / 2.00 s  ━━━━━━━━━●━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━  1× ▾   │ the play bar
└─────────────────────────────────────────────────────────────────────────┘
  inspector, a key picked: KEY · Time · Value · Ease · Interpolation
```

While Record is lit (in the danger colour), every edit to a node under the
player keys what it changed at the playhead, its track made where missing: a
drag in the viewport, a bone's turn (its rotation alone) or an inspector row.
The key lands in the edit's own undo step. Scrubbing keys nothing.

A picked key's time, value and `ease`, and its track's `interpolation`, are
rows at the head of the inspector (`keyrows.bs`). In the Animation workspace
a node's row that a track can key carries a key icon, which keys it at the
playhead. Mute and Solo change the preview only; the file keeps every lane.
Onion skin ghosts the rig at the keys before and after the playhead in the
viewport, posed by the engine's own player.

Shots: `target/asset-tools-shots/animation/`. States: `test:transport`,
`test:timeline_play`, `test:clips`, `test:keys`, `test:tracks`,
`test:time_view`, `test:anim_library`, `test:curves`, `test:record`.

### 5b. The play bar: `transport.bs`, `scenes/items/transport.toml`

One module for anything that plays: play and pause, loop, the time, a
scrubber and a speed. Space plays and pauses whichever bar is on screen.

```
│ ▶ ⟲  0.42 / 1.20 s  ━━━━━━━●━━━━━━━━━━━━━━━  1× ▾ │
```

| Call | What it does |
| --- | --- |
| `transport::mount(host)` | puts the bar under `host`, an empty node, as its one child |
| `transport::fill(state, host, now, heard)` | writes `now`, a `transport::Bar`, onto the bar; every press calls `heard(state, data, value)` |
| `transport::ask_of(data, value)` | what a press asks: `PLAY`, `PAUSE`, `LOOP`, `SEEK` with a time, `SPEED` with a rate |
| `transport::advance(now, delta)` | the clock a host steps its frame with: on by `speed`, wrapped when `looping`, stopped at the end when not |
| `transport::toggle_shown(state)` | what Space runs: plays or pauses the bar on screen |

A `Bar` holds `playing`, `looping`, `time`, `length`, `speed` and `fps`, 0
to count in seconds. The host keeps the time; the bar keeps nothing.

### 5c. State machine: `statemachine.bs`, `panels/statemachine.bs`

```
┌ State machine ─────────────────────────────────────────────────────────┐
│ Hero › move  [Graph|List] [Live] [Text]  start [walk ▾]  now run  add state  − 100 % + │
├────────────────────────────────────────────────────────────────────────┤
│  ┏━━━━━━┓  fast · 0.2 s    ┌──────┐                                    │ start accented
│ ○┃ walk ┃●━━━━━━━━━●━━━━━▶○│ run  │●                                   │ a blend's marker
│  ┃ wave ┃                  │ bow  │                                    │ along the live arrow
│  ┗━━━━━━┛                  └──────┘                                    │
│              ┌╌╌╌╌╌╌╌╌╌╌╌┐                                              │
│             ○╎ jump  ›   ╎●     a nested machine: dashed, double-click │
│              └╌╌╌╌╌╌╌╌╌╌╌┘                                              │
└────────────────────────────────────────────────────────────────────────┘
  inspector: the picked state's clip and start, or the picked transition's fields
```

The Graph view is a `graph` widget. A state is a box, the start state's
outlined in the accent and the running one filled with it. A transition is
an arrow saying its condition and blend time. A drag from a box's right
port to another's left port adds a transition, a drag of a box writes
`[positions]` into the machine, and each is one undo. A click picks a state
or an arrow, and the inspector shows its fields in place of the node's
components until `node` is pressed. A nested machine opens as its own level
on a double click, and the breadcrumb goes back. While the game runs with
Live on, the blend into the running state draws its progress along its
arrow. List shows the level as rows, one a state and one a transition, and
Text puts the level's TOML beside either.

Shots: `graph.png`, `nested.png`, `picked.png` and `live.png` under
`target/asset-tools-shots/statemachine/`, from `test:machine_graph`,
`test:machine_nested`, `test:machine_pick` and `test:machine_live`.

---

## 6. Right dock: `panels/inspector.bs`, `drawers.bs`

```
┌────────────────────────────────┐ 288
│ ◉  Spinner   MeshInstance3D    │ title, its type beside it
│ [ Search                     ] │
│ ▾ TRANSFORM ─────────────── ×  │ caret, title, enabled, ×
│ Position   [x 0.00][y 0.00][z] │
│ ⚠ Scale    [x 0.00][y 0.00][z] │ a warning: a mark on the label
│ ▸ Advanced · 3                 │ a group, shut until it is opened
│ ▾ SCRIPT ───────────────────── │
│ Source     [ scripts/x.bs pick]│
│ Clockwise  [x]                 │
│ Speed      [ 3.50      ] reset │ off its default: a chip on the row
│                                │
│ [      ＋ Add component      ] │ accent
└────────────────────────────────┘
```

A row's control follows its property's type: number field, vector of number
fields, checkbox, dropdown, swatch, pills, node path, asset path with its own
rows under it, or a text field. A `list` or `map` is a head that adds and an
entry's row that takes it out; a `record` or `variant` is a head and its
fields. Component sections come from `scene::component_schema`, so a plugin's
component gets a section for free. The transform is one of them:
`[nodes.transform]` in the file, `node.transform.position` in a script, and a
node that names none has none. A row is labelled from its property name
(`half_extents` reads "Half extents"). Its label carries the schema's
`description` as a tooltip, then what its mark says: a warning, or that it
changes what the prefab sets.

Only the rows on screen are nodes. An edit writes one property, and the change
log rewrites that row.

The Import tab (`panels/import.bs`) shows the file the Assets tab has
selected.

---

## 7. The mark menu: `menu.bs`

The mark at the head of the bar is the shell's one menu, opened with a left
click. It holds the command palette, Settings, the theme, the input map, the
translations, Export and About,
each a command of `commands.bs` beside its key's chord, then every panel
with a tick beside the open ones, two to a line. Its last row puts the current
workspace's panels back. A folded side dock is a rail of the same marks: the
one that opens it, then one per panel it holds. Shot `36-menu`, whose `menu`
state draws the rows as a sheet, since no offscreen run can click a popup open.

---

## 8. Overlays and windows

| Surface | Script | Shot | State |
|---|---|---|---|
| Command palette | `palette.bs` | `07` | ⌘K, or `palette` |
| Input overlay | `panels/inputview.bs`: key chips, click ripples, drawn cursor | `18` | `input` |
| Plugin window | `plugins.bs`, `panels/plugin.bs` | `19` | `test:plugin_docks` |
| Showcase driver | `showcase.bs`: scripted input for the manual's clips | — | `show:<name>` |
| Font sheet | `shell_checks::font_sheet`: every script the chain covers, the faces, the icon font | `28` | `font_sheet` |
| Theme window | `themewin.bs` on `window::sheet_form`, pages down the side, each role drawn as itself | `42`, `43` | the mark menu's Theme, `theme:<page>:<role>`, or a `widget_theme` document's Open in Theme window (`test:game_theme`) |
| Populate | `populate.bs` on `window::sheet_form`, one row per option of the layout picked | `44` | Populate… on a `multimesh3d` or `multimesh2d` section, or `populate` |
| Changed on disk | `disk::fill` on `window::sheet_form`, a row per file with its two answers, and both for all | — | a file changed under unsaved edits, or `test:disk_changed` |

A state is passed as `balaur edit --state <list>`. The theme window is the one
sheet whose rows change the chrome around them: an edit to a user theme is worn
at once, and a bundled theme is read-only. Opened over a game's `themes/*.toml`
it wears nothing: each edit is written to the file as one step of its
document's undo, and the document's sheet draws it.

```
┌ Theme ────────────────────────────────────────────────────── Save  Close ┐
│ Colours  34   │ [dusk ▾] [based on dark ▾]           Duplicate  Delete   │
│ Text     25   │ name         [dusk                                    ]   │
│ Controls 39   │ …/balaur/themes/dusk.toml · states only what differs      │
│ Boxes    31   │ chip         ( chip )                          [editing]  │
│ Layout   32   │   table      (role) (hover) + active + focus + touch      │
│ Kinds     3   │   fill       ■ [sunken                             ▾]    │
│ Problems  0   │   color      ■ [dim                                ▾] ×  │
│               │   size       [              11                      ]    │
│               │   add        [add a key…  ▾]                              │
│               │ dim on sunken: 6.22:1, reads at AA                        │
└──────────────────────────────────────────────────────────────────────────┘
```

Populate is Godot's Populate Surface over the selected multimesh. The rows
follow the layout: a surface asks which node, a grid its columns and rows,
a ring its radius. The last row says where the list will land.

```
┌ Populate ─────────────────────────────────────────────────────── Close ┐
│ Layout        [surface                                          ▾]   │
│ Surface       [/Main/World/Ground                               ▾]   │
│ Count         [                       50                         ]   │
│ Rotation      [                      1.00                        ]   │
│ Tilt          [                      0.00                        ]   │
│ Scale         [                      1.00                        ]   │
│ Random scale  [                      0.20                        ]   │
│ Seed          [                         1                        ]   │
│ Writes        the scene's [[assets]] block #blades                     │
│ [                          Populate                                ]   │
└────────────────────────────────────────────────────────────────────────┘
```

---

## 9. Folded, moved and resized

The same shell with a dock taken away, a panel moved, the scale raised or the
screen changed. `layout.bs` computes every rect from the room left, so none of
these has code of its own; the shots prove the rects still add up.

| Shot | State | What changes |
| --- | --- | --- |
| `26` | `shut:left,shut:right` | Both side docks fold to their handles in the top corners; the tool rail moves to the left edge and the bottom dock spans the full width. |
| `27` | `move:output:left,move:assets:right` | Output joins the left dock's tabs and Assets the right's (`docks::move_to`). See D25. |
| `29` | `scale:1.8` | 1067 design px, under `COMPACT_WIDTH`: the workspace and bar labels fold to icons, and the dock's filter and level pills drop out. |
| `30` | `scale:2.4` | 800 design px: the tool rail goes to two columns, the viewport keeps two of its chips, and the side docks hold their widths while the stage narrows. |

`38`–`41` set the framebuffer with `--size`, and the last three add `--touch`,
which raises the scale to the 44 px touch target. The classes are
[PLAN-responsive.md](PLAN-responsive.md)'s.

| Shot | Size | Classes | What changes |
| --- | --- | --- | --- |
| `38` | 1920 × 1080 | `pointer`, `wide`, `tall` | Nothing: the default shell, as `01`. |
| `39` | 834 × 1194, touch | `touch`, `medium`, `tall` | Workspace labels fold to icons, both side docks fold to handles, and the bottom dock runs the full width. |
| `40` | 390 × 844, touch | `touch`, `narrow`, `tall` | The bottom dock folds to a ▲ chip beside the zoom reading; the top bar ends after the fourth workspace. See D24. |
| `41` | 844 × 390, touch | `touch`, `medium`, `short` | The bottom dock folds away and the tool rail goes to two columns; the top bar is cut at the right edge. |

---

## 10. What the screenshots show is wrong

Open defects, reproducible from the state in the last column. A fixed one is
dropped; git holds it.

| # | Defect | Where | Seen in |
| --- | --- | --- | --- |
| D4 | **Long property names widen the inspector.** `Angular damping` and `Center of mass` widen the label column and the panel with it, though the values stay inside the window. | `panels/inspector.bs` | `02`, `20`, `34` |
| D10 | **The Script workspace's inspector is ~500 px of nothing** between Events and Add component. | `panels/inspector.bs` | `03`, `12` |
| D13 | **The palette card has no edge.** Card fill ≈ scrimmed background, the first-row highlight is narrower than the rows, and the list clips mid-row with no scroll cue. | `palette.bs` | `07` |
| D14 | **Script identity is stated four times:** the tree's `‹›` glyph, the hooks sidebar, the inspector's Events section and the events document tab. | across | `03`, `16` |
| D15 | **The dock tab row is 12 controls wide:** the tabs, a filter field, three level pills and clear, with no grouping. | `panels/dock.bs` | `01` |
| D24 | **The top bar clips instead of folding on a narrow screen.** At 390 px the bar ends after the fourth workspace: UI, play, pause, stop and the command pill are not drawn, so a phone cannot start the game from the bar. At 844 × 390 the last control is cut at the edge. | `panels/topbar.bs` | `40`, `41` |
| D25 | **A moved panel draws in the wrong dock.** Output moved to the left dock shows an empty body; Assets moved to the right draws its toolbar there and its cards in the bottom dock. | `docks::move_to`, `panels/dock.bs` | `27` |
| D26 | **Whatever draws at the top of the stage sits under the viewport's chip strip.** The font sheet's `FONT COVERAGE` and a playing game's `Score 0` overdraw `3D · Perspective` and `2D · Orthographic`. | `panels/chips.bs` | `09`, `28` |
| D27 | **Bone names overdraw each other.** A chain's labels sit at their joints at one size, so `Plume`, `Plume2`, `Plume3`, `Elbow` and `Hand` pile into one unreadable block. | `rig.bs` | `21` |
| D28 | **Deep tree rows clip names mid-word.** Past the fifth level the row runs out of width and cuts `Plume2` to `Plum` and `Hand` to `Ha`, with no ellipsis. | `panels/scene_tree.bs` | `21` |

### Where the measurements live

The token set is in `editor/themes/`: each theme a folder of a dark and a light
half, and `roles.toml` for the roles every theme shares. Type is four sizes,
`style::SMALL` 11, `MEDIUM` 12, `LARGE` 14 and `EXTRA_LARGE` 17, and a call
site names one of those or takes the size its `role` carries. The rest, dock
sizes and seams, live in the scene and the roles that draw them.
