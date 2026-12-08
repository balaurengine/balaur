//! `window::set_status_bar` and `set_status_bar_hidden` on a phone: iOS
//! through the window's view controller, Android through the platform's
//! `SystemBars` shim. Asked only when what the bar should be moves.

use kiss3d::window::Window;

use crate::status_bar::StatusBar;

#[cfg(mobile)]
thread_local! {
    /// The dark page and hidden last put on the bar; nothing until the first frame.
    static APPLIED: std::cell::Cell<Option<(Option<bool>, bool)>> = const { std::cell::Cell::new(None) };
}

/// Put `style` and `hidden` on the bar if they differ from what it shows.
#[cfg_attr(
    not(mobile),
    allow(clippy::missing_const_for_fn, reason = "only a phone has a status bar")
)]
pub(crate) fn apply(window: &Window, style: StatusBar, hidden: bool) {
    #[cfg(mobile)]
    {
        let dark_page = match style {
            StatusBar::Auto => None,
            StatusBar::Light => Some(false),
            StatusBar::Dark => Some(true),
        };
        // Android draws its bars for the activity's theme, not the system's
        // appearance, so an automatic bar is told which it is.
        #[cfg(target_os = "android")]
        let dark_page = Some(dark_page.unwrap_or_else(crate::appearance::is_dark));
        if APPLIED.get() == Some((dark_page, hidden)) {
            return;
        }
        APPLIED.set(Some((dark_page, hidden)));
        #[cfg(target_os = "ios")]
        window.set_status_bar(dark_page, hidden);
        #[cfg(target_os = "android")]
        {
            let _ = window;
            balaur_platform::set_system_bars(dark_page != Some(true), hidden);
        }
    }
    #[cfg(not(mobile))]
    let _ = (window, style, hidden);
}
