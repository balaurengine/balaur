# Plan: an editor for every asset

Every kind of file a project holds opens in an asset editor of its own: a
picture to look at, the controls to change it, and a way to make one from
nothing. Every asset editor sits in one frame, so they share a look, a chip
strip and the same rules. Design comes first: the mockups below are what each
step builds, and a step starts once its mockup is agreed.

## What there is

Every step below is built except the four pieces listed below. The frame
(`docs/EDITOR-SCREENS.md` section 4j) is asset documents with their own undo
(`assetdoc.bs`), the strip the viewport shares (`strip.bs`), the zoom canvas
(`canvas.bs`), the text beside, and New over `assets::types()`. On it sit
the viewers, the sheet, tile set and preview editors, the Timeline, the state
machine graph, the rigging tools and the project's data tables.

What is left, by step:

- **9.** A sound's import sidecar settings beside its waveform.
- **10.** A model's material opening in its own editor.

## Rules every asset editor keeps

1. **An asset opens as a document.** A `.toml` holding `type` opens the asset
   editor its type registers, and a type with none opens the generic one. A
   `.toml` holding `[nodes]` stays a scene, and any other `.toml` stays text.
2. **The chip strip heads it.** The viewport's strip (`panels/chips.bs`,
   `center::fill_chips`) is the one every document has. Its groups run
   left to right: modes, toggles, view, then zoom at the far end. A chip is
   `items/chip.toml`, worn in the same roles.
3. **The inspector holds the asset.** While an asset document is in front,
   the inspector shows the asset's own rows, as it shows a node's. A row's
   edit and a drag in the editor both write one property.
4. **The text is one chip away.** A Text chip shows the file's TOML beside
   the editor, in the code sheet's colours. An edit on either side shows on
   the other.
5. **An edit is one undo.** Every gesture goes through `history`, is saved by
   `assets::save`, and reaches a running scene through the reload a save
   already makes.
6. **Made from nothing.** A type the editor can make offers New in the Assets
   dock, and in the inspector beside an empty asset row. The new file starts
   from the schema's defaults, in `assets::directory(type)`.
7. **One part, one module.** A canvas that zooms, a transport that plays and
   a set of lanes are each one module that every asset editor needing them
   calls (Shared parts, below). No asset editor draws its own.
8. **A state and a shot.** Each step lands with a `test:<name>` self-test,
   and a screenshot and mockup in `docs/EDITOR-SCREENS.md`.

The frame, for any asset:

```
┌ hero.png ×  walk.toml ×  ─────────────────────────────────────────────┐ doc tabs
│ [Mode a|Mode b]  [Grid] [Alpha]  [View ▾]           [Text]  − 100 % ＋ │ chip strip
├───────────────────────────────────────────────────────────────────────┤
│                                                                       │
│                  the asset editor's own body                          │
│                                                                       │
├───────────────────────────────────────────────────────────────────────┤
│ ▶ ❚❚ ⟲  0.42 / 1.20 s  ━━━━━━━●━━━━━━━━━━━━━━━  1×                    │ transport, when it plays
└───────────────────────────────────────────────────────────────────────┘
  inspector: the asset's rows · Text chip: the TOML beside the body
```

## Shared parts

1. **Asset documents.** Built: `kind_of` reads `type` and gives an asset
   kind, `documents.bs` opens its document, and `inspector.bs` takes the file
   as the thing inspected. The generic asset editor is the Inspector's rows
   over the Text chip's TOML. A `physics_material`, a `camera_effects` and a
   `font` definition each open from New, a row's edit is written to the file,
   and one undo takes it back. `test:asset_docs`.
2. **The chip strip, shared.** Built: `strip.bs` fills every document's
   groups, and `strip::group` fills the viewport's toggles and the Polygon
   and geometry modes, in the same chip scene and role. The image viewer's
   zoom is strip chips. `test:asset_docs` reads one role on both strips;
   `docs/EDITOR-SCREENS.md` section 4j holds the rules.
3. **The text beside.** Built: the Text chip splits the body with the file's
   TOML. A typed edit re-reads the asset and a row's edit rewrites the text in
   the same pass, each one undo; text that does not parse is held as what is
   wrong with it. `test:asset_docs`.
4. **The canvas.** Built: `canvas.bs`, a zoom-and-pan surface with the
   checker and a pixel grid past 8×. The wheel zooms on the pointer, a middle
   drag pans, and Fit or F fits. The image, the sprite sheet, the tile set
   and a `texture` asset draw on it, and `test:asset_docs` zooms each the same
   way. The glyph grid stays a grid of cells in the face, sized by the font.
