//! In-engine log capture: a bounded ring buffer that records every `tracing`
//! event so tools (the editor's Output dock, in-game consoles) can display
//! them, and so tests can assert that something was reported.
//!
//! Events keep their structured fields. A test asserts on `fields`, not on the
//! wording of `message`.
//!
//! The buffer is process-global because the subscriber is process-global.

use crate::time::Instant;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::sync::Mutex;

use tracing::field::{Field, Visit};
use tracing::level_filters::LevelFilter;
use tracing::{Event, Subscriber};
use tracing_subscriber::layer::{Context, Layer, SubscriberExt as _};
use tracing_subscriber::util::SubscriberInitExt as _;

const CAPACITY: usize = 500;

#[derive(Clone, Debug)]
pub struct LogEntry {
    /// Its place in everything captured, from 1: a reader resumes after one.
    pub seq: u64,
    /// Seconds since the subscriber was installed.
    pub time: f64,
    /// "info", "warn", "error", "debug", "trace".
    pub level: String,
    /// The crate that logged it without `balaur_`, or `script` for a
    /// script's own line: the tag column.
    pub tag: String,
    pub message: String,
    /// Structured fields other than `message`, in declaration order.
    pub fields: Vec<(String, String)>,
}

impl LogEntry {
    /// The value of a field, or `None` if the event did not carry it.
    pub fn field(&self, name: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
}

struct Buffer {
    start: Instant,
    entries: VecDeque<LogEntry>,
    /// Every entry ever captured, the ring's evictions included.
    total: u64,
}

static BUFFER: Mutex<Option<Buffer>> = Mutex::new(None);

thread_local! {
    /// What this thread logged since a test asked, apart from the ring: the
    /// tests of one binary share the ring, and another's lines can push a
    /// test's own out of it before it reads them.
    static HEARD: RefCell<Option<Vec<LogEntry>>> = const { RefCell::new(None) };
}

/// Lock the buffer, recovering from poisoning.
///
/// A panic while holding this lock must not make every later event panic too:
/// losing the buffer's contents is acceptable, losing the process is not.
fn lock_buffer() -> std::sync::MutexGuard<'static, Option<Buffer>> {
    BUFFER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[derive(Default)]
struct FieldVisitor {
    message: String,
    fields: Vec<(String, String)>,
}

impl Visit for FieldVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == words::MESSAGE {
            let _ = write!(self.message, "{value:?}");
        } else {
            self.fields
                .push((field.name().to_string(), format!("{value:?}")));
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == words::MESSAGE {
            self.message.push_str(value);
        } else {
            self.fields
                .push((field.name().to_string(), value.to_string()));
        }
    }
}

/// Records every event into the ring buffer.
struct CaptureLayer;

impl<S: Subscriber> Layer<S> for CaptureLayer {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let mut visitor = FieldVisitor::default();
        event.record(&mut visitor);
        let meta = event.metadata();
        let first = meta
            .target()
            .split("::")
            .next()
            .unwrap_or(words::modules::LOG);
        let tag = first.strip_prefix("balaur_").unwrap_or(first).to_string();

        let mut guard = lock_buffer();
        if let Some(buffer) = guard.as_mut() {
            if buffer.entries.len() == CAPACITY {
                buffer.entries.pop_front();
            }
            let time = buffer.start.elapsed().as_secs_f64();
            buffer.total += 1;
            let entry = LogEntry {
                seq: buffer.total,
                time,
                level: meta.level().as_str().to_lowercase(),
                tag,
                message: visitor.message,
                fields: visitor.fields,
            };
            file::append(&entry);
            HEARD.with(|heard| {
                if let Some(heard) = heard.borrow_mut().as_mut() {
                    heard.push(entry.clone());
                }
            });
            buffer.entries.push_back(entry);
        }
        // Outside the lock: the wake may log, and this layer would take it again.
        drop(guard);
        crate::wake::wake();
    }
}

/// Where gilrs times its force-feedback loop, held to errors.
const QUIET_RUMBLE: &str = "gilrs::ff::server=error";

