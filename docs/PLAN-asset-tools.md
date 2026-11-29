# Plan: an editor for every asset

Every kind of file a project holds opens in an asset editor of its own: a
picture to look at, the controls to change it, and a way to make one from
nothing. Every asset editor sits in one frame, so they share a look, a chip
strip and the same rules. Design comes first: the mockups below are what each
step builds, and a step starts once its mockup is agreed.

## What there is

`documents::kind_of` (`editor/scripts/documents.bs`) sorts a file into one of
eight kinds, and the kind picks what opens it.

| Kind | Opens in | What it shows |
| --- | --- | --- |
| scene | the viewport | the scene, its chip strip, its tools |
| model | the viewport, read-only | the model at the origin under one light |
| code | the code sheet | `.bs`, `.wesl`, `.wgsl` |
| text | the code sheet | `.json`, and every `.toml` with no `[nodes]` |
| image | `viewer.bs` | fit, 1× and 2×, a checker, the size |
| font | `viewer.bs` | a sample typed in, at three sizes |
| audio | `viewer.bs` | play, stop, length, rate, channels |
| other | `viewer.bs` | "No viewer for this kind of file." |

An asset definition, a `.toml` with `type = "…"`, is text: a material, an
animation library and a tile set all open as TOML. Elsewhere:

- The inspector edits an asset through the node naming it. A type with a
  schema shows its fields under the row, and a material its shader,
  `[features]` and `[params]` (`drawers.bs`, `inspectlines.bs`).
- The Timeline (`timeline.bs`, `anim.bs`) shows a lane per track and its keys,
  a ruler and a scrubber. It adds and deletes a key at the playhead, and sets
  the clip's length and loop mode.
- The State machine dock lists states and transitions as rows.
- The Tiles tool paints from a palette, with terrains and layers, and sets a
  tile Solid, One-way or Blocks light.
- The Pen tool edits `path2d`, Populate writes `multimesh`, and Bone map,
  Weights, Polygon and Rig cover rigging.
- The Theme window edits the editor's own themes, never a game's
  `widget_theme`.
- The Assets dock draws an icon per card, never a picture of the file.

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
5. **The transport.** Play, pause, loop, the time, a scrubber and a speed,
   for anything that plays. The audio viewer, the Timeline, a sprite sheet's
   tags and a model's clips use it. Done when space plays and pauses in each.
6. **New from nothing.** A host call `assets.types()` lists the registered
   types, each with its directory and whether it has a schema. The Assets
   dock's New menu lists them, and the new file opens at once. Done when a
   self-test makes each type in an empty project and reopens it.

## Files the engine imports

7. **Image.** On the canvas: a colour and alpha toggle per channel, the
   pixel under the pointer with its colour, and the mip levels. A side note
   says how the sidecar reads it: `filter`, `pixels_per_unit`, the atlas it
   lands in. Needs a host call for one pixel's colour, and a channel mask on
   `widget_image`.
8. **Font.** The typed sample stays, at its three sizes. Below it come a
   grid of every glyph the face holds, the scripts it covers, its metrics
   (ascent, descent, line gap), the other faces of its family under
   `fonts/`, and a toggle per OpenType feature it carries. A `.fnt` face
   shows its pages. Needs a host call for a face's family, metrics, coverage
   and features.
9. **Audio.** A waveform per channel, drawn from a host call returning a
   file's peaks at a given width, with the transport's playhead over it.
   Adds a loop region to play between, volume and the import sidecar's
   settings.
10. **Model.** The scene preview stays. A side list shows the meshes,
    materials, skeleton and clips the file holds, with a triangle count per
    mesh. A clip plays through the transport, and a material opens in its
    own editor. Needs a host call listing what a model file holds.

## Animation

11. **The Timeline plays.** The transport under the lanes plays,
    pauses and loops the clip on its own, with the scene held. A clip
    picker lists `anim::clip_names` with New, Rename, Duplicate and Delete.
12. **Keys are things.** A key is picked with a click and a box, moved
    with a drag, snapped to frames or to other keys, and copied and
    pasted at the playhead. The inspector shows a picked key's time, value
    and `ease`, and the track's `interpolation`.
