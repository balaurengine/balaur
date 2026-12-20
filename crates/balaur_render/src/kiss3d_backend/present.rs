//! `[window] msaa`, `vsync` and `render_scale`, applied to the window when a
//! setting moves rather than only when it opens, and `graphics`, which it
//! opens with.

use balaur_core::App;
use balaur_core::project::{GraphicsApi, WindowSettings};
use kiss3d::window::{NumSamples, Window};

/// The sample count `[window] msaa` asks for, in kiss3d's words; a count the
/// renderer does not offer takes four.
pub(super) fn samples_of(settings: &WindowSettings) -> NumSamples {
    NumSamples::from_u32(settings.msaa).unwrap_or_else(|| {
        tracing::warn!(
            "project.toml asks for msaa = {}; this renderer offers 1 or 4, using 4",
            settings.msaa
        );
        NumSamples::Four
    })
}

/// Which API the project asks an adapter of first, for the canvas that opens
/// the window.
pub(super) fn graphics_of(settings: &WindowSettings) -> kiss3d::window::GraphicsApi {
    match settings.graphics {
        GraphicsApi::Auto => kiss3d::window::GraphicsApi::Auto,
        GraphicsApi::Vulkan => kiss3d::window::GraphicsApi::Vulkan,
        GraphicsApi::OpenGl => kiss3d::window::GraphicsApi::OpenGl,
    }
}

thread_local! {
    /// What [`taken_scale`] answers, kept as the setting is handed over.
    static TAKEN: std::cell::Cell<Option<f64>> = const { std::cell::Cell::new(None) };
}

/// The share of its pixels a side the window draws, where the system
/// stretches a surface over its window and `[window] render_scale` is taken;
/// `None` where it is not, and before a window's first frame.
pub(crate) fn taken_scale() -> Option<f64> {
    TAKEN.get()
}

/// Set to anything, it starts a run whose window cannot present.
pub const NO_PRESENT_VAR: &str = "BALAUR_NO_PRESENT";

/// While this is in the engine, the window's surface hands out no frame, as a
/// display that is asleep does: a test's way to run the frames a window cannot
/// present. [`NO_PRESENT_VAR`] inserts it as a run opens its window.
pub struct NoPresent;

/// Insert [`NoPresent`] when the environment asks for it.
pub(super) fn hear_no_present(app: &App) {
    if std::env::var_os(NO_PRESENT_VAR).is_some() {
        app.engine.insert_resource(NoPresent);
    }
}

/// Tell the window whether this frame may present.
pub(super) fn apply_no_present(app: &App, window: &mut Window) {
    window.set_surface_refused(app.engine.try_resource::<NoPresent>().is_some());
}

/// What the window was last told, so a frame whose settings did not move
/// reads none of them.
pub(super) struct Present {
    revision: Option<u64>,
    /// The count as asked, so an unsupported one warns once per change.
    msaa: u32,
}

impl Present {
    /// What the window was opened with.
    pub(super) fn opened_with(settings: &WindowSettings) -> Self {
        Self {
            revision: None,
            msaa: settings.msaa,
        }
    }

    /// Hand the window a changed sample count or present mode.
    pub(super) fn apply(&mut self, app: &App, window: &mut Window) {
        let revision = balaur_core::settings::revision(&app.engine);
        if self.revision == Some(revision) {
            return;
        }
        self.revision = Some(revision);
        let settings = WindowSettings::of(&app.engine);
        if settings.msaa != self.msaa {
            self.msaa = settings.msaa;
            let samples = samples_of(&settings);
            if samples as u32 != window.samples() {
                window.set_samples(samples);
            }
        }
        if settings.vsync != window.vsync() {
            window.set_vsync(settings.vsync);
        }
        let scale = window.render_scale();
        window.set_render_scale(f64::from(settings.render_scale));
        if (window.render_scale() - scale).abs() > f64::EPSILON {
            // The safe area and the keyboard are told in surface pixels.
            crate::device::moved();
        }
        TAKEN.set(window.stretches().then(|| window.render_scale()));
    }
}

#[cfg(test)]
mod tests {
    use balaur_core::project::WindowSettings;
    use kiss3d::window::NumSamples;

    #[test]
    fn a_run_asks_its_canvas_for_the_sample_count_the_project_names() {
        let at = |msaa| {
            super::samples_of(&WindowSettings {
                msaa,
                ..WindowSettings::default()
            })
        };
        assert_eq!(at(1), NumSamples::One, "msaa = 1 is off");
        assert_eq!(at(4), NumSamples::Four);
        assert_eq!(at(8), NumSamples::Four, "a count it lacks takes four");
    }
}
