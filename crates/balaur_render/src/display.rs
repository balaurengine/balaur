//! The display the window is on, apart from the window: `window::display`.
//! Read from the system at the call, never recorded: what a script does with
//! it is presentation, like the GPU it reads beside it.

use balaur_script::Value;

const WIDTH: &str = "width";
const HEIGHT: &str = "height";
const SCALE: &str = "scale";

/// A display's whole size in physical pixels, and the physical pixels it
/// draws per logical one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Display {
    pub size: [f64; 2],
    pub scale: f64,
}

impl Display {
    #[cfg_attr(
        not(any(
            all(feature = "window", target_os = "macos"),
            all(feature = "window", windows),
            target_family = "wasm",
            test
        )),
        expect(dead_code, reason = "this target names no display")
    )]
    fn of(size: [f64; 2], scale: f64) -> Option<Self> {
        (size.iter().all(|side| *side > 0.0) && scale > 0.0).then_some(Self { size, scale })
    }
}

/// `window::display`'s record; nil where the system does not say.
pub(crate) fn table() -> Value {
    let Some(display) = imp::current() else {
        return Value::Nil;
    };
    Value::Map(vec![
        (WIDTH.to_string(), Value::Num(display.size[0])),
        (HEIGHT.to_string(), Value::Num(display.size[1])),
        (SCALE.to_string(), Value::Num(display.scale)),
    ])
}

/// The screen the window is on, else the main one, in points by its backing scale.
#[cfg(all(feature = "window", target_os = "macos"))]
mod imp {
    use objc2_app_kit::NSScreen;

    pub(super) fn current() -> Option<super::Display> {
        let (mtm, window) = crate::titlebar::app_window()?;
        let screen = window.screen().or_else(|| NSScreen::mainScreen(mtm))?;
        let frame = screen.frame();
        let scale = screen.backingScaleFactor();
        super::Display::of([frame.size.width * scale, frame.size.height * scale], scale)
    }
}

/// The monitor the window is on, else the primary one. Physical pixels: winit
/// makes the process aware of each monitor's DPI.
#[cfg(all(feature = "window", windows))]
mod imp {
    #[repr(C)]
    #[derive(Default)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct MonitorInfo {
        size: u32,
        monitor: Rect,
        work: Rect,
        flags: u32,
    }

    /// `MONITOR_DEFAULTTOPRIMARY`: no window answers the primary monitor.
    const TO_PRIMARY: u32 = 1;
    /// The DPI a scale of 1 is drawn at.
    const BASE_DPI: f64 = 96.0;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetActiveWindow() -> isize;
        fn MonitorFromWindow(window: isize, flags: u32) -> isize;
        fn GetMonitorInfoW(monitor: isize, info: *mut MonitorInfo) -> i32;
        fn GetDpiForWindow(window: isize) -> u32;
        fn GetDpiForSystem() -> u32;
    }

    pub(super) fn current() -> Option<super::Display> {
        // SAFETY: plain queries of this thread's window and its monitor; the
        // info struct is sized as its first field says.
        unsafe {
            let window = GetActiveWindow();
            let monitor = MonitorFromWindow(window, TO_PRIMARY);
            let mut info = MonitorInfo {
                size: u32::try_from(std::mem::size_of::<MonitorInfo>()).ok()?,
                ..MonitorInfo::default()
            };
            if monitor == 0 || GetMonitorInfoW(monitor, &raw mut info) == 0 {
                return None;
            }
            let dpi = match GetDpiForWindow(window) {
                0 => GetDpiForSystem(),
                dpi => dpi,
            };
            let rect = &info.monitor;
            super::Display::of(
                [
                    f64::from(rect.right - rect.left),
                    f64::from(rect.bottom - rect.top),
                ],
                f64::from(dpi) / BASE_DPI,
            )
        }
    }
}

/// `screen`'s size is in CSS pixels, which `devicePixelRatio` turns physical.
#[cfg(target_family = "wasm")]
mod imp {
    use super::{HEIGHT, WIDTH};

    fn number(of: &wasm_bindgen::JsValue, field: &str) -> Option<f64> {
        js_sys::Reflect::get(of, &field.into()).ok()?.as_f64()
    }

    pub(super) fn current() -> Option<super::Display> {
        let global = js_sys::global();
        let screen = js_sys::Reflect::get(&global, &"screen".into()).ok()?;
        let scale = number(&global, "devicePixelRatio")?;
        super::Display::of(
            [
                number(&screen, WIDTH)? * scale,
                number(&screen, HEIGHT)? * scale,
            ],
            scale,
        )
    }
}

/// Linux names no display apart from winit's, which the window does not hand
/// out; a phone's window is its screen.
#[cfg(not(any(
    all(feature = "window", target_os = "macos"),
    all(feature = "window", windows),
    target_family = "wasm"
)))]
mod imp {
    pub(super) const fn current() -> Option<super::Display> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::Display;

    #[test]
    fn a_display_with_no_size_or_scale_is_none() {
        assert_eq!(Display::of([0.0, 1080.0], 2.0), None);
        assert_eq!(Display::of([1920.0, 1080.0], 0.0), None);
        assert_eq!(
            Display::of([3024.0, 1964.0], 2.0),
            Some(Display {
                size: [3024.0, 1964.0],
                scale: 2.0
            })
        );
    }
}
