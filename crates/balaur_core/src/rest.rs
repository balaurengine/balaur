//! Whether the simulation still needs frames, for a loop that sleeps.
//!
//! Under `[window] low_processor` the loop draws no frame while nothing asks
//! for one, and simulated time moves only on frames: asleep, a falling body
//! hangs in the air. So the loop asks [`owed`] before it sleeps. Each
//! subsystem with a clock registers one [`Probe`], which reads a count or a
//! flag its own step keeps, and [`pending`] is their OR.
//!
//! A step's flag cannot see what was started after the step ran: a handler
//! that plays a clip, a script that starts a timer. So [`owed`] also holds
//! the loop awake until one fixed step has run with nothing pending on
//! either side of it, which is the step that counts what the frame before
//! started. A frame owed for any other reason starts that over
//! ([`disturb`]).
//!
//! A `task` wait is the one thing pending that needs no frame until it runs
//! out: with waits alone left, the loop sleeps until the soonest is a step
//! away and [`slept`] counts the sleep off every one, as the fixed steps it
//! spanned would have. Not where steps are kept or shared, a recording, a
//! replay and a rollback session: there a wait counts the steps that ran.
//!
//! Why each frame ran is counted ([`ask`]) and read with the stretch's
//! frames, `engine::frame_stats`: a screen that draws while nothing moves
//! says what asked.
//!
//! Nothing here reaches the simulation's order: a probe only reads, a wait
//! slept through wakes on a step as any other does, and when a frame runs is
//! a wall-clock matter a replay already ignores.

use std::time::Duration;

use crate::engine::Engine;
use crate::hecs::{Entity, World};

/// What the kernel's probes answer to: `task::seconds`, `task::frames` and
/// parked jobs; a replay being fed; scenes a pack still has to warm.
pub const TASK: &str = "task";
pub const REPLAY: &str = "replay";
pub const PRELOAD: &str = "preload";

/// Why a frame ran that no probe asked for, as [`ask`] counts them: the
/// window handed input over, work on another thread finished or a line was
/// logged, the step after the last thing pending, and a loop that never
/// sleeps.
pub const INPUT: &str = "input";
pub const WAKE: &str = "wake";
pub const SETTLE: &str = "settle";
pub const ALWAYS: &str = "always";

/// What a loop that sleeps owes the simulation before it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owed {
    /// A frame now.
    Frame,
    /// Nothing for this long: waits are all that is pending, and the soonest
    /// is a step past it. [`slept`] counts the sleep off them.
    Wait(Duration),
    /// Nothing: the loop sleeps until something asks for a frame.
    Nothing,
}

/// Whether a subsystem has work only more frames will finish. Asked before
/// every sleep, so it reads what the subsystem's step already counted.
pub type Probe = fn(&Engine) -> bool;

