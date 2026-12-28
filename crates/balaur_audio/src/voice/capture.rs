//! The microphone itself: what it hears, mixed to one channel as it arrives.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Mutex, PoisonError};

/// What an open microphone fills, from its driver's own thread.
pub struct Take {
    max_seconds: f64,
    /// Locked by the driver's thread alone until the stream is closed.
    samples: Mutex<Vec<f32>>,
    /// Samples the clip holds at most, at the device's rate.
    room: AtomicUsize,
    rate: AtomicU32,
    /// Samples heard, whether or not the clip had room.
    heard: AtomicUsize,
    /// The loudest sample since the last look, as bits: positive floats order
    /// as their bits do.
    peak: AtomicU32,
    /// `peak` as the last look read it, held while a frame hears nothing new.
    level: Mutex<(usize, f32)>,
    lost: Mutex<Option<String>>,
}

impl Take {
    pub(super) fn new(max_seconds: f64) -> Self {
        Self {
            max_seconds,
            samples: Mutex::default(),
            room: AtomicUsize::new(0),
            rate: AtomicU32::new(0),
            heard: AtomicUsize::new(0),
            peak: AtomicU32::new(0),
            level: Mutex::default(),
            lost: Mutex::default(),
        }
    }

    /// Take room for the whole clip at `rate`, so the driver's thread never
    /// allocates. Called before the first [`Take::hear`].
    pub fn begin(&self, rate: u32) {
        let room = (self.max_seconds * f64::from(rate)).ceil() as usize;
        held(&self.samples).reserve_exact(room);
        self.room.store(room, Ordering::Relaxed);
        self.rate.store(rate, Ordering::Relaxed);
    }

    /// What the microphone heard next, one channel, -1 to 1.
    pub fn hear(&self, heard: impl Iterator<Item = f32>) {
        let room = self.room.load(Ordering::Relaxed);
        let mut samples = held(&self.samples);
        let (mut count, mut peak) = (0, 0.0_f32);
        for sample in heard {
            count += 1;
            peak = peak.max(sample.abs().min(1.0));
            if samples.len() < room {
                samples.push(sample);
            }
        }
        self.peak.fetch_max(peak.to_bits(), Ordering::Relaxed);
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

    pub(super) fn is_full(&self) -> bool {
        let room = self.room.load(Ordering::Relaxed);
        room > 0 && self.heard() >= room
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

    /// Every sample kept, and their rate.
    pub(super) fn finish(&self) -> (Vec<f32>, u32) {
        let samples = std::mem::take(&mut *held(&self.samples));
        (samples, self.rate.load(Ordering::Relaxed))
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

/// Where the voice comes from: the machine's microphone, or a test's.
pub trait Capture: Send + Sync {
    /// Ask the person for the microphone and answer on `reply`, at once when
    /// they have answered before. Dropped without an answer, it is a no.
    fn ask(&self, reply: Sender<bool>);

    /// Open the microphone called `device`, or the system's own when that is
    /// empty, and fill `take` until the answer is dropped. Runs off the frame.
    ///
    /// # Errors
    /// The [`Refusal`] a script is told.
    fn open(&self, device: &str, take: &std::sync::Arc<Take>) -> Result<Opened, Refusal>;

    /// Every microphone's name.
    fn devices(&self) -> Vec<String>;
}

/// The machine's own microphone.
pub(super) struct Hardware;

#[cfg(not(all(feature = "voice", not(target_family = "wasm"))))]
impl Capture for Hardware {
    fn ask(&self, reply: Sender<bool>) {
        let _ = reply.send(true);
    }

    fn open(&self, _: &str, _: &std::sync::Arc<Take>) -> Result<Opened, Refusal> {
        Err(Refusal::Lost("this build opens no microphone".into()))
    }

    fn devices(&self) -> Vec<String> {
        Vec::new()
    }
}

#[cfg(all(feature = "voice", not(target_family = "wasm")))]
mod hardware {
    use std::sync::Arc;
    use std::sync::mpsc::Sender;

    use rodio::cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    use rodio::cpal::{
        self, Error, ErrorKind, FromSample, SampleFormat, SizedSample, SupportedStreamConfig,
    };

    use super::{Capture, Hardware, Opened, Refusal, Take};

    impl Capture for Hardware {
        fn ask(&self, reply: Sender<bool>) {
            super::super::permission::ask(reply);
        }

        fn open(&self, name: &str, take: &Arc<Take>) -> Result<Opened, Refusal> {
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

        fn devices(&self) -> Vec<String> {
            let Ok(devices) = cpal::default_host().input_devices() else {
                return Vec::new();
            };
            devices.filter_map(|device| name_of(&device)).collect()
        }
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
        // An interface's further channels are other inputs, not this voice.
        let mixed = channels.min(2);
        let (fill, lose) = (take.clone(), take.clone());
        device.build_input_stream(
            config.config(),
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                fill.hear(data.chunks_exact(channels).map(|frame| {
                    let sum: f32 = frame[..mixed].iter().map(|s| f32::from_sample_(*s)).sum();
                    sum / mixed as f32
                }));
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
