//! `[window] titlebar` on a Mac: the title bar drawn see-through with the
//! content under it, how much of the window it covers, and what a
//! `drags_window` widget asks of the window. Every other platform keeps the
//! system's bar and answers that it covers nothing.

use balaur_core::project::Titlebar;

/// Put `style` on the open window, once, before its first frame.
pub(crate) fn apply(style: Titlebar) {
    if style != Titlebar::System {
        imp::apply(style);
        crate::device::moved();
    }
}

/// The see-through bar's height, then how far the window's buttons reach in
/// from the left and from the right, in physical pixels; zero in fullscreen,
/// where the system hides the bar.
pub(crate) fn covered() -> [f32; 3] {
    imp::covered()
}

/// Carry out what a `drags_window` widget heard this pass.
pub(crate) fn answer(window: &kiss3d::window::Window, gesture: balaur_ui::WindowGesture) {
    imp::answer(window, gesture);
}

/// The app's own window, the one winit draws in.
#[cfg(target_os = "macos")]
pub(crate) use imp::window as app_window;

#[cfg(target_os = "macos")]
mod imp {
    use balaur_core::project::Titlebar;
    use balaur_ui::WindowGesture;
    use objc2::MainThreadOnly;
    use objc2::rc::Retained;
    use objc2_app_kit::{
        NSApplication, NSToolbar, NSWindow, NSWindowButton, NSWindowStyleMask,
        NSWindowTitleVisibility, NSWindowToolbarStyle,
    };
    use objc2_foundation::{MainThreadMarker, NSString, NSUserDefaults};

    /// The class winit gives the view it draws in, which names its window
    /// among the app's others: a file dialog, a sheet. A suffix, since a
    /// screen reader's adapter subclasses the view at run time.
    const WINIT_VIEW: &[u8] = b"WinitView";
    /// An empty toolbar is what makes AppKit draw the taller bar.
    const TOOLBAR: &str = "balaur.titlebar";
    /// The user's choice in Desktop & Dock for a double-click on a title bar.
    const DOUBLE_CLICK_ACTION: &str = "AppleActionOnDoubleClick";
    const MINIMIZE: &str = "Minimize";
    const NOTHING: &str = "None";

    pub(crate) fn window() -> Option<(MainThreadMarker, Retained<NSWindow>)> {
        let mtm = MainThreadMarker::new()?;
        let windows = NSApplication::sharedApplication(mtm).windows();
        let ours = windows.iter().find(|window| {
            window
                .contentView()
                .is_some_and(|view| view.class().name().to_bytes().ends_with(WINIT_VIEW))
        })?;
        Some((mtm, ours))
    }

    pub(super) fn apply(style: Titlebar) {
        let Some((mtm, window)) = window() else {
            return;
        };
        window.setStyleMask(window.styleMask() | NSWindowStyleMask::FullSizeContentView);
        window.setTitlebarAppearsTransparent(true);
        window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
        if style == Titlebar::Unified {
            let toolbar =
                NSToolbar::initWithIdentifier(NSToolbar::alloc(mtm), &NSString::from_str(TOOLBAR));
            window.setToolbar(Some(&toolbar));
            window.setToolbarStyle(NSWindowToolbarStyle::Unified);
        }
    }

    pub(super) fn covered() -> [f32; 3] {
        let Some((_, window)) = window() else {
            return [0.0; 3];
        };
        let mask = window.styleMask();
        let fullscreen = mask.contains(NSWindowStyleMask::FullScreen);
        // Fullscreen draws a toolbar as an opaque band over the content, and
        // its buttons nowhere: the band goes while the window fills a screen.
        if let Some(toolbar) = window.toolbar() {
            toolbar.setVisible(!fullscreen);
        }
        if !mask.contains(NSWindowStyleMask::FullSizeContentView) || fullscreen {
            return [0.0; 3];
        }
        // Measured in the title bar's own view: a frame drawn inside a live
        // resize runs before AppKit moves the bar to the window's new top.
        let mut width = 0.0;
        let mut left = f64::INFINITY;
        let mut right = f64::NEG_INFINITY;
        let mut middle = 0.0;
        let mut count = 0.0;
        for kind in [
            NSWindowButton::CloseButton,
            NSWindowButton::MiniaturizeButton,
            NSWindowButton::ZoomButton,
        ] {
            let Some(button) = window.standardWindowButton(kind) else {
                continue;
            };
            if button.isHidden() {
                continue;
            }
            // SAFETY: the bar is retained for as long as it is read here.
            let Some(bar) = (unsafe { button.superview() }) else {
                continue;
            };
            let rect = button.convertRect_toView(button.bounds(), Some(&bar));
            let size = bar.bounds().size;
            let centre = rect.origin.y + rect.size.height / 2.0;
            width = size.width;
            left = left.min(rect.origin.x);
            right = right.max(rect.origin.x + rect.size.width);
            middle += if bar.isFlipped() {
                centre
            } else {
                size.height - centre
            };
            count += 1.0;
        }
        if count == 0.0 {
            return [0.0; 3];
        }
        // The bar is the band the buttons sit centred in. The unified
        // toolbar's own layout inset runs past it on macOS 27.
        let height = 2.0 * middle / count;
        // The buttons' margin from their edge, kept again on their far side.
        let (from_left, from_right) = if left <= width - right {
            (right + left, 0.0)
        } else {
            (0.0, 2.0 * width - left - right)
        };
        let scale = window.backingScaleFactor();
        [height, from_left, from_right].map(|points| (points * scale) as f32)
    }

    pub(super) fn answer(window: &kiss3d::window::Window, gesture: WindowGesture) {
        let Some((mtm, ns_window)) = self::window() else {
            return;
        };
        match gesture {
            // AppKit moves the window itself until the button comes up.
            WindowGesture::Drag => {
                if let Some(event) = NSApplication::sharedApplication(mtm).currentEvent() {
                    ns_window.performWindowDragWithEvent(&event);
                }
            }
            WindowGesture::DoubleClick => {
                let defaults = NSUserDefaults::standardUserDefaults();
                let action = defaults
                    .stringForKey(&NSString::from_str(DOUBLE_CLICK_ACTION))
                    .map(|action| action.to_string());
                match action.as_deref() {
                    Some(NOTHING) => {}
                    Some(MINIMIZE) => ns_window.performMiniaturize(None),
                    // A fullscreen window has nothing to zoom to.
                    _ if window.is_fullscreen() => {}
                    // Through kiss3d, which zooms inside a turn of winit's
                    // loop: AppKit resizes the view before the zoom returns,
                    // and winit drops the events it hears between turns.
                    _ => window.set_maximized(!window.is_maximized()),
                }
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use balaur_core::project::Titlebar;
    use balaur_ui::WindowGesture;

    pub(super) const fn apply(_: Titlebar) {}

    pub(super) const fn covered() -> [f32; 3] {
        [0.0; 3]
    }

    pub(super) const fn answer(_: &kiss3d::window::Window, _: WindowGesture) {}
}
