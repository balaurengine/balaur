//! What a game changes of its window as it runs: title, frame cap, size,
//! position and monitor, each applied from the next frame, and the monitors
//! it may move to.

use anyhow::{anyhow, bail};
use balaur_core::Engine;
use balaur_script::{Effect, Module, Value};

use crate::WindowConfig;

const SET_TITLE: &str = "set_title";
const SET_MAX_FPS: &str = "set_max_fps";
const SET_SIZE: &str = "set_size";
const SET_POSITION: &str = "set_position";
const SET_MONITOR: &str = "set_monitor";
const MONITORS: &str = "monitors";
const MONITOR: &str = "monitor";

const NAME: &str = "name";
const X: &str = "x";
const Y: &str = "y";
const WIDTH: &str = "width";
const HEIGHT: &str = "height";
const SCALE: &str = "scale";

/// One monitor as the window last saw it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MonitorInfo {
    pub name: String,
    pub position: (i32, i32),
    pub size: (u32, u32),
    pub scale: f64,
}

/// The monitors the system offers and the one the window is on, read when
/// the window opens, gains focus or is moved.
#[derive(Default)]
pub(crate) struct Monitors {
    pub list: Vec<MonitorInfo>,
    pub current: Option<usize>,
    /// Read again at the next frame.
    #[cfg_attr(
        not(feature = "window"),
        expect(dead_code, reason = "no window reads them")
    )]
    pub stale: bool,
}

impl Monitors {
    fn table(&self) -> Value {
        Value::List(
            self.list
                .iter()
                .map(|m| {
                    Value::Map(vec![
                        // copy: the list stays for the next call.
                        (NAME.into(), Value::Str(m.name.clone())),
                        (X.into(), Value::Int(m.position.0.into())),
                        (Y.into(), Value::Int(m.position.1.into())),
                        (WIDTH.into(), Value::Int(m.size.0.into())),
                        (HEIGHT.into(), Value::Int(m.size.1.into())),
                        (SCALE.into(), Value::Num(m.scale)),
                    ])
                })
                .collect(),
        )
    }
}

/// The monitors to read again at the next frame: the window gained focus,
/// and a monitor may have come or gone meanwhile.
#[cfg_attr(
    not(feature = "window"),
    expect(dead_code, reason = "no window gains focus")
)]
pub(crate) fn mark_stale(eng: &Engine) {
    if let Some(monitors) = eng.try_resource::<Monitors>() {
        monitors.borrow_mut().stale = true;
    }
}

fn changed(eng: &Engine, change: impl FnOnce(&mut WindowConfig)) {
    let config = eng.resource::<WindowConfig>();
    let mut config = config.borrow_mut();
    change(&mut config);
    config.changed = true;
}