13. **Any property is a track.** A plus on a lane head lists the selected
    node's animatable properties: transform parts, `visible`, `tint` and
    `<component>/<property>`. A key icon beside an inspector row keys that
    property at the playhead. A lane can be removed, muted, soloed and
    moved, and a method track draws its calls by name.
14. **Time can be read.** The wheel zooms the time axis and a drag pans it.
    The ruler reads seconds or frames, and a frame rate is set on the clip.
15. **A library is a document.** An `animation_library` file opens in the
    Timeline against a preview player, so a clip is edited with no scene
    naming it.
16. **Curve editor and onion skin.** A curve view under the lanes draws
    each track's channels as curves against time. A segment's easing is
    edited by dragging a handle at the key. The named easings
    (`animation::ease_names`) stay the storage: a drag picks the nearest
    one, so the file stays readable. Onion skin ghosts the posed rig at the
    previous and next keys behind the viewport, from the sampler the
    preview uses. Done when a handle drag changes a key's easing through
    history, and a self-test shoots both.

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

16a. **Record.** A Record chip in the Timeline's strip: while it is lit,
    every edit to a node under the player, a viewport drag or an inspector
    row, writes a key at the playhead on that property's track, made if it
    is missing. A bone's rotation is keyed alone, as `anim::add_key` keys it
    now. The key icon beside an inspector row keys one property without
    Record. Done when a self-test drags a bone with Record on and finds the
    key, and one undo takes back the drag and the key together.
17. **The state machine as a graph.** On the `graph` widget kind
    (`PLAN-widgets.md`, Containers), states are boxes and transitions are
    arrows. A drag between two boxes makes a transition. The transition
    picked shows its fields in the inspector, and the rows the dock shows
    now stay as its list view. A nested machine opens as its own level
    with a breadcrumb back. While the game runs, the live state lights and
    a blend draws its progress along the arrow.

## Rigging

17a. **Polygon, bones and weights in the shared frame.** The Polygon tool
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
    frame, with its `center` and `pivot` dragged in place.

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
    - its collision polygons, edited point by point, with `one_way` and a
      `physics_material`
    - its occluder
    - its animation frames and `fps`
    - its `chance` among tiles of one terrain
    A terrain is made from the panel, with its `kind`, and its tiles are
    picked or painted on the sheet. The shape (orthogonal, isometric, hex)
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
    `themes/*.toml` as they open the editor's own. Done when an edit in the
    window redraws the sheet, and a self-test shoots both.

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

## Project data

24. **Input map.** `[input.actions]` in `project.toml` as a table: an
    action per row with its keys, buttons and axes as chips. A chip is added
    by pressing the input, through the Input overlay's capture.
25. **Translations.** `strings/<locale>.toml` as one table, keys down and
    locales across. A missing entry is marked, and a column is added per new
    locale.
26. **Pictures on cards.** The Assets dock draws an image's card as the
    image. A material, a model and a scene each get a picture drawn once and
    kept in the editor's data folder, dropped when the file changes.
27. **Anything else.** "Other" shows the file's size and type, with Open as
    text. A plugin's file kind (`PLAN-assets.md`) registers its asset editor
    in the same way a type does.

## Open questions

1. **Where a preview draws.** In the viewport now, as the model preview
   does, or inside the document once the `view` widget lands. Either way a
   preview has to stay out of the game's scene and its digest.
2. **Starting values.** A type without a schema (`tileset`, `sprite_sheet`,
   `animation_library`) has no defaults to start from. Each could register
   a starting table, or the editor could keep one per type.
3. **Channel view.** A mask on `widget_image`, or a material over the
   picture. The mask is the smaller primitive; a material also covers mip
   and colour-space views.
4. **Changing the file itself.** Painting pixels, trimming a sound or
   editing a glyph is an image, sound or font editor's work. Whether any of
   it belongs here is undecided.
5. **Order.** The Shared parts come first. After them, the order of the
   rest is open; the Timeline and the sprite sheet are what a 2D game
   reaches for first.
