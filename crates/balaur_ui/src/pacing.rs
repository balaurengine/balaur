//! When the UI pass runs.
//!
//! Every frame by default: a HUD reads live state each pass. Lazily, a pass runs
//! only when something asks for one: input, a widget node written or hidden,
//! `ui.request_repaint`, an asset reload, another locale or screen, or an egui
//! animation, and the frames between re-present the last pass's shapes: an
//! untouched UI draws nothing. `[ui] lazy` asks for that in a game, whose world
//! moves every frame under a HUD that does not. `[window] low_processor` asks for
//! it and stops the frames too, as the editor does: on the web its shell is most
//! of the frame, and nothing in it moves while nobody touches it; a log line owes
//! a pass there, for its console. A focused field's caret blinks for [`BLINK_FOR`] after the last input
//! and then holds still: egui owes a pass for every blink, for as long as the
//! field keeps focus.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use balaur_core::Engine;
use balaur_core::time::Instant;
use balaur_script::{Effect, Module, Value};

use crate::UiState;
use crate::vocabulary::words;

const REQUEST_REPAINT: &str = "request_repaint";

/// Why the UI asked for a frame, as `balaur_core::rest::ask` counts them: a
/// script's `request_repaint`, fonts or a theme still settling, a widget
/// written, and a repaint egui or a script scheduled coming due.
const ASKED_REQUEST: &str = "ui request";
const ASKED_THEME: &str = "ui theme";
const ASKED_WRITTEN: &str = "ui written";
const ASKED_REPAINT: &str = "ui repaint";

/// Seconds a caret blinks after the last input before it holds still, as
/// GTK's `gtk-cursor-blink-timeout` does. Every blink is a pass, so a lazy UI
/// left with a field focused would otherwise draw two a second for good.
const BLINK_FOR: f64 = 10.0;

/// What a pass is filed under in the profiler, and what the passes after it
/// in the same frame are: egui reruns the whole closure when a pass only
/// learned a size, so the shell is built twice and the rows say so.
const PASS: &str = "ui";
const RERUN: &str = "ui rerun";

/// Whether the next frame runs the UI pass.
#[derive(Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent switches, each with its own writer: the loop, a script, egui's hook"
)]
pub struct Pacing {
    lazy: bool,
    /// Whether a log line owes a pass: under `[window] low_processor`, whose
    /// UI may show the log. A game's does not, and a game may log every frame.
    shows_log: bool,
    /// Set by the windowed loop. Offscreen runs stay per frame, so a capture
    /// never shows a stale shell.
    honoured: bool,
    requested: bool,
    /// A request's claim on the next frame: `requested` is spent by this
    /// frame's pass, and a sleeping loop has to see the ask after it.
    owed: bool,
    /// Passes this frame, counted by [`note_pass`] and zeroed by
    /// [`wants_pass`], which the loop calls once a frame.
    passes: u32,
    logs_seen: u64,
    assets_seen: u64,
    shown_seen: u64,
    /// What else the last pass was laid out by; `None` before the first.
    laid_by: Option<LaidBy>,
    /// When passes are owed: egui's delayed requests, which it reports from
    /// any thread, and a script's `request_repaint({ after })`. Every one is
    /// kept, so one asked for as another comes due is not lost behind it.
    due: Arc<Mutex<BTreeSet<Instant>>>,
    /// Whether egui reports its requests into `due` yet.
    heard: bool,
    /// The egui time of the pass that answered the last input; `None` while
    /// that pass has yet to run, which blinks.
    input_at: Option<f64>,
}

/// What a pass lays out by that no widget is written for.
#[derive(PartialEq)]
struct LaidBy {
    order: u64,
    locale: String,
    device: balaur_core::facts::DeviceFacts,
}

impl LaidBy {
    fn now(eng: &Engine) -> Self {
        let mut device = balaur_core::facts::device(eng);
        // Measured, so it wavers from frame to frame, and lays nothing out.
        device.refresh_rate = 0.0;
        Self {
            order: balaur_core::scene::order_revision(),
            locale: balaur_core::strings::locale(eng),
            device,
        }
    }
}

/// What a low-processor loop does before its next frame.
#[derive(Debug, PartialEq, Eq)]
pub enum NextFrame {
    /// Something is owed a frame now.
    Now,
    /// Nothing is; sleep until input, a wake, or this long if it says.
    Sleep(Option<Duration>),
}

