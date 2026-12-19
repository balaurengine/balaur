//! The window the loop draws into, as `[window]` opens it, and the loop's
//! pace: asleep while nothing is owed, capped at `[window] max_fps`.

use balaur_core::App;
use balaur_core::time::Instant;
use kiss3d::prelude::*;

use super::{Running, boot_cost, present};
use crate::WindowConfig;

/// The window `[window]` asks for, on `canvas_id` in a browser, set up as the
/// loop draws into it.
pub(super) async fn open_window(
    app: &App,
    title: &str,
    canvas_id: &str,
    window_settings: &balaur_core::project::WindowSettings,
) -> Window {
    let setup = CanvasSetup {
        canvas_id: canvas_id.to_string(),
        vsync: window_settings.vsync,
        samples: present::samples_of(window_settings),
        accessible: true,
        graphics: present::graphics_of(window_settings),
        ..CanvasSetup::default()
    };
    let phase = boot_cost::window_opening();
    let mut window =
        Window::new_with_setup(title, window_settings.width, window_settings.height, setup).await;
    boot_cost::note_window_opened(&phase);
    let (min_width, min_height) = (window_settings.min_width, window_settings.min_height);
    if min_width > 0 || min_height > 0 {
        // A side left free is held at one pixel: the window system takes a
        // limit on both sides or none.
        window.set_min_inner_size(f64::from(min_width.max(1)), f64::from(min_height.max(1)));
    }
    crate::launch_ground::fill(app);
    crate::titlebar::apply(window_settings.titlebar);
    // A lazy UI builds no widgets on an idle frame, so the last pass's shapes
    // have to be drawn again. kiss3d stopped doing that by default.
    window.set_ui_retained(true);
    // A frame is copied for reading back only when a screenshot is due on
    // it (`screenshot::keep_if_due`): every frame's copy is a full-screen
    // pass a slow phone feels, and nothing else reads it.
    window.set_readback_on_ask(true);
    if window_settings.mode != balaur_core::project::WindowMode::Windowed {
        // Seed the state a script's own toggle drives, so `apply_window_config`
        // puts the window up on the first frame through one path.
        app.engine.insert_resource(WindowConfig {
            mode: window_settings.mode,
            changed: true,
            ..WindowConfig::default()
        });
    }
    window.set_ime_allowed(true);
    window
}

/// Wait out the frames nothing is owed under `[window] low_processor`: no
/// input, no `balaur_core::wake`, no repaint due, and the simulation at rest
/// (`balaur_core::rest`). A desktop blocks in the window system; a browser
/// owns its loop, so a tab awaits a promise a wake, input or the repaint due
/// settles, or turning hidden, which is the loop's own case.
#[cfg_attr(
    not(target_family = "wasm"),
    allow(clippy::unused_async, reason = "only a tab's wait is awaited")
)]
pub(super) async fn sleep_until_owed(running: &mut Running, window: &mut Window) {
    // A frame run for a reason of its own: the step after it counts what it started.
    let owed = |app: &App| balaur_core::rest::disturb(&app.engine);
    let repaint = loop {
        let engine = &running.app.engine;
        let next = if balaur_core::wake::take() || window.has_unread_ui_input() {
            balaur_ui::NextFrame::Now
        } else {
            balaur_ui::next_frame(engine, window.egui_context())
        };
        let wait = match next {
            balaur_ui::NextFrame::Now => break true,
            // Simulated time moves only on frames, so a timer counting is owed them.
            balaur_ui::NextFrame::Sleep(_) if balaur_core::rest::busy(engine) => break false,
            balaur_ui::NextFrame::Sleep(wait) => wait,
        };
        #[cfg(target_family = "wasm")]
        if crate::hidden_tab::rest(window, wait).await {
            return owed(&running.app);
        }
        #[cfg(not(target_family = "wasm"))]
        if running.pump(window, wait) {
            // The frame about to run serves a wake that came with the input.
            balaur_core::wake::take();
            return owed(&running.app);
        }
    };
    // Input that arrived during the last draw belongs to the step about to
    // run, even if a repaint already woke it.
    #[cfg(not(target_family = "wasm"))]
    let repaint = if running.pump(window, Some(std::time::Duration::ZERO)) {
        balaur_core::wake::take();
        true
    } else {
        repaint
    };
    if repaint {
        owed(&running.app);
    }
}

/// Sleep out whatever is left of the frame's budget.
///
/// A browser has no frame to sleep in — the animation frame it is handed is
/// already paced — so the cap is a native one.
#[allow(
    clippy::disallowed_methods,
    reason = "pacing the loop against a wall clock; nothing the tick reads"
)]
pub(super) fn cap_frame_rate(budget: Option<std::time::Duration>, started: Instant) {
    #[cfg(not(target_family = "wasm"))]
    if let Some(budget) = budget
        && let Some(left) = budget.checked_sub(started.elapsed())
    {
        // The frame cap itself: pacing, not a wait on anything.
        std::thread::sleep(left);
    }
    #[cfg(target_family = "wasm")]
    let _ = (budget, started);
}
