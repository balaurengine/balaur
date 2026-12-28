//! Every key a sound file's import settings and `[audio.buses]` spell, for
//! their readers and the script tables alike. One list for the crate, so the
//! two cannot disagree about a spelling. The `sound` and `listener`
//! components spell theirs once, in their structs.

/// A sound file's decoder keys and a bus's, for their readers and the script
/// tables alike.
#[allow(dead_code, reason = "a word's only reader may sit behind a feature")]
pub(crate) mod keys {
    /// A sound file's import keys for its decoder, beside core's own.
    pub(crate) const GAPLESS: &str = "gapless";

    /// What `audio.file_info` answers about a sound file.
    pub(crate) const SECONDS: &str = "seconds";
    pub(crate) const SAMPLE_RATE: &str = "sample_rate";
    pub(crate) const CHANNELS: &str = "channels";

    /// A bus's effects, in `[audio.buses]` and in `audio.bus_effects`.
    pub(crate) const AUTO_GAIN: &str = "auto_gain";
    pub(crate) const AUTO_GAIN_ATTACK_TIME: &str = "auto_gain_attack_time";
    pub(crate) const AUTO_GAIN_FLOOR: &str = "auto_gain_floor";
    pub(crate) const AUTO_GAIN_MAX: &str = "auto_gain_max";
    pub(crate) const AUTO_GAIN_RELEASE_TIME: &str = "auto_gain_release_time";
    pub(crate) const AUTO_GAIN_TARGET: &str = "auto_gain_target";
    pub(crate) const DISTORTION_GAIN: &str = "distortion_gain";
    pub(crate) const DISTORTION_THRESHOLD: &str = "distortion_threshold";
    pub(crate) const HIGH_PASS_HZ: &str = "high_pass_hz";
    pub(crate) const HIGH_PASS_Q: &str = "high_pass_q";
    pub(crate) const LOW_PASS_HZ: &str = "low_pass_hz";
    pub(crate) const LOW_PASS_Q: &str = "low_pass_q";
    pub(crate) const REVERB_LEVEL: &str = "reverb_level";
    pub(crate) const REVERB_TIME: &str = "reverb_time";

    /// A bus's limiter, in `[audio.buses]` and in `audio.bus_limit`.
    pub(crate) const LIMIT: &str = "limit";
    pub(crate) const LIMIT_ATTACK_TIME: &str = "limit_attack_time";
    pub(crate) const LIMIT_KNEE_DB: &str = "limit_knee_db";
    pub(crate) const LIMIT_RELEASE_TIME: &str = "limit_release_time";
    pub(crate) const LIMIT_THRESHOLD_DB: &str = "limit_threshold_db";
}

/// The `[audio]` settings, by path.
pub(crate) mod settings {
    pub(crate) const BUFFER_FRAMES: &str = "audio/buffer_frames";
    pub(crate) const BUSES: &str = "audio/buses";
    pub(crate) const CHANNELS: &str = "audio/channels";
    pub(crate) const DEVICE: &str = "audio/device";
    pub(crate) const DITHER_BITS: &str = "audio/dither_bits";
    pub(crate) const PLAY_WHEN_SILENCED: &str = "audio/play_when_silenced";
    pub(crate) const SAMPLE_RATE_HZ: &str = "audio/sample_rate_hz";

    /// `[microphone]`, which `balaur_export` reads too.
    pub(crate) const MICROPHONE_USAGE: &str = "microphone/usage";
}

#[allow(dead_code, reason = "a word's only reader may sit behind a feature")]
pub(crate) mod words {

    pub(crate) mod general {
        pub(crate) const AUDIO: &str = "audio";
        pub(crate) const MICROPHONE: &str = "microphone";
    }

    /// The names a recording files the crate's answers under.
    pub(crate) mod replay {
        pub(crate) const AUDIO_DEVICE: &str = "audio_device";
        pub(crate) const MICROPHONE: &str = "microphone";
    }

    /// The `microphone` module: its event, what that carries, and what
    /// `start` takes.
    pub(crate) mod microphone {
        pub(crate) const MICROPHONE: &str = "microphone";
        pub(crate) const KIND: &str = "kind";
        pub(crate) const STARTED: &str = "started";
        pub(crate) const CHUNK: &str = "chunk";
        pub(crate) const STOPPED: &str = "stopped";
        pub(crate) const DENIED: &str = "denied";
        pub(crate) const DEVICE_LOST: &str = "device_lost";
        pub(crate) const BYTES: &str = "bytes";
        pub(crate) const TYPE: &str = "type";
        pub(crate) const SECONDS: &str = "seconds";
        pub(crate) const MESSAGE: &str = "message";

        pub(crate) const FORMAT: &str = "format";
        pub(crate) const OPUS: &str = "opus";
        pub(crate) const WAV: &str = "wav";
        pub(crate) const NONE: &str = "none";
        pub(crate) const MAX_SECONDS: &str = "max_seconds";
        pub(crate) const CHUNK_SECONDS: &str = "chunk_seconds";
        pub(crate) const SILENCE_SECONDS: &str = "silence_seconds";
        pub(crate) const SILENCE_LEVEL: &str = "silence_level";
        pub(crate) const CHANNELS: &str = "channels";
        pub(crate) const SAMPLE_RATE_HZ: &str = "sample_rate_hz";
        pub(crate) const BITS_PER_SECOND: &str = "bits_per_second";

        /// `permission`'s answers, beside `DENIED`.
        pub(crate) const GRANTED: &str = "granted";
        pub(crate) const UNASKED: &str = "unasked";
    }
}
