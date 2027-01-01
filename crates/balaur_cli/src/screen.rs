//! The screen a run is drawn on, as `--size`, `--scale` and `--device` ask.

use anyhow::Result;
use balaur_core::devices::Device;

use crate::Display;

/// What `balaur run` is told of its screen.
#[derive(clap::Args)]
pub(crate) struct ScreenArgs {
    /// The offscreen framebuffer as `WIDTHxHEIGHT` in physical pixels, in
    /// place of the project's `[window]` size: a poster or a showcase
    /// shot framed as the picture wants rather than as the game's screen
    /// is. Only an `--offscreen` run reads it.
    #[arg(long, value_name = "WIDTHxHEIGHT")]
    size: Option<String>,
    /// The pixels the offscreen display draws a design pixel, as a
    /// phone's screen draws 2 or 3: a picture at a device's own density,
    /// laid out as on the device. `--size` stays in pixels, so `--size
    /// 1320x2868 --scale 3` is a screen 440 by 956; with no `--size` the
    /// game's window, or the `--device`, is drawn that many times
    /// larger. Only an `--offscreen` run reads it.
    #[arg(long, value_name = "N")]
    scale: Option<f32>,
    /// Preview the game as a device: `iphone`, `android`, `ipad` or
    /// `mac`. The window takes its size, unless `--size` says another
    /// (wider than tall is the device held sideways), what its screen
    /// covers is the safe area, and its notch, bars or window buttons
    /// are drawn over the game.
    #[arg(long, value_name = "NAME")]
    device: Option<String>,
}

impl ScreenArgs {
    /// What the flags ask for, or what is wrong with one.
    pub(crate) fn asked(&self, display: Display) -> Result<Screen> {
        let size = self
            .size
            .as_deref()
            .map(crate::new_project::size_of)
            .transpose()?;
        let device = self.device.as_deref().map(named).transpose()?;
        Ok(Screen {
            size,
            device,
            scale: asked_scale(self.scale, display)?,
        })
    }
}

/// The screen a run asked for.
pub(crate) struct Screen {
    /// The framebuffer `--size` asks for, in pixels.
    pub(crate) size: Option<(u32, u32)>,
    /// The device the run previews the game as.
    pub(crate) device: Option<&'static Device>,
    /// The pixels an offscreen display draws a design pixel.
    pub(crate) scale: f32,
}

impl Screen {
    /// Run as the device, where one was asked for: the window its size,
    /// unless `--size` asked for another, and the facts and the drawing that
    /// follow the preview. After the project loads, whose `[window]` size it
    /// stands in for.
    pub(crate) fn preview(&self, app: &balaur_core::App) {
        let Some(device) = self.device else {
            return;
        };
        balaur_core::devices::preview(&app.engine, device);
        let (width, height) = self.window(device);
        for (key, length) in [("window/width", width), ("window/height", height)] {
            balaur_core::settings::set(&app.engine, key, toml::Value::Integer(length.into()));
        }
    }

    /// The window `device` is previewed in, in design pixels: the device's
    /// own size, or the one `--size` is a picture of at the scale.
    pub(crate) fn window(&self, device: &Device) -> (u32, u32) {
        self.size.map_or_else(
            || (device.size[0] as u32, device.size[1] as u32),
            |pixels| points(pixels, self.scale),
        )
    }

    /// An offscreen run's framebuffer: `--size`, else the game's own window
    /// drawn at the scale, so a shot is framed as a player sees it. `--size`
    /// is for the shot that is not the game's screen: a poster.
    pub(crate) fn framebuffer(&self, eng: &balaur_core::Engine) -> (u32, u32) {
        let window = balaur_core::project::WindowSettings::of(eng);
        self.framebuffer_of((window.width, window.height))
    }

    /// The framebuffer of a game whose window is `window` design pixels.
    pub(crate) fn framebuffer_of(&self, window: (u32, u32)) -> (u32, u32) {
        self.size.unwrap_or_else(|| pixels(window, self.scale))
    }
}

/// The device `--device` names, or what it could have named.
fn named(name: &str) -> Result<&'static Device> {
    Device::named(name).ok_or_else(|| {
        anyhow::anyhow!(
            "--device {name}: not a device; one of {}",
            Device::names().collect::<Vec<_>>().join(", ")
        )
    })
}

/// The most pixels a display draws a design pixel: past any screen made, and
/// short of a framebuffer no GPU holds.
const MOST_SCALE: f32 = 8.0;

/// The pixels `--scale` has an offscreen display draw a design pixel: 1 where
/// nothing asked, and in a run with a window or with no renderer, whose
/// display is not this one to say.
pub(crate) fn asked_scale(scale: Option<f32>, display: Display) -> Result<f32> {
    let Some(scale) = scale else {
        return Ok(1.0);
    };
    if !(scale > 0.0 && scale <= MOST_SCALE) {
        anyhow::bail!(
            "--scale {scale}: not a scale; a number above 0 and at most {MOST_SCALE}, as 2 or 3"
        );
    }
    Ok(if display == Display::Offscreen {
        scale
    } else {
        1.0
    })
}

/// The design pixels a screen of `pixels` is at `scale`, each side cut to a
/// whole one as the window says its own (`publish_camera_2d`), and never none.
pub(crate) fn points((width, height): (u32, u32), scale: f32) -> (u32, u32) {
    let side = |length: u32| ((length as f32 / scale) as u32).max(1);
    (side(width), side(height))
}

/// The pixels a window of `points` is drawn in at `scale`, to the nearest
/// whole one.
pub(crate) fn pixels((width, height): (u32, u32), scale: f32) -> (u32, u32) {
    let side = |length: u32| ((length as f32 * scale).round() as u32).max(1);
    (side(width), side(height))
}
