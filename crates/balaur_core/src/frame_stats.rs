//! What the frames since the last read cost, counted by the engine so a script
//! reads it once a stretch rather than every frame: `engine::frame_stats`.
//!
//! A frame's cost is the loop's own work for it, start to finish: under a
//! window the tick, the scene mirrored, the UI pass and the render call, the
//! wait for a free swapchain image included; with no window, the tick. The
//! loop that draws files it ([`note`]); a run that draws nothing files each
//! tick as it publishes. An observer like the rest of `timings`: nothing here
//! reaches the simulation, and nothing records it.

#![allow(
    clippy::disallowed_methods,
    reason = "an observer, never a simulation input"
)]

use std::time::Duration;

use balaur_script::Value;

use crate::engine::Engine;
use crate::time::Instant;

/// The upper edge of every bucket but the last, in seconds: 120, 60 and 30 Hz
/// frames, then the lengths a player feels as a hitch, a stall and a freeze.
pub const BOUNDS: [f64; 7] = [1.0 / 120.0, 1.0 / 60.0, 1.0 / 30.0, 0.05, 0.1, 0.25, 0.5];

/// An idle wait this long between one frame's end and the next one's start
/// ends a period of frames drawn back to back. Past a 30 Hz cap's wait, short
/// of any sleep a loop with nothing to draw takes.
const PERIOD_GAP: Duration = Duration::from_millis(50);

const FRAMES: &str = "frames";
const PERIODS: &str = "periods";
const SECONDS: &str = "seconds";
const TOTAL: &str = "total";
const LONGEST: &str = "longest";
const BUCKETS: &str = "buckets";
const BOUNDS_KEY: &str = "bounds";

/// The frames since the last read.
#[derive(Default)]
pub struct FrameStats {
    frames: u64,
    periods: u64,
    total: Duration,
    longest: Duration,
    buckets: [u64; BOUNDS.len() + 1],
    /// When the last frame filed ended.
    last_end: Option<Instant>,
    /// When the stretch being counted began: the last read, or the first frame.
    since: Option<Instant>,
    /// The cost of the last frame filed, kept across reads.
    last: Duration,
}

impl FrameStats {
    fn file(&mut self, cost: Duration, end: Instant) {
        let start = end.checked_sub(cost).unwrap_or(end);
        let gap = self
            .last_end
            .map(|last| start.saturating_duration_since(last));
        if gap.is_none_or(|gap| gap > PERIOD_GAP) {
            self.periods += 1;
        }
        self.since.get_or_insert(start);
        self.last_end = Some(end);
        self.last = cost;
        self.frames += 1;
        self.total += cost;
        self.longest = self.longest.max(cost);
        let seconds = cost.as_secs_f64();
        let bucket = BOUNDS
            .iter()
            .position(|bound| seconds < *bound)
            .unwrap_or(BOUNDS.len());
        self.buckets[bucket] += 1;
    }

    /// The stretch as a script reads it, and a fresh one begun. A period still
    /// running when this is read counts again in the next stretch.
    fn take(&mut self, now: Instant) -> Value {
        let seconds = self
            .since
            .map_or(Duration::ZERO, |since| now.saturating_duration_since(since));
        let count = |n: u64| Value::Int(i64::try_from(n).unwrap_or(i64::MAX));
        let read = Value::Map(vec![
            (FRAMES.to_string(), count(self.frames)),
            (PERIODS.to_string(), count(self.periods)),
            (SECONDS.to_string(), Value::Num(seconds.as_secs_f64())),
            (TOTAL.to_string(), Value::Num(self.total.as_secs_f64())),
            (LONGEST.to_string(), Value::Num(self.longest.as_secs_f64())),
            (
                BUCKETS.to_string(),
                Value::List(self.buckets.iter().map(|n| count(*n)).collect()),
            ),
            (
                BOUNDS_KEY.to_string(),
                Value::List(BOUNDS.iter().map(|b| Value::Num(*b)).collect()),
            ),
        ]);
        let running = self
            .last_end
            .is_some_and(|last| now.saturating_duration_since(last) <= PERIOD_GAP);
        *self = Self {
            periods: u64::from(running),
            last_end: self.last_end,
            since: Some(now),
            last: self.last,
            ..Self::default()
        };
        read
    }
}

/// File a frame that just ended and cost `cost`.
pub fn note(eng: &Engine, cost: Duration) {
    if let Some(stats) = eng.try_resource::<FrameStats>() {
        stats.borrow_mut().file(cost, Instant::now());
    }
}

/// The whole cost of the last frame filed, zero before the first.
#[must_use]
pub fn last(eng: &Engine) -> Duration {
    eng.try_resource::<FrameStats>()
        .map_or(Duration::ZERO, |stats| stats.borrow().last)
}

/// `engine::frame_stats`: the frames since the last read, then a fresh count.
pub fn take(eng: &Engine) -> Value {
    eng.try_resource::<FrameStats>()
        .map_or(Value::Nil, |stats| stats.borrow_mut().take(Instant::now()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(read: &Value, key: &str) -> Value {
        let Value::Map(fields) = read else {
            panic!("a record, got {read:?}");
        };
        fields
            .iter()
            .find(|(k, _)| k == key)
            .map_or_else(|| panic!("no {key}"), |(_, v)| v.clone())
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn frames_fall_into_the_bucket_their_cost_reaches() {
        let mut stats = FrameStats::default();
        let mut at = Instant::now();
        for cost in [ms(5), ms(12), ms(12), ms(40), ms(700)] {
            at += cost;
            stats.file(cost, at);
        }
        let read = stats.take(at);
        assert_eq!(field(&read, FRAMES), Value::Int(5));
        assert_eq!(
            field(&read, BUCKETS),
            Value::List(
                [1, 2, 0, 1, 0, 0, 0, 1]
                    .into_iter()
                    .map(Value::Int)
                    .collect()
            )
        );
        assert_eq!(field(&read, LONGEST), Value::Num(0.7));
        let Value::Num(total) = field(&read, TOTAL) else {
            panic!("total is seconds");
        };
        assert!((total - 0.769).abs() < 1e-9, "{total}");
    }

    #[test]
    fn an_idle_wait_between_frames_starts_a_new_period() {
        let mut stats = FrameStats::default();
        let mut at = Instant::now();
        for _ in 0..3 {
            at += ms(16);
            stats.file(ms(16), at);
        }
        at += ms(500);
        for _ in 0..2 {
            at += ms(16);
            stats.file(ms(16), at);
        }
        assert_eq!(field(&stats.take(at), PERIODS), Value::Int(2));
    }

    #[test]
    fn reading_starts_the_count_over() {
        let mut stats = FrameStats::default();
        let mut at = Instant::now();
        at += ms(16);
        stats.file(ms(16), at);
        let first = stats.take(at);
        assert_eq!(field(&first, FRAMES), Value::Int(1));
        let again = stats.take(at + ms(1000));
        assert_eq!(field(&again, FRAMES), Value::Int(0));
        assert_eq!(field(&again, LONGEST), Value::Num(0.0));
        assert_eq!(field(&again, SECONDS), Value::Num(1.0));
    }

    #[test]
    fn a_period_running_through_a_read_counts_in_the_next_stretch_too() {
        let mut stats = FrameStats::default();
        let mut at = Instant::now();
        at += ms(16);
        stats.file(ms(16), at);
        stats.take(at);
        at += ms(16);
        stats.file(ms(16), at);
        assert_eq!(field(&stats.take(at), PERIODS), Value::Int(1));
    }
}
