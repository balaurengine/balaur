//! How long a live frame says it took: `[time] frame_time` and
//! `[time] interpolation`.
//!
//! A display shows a frame for whole refreshes, but the loop can only time
//! when it started one, and that wanders by however long the frame before
//! waited. Fed as measured, a frame lands just short of a fixed step and runs
//! none, and the next runs two. So by default a frame is worth the refreshes
//! it was on screen for.
//!
//! Settled before the tick, which records the time it was given: a replay on
//! another display takes the same steps.

use std::rc::Rc;

use crate::engine::Engine;
use crate::vocabulary::words::{frame_times, interpolations};

/// `[time] frame_time`: what a live frame is worth.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FrameTime {
    /// The whole refreshes it was shown for.
    #[default]
    Refresh,
    /// What the clock measured.
    Measured,
    /// One fixed step, however long it took.
    Fixed,
}

/// `[time] interpolation`: whether a frame draws between two fixed steps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Interpolate {
    /// Only where the display runs at another rate than the tick.
    #[default]
    Auto,
    Always,
    Never,
}

/// `[time]`'s two answers about frames, worked out once per settings change.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FramePacing {
    pub frame_time: FrameTime,
    pub interpolate: Interpolate,
}

impl FramePacing {
    pub(crate) fn of(eng: &Engine) -> Rc<Self> {
        crate::settings::kept(eng, |eng| {
            let word = |path| {
                let value = crate::settings::get(eng, path);
                value.and_then(|value| value.as_str().map(str::to_owned))
            };
            Self {
                frame_time: match word("time/frame_time").as_deref() {
                    Some(frame_times::MEASURED) => FrameTime::Measured,
                    Some(frame_times::FIXED) => FrameTime::Fixed,
                    _ => FrameTime::Refresh,
                },
                interpolate: match word("time/interpolation").as_deref() {
                    Some(interpolations::ALWAYS) => Interpolate::Always,
                    Some(interpolations::NEVER) => Interpolate::Never,
                    _ => Interpolate::Auto,
                },
            }
        })
    }
}

/// How far the display and the tick may be apart and still count as one rate.
/// A 59.94 Hz panel under a 60 Hz tick slips one step in seventeen seconds,
/// which is not worth a tick of latency on every frame.
const SAME_RATE_HZ: f32 = 1.0;

/// Whether the display refreshes once a fixed step.
pub(crate) fn display_runs_at_the_tick(eng: &Engine) -> bool {
    #[allow(clippy::cast_precision_loss, reason = "a rate bounded at 1..=480")]
    let tick = crate::app::tick_hz() as f32;
    (crate::facts::device(eng).refresh_rate - tick).abs() < SAME_RATE_HZ
}

/// How much of a refresh frames may miss by on average and still be on the
/// display's beat. Jitter averages out to nothing; a 45 fps cap on a 60 Hz
/// display, or no vsync, does not.
const OFF_BEAT: f32 = 0.05;

/// How many frames that average remembers, about.
const REMEMBERED: f32 = 16.0;

/// Rounds measured frame times to the display's refreshes. What a frame was
/// rounded by is carried, and paid back once it is half a refresh, so the game
/// keeps to the wall clock.
#[derive(Default)]
pub(crate) struct Cadence {
    carried: f32,
    /// What frames miss a whole refresh by on average, in refreshes.
    drift: f32,
}

impl Cadence {
    /// What the frame measured at `measured` seconds is worth to the game.
    pub(crate) fn worth(&mut self, eng: &Engine, measured: f32) -> f32 {
        match FramePacing::of(eng).frame_time {
            FrameTime::Measured => measured,
            FrameTime::Fixed => crate::fixed_dt(),
            FrameTime::Refresh => {
                // Exactly a step where the rates are one: a panel's 59.94
                // would leave a sliver that adds up to a frame with no step.
                let refresh = if display_runs_at_the_tick(eng) {
                    crate::fixed_dt()
                } else {
                    1.0 / crate::facts::device(eng).refresh_rate.max(1.0)
                };
                self.rounded(measured, refresh)
            }
        }
    }

    fn rounded(&mut self, measured: f32, refresh: f32) -> f32 {
        let whole = (measured / refresh).round() * refresh;
        let off = measured - whole;
        self.drift += (off / refresh - self.drift) / REMEMBERED;
        if whole <= 0.0 {
            return measured;
        }
        if self.drift.abs() > OFF_BEAT {
            return measured + std::mem::take(&mut self.carried);
        }
        self.carried += off;
        if self.carried.abs() < refresh / 2.0 {
            return whole;
        }
        whole + std::mem::take(&mut self.carried)
    }
}
