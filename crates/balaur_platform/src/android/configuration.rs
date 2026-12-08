//! What the activity's `Configuration` holds that the NDK's does not.

use jni::{jni_sig, jni_str};

/// How much larger than standard the reader asked their text to be, from
/// the activity's `Configuration.fontScale`; `None` when the VM cannot say.
#[must_use]
pub fn font_scale() -> Option<f32> {
    super::with_activity(|env, activity| {
        let resources = env
            .call_method(
                activity,
                jni_str!("getResources"),
                jni_sig!("()Landroid/content/res/Resources;"),
                &[],
            )?
            .l()?;
        let configuration = env
            .call_method(
                &resources,
                jni_str!("getConfiguration"),
                jni_sig!("()Landroid/content/res/Configuration;"),
                &[],
            )?
            .l()?;
        env.get_field(&configuration, jni_str!("fontScale"), jni_sig!("F"))?
            .f()
    })
    .inspect_err(|err| tracing::debug!("font scale: {err}"))
    .ok()
    .filter(|scale| scale.is_finite() && *scale > 0.0)
}