/// Where winit's macOS backend reports an event with no handler. The module
/// path is winit 0.30's; a later one moves it to `apple::appkit`.
const QUIET_APPKIT: &str = "winit::platform_impl::macos::event_handler=off";

/// Where winit's iOS backend reports the order it delivers a loop turn's
/// events in, held to errors. The module path is winit 0.30's.
const QUIET_IOS_REDRAW: &str = "winit::platform_impl::ios::app_state=error";

/// Where android-activity reports a JVM callback after the activity it was
/// for is gone, as an error: the app is ending, and nothing can act on it.
const QUIET_ANDROID_GLUE: &str = "android_activity::native_activity::glue=off";

/// Where winit's Android backend notes the lifecycle calls it does not pass
/// on, held to errors: a line on every start and resume. winit 0.30's path.
const QUIET_ANDROID_LIFECYCLE: &str = "winit::platform_impl::android=error";

/// Where wgpu warns that the device misses flags a WebGPU device has, held to
/// errors: it describes the phone's GPU, which no game can change.
const QUIET_DOWNLEVEL: &str = "wgpu_core::instance=error";

/// `max_level`, or what `RUST_LOG` says, with the quiet directives over
/// it, read with tracing's full syntax.
#[cfg(feature = "env-filter")]
fn filter(max_level: LevelFilter) -> tracing_subscriber::EnvFilter {
    tracing_subscriber::EnvFilter::builder()
        .with_default_directive(max_level.into())
        .from_env_lossy()
        // gilrs times its rumble thread and warns whenever the machine is busy:
        // a note about load, not about the game, and a warning fails a test run.
        .add_directive(QUIET_RUMBLE.parse().expect("a fixed directive"))
        // NSApplication outlives the event loop, so AppKit delivers events
        // before it starts and after it ends. winit logs each as an error,
        // which puts four red rows in the editor's Output dock on every boot.
        .add_directive(QUIET_APPKIT.parse().expect("a fixed directive"))
        // winit 0.30 on iOS starts a turn's redraws, then sends that turn's
        // AboutToWait anyway, and warns about its own order: a line a frame,
        // forty a second, into the run's log file.
        .add_directive(QUIET_IOS_REDRAW.parse().expect("a fixed directive"))
        .add_directive(QUIET_ANDROID_GLUE.parse().expect("a fixed directive"))
        .add_directive(QUIET_ANDROID_LIFECYCLE.parse().expect("a fixed directive"))
        .add_directive(QUIET_DOWNLEVEL.parse().expect("a fixed directive"))
}

/// The same filter without `env-filter`'s regex: `RUST_LOG` read as plain
/// `target=level` rows and a bare level, and one that does not parse ignored.
/// A blank one too: `Targets` reads it as an empty target, which is every one
/// at `trace`.
#[cfg(not(feature = "env-filter"))]
fn filter(max_level: LevelFilter) -> tracing_subscriber::filter::Targets {
    let asked = std::env::var("RUST_LOG")
        .ok()
        .filter(|rows| !rows.trim().is_empty())
        .and_then(|rows| rows.parse::<tracing_subscriber::filter::Targets>().ok())
        .unwrap_or_else(|| tracing_subscriber::filter::Targets::new().with_default(max_level));
    [
        QUIET_RUMBLE,
        QUIET_APPKIT,
        QUIET_IOS_REDRAW,
        QUIET_ANDROID_GLUE,
        QUIET_ANDROID_LIFECYCLE,
        QUIET_DOWNLEVEL,
    ]
    .iter()
    .filter_map(|row| row.parse::<tracing_subscriber::filter::Targets>().ok())
    .fold(asked, tracing_subscriber::filter::Targets::with_targets)
}

