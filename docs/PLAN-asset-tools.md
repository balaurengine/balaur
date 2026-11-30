# Plan: an editor for every asset

Every kind of file a project holds opens in an asset editor of its own: a
picture to look at, the controls to change it, and a way to make one from
nothing. Every asset editor sits in one frame, so they share a look, a chip
strip and the same rules. Design comes first: the mockups below are what each
step builds, and a step starts once its mockup is agreed.

## What there is

The shared frame is built on branch `asset-frame` (`docs/EDITOR-SCREENS.md`
section 4f): asset documents with their own undo (`assetdoc.bs`), the
shared strip (`strip.bs`), the zoom canvas and its boxes (`canvas.bs`), the
text beside, and New over `assets::types()`. On it sit the image, font,
sound and model viewers, the sprite sheet and tile set editors, previews for
materials, camera effects, text styles and game themes, the Theme window over
a game's theme, and pictures on the Assets dock's cards. `test:asset_docs`,
`test:docs`, `test:game_theme` and `test:card_pictures` cover them.

The Timeline (`timeline.bs`, `animedit.bs`, `curves.bs`, `onion.bs`) edits a
clip or an `animation_library` file: steps 11 to 16a below.

What is left, by step:

- **9.** A sound's import sidecar settings beside its waveform.
- **10.** A model's material opening in its own editor.
- **19.** A `rules` terrain's tiles, and each rule's `chance`, are written in
  the Text chip: the sheet paints only `sides`, `corners`,
  `corners_and_sides` and `quarters`.

## Rules every asset editor keeps

1. **An asset opens as a document.** A `.toml` holding `type` opens the asset
   editor its type registers, and a type with none opens the generic one. A
   `.toml` holding `[nodes]` stays a scene, and any other `.toml` stays text.
2. **The chip strip heads it.** The viewport's strip (`panels/chips.bs`,
   `center::fill_chips`) becomes the one every document has. Its groups run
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

1. **Asset documents.** `kind_of` reads `type` and gives an asset kind,
   `documents.bs` opens its document, and `inspector.bs` takes the file as
   the thing inspected. The generic asset editor is the inspector's rows over
   the Text chip's TOML, which every schema'd type gets with no code of its
   own. Done when `camera_effects`, `physics_material`, `soft_material`,
   `text_style` and a `font` definition each open from the Assets dock, an
   edit in the inspector is written to the file, and one undo takes it back.
2. **The chip strip, shared.** `chips.bs` and `defs::chips` move to a strip
   keyed by document kind as well as workspace, and the viewport's chips are
   its first user. `docs/EDITOR-SCREENS.md` gains a section with the rules
   above. Done when the image viewer's Fit, 1× and 2× are strip chips, and a
   self-test reads the same roles on both strips.
3. **The text beside.** The Text chip splits the body, with the code sheet's
   editor over the file. A text edit re-reads the asset, and an asset edit
   rewrites the text. Done when an edit made on each side shows on the other
   within one frame, under one undo each.
4. **The canvas.** A zoom-and-pan surface for anything drawn in pixels.
   The wheel zooms on the pointer, a middle or space drag pans, and a key
   fits. It draws the checker, a pixel grid when zoomed in, and rulers in pixels.
   The image, sprite sheet, tile set and glyph grid draw on it. Done when
   each of those zooms and pans the same way in a self-test.
5. **The transport.** Built: `transport.bs` and
   `scenes/items/transport.toml`, its calls in `EDITOR-SCREENS.md` §5b, held
   by `test:transport`. The Timeline, the sound viewer, a sprite sheet's
   tags and a model's clips mount it.
6. **New from nothing.** A host call `assets.types()` lists the registered
   types, each with its directory and whether it has a schema. The Assets
   dock's New menu lists them, and the new file opens at once. Done when a
   self-test makes each type in an empty project and reopens it.

## Files the engine imports

7. **Image.** On the canvas: a colour and alpha toggle per channel, the
   pixel under the pointer with its colour, and the mip levels. A side note
   says how the sidecar reads it: `filter`, `pixels_per_unit`, the atlas it
   lands in. Built: R, G, B and A chips beside RGB set `widget_image`'s
   `channels`, and the Mip chip steps its `mip_level`, a level averaged
   down from the file, with the level's size in the Inspector.
