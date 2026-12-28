//! What a recording is written as, a block at a time as it is heard: Ogg
//! Opus, WAV, or nothing. An hour of speech is fifteen megabytes of Opus, so
//! a recording needs no longest length, and none waits to be encoded at its
//! end.

use opus_pure::{Application, MAX_PACKET_BYTES, OggOpusWriter, OpusEncoder, OpusHead, Signal};

use super::options::{Format, Options};
use super::resample::Resampler;

/// The rates Opus takes; the last is what any other is brought to.
pub(super) const OPUS_RATES: [u32; 5] = [8_000, 12_000, 16_000, 24_000, 48_000];
/// The clock an Opus file counts in, whatever its sound was recorded at.
const CLOCK: u32 = 48_000;
/// Packets a second: the 20 ms each that Opus is at its best with.
const PACKETS: usize = 50;
/// Bytes a page of an Opus file gathers, as `opusenc` does.
const PAGE_BYTES: usize = 4_096;
/// From this many bits a second for each channel there is room for music, and
/// Opus is told to keep it rather than favor speech.
const MUSIC_BITS: u32 = 48_000;

/// What a WAV file's header says of a length nobody knows yet.
const UNKNOWN: u32 = u32::MAX;
/// A WAV file's header, up to its samples.
const WAV_HEADER: usize = 44;

type Result<T> = opus_pure::Result<T>;

/// Bytes of a file, and how much sound they hold.
#[derive(Debug, Default)]
pub(super) struct Part {
    pub(super) bytes: Vec<u8>,
    pub(super) seconds: f64,
}

/// One recording on its way to a file.
pub(crate) struct Encoder {
    rate: u32,
    /// Frames a chunk holds, for a file handed over in parts.
    chunk: Option<usize>,
    resampler: Option<Resampler>,
    /// Interleaved samples at the file's rate that no packet holds yet.
    waiting: Vec<f32>,
    file: File,
}

enum File {
    Opus(Box<Opus>),
    Wav { bytes: Vec<u8>, channels: usize },
    Nothing,
}

struct Opus {
    encoder: OpusEncoder,
    writer: OggOpusWriter<Vec<u8>>,
    packet: Vec<u8>,
    rate: u32,
    channels: usize,
    chunk: usize,
    /// Frames on the page being gathered, and on the pages written.
    gathered: usize,
    written: usize,
}

impl Encoder {
    /// A file as `options` ask, of sound heard at `rate`.
    pub(crate) fn new(options: &Options, rate: u32) -> Result<Self> {
        let channels = usize::from(options.channels);
        let asked = options.sample_rate_hz.unwrap_or(rate);
        let frames_of = |rate: u32| {
            let seconds = options.chunk_seconds?;
            Some((seconds * f64::from(rate)) as usize)
        };
        let (to, file) = match options.format {
            Format::Opus => {
                let to = if OPUS_RATES.contains(&asked) {
                    asked
                } else {
                    CLOCK
                };
                (
                    to,
                    File::Opus(Box::new(Opus::new(options, to, frames_of(to))?)),
                )
            }
            Format::Wav => {
                let bytes = wav_header(asked, options.channels, UNKNOWN);
                (asked, File::Wav { bytes, channels })
            }
            Format::None => (rate, File::Nothing),
        };
        Ok(Self {
            rate: to,
            chunk: frames_of(to),
            resampler: (to != rate).then(|| Resampler::new(rate, to, channels)),
            waiting: Vec::new(),
            file,
        })
    }

    /// Write what was heard next, interleaved.
    pub(crate) fn push(&mut self, samples: &[f32]) -> Result<()> {
        if matches!(self.file, File::Nothing) {
            return Ok(());
        }
        match &mut self.resampler {
            Some(resampler) => resampler.push(samples, &mut self.waiting),
            None => self.waiting.extend_from_slice(samples),
        }
        self.write()
    }

    fn write(&mut self) -> Result<()> {
        match &mut self.file {
            File::Opus(opus) => opus.write(&mut self.waiting),
            File::Wav { bytes, .. } => {
                bytes.extend(self.waiting.drain(..).flat_map(wave));
                Ok(())
            }
            File::Nothing => Ok(()),
        }
    }

    /// The next chunk, once it is whole: every byte since the last one. Always
    /// `None` for a file that is handed over whole.
    pub(super) fn part(&mut self) -> Option<Part> {
        let chunk = self.chunk?;
        let (bytes, frames) = match &mut self.file {
            File::Opus(opus) => opus.part(chunk)?,
            File::Wav { bytes, channels } => {
                let frames = bytes.len() / (*channels * size_of::<i16>());
                if frames < chunk {
                    return None;
                }
                (std::mem::take(bytes), frames)
            }
            File::Nothing => return None,
        };
        let seconds = frames as f64 / f64::from(self.rate);
        Some(Part { bytes, seconds })
    }

