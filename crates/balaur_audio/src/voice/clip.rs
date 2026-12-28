//! The clip a script is handed: Ogg Opus, one channel, so ten seconds of
//! speech is some forty kilobytes on the way to a server.

use opus_pure::{Application, OpusEncoder, Signal};

/// Plenty for one voice: past it Opus adds bytes a listener does not hear.
const BITS_PER_SECOND: i32 = 32_000;
/// The rates Opus takes; the last is what any other is brought to.
const RATES: [u32; 5] = [8_000, 12_000, 16_000, 24_000, 48_000];

/// `samples` as an Ogg Opus file. Empty for none, and for a clip Opus
/// refuses, which is logged.
pub(crate) fn encode(samples: Vec<f32>, rate: u32) -> Vec<u8> {
    if samples.is_empty() || rate == 0 {
        return Vec::new();
    }
    let (samples, rate) = if RATES.contains(&rate) {
        (samples, rate)
    } else {
        let to = RATES[RATES.len() - 1];
        (resampled(&samples, rate, to), to)
    };
    let encoded =
        OpusEncoder::new(rate.cast_signed(), 1, Application::Voip).and_then(|mut encoder| {
            encoder.bitrate_bps = BITS_PER_SECOND;
            // Told apart from music by itself, a held note clicks as it changes its mind.
            encoder.signal_type = Some(Signal::Voice);
            encoder.encode_ogg(&samples, Vec::new())
        });
    encoded.unwrap_or_else(|err| {
        tracing::error!("the microphone's clip would not encode: {err}");
        Vec::new()
    })
}

/// `samples` read at another rate, straight lines between them.
fn resampled(samples: &[f32], from: u32, to: u32) -> Vec<f32> {
    let step = f64::from(from) / f64::from(to);
    let count = (samples.len() as f64 / step) as usize;
    let at = |index: usize| {
        samples
            .get(index)
            .or(samples.last())
            .copied()
            .unwrap_or(0.0)
    };
    (0..count)
        .map(|index| {
            let place = index as f64 * step;
            let (whole, part) = (place as usize, place.fract() as f32);
            at(whole) + (at(whole + 1) - at(whole)) * part
        })
        .collect()
}
