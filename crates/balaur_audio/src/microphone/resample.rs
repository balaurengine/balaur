//! Sound brought from one rate to another as it arrives, through a windowed
//! sinc: a plain straight line between samples would fold what the lower rate
//! cannot hold back into the voice, which a speech recognizer hears.

use std::f64::consts::PI;

/// Zero crossings of the sinc on each side.
const CROSSINGS: f64 = 16.0;
/// How much of the lower rate's band is kept: the rest is the filter's slope.
const KEPT: f64 = 0.94;
/// Weights worked out per input frame, straight lines between them.
const FINE: usize = 256;

pub(super) struct Resampler {
    channels: usize,
    /// Input frames one output frame moves by.
    step: f64,
    /// Input frames the filter reaches on each side.
    reach: usize,
    /// The filter's one side, `FINE` weights a frame.
    weights: Vec<f32>,
    /// Interleaved input still in reach, silence before the first of it.
    held: Vec<f32>,
    /// The next output's place in `held`, in frames.
    place: f64,
    heard: usize,
    made: usize,
}

impl Resampler {
    pub(super) fn new(from: u32, to: u32, channels: usize) -> Self {
        let step = f64::from(from) / f64::from(to);
        let band = KEPT / step.max(1.0);
        let width = CROSSINGS / band;
        let reach = width.ceil() as usize + 1;
        let weights = (0..=reach * FINE)
            .map(|at| weight(at as f64 / FINE as f64, band, width))
            .collect();
        Self {
            channels,
            step,
            reach,
            weights,
            held: vec![0.0; reach * channels],
            place: reach as f64,
            heard: 0,
            made: 0,
        }
    }

    /// Take `samples`, interleaved, and add to `out` what they complete.
    pub(super) fn push(&mut self, samples: &[f32], out: &mut Vec<f32>) {
        self.heard += samples.len() / self.channels;
        self.held.extend_from_slice(samples);
        self.make(usize::MAX, out);
        // The filter reaches back this far for the next output.
        let passed = (self.place as usize).saturating_sub(self.reach);
        self.held.drain(..passed * self.channels);
        self.place -= passed as f64;
    }

    /// The end of the sound: what the filter still held, to its exact length.
    pub(super) fn finish(&mut self, out: &mut Vec<f32>) {
        let whole = (self.heard as f64 / self.step).round() as usize;
        let silence = (self.reach + self.step.ceil() as usize + 1) * self.channels;
        self.held.extend(std::iter::repeat_n(0.0, silence));
        self.make(whole, out);
    }

    /// Every output frame whose whole reach is held, up to `most` in all.
    fn make(&mut self, most: usize, out: &mut Vec<f32>) {
        let frames = self.held.len() / self.channels;
        while self.made < most && self.place as usize + self.reach < frames {
            let nearest = self.place as usize;
            for channel in 0..self.channels {
                let mut sum = 0.0;
                for frame in nearest + 1 - self.reach..=nearest + self.reach {
                    let away = (frame as f64 - self.place).abs();
                    sum += self.held[frame * self.channels + channel] * self.at(away);
                }
                out.push(sum);
            }
            self.made += 1;
            self.place += self.step;
        }
    }

    fn at(&self, away: f64) -> f32 {
        let place = away * FINE as f64;
        let (whole, part) = (place as usize, place.fract() as f32);
        let Some([near, far]) = self.weights.get(whole..whole + 2) else {
            return 0.0;
        };
        near + (far - near) * part
    }
}

/// The filter `away` frames from its middle.
fn weight(away: f64, band: f64, width: f64) -> f32 {
    if away >= width {
        return 0.0;
    }
    let turn = PI * band * away;
    let sinc = if turn < 1e-9 {
        1.0
    } else {
        libm::sin(turn) / turn
    };
    let window = 0.5 + 0.5 * libm::cos(PI * away / width);
    (band * sinc * window) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f64, rate: u32, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|at| (0.5 * libm::sin(at as f64 * hz * 2.0 * PI / f64::from(rate))) as f32)
            .collect()
    }

    fn brought(samples: &[f32], from: u32, to: u32, part: usize) -> Vec<f32> {
        let mut resampler = Resampler::new(from, to, 1);
        let mut out = Vec::new();
        for part in samples.chunks(part) {
            resampler.push(part, &mut out);
        }
        resampler.finish(&mut out);
        out
    }

    fn peak(samples: &[f32]) -> f32 {
        let edge = samples.len() / 8;
        let middle = &samples[edge..samples.len() - edge];
        middle.iter().fold(0.0, |peak, at| at.abs().max(peak))
    }

    #[test]
    fn a_tone_keeps_its_length_loudness_and_shape() {
        for (from, to) in [(44_100, 48_000), (48_000, 16_000), (16_000, 48_000)] {
            let out = brought(&tone(440.0, from, from as usize), from, to, 441);
            assert_eq!(out.len(), to as usize, "{from} to {to}");
            let same = tone(440.0, to, to as usize);
            let edge = out.len() / 8;
            for at in edge..out.len() - edge {
                assert!((out[at] - same[at]).abs() < 0.005, "{from} to {to} at {at}");
            }
        }
    }

    #[test]
    fn what_the_lower_rate_cannot_hold_is_gone_rather_than_folded_back() {
        // 11 kHz at 16 kHz would come back as 5 kHz.
        let out = brought(&tone(11_000.0, 48_000, 48_000), 48_000, 16_000, 480);
        assert!(peak(&out) < 0.002, "{}", peak(&out));
    }

    #[test]
    fn how_it_was_cut_up_changes_nothing() {
        let samples = tone(300.0, 44_100, 10_000);
        let whole = brought(&samples, 44_100, 16_000, 10_000);
        assert_eq!(whole, brought(&samples, 44_100, 16_000, 37));
    }
}
