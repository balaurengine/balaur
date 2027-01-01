//! The run with no window: the windowed loop's own body, drawn into a target
//! nothing presents.

use balaur_core::App;
use balaur_core::time::Instant;
use kiss3d::prelude::*;

use super::{Frontend, chain_of, present, screenshot, views_only};
use crate::{WindowedBackend, boot_cost};

/// Run the app against a hidden window: real GPU rendering, no OS window.
///
/// The third mode, and the reason it is separate from headless: headless runs
/// no renderer at all, which is what keeps tests fast and lets the engine run
/// where there is no adapter. This one renders exactly as the windowed path
/// does — same loop body — so a screenshot taken here is what a player would
/// have seen. What it does not have is an OS window, input, or vsync.
///
/// Frames advance at a fixed `dt` rather than wall clock. There is nothing to
/// pace against without a display, and an automation client asking for frame
/// 90 should get the same frame every time it asks.
///
/// # Errors
/// If no GPU adapter is available. Offscreen still needs a device — it is a
/// window that is missing, not the GPU.
pub fn run_offscreen(app: App, title: &str, width: u32, height: u32) -> anyhow::Result<()> {
    run_offscreen_at(app, title, width, height, 1.0)
}

/// [`run_offscreen`] on a display that draws `scale` pixels a design pixel, as
/// a phone's screen draws two or three. `width` by `height` stay the
/// framebuffer's pixels; the screen the game lays out on, hears of in
/// `on_resize` and asks the size of is `scale` times smaller a side, as it is
/// on the device. What makes a picture at a device's own density.
///
/// # Errors
/// As [`run_offscreen`].
pub fn run_offscreen_at(
    mut app: App,
    title: &str,
    width: u32,
    height: u32,
    scale: f32,
) -> anyhow::Result<()> {
    app.engine.insert_resource(WindowedBackend);
    present::hear_no_present(&app);
    // A surface-less target has no title bar to put this in, so it goes to the
    // log instead — which is where whoever is reading a CI run will look.
    tracing::info!("rendering '{title}' offscreen at {width}x{height}");
    pollster::block_on(async move {
        // Not `new_hidden_*`: a hidden window still needs a display server.
        // Surface-less rendering runs on a CI box with no display at all.
        let phase = boot_cost::window_opening();
        // A headless window draws at the sample count its setup asks, so a
        // shot is antialiased as `[window] msaa` says.
        let window_settings = balaur_core::project::WindowSettings::of(&app.engine);
        let setup = CanvasSetup {
            samples: present::samples_of(&window_settings),
            ..CanvasSetup::default()
        };
        let mut window = Window::new_headless_with_setup(width, height, setup).await;
        boot_cost::note_window_opened(&phase);
        window.set_display_scale(f64::from(scale));
        window.set_ui_retained(true);
        window.set_readback_on_ask(true);
        let mut f = Frontend::new(&window_settings);
        f.on_screen = false;
        let mut in_flight = crate::pacing::InFlight::default();
        // Nothing can close a target that was never shown, so the loop runs
        // until the app asks to stop -- which `--frames` arranges by
        // inserting a quit-after-N system.
        loop {
            // What `frame_stats` counts: presentation, never fed to a tick.
            #[allow(clippy::disallowed_methods)]
            let started = Instant::now();
            let step = balaur_core::fixed_dt();
            if !f.step(&mut app, &mut window, step) {
                break;
            }
            in_flight.wait();
            f.views
                .render(&app, &mut window, &mut f.scene_2d, &mut f.shadows)
                .await;
            // After the step, as the windowed loop draws: a capture of frame
            // N is then step N's shell rather than step N-1's.
            let draws_2d = !f.scene_2d.data().children().is_empty() && !views_only(&app.engine);
            f.shadows_for_window(&window, draws_2d).await;
            screenshot::keep_if_due(&app, &mut window, f.frame);
            let open = window
                .render_chains(
                    Some(&mut f.scene),
                    draws_2d.then_some(&mut f.scene_2d),
                    Some(&mut f.camera),
                    Some(&mut f.camera_2d),
                    None,
                    &mut chain_of(&mut f.post.film),
                    &mut chain_of(&mut f.post.screen),
                )
                .await;
            if !open {
                break;
            }
            balaur_core::frame_stats::note(&app.engine, started.elapsed());
            boot_cost::note_drawn(f.frame);
            f.shoot(&app, &mut window);
            in_flight.submitted();
            if app.engine.quit_requested() {
                break;
            }
        }
    });
    Ok(())
}
