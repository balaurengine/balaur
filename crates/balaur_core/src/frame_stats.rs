//! What the frames since the last read cost, counted by the engine so a script
//! reads it once a stretch rather than every frame: `engine::frame_stats`.
//!
//! A frame's cost is the loop's own work for it, start to finish: under a
//! window the tick, the scene mirrored, the UI pass and the render call, the
//! wait for a free swapchain image included; with no window, the tick. The
//! loop that draws files it ([`note`]); a run that draws nothing files each
//! tick as it publishes. An observer like the rest of `timings`: nothing here
//! reaches the simulation, and nothing records it.
//!
//! Once a script has read a stretch, each frame's parts are summed into the
//! next one too (`add_parts`): the stages, the spans by name, the fixed
//! steps and the process's CPU, so what a frame is made of is read with the
//! stretch and no script builds [`crate::timings::table`] every frame.

#![allow(
    clippy::disallowed_methods,
    reason = "an observer, never a simulation input"
)]

use std::time::Duration;

use balaur_script::Value;
use smol_str::SmolStr;

use crate::engine::Engine;
use crate::time::Instant;
use crate::timings::STAGE_NAMES;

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
const CPU: &str = "cpu";
const FIXED_STEPS: &str = "fixed_steps";
const STAGES: &str = "stages";
const SPANS: &str = "spans";
const ASKED: &str = "asked";

/// A count as a script reads it.
fn count(n: u64) -> Value {
    Value::Int(i64::try_from(n).unwrap_or(i64::MAX))
}

/// What a frame, or the frames of a stretch, were made of, each summed.
#[derive(Default)]
pub(crate) struct Parts {
    cpu: Duration,
    fixed_steps: u64,
    /// In [`STAGE_NAMES`] order.
    stages: [Duration; 8],
    /// By name, in the order each first finished: a span repeats when a
    /// system ran more than once, and a reader wants "physics cost 4 ms",
    /// not four rows of one.
    spans: Vec<(SmolStr, Duration)>,
}

impl Parts {
    /// Add a frame's parts.
    pub(crate) fn add(
        &mut self,
        stages: [Duration; 8],
        fixed_steps: u32,
        cpu: Duration,
        spans: &[(SmolStr, Duration)],
    ) {
        self.cpu += cpu;
        self.fixed_steps += u64::from(fixed_steps);
        for (sum, stage) in self.stages.iter_mut().zip(stages) {
            *sum += stage;
        }
        for (name, elapsed) in spans {
            match self.spans.iter_mut().find(|(n, _)| n == name) {
                Some(slot) => slot.1 += *elapsed,
                // copy: an inline string, once a name.
                None => self.spans.push((name.clone(), *elapsed)),
            }
        }
    }

    /// `cpu`, `fixed_steps`, `stages` and `spans`, in seconds, as a script
    /// reads them of one frame (`engine::timings`) and of a stretch
    /// (`engine::frame_stats`).
    pub(crate) fn table(&self) -> [(String, Value); 4] {
        let seconds = |d: Duration| Value::Num(d.as_secs_f64());
        let stages = STAGE_NAMES.iter().zip(self.stages);
        let spans = self.spans.iter().map(|(name, d)| {
            Value::Map(vec![
                (
                    crate::vocabulary::words::scene_toml::NAME.to_string(),
                    Value::text(name.as_str()),
                ),
                (SECONDS.to_string(), seconds(*d)),
            ])
        });
        [
            (CPU.to_string(), seconds(self.cpu)),
            (FIXED_STEPS.to_string(), count(self.fixed_steps)),
            (
                STAGES.to_string(),
                Value::Map(
                    stages
                        .map(|(name, d)| ((*name).to_string(), seconds(d)))
                        .collect(),
                ),
            ),
            (SPANS.to_string(), Value::List(spans.collect())),
        ]
    }
}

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
    /// The stretch's parts, summed from the first read on: a run no script
    /// reads sums none.
    parts: Option<Parts>,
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
        let parts = self.parts.take().unwrap_or_default();
        let mut read = vec![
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
        ];
        read.extend(parts.table());
        let running = self
            .last_end
            .is_some_and(|last| now.saturating_duration_since(last) <= PERIOD_GAP);
        *self = Self {
            periods: u64::from(running),
            last_end: self.last_end,
            since: Some(now),
            last: self.last,
            parts: Some(Parts::default()),
            ..Self::default()
        };
        Value::Map(read)
    }
}

