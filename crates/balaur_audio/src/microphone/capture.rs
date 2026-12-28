//! The microphone itself: what it hears, handed to the frame as it arrives.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};

use super::options::Options;

/// What an open microphone fills, from its driver's own thread.
pub struct Take {
    channels: usize,
    max_seconds: Option<f64>,
    /// Interleaved samples the frame has not taken yet. Each side holds the
    /// lock for a copy, never for work.
    samples: Mutex<Vec<f32>>,
    /// Frames the recording holds at most, at the device's rate.
    room: AtomicUsize,
    rate: AtomicU32,
    /// Frames heard, kept or not.
    heard: AtomicUsize,
    /// Frames kept for the recording.
    kept: AtomicUsize,
    paused: AtomicBool,
    /// The loudest sample since the last look, as bits: positive floats order
    /// as their bits do.
    peak: AtomicU32,
    /// `peak` as the last look read it, held while a frame hears nothing new.
    level: Mutex<(usize, f32)>,
    lost: Mutex<Option<String>>,
}

impl Take {
    pub(super) fn new(options: &Options) -> Self {
        Self {
            channels: usize::from(options.channels),
            max_seconds: options.max_seconds,
            samples: Mutex::default(),
            room: AtomicUsize::new(0),
            rate: AtomicU32::new(0),
            heard: AtomicUsize::new(0),
            kept: AtomicUsize::new(0),
            paused: AtomicBool::new(false),
            peak: AtomicU32::new(0),
            level: Mutex::default(),
            lost: Mutex::default(),
        }
    }

    /// The microphone hears at `rate`. Called before the first
    /// [`Take::hear`]. Takes a second of room, so the driver's thread
    /// allocates only while a frame lasts longer than that.
    pub fn begin(&self, rate: u32) {
        held(&self.samples).reserve_exact(rate as usize * self.channels);
        let room = self.max_seconds.map_or(usize::MAX, |seconds| {
            (seconds * f64::from(rate)).ceil() as usize
        });
        self.room.store(room, Ordering::Relaxed);
        self.rate.store(rate, Ordering::Release);
    }

    /// What the microphone heard next, left and right, -1 to 1; a microphone
    /// with one channel gives it twice.
    pub fn hear(&self, heard: impl Iterator<Item = [f32; 2]>) {
        let room = self.room.load(Ordering::Relaxed);
        let paused = self.paused.load(Ordering::Relaxed);
        let mut kept = self.kept.load(Ordering::Relaxed);
        let mut samples = held(&self.samples);
        let (mut count, mut peak) = (0, 0.0_f32);
        for [left, right] in heard {
            count += 1;
            if paused || kept >= room {
                continue;
            }
            kept += 1;
            peak = peak.max(left.abs()).max(right.abs());
            if self.channels == 1 {
                samples.push(f32::midpoint(left, right));
            } else {
                samples.extend([left, right]);
            }
        }
        drop(samples);
        self.kept.store(kept, Ordering::Release);
        self.peak
            .fetch_max(peak.min(1.0).to_bits(), Ordering::Relaxed);
        self.heard.fetch_add(count, Ordering::Release);
    }

    /// The microphone is gone, and why.
    pub fn lose(&self, why: String) {
        held(&self.lost).get_or_insert(why);
    }

    pub(super) fn lost(&self) -> Option<String> {
        held(&self.lost).clone()
    }

    pub(super) fn heard(&self) -> usize {
        self.heard.load(Ordering::Acquire)
    }

    pub(super) fn rate(&self) -> u32 {
        self.rate.load(Ordering::Acquire)
    }

    pub(super) fn is_full(&self) -> bool {
        let room = self.room.load(Ordering::Relaxed);
        room > 0 && self.kept.load(Ordering::Acquire) >= room
    }

    #[cfg(all(feature = "microphone", target_family = "wasm"))]
    pub(super) fn channels(&self) -> u32 {
        self.channels as u32
    }

    /// Keep nothing of what is heard until told otherwise.
    pub(super) fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Relaxed);
    }

    /// The loudest since the last look. A frame shorter than the device's
    /// buffer hears nothing new, and answers what the one before it did.
    pub(super) fn level(&self) -> f32 {
        let heard = self.heard();
        let mut level = held(&self.level);
        if level.0 != heard {
            let peak = f32::from_bits(self.peak.swap(0, Ordering::Relaxed));
            *level = (heard, peak);
        }
        level.1
    }

    /// Move everything kept since the last call into `into`. Copied, so the
    /// driver's thread keeps its room.
    pub(super) fn drain(&self, into: &mut Vec<f32>) {
        into.append(&mut held(&self.samples));
    }
}

fn held<T>(lock: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

/// An open microphone: dropping it closes it.
pub type Opened = Box<dyn Send>;

/// Why no microphone opened.
pub enum Refusal {
    Denied,
    Lost(String),
}

/// Whether the game may record, as the system says without asking anyone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    Granted,
    Denied,
    /// Nobody was asked yet, or the system does not say.
    Unasked,
}

/// Where the sound comes from: the machine's microphone, or a test's.
pub trait Capture: Send + Sync {
    /// What the system says without asking the person.
    fn permission(&self) -> Permission;

    /// Ask the person for the microphone and answer on `reply`, at once when
    /// they have answered before. Dropped without an answer, it is a no.
    fn ask(&self, reply: Sender<bool>);

    /// Open the microphone called `device`, or the system's own when that is
    /// empty, and fill `take` until the answer is dropped. Answers on `reply`
    /// and holds no frame up.
    fn open(&self, device: &str, take: &Arc<Take>, reply: Sender<Result<Opened, Refusal>>);

    /// Every microphone's name.
    fn devices(&self) -> Vec<String>;
}

