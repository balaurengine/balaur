//! The closed choices `[window]` makes: how a window opens, which way up a
//! phone holds it, how its title bar is drawn, and which graphics API draws it.

use serde::Deserialize;

use crate::vocabulary::words;

/// Which way up a phone may hold the game.
///
/// A device decides this before the game runs, so it is written into the
/// export's own manifest rather than read at startup like the rest.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Orientation {
    #[default]
    Any,
    Portrait,
    Landscape,
}

impl Orientation {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::Portrait => words::window_modes::PORTRAIT,
            Self::Landscape => words::window_modes::LANDSCAPE,
        }
    }

    #[must_use]
    pub fn parse(name: &str) -> Self {
        match name {
            words::window_modes::PORTRAIT => Self::Portrait,
            words::window_modes::LANDSCAPE => Self::Landscape,
            _ => Self::Any,
        }
    }
}

/// How a window opens, and what `window.set_window_mode` switches between.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum WindowMode {
    #[default]
    Windowed,
    Maximized,
    /// Borderless over the whole screen, at the desktop's own resolution.
    Fullscreen,
    /// The monitor's largest video mode. The web has none, so it is
    /// borderless there.
    Exclusive,
}

impl WindowMode {
    pub const ALL: [Self; 4] = [
        Self::Windowed,
        Self::Maximized,
        Self::Fullscreen,
        Self::Exclusive,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Windowed => words::window_modes::WINDOWED,
            Self::Maximized => words::window_modes::MAXIMIZED,
            Self::Fullscreen => words::window_modes::FULLSCREEN,
            Self::Exclusive => words::window_modes::EXCLUSIVE,
        }
    }

    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            words::window_modes::WINDOWED => Some(Self::Windowed),
            words::window_modes::MAXIMIZED => Some(Self::Maximized),
            words::window_modes::FULLSCREEN => Some(Self::Fullscreen),
            words::window_modes::EXCLUSIVE => Some(Self::Exclusive),
            _ => None,
        }
    }
}

/// How a desktop window's title bar is drawn: the system's own, or see-through
/// with the content running under it and only the window's buttons on top.
/// Only a Mac draws the last two today; elsewhere they are the system's.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Titlebar {
    #[default]
    System,
    /// The bar's own height, with the buttons where the system puts them.
    Overlay,
    /// Taller, the buttons centred in it, as a window with a toolbar has.
    Unified,
}

impl Titlebar {
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            words::titlebars::SYSTEM => Some(Self::System),
            words::titlebars::OVERLAY => Some(Self::Overlay),
            words::titlebars::UNIFIED => Some(Self::Unified),
            _ => None,
        }
    }
}

/// Which graphics API draws the window, where a platform offers more than
/// one: Android has Vulkan and OpenGL ES, and an old phone's driver may run
/// one far better than the other.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum GraphicsApi {
    /// The platform's first choice, and its next where that finds no adapter.
    #[default]
    Auto,
    Vulkan,
    /// OpenGL, and OpenGL ES on a phone.
    OpenGl,
}

impl GraphicsApi {
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            words::graphics_apis::AUTO => Some(Self::Auto),
            words::graphics_apis::VULKAN => Some(Self::Vulkan),
            words::graphics_apis::OPENGL => Some(Self::OpenGl),
            _ => None,
        }
    }
}
