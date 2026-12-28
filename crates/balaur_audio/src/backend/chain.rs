//! A play's files turned into one rodio source: decoded, mixed with their
//! stems, trimmed, looped, queued and panned. And a bus's mix passed through
//! its effects.

use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use rodio::source::{AutomaticGainControlSettings, SeekError};
use rodio::{ChannelCount, Sample, SampleRate, Source};

use super::live::{self, Echo, Live, PERIOD, Pass, Side};
use crate::bus::{Effects, MAX_AUTO_GAIN_TIME, MAX_REVERB_TIME};
use crate::playback::{Clip, Program};

pub(crate) type Boxed = Box<dyn Source + Send>;

/// A decoder over a file's bytes: rodio's own, or Opus's.
///
/// # Errors
/// When no decoder takes them.
pub(crate) fn decoder(bytes: &Arc<[u8]>, gapless: bool, seekable: bool) -> Result<Boxed> {
    #[cfg(all(feature = "voice", not(target_family = "wasm")))]
    if super::opus::is_opus(bytes) {
        return Ok(Box::new(super::opus::Opus::new(bytes.clone())?));
    }
    Ok(Box::new(
        rodio::Decoder::builder()
            .with_data(Cursor::new(bytes.clone()))
            .with_byte_len(bytes.len() as u64)
            .with_gapless(gapless)
            .with_seekable(seekable)
            .build()?,
    ))
}

/// The same over a clip, with its file's decoder settings.
fn decoder_of(clip: &Clip, seekable: bool) -> Result<Boxed> {
    decoder(&clip.bytes, clip.file.gapless, seekable)
}

/// A source already at its first sample. A Vorbis file's first packet holds none,
/// and its decoder says until the next one that the span it is in is empty: to
/// whatever buffers it, a loop among them, that is a source at its end.
struct Begun<S> {
    first: Option<Sample>,
    rest: S,
}

impl<S: Source> Begun<S> {
    fn new(mut rest: S) -> Self {
        let first = rest.next();
        Self { first, rest }
    }
}

impl<S: Source> Iterator for Begun<S> {
    type Item = Sample;

    fn next(&mut self) -> Option<Sample> {
        self.first.take().or_else(|| self.rest.next())
    }
}

impl<S: Source> Source for Begun<S> {
    fn current_span_len(&self) -> Option<usize> {
        self.rest.current_span_len()
    }

    fn channels(&self) -> ChannelCount {
        self.rest.channels()
    }

    fn sample_rate(&self) -> SampleRate {
        self.rest.sample_rate()
    }

    fn total_duration(&self) -> Option<Duration> {
        self.rest.total_duration()
    }

    fn try_seek(&mut self, to: Duration) -> Result<(), SeekError> {
        self.rest.try_seek(to)?;
        self.first = None;
        Ok(())
    }
}

/// How long a clip plays at speed 1, when its container says: found once
/// per file, however many plays ask.
pub(crate) fn length_of(clip: &Clip) -> Option<f64> {
    *clip.length.get_or_init(|| {
        decoder_of(clip, false)
            .ok()?
            .total_duration()
            .map(|length| length.as_secs_f64())
    })
}

/// A span of seconds rodio can take: negative is none, too long is forever.
fn seconds(value: f64) -> Duration {
    Duration::try_from_secs_f64(value.max(0.0)).unwrap_or(Duration::MAX)
}

/// A clip decoded from `at` seconds in: a jump in its container, or, where the
/// format refuses one, decoded up to it. A play from the start reads the file in
/// order, so only a seek asks the decoder to scan for one.
fn decoded_from(clip: &Clip, at: f64) -> Result<Boxed> {
    let level = clip.file.level;
    if at <= 0.0 {
        return Ok(Box::new(
            Begun::new(decoder_of(clip, false)?).amplify(level),
        ));
    }
    let mut seeking = decoder_of(clip, true)?;
    if seeking.try_seek(seconds(at)).is_ok() {
        return Ok(Box::new(Begun::new(seeking).amplify(level)));
    }
    Ok(Box::new(
        Begun::new(decoder_of(clip, false)?)
            .skip_duration(seconds(at))
            .amplify(level),
    ))
}

