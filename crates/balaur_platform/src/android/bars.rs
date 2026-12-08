//! The status and navigation bars' icons, and the status bar hidden:
//! `org.balaur.platform.SystemBars` in the template's `classes.dex`.

use std::sync::OnceLock;

use jni::objects::{JClass, JValue};
use jni::refs::Global;
use jni::{jni_sig, jni_str};

const CLASS: &str = "org.balaur.platform.SystemBars";

static SHIM: OnceLock<Global<JClass<'static>>> = OnceLock::new();

/// Dark icons over a light page when `light_page`, light ones otherwise, and
/// the status bar hidden or shown. Applied on the UI thread, after this returns.
pub fn set_system_bars(light_page: bool, hidden: bool) {
    let asked = super::with_activity(|env, activity| {
        // SAFETY: the shim registers no natives.
        let shim = unsafe { super::shim(env, activity, CLASS, &[], &SHIM)? };
        env.call_static_method(
            shim,
            jni_str!("set"),
            jni_sig!("(Landroid/app/Activity;ZZ)V"),
            &[
                JValue::Object(activity),
                JValue::Bool(light_page),
                JValue::Bool(hidden),
            ],
        )?;
        Ok(())
    });
    if let Err(err) = asked {
        tracing::debug!("system bars: {err}");
    }
}