8. **Font.** The typed sample stays, at its three sizes. Below it come a
   grid of every glyph the face holds, the scripts it covers, its metrics
   (ascent, descent, line gap), the other faces of its family under
   `fonts/`, and a toggle per OpenType feature it carries. A `.fnt` face
   shows its pages. Needs a host call for a face's family, metrics, coverage
   and features. Built: a chip per feature `ui::font_info` lists sets a
   label's `font_features` on the three sample lines.
9. **Audio.** Built: a waveform per channel from `audio::file_peaks`, the
   play bar's playhead over it, a drag across it setting the loop region
   that looping plays between, and a Volume number on the strip.
   `test:asset_docs`. Left: the import sidecar's settings.
10. **Model.** Built: the preview is the scene `balaur import` would write
    (`render::model_scene`), its clips inline on the root's `animation`. The
    Inspector lists the meshes with their triangles, the materials, the
    joints and the clips; a clip picked there, or in the dropdown under the
    viewport, plays through the play bar with the scene held.
    `test:asset_docs`. Left: a material opening in its own editor.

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

17. **The state machine as a graph.** On the `graph` widget kind
    (`PLAN-widgets.md`, Containers), states are boxes and transitions are
    arrows. A drag between two boxes makes a transition. The transition
    picked shows its fields in the inspector, and the rows the dock shows
    now stay as its list view. A nested machine opens as its own level
    with a breadcrumb back. While the game runs, the live state lights and
    a blend draws its progress along the arrow. Done: `test:machine_graph`,
    `test:machine_pick`, `test:machine_nested` and `test:machine_live`, and
    `docs/EDITOR-SCREENS.md` §5c; a box's place is the machine's `[positions]`.

17a. **Polygon, bones and weights in the shared frame.** Built: the
    Polygon tool's modes, Auto polygon, Triangulate and the weight brush sit
    on the strip, weights draw as a heat map, and a picked vertex or bone
    edits in the inspector. A drag on a bone with the Rig tool turns it, as
    one `pose bone` step. A rename or a reparent moves the skins and inline
    clip tracks naming the bone; a clip kept in a file of its own keeps its
    paths. `test:rig_sprite`, `docs/EDITOR-SCREENS.md` section 4i.

## Rigging

17a. **Polygon, bones and weights in the shared frame.** Built:
    `test:rig_sprite` and `docs/EDITOR-SCREENS.md` section 4g. A drag on a
    bone with the Rig tool turns it, as one `pose bone` step for Record to
    key; a rename or a reparent moves the skins and inline clip tracks naming
    the bone. The Polygon tool
    (`polygon.bs`), the Rig tool (`rig.bs`) and the Weights dock
    (`weights.bs`) are built; this step makes them one editor. The
    Polygon tool's modes (outline, polygons, UVs, weights) become strip
    chips. Auto polygon (`render::trace_texture`) gets a chip with its
    tolerance beside it. The picked vertex or bone shows in the Inspector.
    The weight brush shows its radius and strength on the strip and draws
    the picked bone's weights as a heat map. Auto, Normalize and Smooth sit
    on the strip. A bone is added, renamed, reparented and its rest pose
    reset from the viewport and the Inspector. Done when a self-test cuts a
    sprite from its texture, rigs two bones, weights them with Auto and
    poses one.

## Assets the editor makes

18. **Sprite sheet.** A new sheet picks a texture, and Cut slices it by
    cell size or count, with margin and spacing, or by the opaque islands.
    Frames are boxes on the canvas, in order, each with its `duration`. A
    tag is a run picked across the frame strip, with `direction` and
    `repeat`, and it plays through the transport. A slice is a box on a
    frame, moved and sized by a drag, with its `center` and `pivot` dragged
    in place; one drag is one undo.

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

