//! The window's own look before its first frame: an `[application] splash`
//! project's ground and picture, so the system's launch screen gives way to
//! the splash with nothing between. A window shows that look until the
//! loop's first frame is presented, which on a phone is after the scene's
//! first load.

use balaur_core::App;

/// Fill the window just opened with the splash's ground and lay its picture
/// over it. iOS only: a window there is black until something is drawn into
/// it, where Android shows the activity theme's background an export writes,
/// and a desktop's first frame is the splash's.
pub(crate) fn fill(app: &App) {
    #[cfg(target_os = "ios")]
    {
        // What the first frame would read: asked now, ahead of it.
        let dark = crate::appearance::is_dark();
        balaur_core::facts::update_device(&app.engine, |facts| facts.dark_mode = dark);
        if let Some(ground) = balaur_ui::splash_ground(&app.engine) {
            ios::fill(ground);
        }
    }
    #[cfg(not(target_os = "ios"))]
    let _ = app;
}

/// A frame was just drawn, `frame` being how many have stepped. The picture
/// [`fill`] laid comes off once the engine's splash is on the screen: after
/// the second frame, since the first is presented a refresh after it is drawn.
pub(crate) fn lift(frame: u64) {
    #[cfg(target_os = "ios")]
    if frame >= 2 {
        ios::lift();
    }
    #[cfg(not(target_os = "ios"))]
    let _ = frame;
}

#[cfg(target_os = "ios")]
mod ios {
    use std::cell::RefCell;

    use objc2::rc::Retained;
    use objc2::{MainThreadMarker, MainThreadOnly};
    use objc2_foundation::NSString;
    use objc2_ui_kit::{
        UIApplication, UIColor, UIImage, UIImageView, UIView, UIViewAutoresizing,
        UIViewContentMode, UIWindowScene,
    };

    /// The picture's name in the asset catalog an iOS export writes, the one
    /// the system's launch screen shows.
    const PICTURE: &str = "LaunchPicture";

    thread_local! {
        /// The picture laid over the window until the splash is drawn.
        static LAID: RefCell<Option<Retained<UIImageView>>> = const { RefCell::new(None) };
    }

    pub(super) fn fill(ground: egui::Color32) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let channel = |c: u8| f64::from(c) / 255.0;
        let color = UIColor::colorWithRed_green_blue_alpha(
            channel(ground.r()),
            channel(ground.g()),
            channel(ground.b()),
            1.0,
        );
        let picture = UIImage::imageNamed(&NSString::from_str(PICTURE));
        let scenes = UIApplication::sharedApplication(mtm).connectedScenes();
        for scene in &scenes {
            let Ok(scene) = scene.downcast::<UIWindowScene>() else {
                continue;
            };
            for window in &scene.windows() {
                window.setBackgroundColor(Some(&color));
                let Some(view) = window.rootViewController().and_then(|vc| vc.view()) else {
                    continue;
                };
                view.setBackgroundColor(Some(&color));
                if let Some(picture) = &picture {
                    lay(mtm, &view, picture);
                }
            }
        }
    }

    /// The picture at its own size in points, centred on the whole view, as
    /// the launch screen and the splash both place it.
    fn lay(mtm: MainThreadMarker, view: &UIView, picture: &UIImage) {
        let laid = UIImageView::initWithImage(UIImageView::alloc(mtm), Some(picture));
        laid.setFrame(view.bounds());
        laid.setContentMode(UIViewContentMode::Center);
        laid.setAutoresizingMask(
            UIViewAutoresizing::FlexibleWidth | UIViewAutoresizing::FlexibleHeight,
        );
        view.addSubview(&laid);
        LAID.with(|held| *held.borrow_mut() = Some(laid));
    }

    pub(super) fn lift() {
        if let Some(laid) = LAID.with(|held| held.borrow_mut().take()) {
            laid.removeFromSuperview();
        }
    }
}
