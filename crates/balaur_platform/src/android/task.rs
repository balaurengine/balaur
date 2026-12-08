//! The game's task behind the others: what Android's own Back does at the
//! root of an app since Android 12, which keeps the activity, not finishes it.

use jni::objects::JValue;
use jni::{jni_sig, jni_str};

/// Move the game's task behind the others (`Activity.moveTaskToBack`), the
/// game and its state kept as they are.
pub(crate) fn move_to_back() {
    let moved = super::with_activity(|env, activity| {
        env.call_method(
            activity,
            jni_str!("moveTaskToBack"),
            jni_sig!("(Z)Z"),
            &[JValue::Bool(true)],
        )?;
        Ok(())
    });
    if let Err(err) = moved {
        tracing::warn!("back: the task stayed in front, {err}");
    }
}
