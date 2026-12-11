//! The `[application] splash`: a picture over everything for the first
//! seconds of engine time, on every target, while the scene loads behind it.

use crate::widget::paint::Brush;
use balaur_core::Engine;
use egui::{Color32, Rect, pos2};

use crate::vocabulary::tokens as t;

/// The loading bar's thickness, in design pixels.
const HEIGHT: f32 = 4.0;

/// The ground the splash is drawn on, for a host to fill its window with
/// before the first frame: `None` for a project with no splash.
#[must_use]
pub fn ground(eng: &Engine) -> Option<Color32> {
    let named = balaur_core::settings::get(eng, "application/splash")
        .as_ref()
        .and_then(toml::Value::as_str)
        .is_some_and(|path| !path.is_empty());
    named.then(|| crate::theme::ground(eng))
}

/// A number `[application]` holds, never under zero.
fn number(eng: &Engine, key: &str) -> f32 {
    #[allow(
        clippy::cast_possible_truncation,
        reason = "a size or a few seconds, which an f32 holds"
    )]
    let value = balaur_core::settings::get(eng, key)
        .as_ref()
        .and_then(balaur_core::components::as_f64)
        .unwrap_or_default()
        .max(0.0) as f32;
    value
}

/// Draw the splash while its seconds last. Engine time, so a replay shows
/// it for exactly as long as the recording did.
pub(crate) fn draw(eng: &Engine, ctx: &egui::Context) {
    let seconds = f64::from(number(eng, "application/splash_seconds"));
    let loading = eng
        .try_resource::<crate::Loading>()
        // copy: the resource borrow ends before the splash draws.
        .map(|l| l.borrow().clone());
    // Reporting a load holds the splash past its seconds. A run that reports
    // nothing has no resource, and goes when its seconds are up.
    let held = loading.as_ref().is_some_and(|l| !l.done);
    if eng.time() >= seconds && !held {
        return;
    }
    let path = balaur_core::settings::get(eng, "application/splash")
        .as_ref()
        .and_then(toml::Value::as_str)
        .unwrap_or_default()
        .to_string();
    if path.is_empty() {
        return;
    }
    // The pass that takes it down has to be asked for, or a loop sleeping
    // under `[window] low_processor` shows it until the pointer moves.
    if held {
        ctx.request_repaint();
    } else {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(
            (seconds - eng.time()).max(0.0),
        ));
    }
    // A layer painter rather than an area: an area sizes itself invisibly
    // on its first frame, and the first frame is the one a splash is for.
    let rect = ctx.viewport_rect();
    let painter = Brush::layer(
        ctx,
        egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("balaur-splash")),
    );
    // The theme's ground, which is what each launch screen an export writes
    // fills with: the system's screen gives way to this one unseen.
    painter.fill(rect, 0.0, crate::theme::color(t::BG_APP));
    let Ok(texture) = crate::images::texture_of(eng, ctx, &path) else {
        return;
    };
    // `splash_size` across the longer side, else the picture's own pixels;
    // either inside the screen, keeping the picture's aspect.
    let native = crate::images::native_size(eng, &path, &texture);
    let across = number(eng, "application/splash_size");
    let wanted = if across > 0.0 {
        across / native.x.max(native.y)
    } else {
        1.0
    };
    let scale = (rect.width() / native.x)
        .min(rect.height() / native.y)
        .min(wanted);
    let size = native * scale;
    let min = rect.center() - size / 2.0;
    painter.picture(
        texture.id(),
        Rect::from_min_size(min, size),
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );
    // The bar, under the picture: what `ui.set_load_progress` last said, in the
    // theme's accent so a project's own colours reach its first frame. No
    // report, or a load done in the seconds left, no bar: the picture alone.
    let Some(loading) = loading.filter(|l| !l.done) else {
        return;
    };
    let (progress, label) = (loading.progress, loading.label);
    let accent = crate::theme::color(t::PRIMARY_TEXT);
    let track = crate::theme::color(t::BG_CONTROL);
    let ink = crate::theme::color(t::TEXT_SUBTLE);
    let width = size.x.max(160.0).min(rect.width() - 48.0);
    let left = rect.center().x - width / 2.0;
    let top = (min.y + size.y + 24.0).min(rect.bottom() - 32.0);
    let bar = Rect::from_min_size(pos2(left, top), egui::vec2(width, HEIGHT));
    painter.fill(bar, HEIGHT / 2.0, track);
    let filled = width * progress.clamp(0.0, 1.0);
    // Nothing drawn for nothing done: a rounded rect a pixel wide is a dot,
    // which reads as a little progress rather than none.
    if filled >= 1.0 {
        let done = Rect::from_min_size(bar.min, egui::vec2(filled, HEIGHT));
        painter.fill(done, HEIGHT / 2.0, accent);
    }
    let lettered = eng
        .try_resource::<crate::UiState>()
        .is_some_and(|state| state.borrow().fonts_installed);
    if lettered && !label.is_empty() {
        painter.text(
            pos2(rect.center().x, top + 12.0),
            egui::Align2::CENTER_TOP,
            label,
            egui::FontId::proportional(13.0),
            ink,
        );
    }
}