/// Every subsystem's probe, under the name it answers to.
#[derive(Default)]
pub struct ProbeRegistry(Vec<(&'static str, Probe)>);

/// What the sleeping loop has seen since something last asked for a frame.
#[derive(Default)]
pub struct RestState {
    /// Fixed steps run so far.
    steps: u64,
    /// The step count when the loop first found nothing pending; `None` while
    /// something is, and after a frame owed for another reason.
    quiet_at: Option<u64>,
    /// The frames each reason asked for since they were last read.
    asked: Vec<(&'static str, u64)>,
}

impl RestState {
    fn ask(&mut self, why: &'static str) {
        match self.asked.iter_mut().find(|(name, _)| *name == why) {
            Some(slot) => slot.1 += 1,
            None => self.asked.push((why, 1)),
        }
    }
}

/// Have `probe` asked before the loop sleeps, under `name`.
pub fn add_probe(eng: &Engine, name: &'static str, probe: Probe) {
    if let Some(probes) = eng.try_resource::<ProbeRegistry>() {
        probes.borrow_mut().0.push((name, probe));
    }
}

/// The subsystems with work pending, by the names they were added under.
#[must_use]
pub fn pending_names(eng: &Engine) -> Vec<&'static str> {
    eng.try_resource::<ProbeRegistry>()
        .map_or_else(Vec::new, |probes| {
            let probes = probes.borrow();
            let asked = probes.0.iter().filter(|(_, probe)| probe(eng));
            asked.map(|(name, _)| *name).collect()
        })
}

/// Whether any subsystem has work only more frames will finish.
#[must_use]
pub fn pending(eng: &Engine) -> bool {
    eng.try_resource::<ProbeRegistry>()
        .is_some_and(|probes| probes.borrow().0.iter().any(|(_, probe)| probe(eng)))
}

/// Whether work on `entity` keeps the loop awake. A game a tool hosts under
/// `hosted`, [`Engine::debug_scope`], never does: the tool decides when it
/// runs, and asks for the frames it runs on.
#[must_use]
pub fn counts(world: &World, entity: Entity, hosted: Option<Entity>) -> bool {
    hosted.is_none_or(|root| !crate::scene::is_within(world, entity, root))
}

/// A fixed step ran: every subsystem's count is as fresh as that.
pub(crate) fn note_step(eng: &Engine) {
    if let Some(state) = eng.try_resource::<RestState>() {
        state.borrow_mut().steps += 1;
    }
}

/// A frame is about to run for a reason of its own, input or a wake or a
/// repaint: what it starts is counted by the step after it, so the loop
/// stays up for that one.
pub fn disturb(eng: &Engine) {
    if let Some(state) = eng.try_resource::<RestState>() {
        state.borrow_mut().quiet_at = None;
    }
}

/// A frame is about to run because of `why`: a probe's name, or one of the
/// loop's own ([`INPUT`], [`WAKE`], [`ALWAYS`]) and the UI's.
pub fn ask(eng: &Engine, why: &'static str) {
    if let Some(state) = eng.try_resource::<RestState>() {
        state.borrow_mut().ask(why);
    }
}

/// The frames each reason asked for since the last read, then a fresh count.
/// A frame several asked for counts under each.
pub(crate) fn take_asked(eng: &Engine) -> Vec<(&'static str, u64)> {
    eng.try_resource::<RestState>()
        .map_or_else(Vec::new, |state| {
            std::mem::take(&mut state.borrow_mut().asked)
        })
}

/// The fixed steps before the soonest `task` wait wakes, when waits are all
/// the kernel has pending and a sleep may be counted off them.
fn waits(eng: &Engine) -> Option<u32> {
    let kept = crate::replay::is_recording(eng)
        || crate::replay::is_playing(eng)
        || crate::rollback::clock(eng).settled != u64::MAX;
    if kept || crate::task::parked() || crate::scene_async::pending(eng) {
        return None;
    }
    crate::timers::soonest(eng)
}

/// What a sleeping loop owes the simulation: a frame while a subsystem has
/// work only frames finish, or no fixed step has run since the loop first
/// found none had; a wait while `task` waits are all that is left.
#[must_use]
pub fn owed(eng: &Engine) -> Owed {
    let Some(state) = eng.try_resource::<RestState>() else {
        return Owed::Nothing;
    };
    // No step runs under a debugger stop, a held replay, a zero time scale
    // or an app out of sight, so nothing pending would finish however many
    // frames were drawn.
    let scale = eng.time_scale();
    if eng.frozen_root().is_some() || scale <= 0.0 || crate::facts::device(eng).suspended {
        return Owed::Nothing;
    }
    let names = pending_names(eng);
    let left = match names.as_slice() {
        [TASK] => waits(eng),
        _ => None,
    };
    let mut state = state.borrow_mut();
    if !names.is_empty() && left.is_none_or(|left| left <= 1) {
        state.quiet_at = None;
        for name in names {
            state.ask(name);
        }
        return Owed::Frame;
    }
    match state.quiet_at {
        Some(at) if state.steps != at => {}
        Some(_) => {
            state.ask(SETTLE);
            return Owed::Frame;
        }
        None => {
            state.quiet_at = Some(state.steps);
            state.ask(SETTLE);
            return Owed::Frame;
        }
    }
    left.map_or(Owed::Nothing, |left| {
        let seconds = f64::from(left - 1) * f64::from(crate::fixed_dt()) / f64::from(scale);
        Owed::Wait(Duration::try_from_secs_f64(seconds).unwrap_or_default())
    })
}

/// Whether a sleeping loop owes the simulation a frame, now or once a wait
/// runs out.
#[must_use]
pub fn busy(eng: &Engine) -> bool {
    owed(eng) != Owed::Nothing
}

/// The loop slept `elapsed` on an [`Owed::Wait`]: the fixed steps that spans
/// are counted off every wait, short of the one that wakes the soonest,
/// which a frame runs.
pub fn slept(eng: &Engine, elapsed: Duration) {
    let Some(left) = waits(eng) else {
        return;
    };
    let steps = elapsed.as_secs_f64() * f64::from(crate::tick_hz()) * f64::from(eng.time_scale());
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to what the soonest wait has left first"
    )]
    let steps = steps.clamp(0.0, f64::from(left.saturating_sub(1))) as u32;
    crate::timers::skip(eng, steps);
}

/// The kernel's own probes: waits and stepped jobs, a replay being fed, and
/// scenes still to warm.
pub(crate) fn add_core_probes(eng: &Engine) {
    add_probe(eng, TASK, |eng| {
        crate::timers::pending(eng) || crate::task::parked() || crate::scene_async::pending(eng)
    });
    add_probe(eng, REPLAY, crate::replay::is_advancing);
    add_probe(eng, PRELOAD, crate::preload::warming);
}