5. **The transport.** Built: `transport.bs` and
   `scenes/items/transport.toml`, its calls in `EDITOR-SCREENS.md` §5b, held
   by `test:transport`. The Timeline, the sound viewer, a sprite sheet's
   tags and a model's clips mount it.
6. **New from nothing.** Built: `assets::types()` lists the registered
   types, the Assets dock's New menu lists them, and `starters.bs` gives each
   its first table, the schema's defaults or the least a type loads with.
   `test:asset_docs` makes every type, closes it and opens it again.

## Files the engine imports

7. **Image.** Built: R, G, B and A chips beside RGB set `widget_image`'s
   `channels`, and the Mip chip steps its `mip_level`. The Inspector holds
   the pixel under the pointer and its colour, the mip level's size,
   `pixels_per_unit` and the `filter` the sidecar or the project reads it
   with. `test:asset_docs`. An import packs no atlas: `balaur atlas` writes a
   sprite sheet, which opens as step 18.
8. **Font.** Built: the typed sample at three sizes, the Glyphs grid of every
   character the face maps, and a chip per OpenType feature setting
   `font_features` on the sample. The Inspector holds the family, the metrics,
   the scripts its characters cover, and the other faces of its family under
   `fonts/`; a `.fnt` face lists its pages. `ui::font_info` reads the face.
   `test:asset_docs`.
9. **Audio.** Built: a waveform per channel from `audio::file_peaks`, the
   play bar's playhead over it, a drag across it setting the loop region
   that looping plays between, a Volume number on the strip, and the
   import sidecar's keys as Inspector rows under the file's facts, the
   Import tab's own, each edit one undo. `test:asset_docs`.
10. **Model.** Built: the preview is the scene `balaur import` would write
    (`render::model_scene`), its clips inline on the root's `animation`. The
    Inspector lists the meshes with their triangles, the materials, the
    joints and the clips; a clip picked there, or in the dropdown under the
    viewport, plays through the play bar with the scene held. A material
    pressed there is extracted to `materials/<name>.toml`, as the import
    writes it, and opens in the material editor. `test:asset_docs`.

## Animation

11. **The Timeline plays.** Built: the play bar under the lanes plays,
    pauses and loops the clip with the scene held, and the clip picker has
    New, Rename, Duplicate and Delete. `test:timeline_play`, `test:clips`.
12. **Keys are things.** Built: a click and a box pick, a drag moves and
    snaps, copy and paste land at the playhead, and the inspector shows the
    picked key's rows. `test:keys`.
13. **Any property is a track.** Built: a lane head's plus, a key icon on an
    inspector row, remove, mute, solo, move, and method tracks drawn by
    name. `test:tracks`.
14. **Time can be read.** Built: the wheel zooms, a middle drag pans, the
    ruler reads frames, and `fps` on the clip sets their rate. `test:time_view`.
15. **A library is a document.** Built: an `animation_library` file from the
    Assets dock opens in the Timeline, written at each edit and undone through
    `history`. It plays on a preview scene of its own: a player holding the
    file, and a box for every node its tracks name. `test:anim_library`.
16. **Curve editor and onion skin.** Built: the curve view and its ease
    handles, and the onion skin from the player's own pose. `test:curves`.
16a. **Record.** Built: while the Record chip is lit, every edit to a node
    under the player keys what it changed at the playhead, a bone its
    rotation alone, in the edit's own undo step. `test:record`.
    `test:transport`, `test:timeline_play` and `test:clips` cover the play
    bar under it.

```
┌ Timeline ─────────────────────────────────────────────────────────────┐
│ [walk ▾] ＋ ⧉ ✎ 🗑   [Snap] [Frames] [Curves] [Onion]       − 100 % ＋ │
├───────────────┬───────────────────────────────────────────────────────┤
│               │ 0.0     0.2     0.4     0.6     0.8     1.0           │
│ ◉ position  ＋│ ◆───────◆───────────────◆                             │
│ ◉ Arm/rot   M S│     ◆───────◆═══◆                                    │ picked keys bold
│ ◉ on_step()   │         ▸on_step                ▸on_step              │ a method track
│ ＋ track       │                 │ playhead                            │
├───────────────┴───────────────────────────────────────────────────────┤
│ ▶ ❚❚ ⟲  0.42 / 1.00 s  ━━━━━━━━━●━━━━━━━━━━━━  1×   loop [linear ▾]   │
└───────────────────────────────────────────────────────────────────────┘
```