/// File a frame that just ended and cost `cost`.
pub fn note(eng: &Engine, cost: Duration) {
    if let Some(stats) = eng.try_resource::<FrameStats>() {
        stats.borrow_mut().file(cost, Instant::now());
    }
}

/// Add a frame's parts to the stretch a script will read: nothing before the
/// first read. Called as a frame publishes.
pub(crate) fn add_parts(
    eng: &Engine,
    stages: [Duration; 8],
    fixed_steps: u32,
    cpu: Duration,
    spans: &[(SmolStr, Duration)],
) {
    let Some(stats) = eng.try_resource::<FrameStats>() else {
        return;
    };
    if let Some(parts) = &mut stats.borrow_mut().parts {
        parts.add(stages, fixed_steps, cpu, spans);
    }
}

/// The whole cost of the last frame filed, zero before the first.
#[must_use]
pub fn last(eng: &Engine) -> Duration {
    eng.try_resource::<FrameStats>()
        .map_or(Duration::ZERO, |stats| stats.borrow().last)
}

/// `engine::frame_stats`: the frames since the last read, then a fresh count,
/// with the frames each reason asked for ([`crate::rest::ask`]).
pub fn take(eng: &Engine) -> Value {
    let Some(stats) = eng.try_resource::<FrameStats>() else {
        return Value::Nil;
    };
    let mut read = stats.borrow_mut().take(Instant::now());
    let asked = crate::rest::take_asked(eng)
        .into_iter()
        .map(|(name, frames)| {
            Value::Map(vec![
                (
                    crate::vocabulary::words::scene_toml::NAME.to_string(),
                    Value::text(name),
                ),
                (FRAMES.to_string(), count(frames)),
            ])
        });
    if let Value::Map(fields) = &mut read {
        fields.push((ASKED.to_string(), Value::List(asked.collect())));
    }
    read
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
    fn a_stretch_sums_its_frames_parts_once_one_has_been_read() {
        let eng = Engine::default();
        eng.insert_resource(FrameStats::default());
        let spans = [
            (SmolStr::new("ui"), ms(2)),
            (SmolStr::new("render cpu"), ms(5)),
            (SmolStr::new("ui"), ms(1)),
        ];
        let mut stages = [Duration::ZERO; 8];
        stages[2] = ms(4);
        // Nothing has asked yet: a run no script reads sums nothing.
        add_parts(&eng, stages, 3, ms(9), &spans);
        let first = take(&eng);
        assert_eq!(field(&first, SPANS), Value::List(vec![]));
        assert_eq!(field(&first, FIXED_STEPS), Value::Int(0));
        for _ in 0..2 {
            add_parts(&eng, stages, 3, ms(9), &spans);
        }
        let read = take(&eng);
        assert_eq!(field(&read, FIXED_STEPS), Value::Int(6));
        assert_eq!(field(&read, CPU), Value::Num(0.018));
        assert_eq!(
            field(&field(&read, STAGES), STAGE_NAMES[2]),
            Value::Num(0.008)
        );
        let span = |name: &str, seconds: f64| {
            Value::Map(vec![
                ("name".to_string(), Value::text(name)),
                (SECONDS.to_string(), Value::Num(seconds)),
            ])
        };
        assert_eq!(
            field(&read, SPANS),
            Value::List(vec![span("ui", 0.006), span("render cpu", 0.01)])
        );
        assert_eq!(field(&take(&eng), SPANS), Value::List(vec![]));
    }

    #[test]
    fn a_stretch_says_what_asked_for_its_frames_and_starts_the_count_over() {
        let eng = Engine::default();
        eng.insert_resource(FrameStats::default());
        eng.insert_resource(crate::rest::RestState::default());
        crate::rest::ask(&eng, crate::rest::INPUT);
        crate::rest::ask(&eng, crate::rest::TASK);
        crate::rest::ask(&eng, crate::rest::INPUT);
        let asked = |name: &str, frames: i64| {
            Value::Map(vec![
                ("name".to_string(), Value::text(name)),
                (FRAMES.to_string(), Value::Int(frames)),
            ])
        };
        assert_eq!(
            field(&take(&eng), ASKED),
            Value::List(vec![asked("input", 2), asked("task", 1)])
        );
        assert_eq!(field(&take(&eng), ASKED), Value::List(vec![]));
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
