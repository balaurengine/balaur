//! Where a recording is written: a thread of its own, or on a page the frame
//! itself. Closing a microphone waits for its driver, and is done there too.
//!
//! A replay starts none: `replay::suppressed` stops `start` before it, and the
//! frame tells what this wrote through its `ExternalIo`.

use std::sync::Arc;
#[cfg(not(target_family = "wasm"))]
use std::sync::mpsc::{Receiver, Sender, channel};

use super::encode::Encoder;
pub(super) use super::encode::Part;
use super::options::Options;
use super::{Opened, Take};

/// What a recording has to say as it is written.
pub(super) enum Written {
    /// One of the parts it was asked in.
    Chunk(Part),
    /// Its end: the rest of its bytes, and how long all of it is.
    Done(Part),
}

/// What the frame hands over.
enum Heard {
    Sound(Vec<f32>),
    /// Close the microphone, write what it still heard, and end the file.
    End(Opened),
    /// Close the microphone and forget the recording.
    Drop(Opened),
}

struct Writer {
    take: Arc<Take>,
    options: Options,
    encoder: Option<Encoder>,
    frames: usize,
    failed: bool,
}

impl Writer {
    fn new(take: Arc<Take>, options: Options) -> Self {
        Self {
            take,
            options,
            encoder: None,
            frames: 0,
            failed: false,
        }
    }

    /// Take one step, and say what it wrote.
    fn hear(&mut self, heard: Heard, say: &mut impl FnMut(Written)) {
        match heard {
            Heard::Sound(samples) => self.write(&samples, say),
            Heard::End(opened) => {
                drop(opened);
                let mut rest = Vec::new();
                self.take.drain(&mut rest);
                self.write(&rest, say);
                say(Written::Done(self.end()));
            }
            Heard::Drop(opened) => {
                drop(opened);
                say(Written::Done(Part::default()));
            }
        }
    }

    fn write(&mut self, samples: &[f32], say: &mut impl FnMut(Written)) {
        if samples.is_empty() || self.failed {
            return;
        }
        self.frames += samples.len() / usize::from(self.options.channels);
        if let Err(err) = self.encode(samples) {
            // Said once: the recording ends at what it held until then.
            tracing::error!("the microphone's recording would not encode: {err}");
            self.failed = true;
        }
        if let Some(part) = self.encoder.as_mut().and_then(Encoder::part) {
            say(Written::Chunk(part));
        }
    }

    fn encode(&mut self, samples: &[f32]) -> opus_pure::Result<()> {
        let encoder = match &mut self.encoder {
            Some(encoder) => encoder,
            // The rate is known once the microphone has opened.
            none => none.insert(Encoder::new(&self.options, self.take.rate())?),
        };
        encoder.push(samples)
    }

    fn end(&mut self) -> Part {
        let seconds = self.frames as f64 / f64::from(self.take.rate().max(1));
        let bytes = self.encoder.take().map_or(Ok(Vec::new()), Encoder::finish);
        let bytes = bytes.unwrap_or_else(|err| {
            tracing::error!("the microphone's recording would not end: {err}");
            Vec::new()
        });
        Part { bytes, seconds }
    }
}

/// The frame's end of it.
#[cfg(not(target_family = "wasm"))]
pub(super) struct Worker {
    // One recording's samples: the thread takes them faster than they are
    // heard, and the channel goes with the recording.
    to: Sender<Heard>,
    from: Receiver<Written>,
}

#[cfg(not(target_family = "wasm"))]
impl Worker {
    pub(super) fn new(take: Arc<Take>, options: Options) -> Self {
        let (to, heard) = channel();
        let (written, from) = channel();
        let work = move || {
            let mut writer = Writer::new(take, options);
            for heard in heard {
                writer.hear(heard, &mut |told| {
                    let _ = written.send(told);
                    balaur_core::wake::wake();
                });
            }
        };
        let thread = std::thread::Builder::new().name("balaur-microphone".into());
        if let Err(err) = thread.spawn(work) {
            tracing::error!("the microphone's recording has no thread: {err}");
        }
        Self { to, from }
    }

    fn give(&mut self, heard: Heard) {
        // A thread that never started says so through `next`.
        let _ = self.to.send(heard);
    }

    /// What was written since the last call, one at a time. A thread that is
    /// gone wrote the end of an empty recording.
    pub(super) fn next(&mut self) -> Option<Written> {
        use std::sync::mpsc::TryRecvError;
        match self.from.try_recv() {
            Ok(written) => Some(written),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Written::Done(Part::default())),
        }
    }
}

/// On a page the frame writes: twenty milliseconds of Opus take it a small
/// part of one, and the microphone's own objects belong to its thread.
#[cfg(target_family = "wasm")]
pub(super) struct Worker {
    writer: Writer,
    written: std::collections::VecDeque<Written>,
}

#[cfg(target_family = "wasm")]
impl Worker {
    pub(super) fn new(take: Arc<Take>, options: Options) -> Self {
        Self {
            writer: Writer::new(take, options),
            written: std::collections::VecDeque::new(),
        }
    }

    fn give(&mut self, heard: Heard) {
        let written = &mut self.written;
        self.writer.hear(heard, &mut |told| written.push_back(told));
    }

    pub(super) fn next(&mut self) -> Option<Written> {
        self.written.pop_front()
    }
}

impl Worker {
    pub(super) fn sound(&mut self, samples: Vec<f32>) {
        self.give(Heard::Sound(samples));
    }

    pub(super) fn end(&mut self, opened: Opened) {
        self.give(Heard::End(opened));
    }

    pub(super) fn forget(&mut self, opened: Opened) {
        self.give(Heard::Drop(opened));
    }
}