/// Start capturing: stderr output plus the ring buffer, and a bridge so `log`
/// records from dependencies land in the same place.
///
/// Idempotent — a second call is a no-op, which keeps tests from fighting.
#[allow(clippy::disallowed_methods, reason = "log timestamps, not simulation")]
pub fn capture(max_level: LevelFilter) {
    open_buffer();
    let _ = tracing_log::LogTracer::init();
    let filter = filter(max_level);
    // Colour only for a person at a terminal. A pipe is a CI log or a build
    // service's viewer, where the escape codes arrive as `[2m…[0m` around
    // every timestamp.
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    let fmt = tracing_subscriber::fmt::layer()
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr()))
        .with_writer(std::io::stderr);
    // android-activity forwards stderr to logcat as one Info stream, colour codes
    // and all; lines go there directly instead, at their own level.
    #[cfg(target_os = "android")]
    let fmt = tracing_subscriber::fmt::layer()
        .without_time()
        .with_ansi(false)
        .with_writer(logcat::Logcat);
    // A browser has no stderr and no clock for the timestamp column —
    // `SystemTime::now()` panics in a wasm build — so lines go to
    // the console, untimed and unstyled.
    #[cfg(target_arch = "wasm32")]
    let fmt = tracing_subscriber::fmt::layer()
        .without_time()
        .with_ansi(false)
        .with_writer(console::Console);
    let _ = tracing_subscriber::registry()
        .with(filter)
        .with(fmt)
        .with(CaptureLayer)
        .try_init();
}

/// The browser console as a `tracing` writer: the fmt layer asks for a
/// writer per event and writes the whole line to it, so each one is a
/// `console.log` call when it is dropped.
#[cfg(target_arch = "wasm32")]
mod console {
    use std::io::{self, Write};

    pub(super) struct Console;

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Console {
        type Writer = Line;

        fn make_writer(&'a self) -> Line {
            Line(Vec::new())
        }
    }

    pub(super) struct Line(Vec<u8>);

    impl Write for Line {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Drop for Line {
        fn drop(&mut self) {
            if !self.0.is_empty() {
                let line = String::from_utf8_lossy(&self.0);
                web_sys::console::log_1(&line.trim_end().into());
            }
        }
    }
}

/// Logcat as a `tracing` writer: each line is one entry under the `balaur`
/// tag, at the priority of the event's level.
#[cfg(target_os = "android")]
mod logcat {
    use std::ffi::{CString, c_char, c_int};
    use std::io::{self, Write};

    use tracing::{Level, Metadata};

    #[link(name = "log")]
    unsafe extern "C" {
        fn __android_log_write(priority: c_int, tag: *const c_char, text: *const c_char) -> c_int;
    }

    pub(super) struct Logcat;

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Logcat {
        type Writer = Line;

        fn make_writer(&'a self) -> Line {
            Line::at(Level::INFO)
        }

        fn make_writer_for(&'a self, meta: &Metadata<'_>) -> Line {
            Line::at(*meta.level())
        }
    }

    pub(super) struct Line {
        priority: c_int,
        bytes: Vec<u8>,
    }

    impl Line {
        /// android/log.h's `ANDROID_LOG_VERBOSE` up to `ANDROID_LOG_ERROR`.
        fn at(level: Level) -> Self {
            let priority = match level {
                Level::TRACE => 2,
                Level::DEBUG => 3,
                Level::INFO => 4,
                Level::WARN => 5,
                _ => 6,
            };
            Self {
                priority,
                bytes: Vec::new(),
            }
        }
    }

