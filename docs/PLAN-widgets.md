# Plan: the widget kinds a scene cannot hold yet

The `widget` component's kinds are in `crates/balaur_ui/src/vocabulary.rs`
(`WIDGET_KINDS`). These are the theme keys, containers and pickers still
missing, in the order the roadmap ships them.

## Theme icons and colours

1. **The pictures the other kinds draw.** A `widget_theme` entry takes
   `disabled` and `focus` tables beside `hover` and `active`, and a `fold`
   names its `arrow`. Still fixed: a `checkbox`'s mark, a `number_field`'s
   arrows, a `tabs` close, a `slider`'s grabber and a `dropdown`'s arrow.
   Each gets a picture key in its kind's theme table, read in
   `crates/balaur_ui/src/theme.rs`. Done: a theme naming each picture changes
   what its kind draws, with a test per key.
2. **Text colours.** Caret, selection, placeholder and text-shadow colours as
   theme keys. Done: a theme sets each and a `text_field` draws it.
3. **egui's own clock under a fixed step.** A theme's `transition` runs on
   the engine's time when every frame is one step, but egui's own animations
   (a switch's knob, a fold opening, a tooltip's delay) read the time kiss3d
   feeds each pass, the wall clock. A picture taken mid-way through one of
   them differs run to run. Done: kiss3d takes the pass's time from the
   host, and balaur hands it the engine's under a fixed step.

## Containers

4. **`aspect`.** A child held at a ratio inside whatever rect it is given,
   Godot's `AspectRatioContainer`. A widget's `aspect_ratio` already sets a
   height from a width; this fits the child inside both. Done: the child keeps
   its ratio as its parent resizes.
5. **`view` for a 3D camera.** The `view` kind draws what a `camera2d` names
   it in its `view` key. A `camera3d` cannot draw into one yet. Done: a
   `camera3d` drawn in a `view` the layout sizes.

## Pickers and drag

6. **`file`.** Project files as a `list` over `fs.list` with a filter, so it
   sees the web's `MemoryFs` and an export pack; an OS file goes through
   `rfd`. Not `egui-file-dialog`, which browses only `std::fs` and shows the
   machine's drives.
7. **Drag and drop.** `drag` names the value a widget hands over, read off
   the node, and `drop` the method called with it, resolved as a `call` row
   is. Built on egui's own `DragAndDrop` payload seam; a `list` or `tree`
   reorder (`reorderable`) stays apart, since it never leaves its widget.
   Its first users are the editor's own: an Assets card dropped on a tree
   row lands as a child or a component, and on an inspector property that
   names an asset as its path. Today `dock::drop_card`
   (`editor/scripts/dock.bs`) takes a card only over the viewport. Done: both
   drops go through history, and a self-test makes each.

## Website layout parity

What Polyglot Pirates' screens need to lay out as its website does, from
its `docs/plans/23_SITE_CHANGES.md`. A container's `fit` already gives up
detail in as many steps as it names.

8. **Classes by a container's width.** Class words come from the screen and
   from a widget's `classes`, so a list that turns to two columns where it
   is wide follows the window's width instead of its own. Done: a container
   names widths and the class words each puts in force for what it lays
   out, and a test resizes the container alone.
9. **A child's place by class.** A badge sits after a word on a phone and
   before it elsewhere, which takes two nodes today. Done: an `order` a class
   table sets moves a child among its siblings.
10. **A dim under every popup.** A `dialog` dims the screen behind it; a
   menu, a popover and a dropdown dim nothing. Done: each takes the same
   dim, set once in a theme.
11. **A scroll that fades at an edge.** A box that scrolls fades out at an
   edge it goes on past, as the website's CSS mask does. Done: a `scroll`
   with content past an edge draws that edge faded, and a plain edge once
   it reaches the end.