17. **The state machine as a graph.** Built: on the `graph` widget kind,
    states are boxes and transitions are arrows, and a drag between two boxes
    makes a transition. The transition picked shows its fields in the
    Inspector, and the rows stay as its list view. A nested machine opens as
    its own level with a breadcrumb back. While the game runs, the live state
    lights and a blend draws its progress along the arrow. A box's place is
    the machine's `[positions]`. `test:state_machine`, `test:machine_graph`,
    `test:machine_pick`, `test:machine_nested`, `test:machine_live`, and
    `docs/EDITOR-SCREENS.md` §5c.

## Rigging

17a. **Polygon, bones and weights in the shared frame.** Built: the Polygon
    tool's modes (outline, polygons, UVs, weights) are strip chips, with Auto
    polygon and its tolerance, Triangulate, and the weight brush's radius and
    strength beside them. Auto, Normalize and Smooth sit on the strip, and
    the picked bone's weights draw as a heat map. A picked vertex or bone
    edits in the Inspector. A drag on a bone with the Rig tool turns it, as
    one `pose bone` step for Record to key. A rename or a reparent moves the
    skins and inline clip tracks naming the bone; a clip kept in a file of
    its own keeps its paths. `test:rig_sprite` cuts a sprite, rigs two bones,
    weights them with Auto and poses one; `docs/EDITOR-SCREENS.md` section 4i.

## Assets the editor makes

18. **Sprite sheet.** Built: a new sheet names its texture, and Cut slices
    it by cell size, or By count across and down, inside a Margin and with
    Spacing between cells. Cut islands boxes each opaque island. Frames are
    numbered boxes on the canvas, each with its `duration`. A tag is a run of
    frames with `direction` and `repeat`, played through the play bar. A
    slice is a box on a frame, moved and sized by a drag, with its `center`
    and `pivot` dragged in place; one drag is one undo. `test:asset_docs`.

```
┌ walk.toml ────────────────────────────────────────────────────────────┐
│ [Frames|Tags|Slices]  [Grid] [Numbers]  Cut…              − 200 % ＋ │
├───────────────────────────────────────────────────────────────────────┤
│  ┌──┬──┬──┬──┐                                                        │
│  │0 │1 │2 │3 │   the texture on the canvas, frames boxed and numbered │
│  ├──┼──┼──┼──┤                                                        │
│  │4 │5 │  │  │                                                        │
│  └──┴──┴──┴──┘                                                        │
├───────────────────────────────────────────────────────────────────────┤
│ walk  ▕0▏1▕2▏3▕   idle ▕4▏5▕          the tags over the frame strip   │
│ ▶ ❚❚ ⟲  frame 2 / 4  ━━━━━━●━━━━━━━  1×                               │
└───────────────────────────────────────────────────────────────────────┘
```

19. **Tile set.** Built: a new set names its texture and is cut by
    `tile_size`, `spacing` and `margin`, with Fit columns counting the cells
    across. A tile picked on the sheet shows its keys in the Inspector:
    `one_way`, its `physics_material`, its occluder, and its animation
    frames and `fps`. Its collision polygons are edited point by point: a
    click adds a point on the nearest edge, a drag moves one, a right-click
    takes one out, and Full and Clear sit on the strip. A terrain is made
    from the strip, and its tiles are painted on the sheet: a click starts a
    block kind at the tile, and a quartered one takes the tile as the picture
    its chip names. Orthogonal, Isometric and Hex are chips. The Tiles tool
    paints a map whose cells live in a `.cells` file, written back to it.
    A `rules` terrain has a chip per rule, with + Rule and − Rule:
    a click sets the picked rule's tile, a 3×3 grid in the Inspector steps
    each neighbour through same, empty and any, and the Inspector sets its
    `chance`, `mirror` and `rotate`. `test:asset_docs`, `test:tiles`,
    `test:tiles_cells`.
20. **Material.** Built: Sphere, Cube, Plane and Quad chips pick what
    Preview draws it on, Quad as a 2D `shape2d` rectangle. A Light number,
    dragged, turns the preview's light about the vertical. A new material
    names its shader in the Inspector's `shader` row, or none for kiss3d's
    own surface. The preview opens in the viewport as a model does, built
    afresh from the strip each time. `test:asset_docs`.