/// Owe a pass at `at`.
fn owe(due: &Mutex<BTreeSet<Instant>>, at: Instant) {
    due.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(at);
}

/// Have egui report every repaint it asks for, with its delay, into `due`.
#[allow(
    clippy::disallowed_methods,
    reason = "egui's delays are wall-clock time; nothing simulated reads them"
)]
fn hear_egui(pacing: &mut Pacing, ctx: &egui::Context) {
    if pacing.heard {
        return;
    }
    pacing.heard = true;
    let due = Arc::clone(&pacing.due);
    ctx.set_request_repaint_callback(move |info| {
        owe(&due, Instant::now() + info.delay);
        if info.delay.is_zero() {
            balaur_core::wake::wake();
        }
    });
}

/// Whether a low-processor loop owes a frame now, and otherwise how long it
/// may sleep before one is due. Input and `balaur_core::wake`, which a log
/// line calls, are the loop's own to check; this answers for the UI: a widget
/// written, a request, a theme still settling, and every repaint egui or a
/// script scheduled.
#[allow(
    clippy::disallowed_methods,
    reason = "a sleeping loop is paced against the wall clock; nothing simulated reads it"
)]
pub fn next_frame(eng: &Engine, ctx: &egui::Context) -> NextFrame {
    let Some(pacing) = eng.try_resource::<Pacing>() else {
        return NextFrame::Now;
    };
    let mut pacing = pacing.borrow_mut();
    hear_egui(&mut pacing, ctx);
    let why = if std::mem::take(&mut pacing.owed) || pacing.requested || crate::fed::waiting(eng) {
        Some(ASKED_REQUEST)
    } else if settling(eng) {
        Some(ASKED_THEME)
    } else if crate::widget::arena::has_dirty() {
        Some(ASKED_WRITTEN)
    } else {
        None
    };
    if let Some(why) = why {
        balaur_core::rest::ask(eng, why);
        return NextFrame::Now;
    }
    let due = pacing
        .due
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .first()
        .copied();
    match due {
        None => NextFrame::Sleep(None),
        Some(at) => match at.checked_duration_since(Instant::now()) {
            Some(left) if !left.is_zero() => NextFrame::Sleep(Some(left)),
            _ => {
                balaur_core::rest::ask(eng, ASKED_REPAINT);
                NextFrame::Now
            }
        },
    }
}

/// Fonts, a theme swap and a forgotten scene each take a pass to settle.
fn settling(eng: &Engine) -> bool {
    eng.try_resource::<UiState>()
        .is_some_and(|state| !state.borrow().fonts_installed)
        || crate::theme::out_of_date(eng)
}

/// Whether a repaint egui or a script scheduled has come due, clearing what has.
#[allow(
    clippy::disallowed_methods,
    reason = "a scheduled repaint is paced against the wall clock; nothing simulated reads it"
)]
fn take_due(pacing: &Pacing) -> bool {
    let now = Instant::now();
    let mut due = pacing.due.lock().unwrap_or_else(PoisonError::into_inner);
    let before = due.len();
    due.retain(|at| *at > now);
    due.len() < before
}

/// Let `[ui] lazy` and `[window] low_processor` take effect: the loop calling
/// this re-presents the last pass's shapes on a frame that skips one.
pub fn honour_lazy(eng: &Engine) {
    if let Some(pacing) = eng.try_resource::<Pacing>() {
        let mut pacing = pacing.borrow_mut();
        pacing.honoured = true;
        pacing.shows_log = balaur_core::project::WindowSettings::of(eng).low_processor;
        pacing.lazy = pacing.shows_log
            || balaur_core::settings::get(eng, "ui/lazy") == Some(toml::Value::Boolean(true));
    }
}

