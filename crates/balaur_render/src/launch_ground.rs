//! What an iPhone shows between the system's launch screen and the first
//! frame. iOS fades its launch screen out once the app has finished
//! launching, and a window opens only when the app turns active, with the
//! device and the first frame made in the same turn: until that turn ends
//! there is nothing of the game's to fade to, and a player sees black. So a
//! cover that looks like the launch screen goes up while the app launches,
//! and comes off once a frame is on the screen.

use balaur_core::App;
use kiss3d::window::Window;

/// Turns of the loop the cover stays after the GPU is done with a frame: the
/// display takes a finished frame at its next refresh.
#[cfg(any(target_os = "ios", test))]
const SETTLE_TURNS: u8 = 3;

/// Have the cover put up as the app finishes launching. Called before the
/// system's loop starts, which is what posts that notice.
#[cfg(target_os = "ios")]
pub(crate) fn cover_launch() {
    ios::cover_launch();
}

/// Fill the window just opened with the splash's ground, which shows where no
/// frame reaches. iOS only: a window there is black of its own, where Android
/// shows the activity theme's background an export writes.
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

/// A turn of the loop is over: take the cover off once a frame `window` drew
/// is on the screen. A turn with no surface to draw into draws nothing.
pub(crate) fn lift(window: &Window) {
    #[cfg(target_os = "ios")]
    ios::lift(window.render_timings().is_some());
    #[cfg(not(target_os = "ios"))]
    let _ = window;
}

/// How long the cover has left.
#[cfg(any(target_os = "ios", test))]
struct Hold {
    turns: u8,
}

#[cfg(any(target_os = "ios", test))]
impl Hold {
    const fn new() -> Self {
        Self {
            turns: SETTLE_TURNS,
        }
    }

    /// One turn: whether the cover comes off, `finished` being whether the
    /// GPU is done with a frame.
    fn over(&mut self, finished: bool) -> bool {
        if !finished {
            return false;
        }
        self.turns = self.turns.saturating_sub(1);
        self.turns == 0
    }
}

#[cfg(target_os = "ios")]
mod ios {
    use std::cell::RefCell;
    use std::ptr::NonNull;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::{MainThreadMarker, MainThreadOnly};
    use objc2_foundation::{NSNotification, NSNotificationCenter, NSString};
    use objc2_ui_kit::{
        UIApplication, UIApplicationDidFinishLaunchingNotification, UIColor, UIImage, UIImageView,
        UIScreen, UIViewContentMode, UIViewController, UIWindow, UIWindowLevelNormal,
        UIWindowScene,
    };

    use super::Hold;

    /// The names of the launch screen's ground and picture in the asset
    /// catalog an iOS export writes. A project with no splash has neither.
    const GROUND: &str = "LaunchGround";
    const PICTURE: &str = "LaunchPicture";

    /// The cover while it is up.
    struct Cover {
        window: Retained<UIWindow>,
        /// Set once the GPU is done with a frame; `None` before one is drawn.
        finished: Option<Arc<AtomicBool>>,
        hold: Hold,
    }

    thread_local! {
        static COVER: RefCell<Option<Cover>> = const { RefCell::new(None) };
    }

    pub(super) fn cover_launch() {
        let launched = RcBlock::new(|_: NonNull<NSNotification>| {
            if let Some(mtm) = MainThreadMarker::new() {
                put_up(mtm);
            }
        });
        // The centre keeps the observer, which hears the one launch there is.
        let _observer = unsafe {
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                Some(UIApplicationDidFinishLaunchingNotification),
                None,
                None,
                &launched,
            )
        };
    }

    /// A window of the launch screen's ground and picture, over every other
    /// the app opens and never the key one, so the game's is.
    #[allow(
        deprecated,
        reason = "made from the screen's frame, as winit makes the game's: no scene need be connected yet"
    )]
    fn put_up(mtm: MainThreadMarker) {
        let Some(ground) = UIColor::colorNamed(&NSString::from_str(GROUND)) else {
            return;
        };
        let picture = UIImage::imageNamed(&NSString::from_str(PICTURE));
        // Centred on the whole screen at its own size, as the launch screen
        // and the splash both place it.
        let view = UIImageView::initWithImage(UIImageView::alloc(mtm), picture.as_deref());
        view.setContentMode(UIViewContentMode::Center);
        view.setBackgroundColor(Some(&ground));
        // UIKit ends an app holding a window with no controller at launch.
        let controller = UIViewController::new(mtm);
        controller.setView(Some(&view));
        let screen = UIScreen::mainScreen(mtm);
        let window = UIWindow::initWithFrame(UIWindow::alloc(mtm), screen.bounds());
        window.setRootViewController(Some(&controller));
        window.setWindowLevel(unsafe { UIWindowLevelNormal } + 1.0);
        window.setUserInteractionEnabled(false);
        window.setHidden(false);
        COVER.set(Some(Cover {
            window,
            finished: None,
            hold: Hold::new(),
        }));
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

    pub(super) fn lift(drawn: bool) {
        COVER.with_borrow_mut(|held| {
            let Some(cover) = held.as_mut().filter(|_| drawn) else {
                return;
            };
            let finished = cover.finished.get_or_insert_with(|| {
                let finished = Arc::new(AtomicBool::new(false));
                let tell = Arc::clone(&finished);
                kiss3d::context::Context::get()
                    .queue
                    .on_submitted_work_done(move || tell.store(true, Ordering::Release));
                finished
            });
            if cover.hold.over(finished.load(Ordering::Acquire)) {
                cover.window.setHidden(true);
                *held = None;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{Hold, SETTLE_TURNS};

    #[test]
    fn the_cover_stays_until_a_finished_frame_has_had_its_turns() {
        let mut hold = Hold::new();
        for _ in 0..100 {
            assert!(!hold.over(false), "no frame is on the screen yet");
        }
        for _ in 1..SETTLE_TURNS {
            assert!(!hold.over(true));
        }
        assert!(hold.over(true));
    }
}
