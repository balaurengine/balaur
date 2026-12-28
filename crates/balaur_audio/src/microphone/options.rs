//! What `microphone.start` asks of a recording.

use anyhow::{Result, bail, ensure};

use crate::vocabulary::words::microphone as word;

/// The most channels a recording keeps: an interface's further ones are other
/// inputs, not this microphone.
const MOST_CHANNELS: u16 = 2;
/// What a voice needs in Opus: past it a listener hears no more.
const VOICE_BITS_PER_SECOND: u32 = 32_000;
/// What Opus takes, for one channel or two.
const BITS_PER_SECOND: std::ops::RangeInclusive<u32> = 6_000..=510_000;
const SAMPLE_RATES: std::ops::RangeInclusive<u32> = 8_000..=192_000;
/// The shortest chunk: under it a file is mostly its pages' headers.
const SHORTEST_CHUNK: f64 = 0.1;
/// Quieter than this is silence: a room's own noise is a tenth of it, and
/// speech close by five times it.
const SILENCE_LEVEL: f32 = 0.02;

/// What the recording is written as.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Format {
    #[default]
    Opus,
    Wav,
    /// Nothing is kept: the microphone is only listened to.
    None,
}

impl Format {
    /// # Errors
    /// For a word that names no format.
    pub fn named(word: &str) -> Result<Self> {
        Ok(match word {
            word::OPUS => Self::Opus,
            word::WAV => Self::Wav,
            word::NONE => Self::None,
            other => bail!(
                "microphone::start takes the format `{}`, `{}` or `{}`, not `{other}`",
                word::OPUS,
                word::WAV,
                word::NONE
            ),
        })
    }

    /// The media type of its bytes, empty for none.
    pub(super) fn media_type(self) -> &'static str {
        match self {
            Self::Opus => "audio/ogg",
            Self::Wav => "audio/wav",
            Self::None => "",
        }
    }
}

/// How one recording goes, as `microphone::StartOptions` spells it.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub format: Format,
    /// Stop by itself after this long. `None` records until it is stopped.
    pub max_seconds: Option<f64>,
    pub channels: u16,
    /// The file's rate. `None` is the microphone's own.
    pub sample_rate_hz: Option<u32>,
    pub bits_per_second: u32,
    /// Hand the file over in parts this long instead of whole.
    pub chunk_seconds: Option<f64>,
    /// Stop by itself after this much silence, once there was a sound.
    pub silence_seconds: Option<f64>,
    pub silence_level: f32,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            format: Format::default(),
            max_seconds: None,
            channels: 1,
            sample_rate_hz: None,
            bits_per_second: VOICE_BITS_PER_SECOND,
            chunk_seconds: None,
            silence_seconds: None,
            silence_level: SILENCE_LEVEL,
        }
    }
}

impl Options {
    /// # Errors
    /// For a value no recording can have, said by its key.
    pub(super) fn check(&self) -> Result<()> {
        for (key, seconds) in [
            (word::MAX_SECONDS, self.max_seconds),
            (word::CHUNK_SECONDS, self.chunk_seconds),
            (word::SILENCE_SECONDS, self.silence_seconds),
        ] {
            ensure!(
                seconds.is_none_or(|seconds| seconds.is_finite() && seconds > 0.0),
                "`{key}` is a number of seconds above 0"
            );
        }
        ensure!(
            self.chunk_seconds
                .is_none_or(|chunk| chunk >= SHORTEST_CHUNK),
            "`{}` is {SHORTEST_CHUNK} at least",
            word::CHUNK_SECONDS
        );
        ensure!(
            (1..=MOST_CHANNELS).contains(&self.channels),
            "`{}` is 1 or {MOST_CHANNELS}",
            word::CHANNELS
        );
        ensure!(
            BITS_PER_SECOND.contains(&self.bits_per_second),
            "`{}` is {} to {}",
            word::BITS_PER_SECOND,
            BITS_PER_SECOND.start(),
            BITS_PER_SECOND.end()
        );
        ensure!(
            (0.0..1.0).contains(&self.silence_level),
            "`{}` is 0 up to 1",
            word::SILENCE_LEVEL
        );
        let Some(rate) = self.sample_rate_hz else {
            return Ok(());
        };
        ensure!(
            SAMPLE_RATES.contains(&rate),
            "`{}` is {} to {}",
            word::SAMPLE_RATE_HZ,
            SAMPLE_RATES.start(),
            SAMPLE_RATES.end()
        );
        ensure!(
            self.format != Format::Opus || super::OPUS_RATES.contains(&rate),
            "Opus records at a `{}` of {:?}, not {rate}",
            word::SAMPLE_RATE_HZ,
            super::OPUS_RATES
        );
        Ok(())
    }
}