    impl Write for Line {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.bytes.extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// One entry per line, since logcat cuts an entry past about 4 KB.
    impl Drop for Line {
        fn drop(&mut self) {
            for line in self
                .bytes
                .split(|&b| b == b'\n')
                .filter(|line| !line.is_empty())
            {
                let text: Vec<u8> = line.iter().copied().filter(|&b| b != 0).collect();
                let Ok(text) = CString::new(text) else {
                    continue;
                };
                // SAFETY: both are NUL-terminated strings that outlive the call.
                unsafe {
                    __android_log_write(self.priority, c"balaur".as_ptr(), text.as_ptr());
                }
            }
        }
    }
}

/// Capture only, without stderr output, and what the calling thread logs
/// kept for [`heard`] too. For tests.
pub fn capture_for_test() {
    HEARD.with(|heard| heard.borrow_mut().get_or_insert_with(Vec::new).clear());
    open_buffer();
    // wasmtime's `log::trace!` lines, a few per script call, would fill the
    // ring before a test reads it.
    let _ = tracing_subscriber::registry()
        .with(CaptureLayer.with_filter(LevelFilter::DEBUG))
        .try_init();
}

/// The buffer, opened if it is not open already.
///
/// Emphatically not a reset: the buffer is one per process, and the tests of
/// one binary run in parallel threads that each ask for capture. Emptying it
/// here would let one test wipe the lines another was still counting, which
/// is a failure that only shows up on a machine scheduling them differently.
/// A caller that wants a fresh start calls [`clear`], and they all do.
#[allow(clippy::disallowed_methods, reason = "log timestamps, not simulation")]
fn open_buffer() {
    let mut guard = lock_buffer();
    if guard.is_none() {
        *guard = Some(Buffer {
            start: Instant::now(),
            entries: VecDeque::new(),
            total: 0,
        });
    }
}

/// The most recent `n` entries, oldest first.
pub fn recent(n: usize) -> Vec<LogEntry> {
    let guard = lock_buffer();
    guard.as_ref().map_or_else(Vec::new, |buffer| {
        let skip = buffer.entries.len().saturating_sub(n);
        // copy: the entries stay behind the lock.
        buffer.entries.iter().skip(skip).cloned().collect()
    })
}

/// What was captured after `cursor`, oldest first, the cursor to pass next,
/// and how many the ring dropped before they could be read.
///
/// `cursor` is a `seq`; 0 reads everything the ring still holds.
pub fn since(cursor: u64) -> (Vec<LogEntry>, u64, u64) {
    let guard = lock_buffer();
    let Some(buffer) = guard.as_ref() else {
        return (Vec::new(), cursor, 0);
    };
    let entries: Vec<LogEntry> = buffer
        .entries
        .iter()
        .filter(|entry| entry.seq > cursor)
        .cloned()
        .collect();
    let first = entries.first().map_or(buffer.total + 1, |entry| entry.seq);
    let missed = first.saturating_sub(cursor + 1);
    (entries, buffer.total, missed)
}

/// How many entries have been captured since `capture`, evicted ones
/// included: a reader compares two values to learn whether anything is new.
pub fn total() -> u64 {
    lock_buffer().as_ref().map_or(0, |buffer| buffer.total)
}

/// Empties the ring, and what this thread logged since [`capture_for_test`].
pub fn clear() {
    if let Some(buffer) = lock_buffer().as_mut() {
        buffer.entries.clear();
    }
    HEARD.with(|heard| {
        if let Some(heard) = heard.borrow_mut().as_mut() {
            heard.clear();
        }
    });
}

/// What this thread logged since it called [`capture_for_test`] or [`clear`],
/// oldest first, whatever other threads logged meanwhile.
pub fn heard() -> Vec<LogEntry> {
    // copy: the caller keeps what was heard.
    HEARD.with(|heard| heard.borrow().clone().unwrap_or_default())
}

/// Whether this thread is reporting `key` under `site` for the first time. A
/// problem hit every frame is logged once, not sixty times a second.
pub fn first_time(site: &'static str, key: &str) -> bool {
    use std::collections::{HashMap, HashSet};
    thread_local! {
        static SAID: RefCell<HashMap<&'static str, HashSet<String>>> = RefCell::new(HashMap::new());
    }
    SAID.with_borrow_mut(|said| {
        let keys = said.entry(site).or_default();
        !keys.contains(key) && keys.insert(key.to_owned())
    })
}

use crate::vocabulary::words;
pub use file::{close as close_file, flush as flush_file, open as open_file, path as file_path};

/// The same stream kept in a file, so the run that crashed leaves its lines
/// behind. Written through the `files` backend: the disk natively, the page's
/// storage in a browser.
mod file {
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::thread::ThreadId;

    use super::LogEntry;
    use crate::files::FileBackend;

    struct Sink {
        path: PathBuf,
        /// The thread that opened the file: its backend is the one written to.
        owner: ThreadId,
        /// Lines captured on any thread since the last write.
        waiting: String,
    }

