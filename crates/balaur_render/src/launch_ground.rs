//! The window's own colour before its first frame: an `[application] splash`
//! project's ground, so the system's launch screen gives way to the splash
//! with nothing between. A window shows that colour until the loop's first
//! frame is presented, which on a phone is after the scene's first load.

use balaur_core::App;

/// Fill the window just opened with the splash's ground. iOS only: a
/// window there is black until something is drawn into it, where Android
/// shows the activity theme's background an export writes, and a desktop's
/// first frame is the splash's.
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

#[cfg(target_os = "ios")]
mod ios {
    use objc2::MainThreadMarker;
    use objc2_ui_kit::{UIApplication, UIColor, UIWindowScene};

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
        let scenes = UIApplication::sharedApplication(mtm).connectedScenes();
        for scene in &scenes {
            let Ok(scene) = scene.downcast::<UIWindowScene>() else {
                continue;
            };
            for window in &scene.windows() {
                window.setBackgroundColor(Some(&color));
                if let Some(view) = window.rootViewController().and_then(|vc| vc.view()) {
                    view.setBackgroundColor(Some(&color));
                }
            }
        }
    }
}