pub(crate) fn install(m: &mut Module<Engine>) {
    m.records(&[(
        "Monitor",
        "{ name: string, x: int, y: int, width: int, height: int, scale: float }",
        "A monitor the window may move to: the system's `name` for it, its top left corner `x`, `y` on the desktop and its `width` and `height`, in physical pixels, and its `scale`, physical pixels per logical one.",
    )]);
    m.describe(&[
        (SET_TITLE, &[], "(title: string)", "The window's title, from the next frame; a page's tab title. `[application] name` is what it opens with."),
        (SET_MAX_FPS, &[], "(fps: int)", "The most frames a second the loop draws, from the next frame; zero paces it against the tick. `[window] max_fps` is what it opens with. A page's frames are the browser's, so it is held and changes nothing there."),
        (SET_SIZE, &[], "(width: float, height: float)", "Ask for a window this many logical pixels inside, from the next frame. The system may give another size, which `on_resized` reports. Held and ignored on a phone and on the web, where the window is the screen or the page."),
        (SET_POSITION, &[], "(x: int, y: int)", "Put the window's top left corner at `x`, `y` on the desktop, in physical pixels, from the next frame. Wayland and the web place windows themselves and ignore it."),
        (SET_MONITOR, &[], "(index: int)", "Move the window onto monitor `index` of `monitors()` from the next frame: centred there, or fullscreen there in the mode it is fullscreen in."),
        (MONITORS, &[], "() -> [Monitor]", "The monitors the system offers, as the window last read them: when it opened, gained focus or was moved. Empty with no window, on a phone and on the web."),
        (MONITOR, &[], "() -> int?", "Where in `monitors()` the window is; nil where the system does not say."),
    ]);
    m.function(SET_TITLE, |eng: &Engine, title: &str| {
        changed(eng, |config| config.title = Some(title.to_owned()));
        Ok(())
    })
    .effect(Effect::External);
    m.function(SET_MAX_FPS, |eng: &Engine, fps: i64| {
        let fps = u32::try_from(fps)
            .map_err(|_| anyhow!("a frame cap is zero or more frames a second, got {fps}"))?;
        eng.resource::<WindowConfig>().borrow_mut().max_fps = Some(fps);
        Ok(())
    })
    .effect(Effect::External);
    m.function(SET_SIZE, |eng: &Engine, (width, height): (f64, f64)| {
        if !(width > 0.0 && height > 0.0 && width.is_finite() && height.is_finite()) {
            bail!("a window is wider and taller than nothing, got {width} by {height}");
        }
        changed(eng, |config| config.size = Some((width, height)));
        Ok(())
    })
    .effect(Effect::External);
    m.function(SET_POSITION, |eng: &Engine, (x, y): (i64, i64)| {
        let corner = (i32::try_from(x), i32::try_from(y));
        let (Ok(x), Ok(y)) = corner else {
            bail!("a desktop position is within 32 bits, got {x}, {y}");
        };
        changed(eng, |config| config.position = Some((x, y)));
        Ok(())
    })
    .effect(Effect::External);
    m.function(SET_MONITOR, |eng: &Engine, index: i64| {
        let count = eng.resource::<Monitors>().borrow().list.len();
        let index = usize::try_from(index)
            .ok()
            .filter(|at| *at < count)
            .ok_or_else(|| anyhow!("there is no monitor {index}: `monitors()` lists {count}"))?;
        changed(eng, |config| config.monitor = Some(index));
        Ok(())
    })
    .effect(Effect::External);
    m.function(MONITORS, |eng: &Engine, ()| {
        Ok(eng.resource::<Monitors>().borrow().table())
    })
    .effect(Effect::Reads);
    m.function(MONITOR, |eng: &Engine, ()| {
        let current = eng.resource::<Monitors>().borrow().current;
        Ok(current.map_or(Value::Nil, |at| {
            Value::Int(i64::try_from(at).unwrap_or(i64::MAX))
        }))
    })
    .effect(Effect::Reads);
}

/// The window's size, position and monitor as a script asked, then the
/// monitors read again where they may have changed.
#[cfg(feature = "window")]
pub(crate) fn apply(eng: &Engine, config: &mut WindowConfig, window: &kiss3d::window::Window) {
    let moved = config.size.is_some() || config.position.is_some() || config.monitor.is_some();
    if let Some((width, height)) = config.size.take() {
        window.set_inner_size(width, height);
    }
    if let Some((x, y)) = config.position.take() {
        window.set_outer_position(x, y);
    }
    if let Some(index) = config.monitor.take() {
        window.move_to_monitor(index);
    }
    let Some(monitors) = eng.try_resource::<Monitors>() else {
        return;
    };
    let mut monitors = monitors.borrow_mut();
    if !(moved || monitors.stale) {
        return;
    }
    monitors.stale = false;
    monitors.list = window
        .monitors()
        .into_iter()
        .map(|m| MonitorInfo {
            name: m.name.unwrap_or_default(),
            position: m.position,
            size: m.size,
            scale: m.scale_factor,
        })
        .collect();
    monitors.current = window.current_monitor();
}