    static SINK: Mutex<Option<Sink>> = Mutex::new(None);

    fn lock() -> std::sync::MutexGuard<'static, Option<Sink>> {
        SINK.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Where the file is, once one is open.
    pub fn path() -> Option<PathBuf> {
        // copy: the path stays behind the lock.
        lock().as_ref().map(|sink| sink.path.clone())
    }

    /// Start writing `<dir>/<name>.log`, keeping the last `keep` runs as
    /// `<name>.1.log` and so on, and write a panic there before it unwinds.
    /// The thread that calls this writes the file, through its default
    /// backend, each time it calls [`flush`].
    ///
    /// # Errors
    /// When the directory or the file cannot be made.
    pub fn open(dir: &Path, name: &str, keep: usize) -> anyhow::Result<PathBuf> {
        flush();
        let fs = crate::files::default_backend();
        fs.mkdir(dir)?;
        let path = dir.join(format!("{name}.log"));
        rotate(&*fs, dir, name, keep);
        // What was logged before the file opened, `init` included, goes first.
        let mut first = String::new();
        for entry in &super::since(0).0 {
            push_line(&mut first, entry);
        }
        fs.write(&path, first.as_bytes())?;
        let had = lock().replace(Sink {
            path: path.clone(),
            owner: std::thread::current().id(),
            waiting: String::new(),
        });
        if had.is_none() {
            let previous = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                previous(info);
                keep_panic(&format!("panic {info}\n"));
            }));
        }
        Ok(path)
    }

    /// Write the lines waiting since the last call, in one append. The engine
    /// calls it once a frame; on a thread other than the opener's it does
    /// nothing, and the lines wait for that thread.
    pub fn flush() {
        let (path, text) = {
            let mut guard = lock();
            let Some(sink) = guard.as_mut() else {
                return;
            };
            if sink.waiting.is_empty() || sink.owner != std::thread::current().id() {
                return;
            }
            (sink.path.clone(), std::mem::take(&mut sink.waiting))
        };
        // Unlocked first: a backend that logs lands back in `append`.
        let _ = crate::files::default_backend().append(&path, text.as_bytes());
    }

    /// Write what is waiting and stop keeping the file.
    pub fn close() {
        flush();
        *lock() = None;
    }

    /// The panic's line and whatever was waiting, written and synced at once:
    /// a browser stops the module as soon as the hook returns.
    fn keep_panic(line: &str) {
        let (path, text) = {
            let mut guard = lock();
            let Some(sink) = guard.as_mut() else {
                return;
            };
            let mut text = std::mem::take(&mut sink.waiting);
            text.push_str(line);
            (sink.path.clone(), text)
        };
        let fs = crate::files::default_backend();
        let _ = fs.append(&path, text.as_bytes());
        fs.sync(&path);
    }

    /// `<name>.log` becomes `<name>.1.log`, and so on, the oldest dropped.
    fn rotate(fs: &dyn FileBackend, dir: &Path, name: &str, keep: usize) {
        let at = |n: usize| {
            if n == 0 {
                dir.join(format!("{name}.log"))
            } else {
                dir.join(format!("{name}.{n}.log"))
            }
        };
        if keep == 0 {
            return;
        }
        let _ = fs.remove(&at(keep));
        for n in (0..keep).rev() {
            if fs.exists(&at(n)) {
                let _ = fs.rename(&at(n), &at(n + 1));
            }
        }
    }

    /// One line per entry: elapsed seconds, level, tag, message, fields.
    fn push_line(out: &mut String, entry: &LogEntry) {
        use std::fmt::Write as _;
        let _ = write!(
            out,
            "{:10.3} {:5} {}: {}",
            entry.time, entry.level, entry.tag, entry.message
        );
        for (name, value) in &entry.fields {
            let _ = write!(out, " {name}={value}");
        }
        out.push('\n');
    }

    pub(super) fn append(entry: &LogEntry) {
        if let Some(sink) = lock().as_mut() {
            push_line(&mut sink.waiting, entry);
        }
    }
}