21. **Assets with a schema.** Built: each type that can be seen shows
    itself. A `text_style` and a `font` definition draw a sample line in
    themselves above the rows. A `texture` asset draws its source on the
    canvas. A `camera_effects` previews a stock scene through its passes,
    with a chip per pass that turns it off in the preview and leaves the
    file alone. A `multimesh` previews its mesh at its instances. A
    `physics_material`, a `soft_material` and a `bone_map` keep the generic
    asset editor, and a `path2d` does too, since no component draws one yet.
    `test:asset_docs`.
22. **A game's theme.** Built: `widget_theme` has a schema, so its tokens
    and kinds are Inspector rows. Its document is a sheet: every widget kind
    in rest, hover, pressed, disabled and focus, in the theme. The Theme
    window opens a project's `themes/*.toml` from the document's Open in
    Theme window chip without wearing it, and each edit writes the file as
    one step of the document's undo. `test:game_theme`.

```
┌ menu_theme.toml ──────────────────────────────────────────────────────┐
│ [Sheet|Tokens]  [Dark bg] [States]  [Kinds ▾]                 [Text]  │
├───────────────────────────────────────────────────────────────────────┤
│ button     ( Play )  ( Play )  ( Play )  ( Play )  ( Play )           │
│            rest      hover     pressed   disabled  focus              │
│ checkbox   [x] On    [x] On    …                                      │
│ slider     ━━●━━━    ━━●━━━    …                                      │
│ text_field [ Name ]  [ Name ]  …                                      │
└───────────────────────────────────────────────────────────────────────┘
```

23. **Geometry assets.**
    - A `mesh` definition, a primitive `kind` or its own `positions`, opens
      as a preview like a model, with wireframe and normals as chips.
    - `path3d` gets the Pen tool in 3D.
    - A `heightfield` shows as a surface, with a brush that raises, lowers
      and smooths it and paints holes.
    - `voxels` shows its cells, with a brush that adds and removes them.
    - A `skeleton_profile` shows its bones at rest, and the Bone map dock
      can pick one in place of the built-in humanoid.
    Built: `geometry.bs` opens each as a preview in the scene tab, built
    from the file and never saved as a scene; `geobrush.bs` and `pen3d.bs`
    edit it, and `history::note_file` makes each edit one undo.
    `test:mesh_preview`, `test:path3d`, `test:heightfield`, `test:voxels`,
    `test:skeleton_profile`, and `docs/EDITOR-SCREENS.md` section 4f.

## Project data

24. **Input map.** `[input.actions]` in `project.toml` as a table: an
    action per row with its keys, buttons and axes as chips. A chip is added
    by pressing the input, through the Input overlay's capture. Built:
    `inputmap.bs`, a centre tab from the mark menu and the palette.
    `test:input_map`.
25. **Translations.** `strings/<locale>.toml` as one table, keys down and
    locales across. A missing entry is marked, and a column is added per new
    locale. Built: `translations.bs`, with a Missing only chip, opened from
    the mark menu, the palette and any `strings/*.toml` in the Assets dock.
    `test:translations`.
26. **Pictures on cards.** The Assets dock draws an image's card as the
    image. A material, a model and a scene each get a picture drawn once and
    kept in the editor's data folder, dropped when the file changes. Built:
    `cards.bs` draws one at a time through `picture::write`, whose `frame`
    aims the camera at what a model or a material preview draws, and names
    each picture by the file's modified time. `test:card_pictures`.
27. **Anything else.** Built: a file no editor knows shows its size and
    type, with Open as text. `test:asset_docs`. A plugin's file kind
    (`PLAN-assets.md`) registers its asset editor in the same way a type
    does: `asseteditors.bs` holds every editor, the editor's own and a
    plugin's `asset_editors`, by type or extension; `plugins/csvtable.bs`
    opens a `.csv` as a table, `test:plugin_asset_editor`.

## Settled

1. **Where a preview draws.** In the viewport, as a scene tab of its own
   that is never written: a model, a material, a camera's effects, a
   multimesh and an animation library each build one. Drawing it inside the
   document waits on the `view` widget kind (`PLAN-widgets.md`).
2. **Starting values.** The editor keeps one per type: `starters.bs` fills
   a schema'd type from its defaults and gives `tileset`, `sprite_sheet`,
   `animation_library` and the rest the least each loads with.
3. **Channel view.** `channels` and `mip_level` on `widget_image`. A
   colour-space view would still need a material over the picture.
4. **Changing the file itself.** Not here. Painting pixels, trimming a sound
   or editing a glyph is an image, sound or font tool's work; the asset
   editors write definitions and sidecars, and leave the files they name as
   they are.