    /// End the file: the rest of its bytes.
    pub(crate) fn finish(mut self) -> Result<Vec<u8>> {
        if let Some(resampler) = &mut self.resampler {
            resampler.finish(&mut self.waiting);
        }
        self.write()?;
        match self.file {
            File::Opus(opus) => opus.finish(&self.waiting),
            File::Wav { mut bytes, .. } => {
                // A file handed over whole says its length; one that went out
                // in parts said it had none long ago.
                if self.chunk.is_none() {
                    let samples = u32::try_from(bytes.len() - WAV_HEADER).unwrap_or(UNKNOWN);
                    bytes[4..8].copy_from_slice(&riff_length(samples).to_le_bytes());
                    bytes[40..44].copy_from_slice(&samples.to_le_bytes());
                }
                Ok(bytes)
            }
            File::Nothing => Ok(Vec::new()),
        }
    }
}

impl Opus {
    fn new(options: &Options, rate: u32, chunk: Option<usize>) -> Result<Self> {
        let music = options.bits_per_second >= MUSIC_BITS * u32::from(options.channels);
        let (application, signal) = if music {
            (Application::Audio, None)
        } else {
            // Told apart from music by itself, a held note clicks as Opus
            // changes its mind.
            (Application::Voip, Some(Signal::Voice))
        };
        let channels = usize::from(options.channels);
        let mut encoder = OpusEncoder::new(rate.cast_signed(), channels, application)?;
        encoder.bitrate_bps = options.bits_per_second.cast_signed();
        encoder.signal_type = signal;
        let head = OpusHead::for_encoder(&encoder, rate);
        let writer = OggOpusWriter::new(Vec::new(), head)?;
        Ok(Self {
            encoder,
            writer,
            packet: vec![0; MAX_PACKET_BYTES],
            rate,
            channels,
            chunk: chunk.unwrap_or(usize::MAX),
            gathered: 0,
            written: 0,
        })
    }

    /// Frames in a packet.
    fn frames(&self) -> usize {
        self.rate as usize / PACKETS
    }

    /// Write every whole packet of `waiting`.
    fn write(&mut self, waiting: &mut Vec<f32>) -> Result<()> {
        let block = self.frames() * self.channels;
        let whole = waiting.len() - waiting.len() % block;
        for samples in waiting[..whole].chunks_exact(block) {
            self.packet_of(samples, self.frames())?;
        }
        waiting.drain(..whole);
        Ok(())
    }

    /// One packet, of which `frames` are the sound's.
    fn packet_of(&mut self, samples: &[f32], frames: usize) -> Result<()> {
        let size = self
            .encoder
            .encode(samples, self.frames(), &mut self.packet)?;
        let ticks = frames as u32 * (CLOCK / self.rate);
        // A page ends as the packet after it comes, once it holds its target:
        // a target of one byte ends it at a chunk's end, exactly.
        let before = self.length();
        let whole = self.written + self.gathered >= self.chunk;
        self.writer
            .set_page_target(if whole { 1 } else { PAGE_BYTES });
        self.writer
            .write_packet_with_duration(&self.packet[..size], ticks)?;
        if self.length() > before {
            self.written += std::mem::take(&mut self.gathered);
        }
        self.gathered += frames;
        Ok(())
    }

    /// Bytes written and not yet taken.
    fn length(&self) -> usize {
        self.writer.get_ref().map_or(0, Vec::len)
    }

    fn part(&mut self, chunk: usize) -> Option<(Vec<u8>, usize)> {
        if self.written < chunk {
            return None;
        }
        let bytes = std::mem::take(self.writer.get_mut()?);
        Some((bytes, std::mem::take(&mut self.written)))
    }

    /// The last, partial packet and what the encoder still holds, cut to
    /// where the sound ended.
    fn finish(mut self, tail: &[f32]) -> Result<Vec<u8>> {
        let frames = self.frames();
        let mut left = tail.len() / self.channels + self.encoder.lookahead();
        let mut samples = vec![0.0; frames * self.channels];
        samples[..tail.len()].copy_from_slice(tail);
        while left > 0 {
            let kept = left.min(frames);
            self.packet_of(&samples, kept)?;
            samples.fill(0.0);
            left -= kept;
        }
        self.writer.finish()
    }
}

/// A sample as a WAV file holds it, sixteen bits.
fn wave(sample: f32) -> [u8; 2] {
    let whole = (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round();
    (whole as i16).to_le_bytes()
}

/// The length a WAV file's first four bytes of size say: all after them.
fn riff_length(samples: u32) -> u32 {
    samples.saturating_add(WAV_HEADER as u32 - 8)
}

fn wav_header(rate: u32, channels: u16, samples: u32) -> Vec<u8> {
    const PCM: u16 = 1;
    const BITS: u16 = 16;
    let frame = channels * (BITS / 8);
    let mut out = Vec::with_capacity(WAV_HEADER);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_length(samples).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&u32::from(BITS).to_le_bytes());
    out.extend_from_slice(&PCM.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * u32::from(frame)).to_le_bytes());
    out.extend_from_slice(&frame.to_le_bytes());
    out.extend_from_slice(&BITS.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&samples.to_le_bytes());
    out
}
