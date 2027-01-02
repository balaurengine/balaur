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
        pipelines_dir: Some(crate::kept_pipelines::dir(&app.engine)),
        ..CanvasSetup::default()
    };
    let phase = boot_cost::window_opening();
    let mut window =
        Window::new_with_setup(title, window_settings.width, window_settings.height, setup).await;
    boot_cost::note_window_opened(&phase);
    // A phone's window is its screen: it has no smallest size to hold, and
    // its window system warns when given one.
    #[cfg(not(mobile))]
    {
        let (min_width, min_height) = (window_settings.min_width, window_settings.min_height);
        if min_width > 0 || min_height > 0 {
            // A side left free is held at one pixel: the window system takes a
            // limit on both sides or none.
            window.set_min_inner_size(f64::from(min_width.max(1)), f64::from(min_height.max(1)));
        }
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

impl Running {
    /// Pump the window system, waiting up to `timeout`. A drag on the
    /// window's edge holds the pump until the button comes up, and the frames
    /// meanwhile are drawn from inside it, each presented with the resize.
    /// Answers whether anything arrived.
    #[cfg(not(target_family = "wasm"))]
    pub(super) fn pump(
        &mut self,
        window: &mut Window,
        timeout: Option<std::time::Duration>,
    ) -> bool {
        let mut resizing = false;
        let arrived = window.wait_events_drawing(timeout, &mut |window| {
            if !resizing {
                resizing = true;
                crate::live_resize::present_with_window(true);
            }
            if self.open {
                // Boxed: a frame's future is too large for a stack this deep.
                self.open = pollster::block_on(Box::pin(self.frame(window)));
            }
        });
        if resizing {
            crate::live_resize::present_with_window(false);
        }
        arrived
    }
}

/// Wait out the frames nothing is owed under `[window] low_processor`: no
/// input, no `balaur_core::wake`, no repaint due, and the simulation at rest
/// or only waiting (`balaur_core::rest`). A desktop blocks in the window
/// system; a browser and UIKit own their loops, so there the loop's future
/// yields until a wake, input or the repaint due settles it, or a tab turns
/// hidden, which is the loop's own case. Each frame it lets through is
/// counted under what asked for it (`rest::ask`).
#[cfg_attr(
    not(any(target_family = "wasm", target_os = "ios")),
    allow(
        clippy::unused_async,
        reason = "only a tab's wait and UIKit's are awaited"
    )
)]
#[allow(
    clippy::disallowed_methods,
    reason = "how long the loop slept, counted off the waits; a replay never sleeps on one"
)]
pub(super) async fn sleep_until_owed(running: &mut Running, window: &mut Window) {
    use balaur_core::rest;
    // A frame run for a reason of its own: the step after it counts what it started.
    let owed = |app: &App| rest::disturb(&app.engine);
    let repaint = loop {
        let engine = &running.app.engine;
        let next = if balaur_core::wake::take() {
            rest::ask(engine, rest::WAKE);
            balaur_ui::NextFrame::Now
        } else if window.has_unread_ui_input() {
            rest::ask(engine, rest::INPUT);
            balaur_ui::NextFrame::Now
        } else {
            balaur_ui::next_frame(engine, window.egui_context())
        };
        let (wait, counted) = match next {
            balaur_ui::NextFrame::Now => break true,
            // Simulated time moves only on frames, so work under way is owed
            // them; a wait is owed the one it runs out on.
            balaur_ui::NextFrame::Sleep(wait) => match rest::owed(engine) {
                rest::Owed::Frame => break false,
                rest::Owed::Wait(until) => (Some(wait.map_or(until, |wait| wait.min(until))), true),
                rest::Owed::Nothing => (wait, false),
            },
        };
        let began = Instant::now();
        #[cfg(target_family = "wasm")]
        let arrived = crate::hidden_tab::rest(window, wait).await;
        #[cfg(target_os = "ios")]
        let arrived = rest_in_uikit(running, window, wait).await;
        #[cfg(not(any(target_family = "wasm", target_os = "ios")))]
        let arrived = running.pump(window, wait);
        let engine = &running.app.engine;
        if counted {
            rest::slept(engine, began.elapsed());
        }
        if arrived {
            // The frame about to run serves a wake that came with the input.
            let why = if balaur_core::wake::take() {
                rest::WAKE
            } else {
                rest::INPUT
            };
            rest::ask(engine, why);
            return owed(&running.app);
        }
    };
    // Input that arrived during the last draw belongs to the step about to
    // run, even if a repaint already woke it.
    #[cfg(not(target_family = "wasm"))]
    let repaint = if running.pump(window, Some(std::time::Duration::ZERO)) {
        balaur_core::wake::take();
        rest::ask(&running.app.engine, rest::INPUT);
        true
    } else {
        repaint
    };
    if repaint {
        owed(&running.app);
    }
}

/// How long the loop waits between frames with no surface to draw into.
#[cfg(not(any(target_family = "wasm", target_os = "ios")))]
const OUT_OF_SIGHT: std::time::Duration = std::time::Duration::from_secs(1);

/// Wait [`OUT_OF_SIGHT`] from `last`, the start of the frame before, or until
/// the app is back in front. No display paces a frame in the background, and
/// what one queues wakes the next, so the loop would run flat out; one a
/// second still hears what a server answers. UIKit stops the app itself.
#[cfg(not(any(target_family = "wasm", target_os = "ios")))]
#[allow(
    clippy::disallowed_methods,
    reason = "pacing the loop against a wall clock; nothing the tick reads"
)]
pub(super) fn wait_out_of_sight(running: &mut Running, window: &mut Window) {
    while window.is_suspended()
        && let Some(left) = OUT_OF_SIGHT.checked_sub(running.last.elapsed())
        && !left.is_zero()
    {
        running.pump(window, Some(left));
    }
}

/// One wait of a loop UIKit owns: true when input is here already, else
/// once the wait has ended. UIKit hands input over only between the turns of
/// its loop, so the wait is one the loop's future yields in, never a block.
#[cfg(target_os = "ios")]
async fn rest_in_uikit(
    running: &mut Running,
    window: &mut Window,
    due: Option<std::time::Duration>,
) -> bool {
    if running.pump(window, Some(std::time::Duration::ZERO)) {
        return true;
    }
    window.rest(due).await;
    false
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
