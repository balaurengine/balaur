//! The note in what was heard: YIN (de Cheveigné and Kawahara, 2002), the
//! shortest wait after which the wave looks like itself again.

/// The lowest and the highest note looked for, in hertz: below a bass voice
/// and above a whistled tune's usual range.
const LOWEST_HZ: f32 = 60.0;
const HIGHEST_HZ: f32 = 1_600.0;
/// The wave is thinned to about this rate first, which is plenty for a note.
const THINNED_HZ: u32 = 16_000;
/// How unlike itself a wave may be and still hold a note.
const UNLIKE: f32 = 0.15;
/// Quieter than this there is no note to look for.
const QUIET: f32 = 0.005;

/// How much sound [`of`] looks at, in frames at `rate`.
pub(super) fn window(rate: u32) -> usize {
    (3.0 * rate as f32 / LOWEST_HZ) as usize
}

/// The note `samples` hold, in hertz. `None` for quiet, noise and speech with
/// no voice in it.
pub(super) fn of(samples: &[f32], rate: u32) -> Option<f32> {
    let thin = (rate / THINNED_HZ).max(1) as usize;
    let wave: Vec<f32> = samples
        .chunks_exact(thin)
        .map(|frames| frames.iter().sum::<f32>() / thin as f32)
        .collect();
    let rate = rate as f32 / thin as f32;
    if wave.iter().all(|sample| sample.abs() < QUIET) {
        return None;
    }
    let longest = (rate / LOWEST_HZ) as usize;
    let shortest = ((rate / HIGHEST_HZ) as usize).max(2);
    let compared = wave.len().checked_sub(longest + 1)?;
    if compared < longest {
        return None;
    }
    // How unlike itself the wave is after each wait, against the average of
    // every shorter one.
    let mut sum = 0.0;
    let unlike: Vec<f32> = (0..=longest)
        .map(|wait| {
            let far: f32 = (0..compared)
                .map(|at| (wave[at] - wave[at + wait]).powi(2))
                .sum();
            sum += far;
            if sum > 0.0 {
                far * wait as f32 / sum
            } else {
                1.0
            }
        })
        .collect();
    let mut wait = (shortest..longest).find(|wait| unlike[*wait] < UNLIKE)?;
    while wait + 1 < longest && unlike[wait + 1] < unlike[wait] {
        wait += 1;
    }
    // The lowest point of the curve through it and its two neighbors.
    let (before, here, after) = (unlike[wait - 1], unlike[wait], unlike[wait + 1]);
    let bend = before - 2.0 * here + after;
    let nudge = if bend > 0.0 {
        (0.5 * (before - after) / bend).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    Some(rate / (wait as f32 + nudge))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A voice-like wave: a note and two overtones, the first the louder.
    fn sung(hz: f64, rate: u32) -> Vec<f32> {
        (0..window(rate))
            .map(|at| {
                let turn = at as f64 * hz * std::f64::consts::TAU / f64::from(rate);
                let wave = 0.2 * libm::sin(turn)
                    + 0.3 * libm::sin(2.0 * turn)
                    + 0.1 * libm::sin(3.0 * turn);
                wave as f32
            })
            .collect()
    }

    #[test]
    fn a_sung_note_is_told_within_a_tenth_of_a_semitone() {
        for rate in [16_000, 44_100, 48_000] {
            for hz in [82.4, 110.0, 220.0, 440.0, 880.0] {
                let told = of(&sung(hz, rate), rate).expect("a note");
                let off = 12.0 * libm::log2(f64::from(told) / hz);
                assert!(off.abs() < 0.1, "{told} for {hz} at {rate}");
            }
        }
    }

    #[test]
    fn quiet_and_noise_hold_no_note() {
        assert_eq!(of(&[0.0; 2400], 48_000), None);
        assert_eq!(of(&[], 48_000), None);
        let mut seed = 1_u32;
        let noise: Vec<f32> = (0..2400)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 16) as f32 / 65_536.0 - 0.5
            })
            .collect();
        assert_eq!(of(&noise, 48_000), None);
    }
}
