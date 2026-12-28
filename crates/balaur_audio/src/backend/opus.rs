//! Ogg Opus files, which rodio's own decoders do not take: what the
//! microphone records in.

use std::io::Cursor;
use std::num::NonZero;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, bail};
use opus_pure::{MAX_PACKET_SAMPLES, OggOpusReader, OggPacket, OpusDecoder, Trim};
use rodio::source::SeekError;
use rodio::{ChannelCount, Sample, SampleRate, Source};

/// The rate Opus is decoded at, whatever it was recorded at.
const RATE: u32 = 48_000;
/// An Ogg page's first bytes, and an Opus file's just after its header.
const PAGE: &[u8] = b"OggS";
const HEAD: &[u8] = b"OpusHead";
/// Where in a page its clock is: samples at `RATE` up to its end.
const PAGE_CLOCK: std::ops::Range<usize> = 6..14;

/// Whether `bytes` are an Ogg Opus file: a Vorbis one starts the same way.
pub(super) fn is_opus(bytes: &[u8]) -> bool {
    let start = &bytes[..bytes.len().min(64)];
    start.starts_with(PAGE) && start.windows(HEAD.len()).any(|at| at == HEAD)
}

/// An Ogg Opus file decoded a packet at a time.
pub(super) struct Opus {
    reader: OggOpusReader<Cursor<Arc<[u8]>>>,
    decoder: OpusDecoder,
    trim: Trim,
    packet: OggPacket,
    channels: ChannelCount,
    length: Option<Duration>,
    /// One packet's samples, and what of them is still to play.
    samples: Vec<Sample>,
    left: std::ops::Range<usize>,
}

impl Opus {
    pub(super) fn new(bytes: Arc<[u8]>) -> Result<Self> {
        let end = last_clock(&bytes);
        let reader = OggOpusReader::new(Cursor::new(bytes))?;
        let head = reader.head();
        let Some(channels) = NonZero::new(u16::from(head.channel_count)) else {
            bail!("an Opus file with no channel");
        };
        let count = usize::from(channels.get());
        let skipped = u64::from(head.pre_skip);
        Ok(Self {
            decoder: head.decoder(RATE.cast_signed())?,
            trim: Trim::new(head, RATE.cast_signed(), count)?,
            packet: OggPacket::default(),
            channels,
            length: end.map(|end| {
                Duration::from_secs_f64(end.saturating_sub(skipped) as f64 / f64::from(RATE))
            }),
            samples: vec![0.0; MAX_PACKET_SAMPLES * count],
            left: 0..0,
            reader,
        })
    }

    /// Decode packets until one holds a sample to play. False at the end, and
    /// at a packet that will not decode, which ends the file there.
    fn refill(&mut self) -> bool {
        let count = usize::from(self.channels.get());
        while self.left.is_empty() {
            if !matches!(self.reader.read_packet_into(&mut self.packet), Ok(true)) {
                return false;
            }
            let decoded =
                self.decoder
                    .decode(&self.packet.data, MAX_PACKET_SAMPLES, &mut self.samples);
            let Ok(decoded) = decoded else {
                return false;
            };
            self.left = self.trim.keep_range(&self.packet, decoded * count);
        }
        true
    }
}

/// The clock of the file's last page, which is where its sound ends.
fn last_clock(bytes: &[u8]) -> Option<u64> {
    let page = bytes.windows(PAGE.len()).rposition(|at| at == PAGE)?;
    let clock = bytes.get(page..)?.get(PAGE_CLOCK)?;
    Some(u64::from_le_bytes(clock.try_into().ok()?))
}

impl Iterator for Opus {
    type Item = Sample;

    fn next(&mut self) -> Option<Sample> {
        if self.left.is_empty() && !self.refill() {
            return None;
        }
        self.left.next().map(|at| self.samples[at])
    }
}

impl Source for Opus {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> ChannelCount {
        self.channels
    }

    fn sample_rate(&self) -> SampleRate {
        const { NonZero::new(RATE).expect("Opus decodes at 48 kHz") }
    }

    fn total_duration(&self) -> Option<Duration> {
        self.length
    }

    /// Refused: the caller decodes up to the place instead.
    fn try_seek(&mut self, _: Duration) -> Result<(), SeekError> {
        Err(SeekError::NotSupported {
            underlying_source: "Ogg Opus",
        })
    }
}

#[cfg(test)]
#[cfg(feature = "microphone")]
mod tests {
    use super::*;
    use crate::microphone::{Encoder, Options};

    fn encode(samples: &[f32], rate: u32) -> Vec<u8> {
        let mut encoder = Encoder::new(&Options::default(), rate).unwrap();
        encoder.push(samples).unwrap();
        encoder.finish().unwrap()
    }

    fn tone(seconds: f64, rate: u32) -> Vec<f32> {
        let count = (seconds * f64::from(rate)) as u32;
        (0..count)
            .map(|at| {
                let turn = 440.0 * f64::from(at) / f64::from(rate);
                (0.5 * libm::sin(turn * std::f64::consts::TAU)) as f32
            })
            .collect()
    }

    /// The middle of a clip, past where the codec settles.
    fn middle(samples: &[f32]) -> f32 {
        let third = samples.len() / 3;
        let part = &samples[third..third * 2];
        part.iter().fold(0.0, |peak, sample| sample.abs().max(peak))
    }

    #[test]
    fn a_clip_plays_back_as_long_and_as_loud_as_it_was_said() {
        // A rate Opus takes, one it does not, and a headset's.
        for rate in [48_000, 44_100, 16_000] {
            let clip: Arc<[u8]> = encode(&tone(1.0, rate), rate).into();
            assert!(is_opus(&clip));
            let made = Opus::new(clip).unwrap();
            let told = made.total_duration().unwrap().as_secs_f64();
            assert_eq!(made.channels().get(), 1);
            let samples: Vec<f32> = made.collect();
            let length = samples.len() as f64 / f64::from(RATE);
            assert!((length - 1.0).abs() < 0.001, "{length} s at {rate} Hz");
            assert!((told - length).abs() < 0.001, "told {told}, plays {length}");
            let peak = middle(&samples);
            assert!((0.4..0.6).contains(&peak), "{peak} at {rate} Hz");
        }
    }

    #[test]
    fn a_vorbis_file_is_left_to_its_own_decoder() {
        let tone = include_bytes!("../../tests/fixtures/tone.ogg");
        assert!(!is_opus(tone));
        assert!(!is_opus(b"OggS"));
        assert!(!is_opus(b""));
    }

    #[test]
    fn a_file_cut_short_ends_rather_than_failing() {
        let clip = encode(&tone(1.0, RATE), RATE);
        let cut: Arc<[u8]> = clip[..clip.len() / 2].into();
        if let Ok(made) = Opus::new(cut) {
            assert!(made.count() <= RATE as usize);
        }
    }
}