/// One file of the program from `at` seconds in: `main` with its stems and
/// its end, or a queued file whole.
fn segment(program: &Program, index: usize, at: f64) -> Result<Boxed> {
    let clip = program.clip(index);
    let stems: &[Clip] = if index == 0 { &program.stems } else { &[] };
    let end = program.end(index, None);
    if program.looped(index) {
        let mut whole = decoded_from(clip, 0.0)?;
        for stem in stems {
            whole = Box::new(whole.mix(decoded_from(stem, 0.0)?));
        }
        let whole: Boxed = match end {
            Some(end) => Box::new(whole.take_duration(seconds(end))),
            None => whole,
        };
        // The first pass starts at `at`; every repeat after it at the loop's
        // own start, so an intro plays once.
        let whole = whole.buffered();
        let (queue, played) = rodio::queue::queue(false);
        queue.append(whole.clone().skip_duration(seconds(at)));
        queue.append(
            whole
                .skip_duration(seconds(f64::from(program.loop_from(index))))
                .repeat_infinite(),
        );
        return Ok(Box::new(played));
    }
    let mut mixed = decoded_from(clip, at)?;
    for stem in stems {
        mixed = Box::new(mixed.mix(decoded_from(stem, at)?));
    }
    Ok(match end {
        Some(end) => Box::new(mixed.take_duration(seconds(end - at))),
        None => mixed,
    })
}

/// Where a play starts: which file, how far into it, and whether this is the
/// play's first start, which is the only one that waits out its `delay` and
/// rises over its `fade_in_time`.
#[derive(Clone, Copy)]
pub(crate) struct From {
    pub index: usize,
    pub at: f64,
    pub fresh: bool,
}

/// The whole program as one source, from `from` on, through its pan.
pub(super) fn source(
    program: &Program,
    from: From,
    live: &Arc<Live>,
    positional: bool,
) -> Result<Boxed> {
    let (queue, files) = rodio::queue::queue(false);
    for index in from.index..program.segments() {
        let at = if index == from.index {
            from.at
        } else {
            f64::from(program.start(index))
        };
        queue.append(segment(program, index, at)?);
    }
    let placed: Boxed = if positional {
        Box::new(live::spread(files, live))
    } else {
        live::balance(Box::new(files), live)
    };
    let faded: Boxed = if from.fresh && program.fade_in_time > 0.0 {
        Box::new(placed.fade_in(seconds(f64::from(program.fade_in_time))))
    } else {
        placed
    };
    Ok(if from.fresh && program.delay > 0.0 {
        Box::new(faded.delay(seconds(f64::from(program.delay))))
    } else {
        faded
    })
}

