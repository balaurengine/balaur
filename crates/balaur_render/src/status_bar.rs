//! `window::set_status_bar` and `set_status_bar_hidden`: what a script asks
//! of a phone's status bar. `bars.rs` puts it on the window.

use balaur_core::Engine;
use balaur_script::{Effect, Module, Value};

use crate::WindowConfig;

const SET_STATUS_BAR: &str = "set_status_bar";
const SET_STATUS_BAR_HIDDEN: &str = "set_status_bar_hidden";

/// The page a phone's status bar sits over: as the system's appearance says,
/// light (dark icons) or dark (light icons).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatusBar {
    #[default]
    Auto,
    Light,
    Dark,
}

impl StatusBar {
    pub const ALL: [Self; 3] = [Self::Auto, Self::Light, Self::Dark];

    #[must_use]
    pub const fn name(self) -> &'static str {
        use crate::vocabulary::words::status_bar as w;
        match self {
            Self::Auto => w::AUTO,
            Self::Light => w::LIGHT,
            Self::Dark => w::DARK,
        }
    }

    #[must_use]
    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|style| style.name() == word)
    }
}

/// A phone's status bar: the page under it, and whether it shows.
pub(crate) fn install(m: &mut Module<Engine>) {
    m.describe(&[
        (SET_STATUS_BAR, &[], "(page: string)", "Say what the page under a phone's status bar looks like, so its icons contrast with it: `STATUS_BAR_LIGHT` draws dark icons, `STATUS_BAR_DARK` light ones, and `STATUS_BAR_AUTO`, the default, follows the system's dark mode. Android's navigation bar follows too. Nothing on a desktop or a page."),
        (SET_STATUS_BAR_HIDDEN, &[], "(hidden: bool)", "Hide a phone's status bar, or show it again; a swipe from the edge shows it for a moment. The safe area follows. Nothing on a desktop or a page."),
    ]);
    for style in StatusBar::ALL {
        m.constant(
            &format!("STATUS_BAR_{}", style.name().to_ascii_uppercase()),
            Value::Str(style.name().into()),
        );
    }
    m.function(SET_STATUS_BAR, |eng: &Engine, page: String| {
        let Some(style) = StatusBar::parse(&page) else {
            anyhow::bail!("no status bar page '{page}': a window::STATUS_BAR_* constant");
        };
        let config = eng.resource::<WindowConfig>();
        let mut config = config.borrow_mut();
        config.status_bar = style;
        config.changed = true;
        Ok(())
    })
    .effect(Effect::External);
    m.function(SET_STATUS_BAR_HIDDEN, |eng: &Engine, hidden: bool| {
        let config = eng.resource::<WindowConfig>();
        let mut config = config.borrow_mut();
        config.status_bar_hidden = hidden;
        config.changed = true;
        Ok(())
    })
    .effect(Effect::External);
}
