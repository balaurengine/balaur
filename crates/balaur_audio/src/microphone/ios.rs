//! The audio session on iOS, which lets the app record only while a
//! microphone is open and is given back as it was.

use objc2::rc::Retained;
use objc2_avf_audio::{
    AVAudioSession, AVAudioSessionCategory, AVAudioSessionCategoryOptions,
    AVAudioSessionCategoryPlayAndRecord,
};

/// The app's audio session while it records. Dropped, it is what it was.
pub(super) struct Session {
    category: Retained<AVAudioSessionCategory>,
    options: AVAudioSessionCategoryOptions,
}

// SAFETY: an immutable string and a number; the shared session takes calls
// from any thread.
unsafe impl Send for Session {}

impl Session {
    /// Let the session record, and keep the game heard: from the speaker
    /// rather than the earpiece, and from a headset in the quality it plays
    /// music in, which leaves the voice to the phone's own microphone.
    pub(super) fn record() -> Result<Self, String> {
        // SAFETY: a constant the framework exports, read once it is linked.
        let Some(recording) = (unsafe { AVAudioSessionCategoryPlayAndRecord }) else {
            return Err("this system has no recording audio category".into());
        };
        let options = AVAudioSessionCategoryOptions::DefaultToSpeaker
            | objc2_avf_audio::AVAudioSessionCategoryOptions::AllowBluetoothA2DP;
        // SAFETY: the shared session takes calls from any thread, and the
        // category and its options are ones it knows.
        unsafe {
            let session = AVAudioSession::sharedInstance();
            let before = Self {
                category: session.category(),
                options: session.categoryOptions(),
            };
            session
                .setCategory_withOptions_error(recording, options)
                .and_then(|()| session.setActive_error(true))
                .map_err(|err| err.to_string())?;
            Ok(before)
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: as in `record`; these are what the session itself answered.
        let restored = unsafe {
            AVAudioSession::sharedInstance()
                .setCategory_withOptions_error(&self.category, self.options)
        };
        if let Err(err) = restored {
            tracing::warn!("the audio session would not go back to playing: {err}");
        }
    }
}
