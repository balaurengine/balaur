# Plan: the window's title bar

What is left of `[window] titlebar`. A Mac draws it: `overlay` and `unified`
make the bar see-through, with the content under it and only the window's
buttons on top. `window.titlebar()` says how much the bar covers, its height
is in `window.safe_area()`'s top, a `safe_padding` widget keeps its content
beside the buttons or below them, and a `drags_window` widget moves the window
and zooms it on a double-click. The editor's head bar and its start screen sit
in the strip (`editor/scripts/titlebar.bs`).

## Measured on macOS 27

- A click in the strip, off the three buttons, reaches the content view in
  all three toolbar styles.
- `performWindowDragWithEvent` started a frame after the press, on egui's
  `drag_started`, moves the window, and the next click lands.
- The buttons sit centred in 32 points (no toolbar), 40 (`unifiedCompact`)
  and 52 (`unified`). The unified toolbar's layout inset is 66, which is why
  the height is taken from the buttons.
- In fullscreen the toolbar is an opaque band over the content, so it is
  hidden there.

## Steps

1. **Polyglot Pirates.** Done: the app's bars carry `safe_padding`, which
   puts a bar's content beside the window's buttons where it fits and under
   the band where it does not, a `fit` container in it giving way first down
   to its last step, and `drags_window`; `balaur run --device mac` and a
   `viewport`'s `device = "mac"` show it without a Mac build.
2. **Windows.** The caption buttons drawn over the content, with the bar
   removed through `WM_NCCALCSIZE` and the buttons' rect from
   `DwmGetWindowAttribute(DWMWA_CAPTION_BUTTON_BOUNDS)`, read into the same
   `titlebar` fact. Done when the editor's head bar sits beside them.
3. **The web.** An installed page's Window Controls Overlay: the manifest's
   `display_override`, the rect from
   `navigator.windowControlsOverlay.getTitlebarAreaRect()`, and a drag region
   over each `drags_window` box. Done when the installed web editor shows its
   bar in the strip.

## Not planned

- **Linux.** Wayland's own decorations and X11's window manager draw the
  bar; neither offers its buttons over the content.
- **Switching while running.** `[window] titlebar` applies on restart. A
  `window.set_titlebar` waits for a game that asks for one.
- **Moving the buttons.** Electron's `trafficLightPosition` places them by
  hand, again after every resize. The toolbar styles are the system's own
  placements.
