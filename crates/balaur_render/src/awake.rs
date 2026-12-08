//! `window::set_keep_awake` off the web: each system's own way of keeping the
//! display from dimming while the game runs. The web's wake lock is in
//! `device.rs`, beside the page's other reads.

use std::sync::atomic::{AtomicBool, Ordering};

/// What was last asked, so a window change that is not this one asks nothing.
static ASKED: AtomicBool = AtomicBool::new(false);

/// Keep the display on, or let it dim again.
pub(crate) fn set(on: bool) {
    if ASKED.swap(on, Ordering::Relaxed) == on {
        return;
    }
    system::set(on);
}

#[cfg(target_os = "ios")]
mod system {
    use objc2::MainThreadMarker;
    use objc2_ui_kit::UIApplication;

    pub(super) fn set(on: bool) {
        let Some(mtm) = MainThreadMarker::new() else {
            tracing::warn!("keep awake asked off the main thread");
            return;
        };
        UIApplication::sharedApplication(mtm).setIdleTimerDisabled(on);
    }
}

#[cfg(target_os = "android")]
mod system {
    use kiss3d::winit::platform::android::activity::WindowManagerFlags;

    pub(super) fn set(on: bool) {
        let Some(app) = crate::appearance::android_app() else {
            return;
        };
        let flag = WindowManagerFlags::KEEP_SCREEN_ON;
        if on {
            app.set_window_flags(flag, WindowManagerFlags::empty());
        } else {
            app.set_window_flags(WindowManagerFlags::empty(), flag);
        }
    }
}

#[cfg(target_os = "macos")]
mod system {
    use objc2::rc::Retained;
    use objc2::runtime::{NSObjectProtocol, ProtocolObject};
    use objc2_foundation::{NSActivityOptions, NSProcessInfo, ns_string};

    thread_local! {
        static ACTIVITY: std::cell::RefCell<Option<Retained<ProtocolObject<dyn NSObjectProtocol>>>> =
            const { std::cell::RefCell::new(None) };
    }

    pub(super) fn set(on: bool) {
        let info = NSProcessInfo::processInfo();
        ACTIVITY.with(|activity| {
            let mut activity = activity.borrow_mut();
            if let Some(held) = activity.take() {
                // SAFETY: the token is the one beginActivity answered.
                unsafe { info.endActivity(&held) };
            }
            if on {
                *activity = Some(info.beginActivityWithOptions_reason(
                    NSActivityOptions::IdleDisplaySleepDisabled,
                    ns_string!("The game keeps the display awake"),
                ));
            }
        });
    }
}

#[cfg(windows)]
mod system {
    use windows_sys::Win32::System::Power::{
        ES_CONTINUOUS, ES_DISPLAY_REQUIRED, SetThreadExecutionState,
    };

    // Held by the thread that asks, which is the window's for the process's life.
    pub(super) fn set(on: bool) {
        let state = if on {
            ES_CONTINUOUS | ES_DISPLAY_REQUIRED
        } else {
            ES_CONTINUOUS
        };
        // SAFETY: takes flags alone and touches no memory of ours.
        unsafe { SetThreadExecutionState(state) };
    }
}

#[cfg(target_os = "linux")]
mod system {
    //! The desktop's `org.freedesktop.ScreenSaver`, else the XDG portal's
    //! `Inhibit`, which a sandboxed game reaches. Both are D-Bus calls, so they
    //! run on a worker, in the order asked.

    use std::collections::HashMap;
    use std::sync::{LazyLock, Mutex, PoisonError};

    use zbus::blocking::Connection;
    use zbus::zvariant::{OwnedObjectPath, Value};

    const SCREENSAVER: &str = "org.freedesktop.ScreenSaver";
    const SCREENSAVER_PATH: &str = "/org/freedesktop/ScreenSaver";
    const PORTAL: &str = "org.freedesktop.portal.Desktop";
    const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
    const PORTAL_INHIBIT: &str = "org.freedesktop.portal.Inhibit";
    const PORTAL_REQUEST: &str = "org.freedesktop.portal.Request";
    const INHIBIT: &str = "Inhibit";
    const UNINHIBIT: &str = "UnInhibit";
    const CLOSE: &str = "Close";
    const REASON: &str = "reason";
    /// The portal's flag for "the session going idle".
    const IDLE: u32 = 8;

    /// What holds the display on; the service lets go once the connection closes.
    enum Held {
        ScreenSaver(Connection, u32),
        Portal(Connection, OwnedObjectPath),
    }

    static WORKER: LazyLock<balaur_core::task::Pool> =
        LazyLock::new(|| balaur_core::task::Pool::new("balaur-awake"));
    static HELD: Mutex<Option<Held>> = Mutex::new(None);

    pub(super) fn set(on: bool) {
        WORKER.submit(move || apply(on), 1);
    }

    fn apply(on: bool) {
        let mut held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(previous) = held.take() {
            release(previous);
        }
        if !on {
            return;
        }
        let name = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.file_stem().map(|s| s.to_string_lossy().into_owned()))
            .unwrap_or_default();
        let reason = "The game keeps the display awake";
        *held = screensaver(&name, reason).or_else(|| portal(reason));
        if held.is_none() {
            tracing::info!("keep awake: no screensaver or portal service answered");
        }
    }

    fn screensaver(name: &str, reason: &str) -> Option<Held> {
        let bus = Connection::session().ok()?;
        let reply = bus
            .call_method(
                Some(SCREENSAVER),
                SCREENSAVER_PATH,
                Some(SCREENSAVER),
                INHIBIT,
                &(name, reason),
            )
            .ok()?;
        let cookie: u32 = reply.body().deserialize().ok()?;
        Some(Held::ScreenSaver(bus, cookie))
    }

    fn portal(reason: &str) -> Option<Held> {
        let bus = Connection::session().ok()?;
        let options = HashMap::from([(REASON, Value::from(reason))]);
        let reply = bus
            .call_method(
                Some(PORTAL),
                PORTAL_PATH,
                Some(PORTAL_INHIBIT),
                INHIBIT,
                &("", IDLE, options),
            )
            .ok()?;
        let handle: OwnedObjectPath = reply.body().deserialize().ok()?;
        Some(Held::Portal(bus, handle))
    }

    fn release(held: Held) {
        let answered = match &held {
            Held::ScreenSaver(bus, cookie) => bus
                .call_method(
                    Some(SCREENSAVER),
                    SCREENSAVER_PATH,
                    Some(SCREENSAVER),
                    UNINHIBIT,
                    cookie,
                )
                .map(drop),
            Held::Portal(bus, handle) => bus
                .call_method(Some(PORTAL), handle, Some(PORTAL_REQUEST), CLOSE, &())
                .map(drop),
        };
        if let Err(err) = answered {
            tracing::debug!(%err, "keep awake: the release was refused; the closed connection lets go");
        }
        // The connection closing is the release a refused call still makes.
        drop(held);
    }
}

#[cfg(not(any(
    target_os = "ios",
    target_os = "android",
    target_os = "macos",
    target_os = "linux",
    windows
)))]
mod system {
    pub(super) const fn set(_on: bool) {}
}