/// A bus's mix through automatic gain control, the two filters, the
/// distortion and the reverb, in that order: the level is evened out before
/// anything shapes it, and the echo carries what the rest made.
///
/// Built once, when the device opens. Gain control and the reverb join only
/// when on, as each holds state of its own; the filters and the distortion
/// read `live` as they play, and hand the mix through untouched while off.
pub(super) fn effects(source: Boxed, effects: &Effects, live: &Arc<Live>) -> Boxed {
    let levelled: Boxed = if effects.auto_gain.on {
        let agc = &effects.auto_gain;
        let settings = AutomaticGainControlSettings {
            target_level: agc.target,
            attack_time: seconds(f64::from(agc.attack_time)),
            release_time: seconds(f64::from(agc.release_time)),
            absolute_max_gain: agc.max,
        };
        let live = live.clone();
        Box::new(
            source
                .automatic_gain_control(settings)
                .periodic_access(PERIOD, move |agc| {
                    use std::sync::atomic::Ordering::Relaxed;
                    let rate = agc.sample_rate().get() as f32;
                    agc.set_enabled(live.auto_gain_on.load(Relaxed));
                    agc.set_floor(Some(live.auto_gain_floor.get()));
                    agc.get_target_level()
                        .store(live.auto_gain_target.get(), Relaxed);
                    agc.get_absolute_max_gain()
                        .store(live.auto_gain_max.get(), Relaxed);
                    agc.get_attack_coeff()
                        .store(coefficient(live.auto_gain_attack_time.get(), rate), Relaxed);
                    agc.get_release_coeff().store(
                        coefficient(live.auto_gain_release_time.get(), rate),
                        Relaxed,
                    );
                }),
        )
    } else {
        source
    };
    let filtered = Pass::new(Pass::new(levelled, live, Side::Low), live, Side::High);
    let distorted = {
        let live = live.clone();
        filtered
            .distortion(1.0, f32::MAX)
            .periodic_access(PERIOD, move |distortion| {
                let threshold = live.distortion_threshold.get();
                if threshold > 0.0 {
                    distortion.set_gain(live.distortion_gain.get());
                    distortion.set_threshold(threshold);
                } else {
                    distortion.set_gain(1.0);
                    distortion.set_threshold(f32::MAX);
                }
            })
    };
    if effects.reverb_time <= 0.0 {
        return Box::new(distorted);
    }
    let trail = effects.reverb_time.min(MAX_REVERB_TIME);
    Box::new(Echo::new(distorted, seconds(f64::from(trail)), live))
}

/// The smoothing coefficient automatic gain control keeps for a time
/// constant: rodio's `duration_to_coefficient`, which it does not export.
fn coefficient(seconds: f32, rate: f32) -> f32 {
    let seconds = seconds.clamp(0.0, MAX_AUTO_GAIN_TIME);
    libm::expf(-1.0 / (seconds * rate))
}

#[cfg(test)]
#[cfg(feature = "vorbis")]
mod tests {
    use super::*;
    use crate::FileSettings;

    /// Half a second of a 440 Hz tone, 22050 samples a second, in Ogg Vorbis.
    const TONE: &[u8] = include_bytes!("../../tests/fixtures/tone.ogg");
    const LENGTH: usize = 11025;

    fn tone() -> Clip {
        Clip::new(TONE.to_vec(), FileSettings::default())
    }

    /// The loudest sample of each stretch of a file's length, on one channel.
    fn passes(program: &Program, at: f64, count: usize) -> Vec<f32> {
        let from = From {
            index: 0,
            at,
            fresh: false,
        };
        let live = Arc::new(Live::of_sound([1.0, 1.0]));
        let made = source(program, from, &live, false).unwrap();
        let channels = usize::from(made.channels().get());
        let samples: Vec<f32> = made.step_by(channels).take(LENGTH * count).collect();
        samples
            .chunks(LENGTH)
            .map(|pass| pass.iter().fold(0.0_f32, |peak, s| peak.max(s.abs())))
            .collect()
    }

    #[test]
    fn a_vorbis_file_is_heard_once_when_it_does_not_loop() {
        let heard = passes(&Program::new(tone()), 0.0, 3);
        assert!(heard[0] > 0.2, "{heard:?}");
        assert!(heard.len() <= 2, "it plays on after its end: {heard:?}");
    }

    #[test]
    fn a_looped_vorbis_file_is_heard_on_every_pass() {
        let mut program = Program::new(tone());
        program.looped = true;
        for at in [0.0, 0.2] {
            let heard = passes(&program, at, 4);
            assert_eq!(heard.len(), 4, "from {at}");
            assert!(heard.iter().all(|peak| *peak > 0.2), "from {at}: {heard:?}");
        }
    }

    #[test]
    fn a_looped_vorbis_file_with_a_stem_and_an_end_is_heard() {
        let mut program = Program::new(tone());
        program.looped = true;
        program.stems.push(tone());
        program.end_time = 0.25;
        let heard = passes(&program, 0.0, 3);
        assert!(
            heard.len() == 3 && heard.iter().all(|peak| *peak > 0.4),
            "{heard:?}"
        );
    }
}