/// The machine's own microphone.
pub(super) struct Hardware;

#[cfg(not(feature = "microphone"))]
impl Capture for Hardware {
    fn permission(&self) -> Permission {
        Permission::Denied
    }

    fn ask(&self, reply: Sender<bool>) {
        let _ = reply.send(true);
    }

    fn open(&self, _: &str, _: &Arc<Take>, reply: Sender<Result<Opened, Refusal>>) {
        let _ = reply.send(Err(Refusal::Lost("this build opens no microphone".into())));
    }

    fn devices(&self) -> Vec<String> {
        Vec::new()
    }
}

#[cfg(all(feature = "microphone", not(target_family = "wasm")))]
mod hardware {
    use std::sync::Arc;
    use std::sync::mpsc::Sender;

    use balaur_core::replay;
    use rodio::cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use rodio::cpal::{
        self, Error, ErrorKind, FromSample, SampleFormat, SizedSample, SupportedStreamConfig,
    };

    use super::{Capture, Hardware, Opened, Permission, Refusal, Take};

    impl Capture for Hardware {
        fn permission(&self) -> Permission {
            super::super::permission::now()
        }

        fn ask(&self, reply: Sender<bool>) {
            #[cfg(any(target_vendor = "apple", target_os = "android"))]
            super::super::permission::ask(reply);
            // Windows and Linux ask nothing: a refused microphone fails its
            // open.
            #[cfg(not(any(target_vendor = "apple", target_os = "android")))]
            replay::report(&reply, true);
        }

        fn open(&self, name: &str, take: &Arc<Take>, reply: Sender<Result<Opened, Refusal>>) {
            let (name, take) = (name.to_string(), take.clone());
            // The answer goes to `reply`: this one says only that it is done.
            drop(balaur_core::task::compute(move || {
                replay::report(&reply, open(&name, &take));
            }));
        }

        fn devices(&self) -> Vec<String> {
            let Ok(devices) = cpal::default_host().input_devices() else {
                return Vec::new();
            };
            devices.filter_map(|device| name_of(&device)).collect()
        }
    }

    fn open(name: &str, take: &Arc<Take>) -> Result<Opened, Refusal> {
        #[cfg(windows)]
        crate::backend::keep_com_alive();
        // First, so a failed open gives the session back as a close does.
        #[cfg(target_os = "ios")]
        let session = super::super::ios::Session::record().map_err(Refusal::Lost)?;
        let host = cpal::default_host();
        let device = named(&host, name)
            .or_else(|| host.default_input_device())
            .ok_or_else(|| Refusal::Lost("no microphone is connected".into()))?;
        let config = device.default_input_config().map_err(|err| refused(&err))?;
        take.begin(config.sample_rate());
        let stream = stream(&device, &config, take).map_err(|err| refused(&err))?;
        stream.play().map_err(|err| refused(&err))?;
        #[cfg(target_os = "ios")]
        let stream = (stream, session);
        Ok(Box::new(stream))
    }

    fn name_of(device: &cpal::Device) -> Option<String> {
        Some(device.description().ok()?.name().to_string())
    }

    fn named(host: &cpal::Host, name: &str) -> Option<cpal::Device> {
        if name.is_empty() {
            return None;
        }
        let found = host
            .input_devices()
            .ok()?
            .find(|device| name_of(device).as_deref() == Some(name));
        if found.is_none() {
            tracing::warn!("microphone '{name}' is not connected; opening the default one");
        }
        found
    }

    fn refused(err: &Error) -> Refusal {
        match err.kind() {
            ErrorKind::PermissionDenied => Refusal::Denied,
            _ => Refusal::Lost(err.to_string()),
        }
    }

    fn stream(
        device: &cpal::Device,
        config: &SupportedStreamConfig,
        take: &Arc<Take>,
    ) -> Result<cpal::Stream, Error> {
        match config.sample_format() {
            SampleFormat::I8 => stream_of::<i8>(device, config, take),
            SampleFormat::I16 => stream_of::<i16>(device, config, take),
            SampleFormat::I24 => stream_of::<cpal::I24>(device, config, take),
            SampleFormat::I32 => stream_of::<i32>(device, config, take),
            SampleFormat::U8 => stream_of::<u8>(device, config, take),
            SampleFormat::U16 => stream_of::<u16>(device, config, take),
            SampleFormat::F32 => stream_of::<f32>(device, config, take),
            other => Err(Error::with_message(
                ErrorKind::UnsupportedConfig,
                format!("the microphone speaks {other}, which nothing here reads"),
            )),
        }
    }

    fn stream_of<T>(
        device: &cpal::Device,
        config: &SupportedStreamConfig,
        take: &Arc<Take>,
    ) -> Result<cpal::Stream, Error>
    where
        T: SizedSample,
        f32: FromSample<T>,
    {
        let channels = usize::from(config.channels().max(1));
        // An interface's further channels are other inputs, not this one.
        let right = usize::from(channels > 1);
        let (fill, lose) = (take.clone(), take.clone());
        device.build_input_stream(
            config.config(),
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                fill.hear(
                    data.chunks_exact(channels)
                        .map(|frame| [frame[0], frame[right]].map(f32::from_sample_)),
                );
            },
            move |err| {
                if ends(err.kind()) {
                    lose.lose(err.to_string());
                } else {
                    tracing::debug!("the microphone: {err}");
                }
            },
            None,
        )
    }

    /// Whether the stream is over. iOS calls a stream invalid for the very
    /// change of category that opened it, and keeps it running.
    fn ends(kind: ErrorKind) -> bool {
        match kind {
            ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied | ErrorKind::Xrun => false,
            ErrorKind::StreamInvalidated => !cfg!(target_os = "ios"),
            _ => true,
        }
    }
}