/// Whether this frame runs the UI pass; `input_seen` is whether the window
/// delivered an event the UI could act on since the last one.
pub fn wants_pass(eng: &Engine, ctx: &egui::Context, input_seen: bool) -> bool {
    let Some(pacing) = eng.try_resource::<Pacing>() else {
        return true;
    };
    let mut pacing = pacing.borrow_mut();
    pacing.passes = 0;
    let requested = std::mem::take(&mut pacing.requested);
    let due = take_due(&pacing);
    if !(pacing.lazy && pacing.honoured) {
        return true;
    }
    let input_seen = input_seen || crate::fed::waiting(eng);
    hear_egui(&mut pacing, ctx);
    hold_caret(&mut pacing, ctx, input_seen);
    let logs = if pacing.shows_log {
        balaur_core::logbuf::total()
    } else {
        0
    };
    let assets = balaur_core::assets::generation(eng);
    let shown = balaur_core::scene::appearance_revision();
    let laid_by = Some(LaidBy::now(eng));
    let changed = logs != pacing.logs_seen
        || assets != pacing.assets_seen
        || shown != pacing.shown_seen
        || laid_by != pacing.laid_by;
    pacing.logs_seen = logs;
    pacing.assets_seen = assets;
    pacing.shown_seen = shown;
    pacing.laid_by = laid_by;
    let written = crate::widget::arena::has_dirty() || crate::touch::any_control(eng);
    input_seen || written || requested || changed || settling(eng) || due
}

/// Blink a focused field's caret until [`BLINK_FOR`] after the last input,
/// then hold it on. Timed by egui's clock rather than the wall's, so a test
/// can step it.
fn hold_caret(pacing: &mut Pacing, ctx: &egui::Context, input_seen: bool) {
    // The last pass's clock: this frame's input has not reached egui yet.
    let time = ctx.input(|i| i.time);
    let blink = if input_seen {
        pacing.input_at = None;
        true
    } else {
        time - *pacing.input_at.get_or_insert(time) < BLINK_FOR
    };
    // Only on a change: a style write is a clone of both themes.
    if ctx.global_style().visuals.text_cursor.blink != blink {
        ctx.all_styles_mut(|style| style.visuals.text_cursor.blink = blink);
    }
}

/// File what a pass cost, under a name that says whether egui had already
/// built the same shell this frame.
pub(crate) fn note_pass(eng: &Engine, elapsed: std::time::Duration) {
    let first = match eng.try_resource::<Pacing>() {
        Some(pacing) => {
            let mut pacing = pacing.borrow_mut();
            pacing.passes += 1;
            pacing.passes <= 1
        }
        None => true,
    };
    balaur_core::timings::record(eng, if first { PASS } else { RERUN }, elapsed);
}

/// The instant `seconds` from now; a negative or absurd count is now.
#[allow(
    clippy::disallowed_methods,
    reason = "a scheduled repaint is paced against the wall clock; nothing simulated reads it"
)]
fn later(seconds: f64) -> Instant {
    Instant::now() + Duration::try_from_secs_f64(seconds).unwrap_or_default()
}

/// `ui.*` bindings: pacing.
pub(crate) fn install(m: &mut Module<Engine>) {
    m.describe(&[
        (REQUEST_REPAINT, &[], "(opts: RepaintOptions?)", "Run the frame and its UI pass under `[window] low_processor`, and the pass under `[ui] lazy`; call it every frame something on screen moves without input, such as while the scene plays. `after` seconds asks for one that far ahead instead."),
    ]);
    m.records(&[(
        "RepaintOptions",
        "{ after: float? }",
        "When `request_repaint` asks: `after` seconds ahead, else this frame.",
    )]);
    m.function(REQUEST_REPAINT, |eng: &Engine, opts: Option<Value>| {
        let after = match &opts {
            Some(Value::Map(entries)) => entries
                .iter()
                .find(|(key, _)| key == words::AFTER)
                .map(|(_, v)| v),
            _ => None,
        };
        let due = || eng.resource::<Pacing>().borrow().due.clone();
        match after {
            None | Some(Value::Nil) => ask(eng),
            Some(Value::Num(seconds)) => owe(&due(), later(*seconds)),
            #[allow(clippy::cast_precision_loss, reason = "a count of seconds")]
            Some(Value::Int(seconds)) => owe(&due(), later(*seconds as f64)),
            Some(other) => anyhow::bail!("`after` is seconds, not {}", other.type_name()),
        }
        Ok(())
    })
    .effect(Effect::Draws);
}

/// Owe the loop a pass this frame, lazy or not: what `request_repaint` asks
/// with no delay, and what a script's write the pass carries out asks too.
pub(crate) fn ask(eng: &Engine) {
    if let Some(pacing) = eng.try_resource::<Pacing>() {
        let mut pacing = pacing.borrow_mut();
        pacing.requested = true;
        pacing.owed = true;
    }
}