19. **Tile set.** A new set picks a texture and is cut by `tile_size`,
    `spacing` and `margin`, set on the canvas over the sheet. A tile
    picked on the sheet shows its keys in the inspector. Each is drawn in
    place:
    - its collision polygons, edited point by point: a click adds a point
      on the nearest edge, a drag moves one, a right-click takes one out,
      and Full and Clear sit on the strip; with `one_way` and a
      `physics_material`
    - its occluder
    - its animation frames and `fps`
    - its `chance` among tiles of one terrain, which a rule holds
    A terrain is made from the panel, with its `kind`, and its tiles are
    painted on the sheet: a chip picks the terrain, a click starts a block
    kind at the tile, and a quartered one takes the tile as the picture its
    chip names. The shape (orthogonal, isometric, hex)
    is a chip. The Tiles tool paints a map whose cells live in a `.cells`
    file, written back to that file.
20. **Material.** A preview drawn on a sphere, a cube, a plane or a 2D quad,
    picked by a chip, with the light turned by a drag. A new material picks
    its shader, or none for kiss3d's own surface. Until the `view` widget
    kind (`PLAN-widgets.md`) draws a camera into a widget, the preview opens
    in the viewport as a model does.
21. **Assets with a schema.** Each type that can be seen gets a preview
    above its rows. A `text_style` shows a typed sample with its outline and
    shadow. A `camera_effects` shows a stock scene seen through its passes,
    with a chip per pass to turn it off. A `physics_material` and a
    `soft_material` keep the generic asset editor.
22. **A game's theme.** `widget_theme` gets a schema, so its tokens and
    kinds are inspector rows. Its document is a sheet: every widget kind in
    rest, hover, pressed, disabled and focus, in the theme. Its tokens show
    as swatches and sizes. The Theme window's pages open a project's
    `themes/*.toml` as they open the editor's own. Done: the document's Open
    in Theme window chip shows the file there without wearing it, and each
    edit writes it as one step of the document's undo. `test:game_theme`.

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
    Done. `geometry.bs` opens each as a preview in the scene tab, built from
    the file and never saved as a scene; `geobrush.bs` and `pen3d.bs` edit
    it, and `history::note_file` makes each edit one undo. Tested by
    `test:mesh_preview`, `test:path3d`, `test:heightfield`, `test:voxels`
    and `test:skeleton_profile`.

## Project data

24. **Input map.** `[input.actions]` in `project.toml` as a table: an
    action per row with its keys, buttons and axes as chips. A chip is added
    by pressing the input, through the Input overlay's capture. Done:
    `inputmap.bs`, a centre tab from the mark menu and the palette, tested
    by `test:input_map`.
25. **Translations.** `strings/<locale>.toml` as one table, keys down and
    locales across. A missing entry is marked, and a column is added per new
    locale. Done: `translations.bs`, with a Missing only chip, opened
    from the mark menu, the palette and any `strings/*.toml` in the Assets
    dock, tested by `test:translations`.
26. **Pictures on cards.** The Assets dock draws an image's card as the
    image. A material, a model and a scene each get a picture drawn once and
    kept in the editor's data folder, dropped when the file changes. Done:
    `cards.bs` draws one at a time through `picture::write`, whose `frame`
    aims the camera at what a model or a material preview draws, and names
    each picture by the file's modified time. `test:card_pictures`.
27. **Anything else.** "Other" shows the file's size and type, with Open as
    text. A plugin's file kind (`PLAN-assets.md`) registers its asset editor
    in the same way a type does. Done: `asseteditors.bs` holds every editor,
    the editor's own and a plugin's `asset_editors`, by type or extension;
    `plugins/csvtable.bs` opens a `.csv` as a table, `test:plugin_asset_editor`.

## Open questions

1. **Where a preview draws.** In the viewport, as a scene tab of its own
   that is never written: a model, a material, a camera's effects and an
   animation library each build one. Inside the document waits on the
   `view` widget.
2. **Starting values.** A type without a schema (`tileset`, `sprite_sheet`,
   `animation_library`) has no defaults to start from. Each could register
   a starting table, or the editor could keep one per type.
3. **Channel view.** Settled: `channels` and `mip_level` on `widget_image`.
   A colour-space view would still need a material over the picture.
4. **Changing the file itself.** Painting pixels, trimming a sound or
   editing a glyph is an image, sound or font editor's work. Whether any of
   it belongs here is undecided.
5. **Order.** The Shared parts come first. After them, the order of the
   rest is open; the Timeline and the sprite sheet are what a 2D game
   reaches for first.
