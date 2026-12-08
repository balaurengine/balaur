//! The window's safe area and the keyboard moving, heard rather than asked
//! every frame: `org.balaur.platform.Insets` in the template's `classes.dex`.

use std::sync::OnceLock;

use jni::objects::{JClass, JValue};
use jni::refs::Global;
use jni::{EnvUnowned, NativeMethod, jni_sig, jni_str};

const CLASS: &str = "org.balaur.platform.Insets";

static SHIM: OnceLock<Global<JClass<'static>>> = OnceLock::new();

/// What hears the insets move, set by the first [`listen_insets`].
static HEARD: OnceLock<fn()> = OnceLock::new();

/// Call `heard` on the UI thread whenever the window's insets or layout move:
/// the safe area, the keyboard. The first call listens; any later one does
/// nothing, since the window is the process's.
pub fn listen_insets(heard: fn()) {
    if HEARD.set(heard).is_err() {
        return;
    }
    let asked = super::with_activity(|env, activity| {
        // Safety: `moved` takes the JNI environment and the class (a static
        // method of no arguments), as its signature says.
        let native = unsafe {
            NativeMethod::from_raw_parts(
                jni_str!("moved"),
                jni_str!("()V"),
                moved as *mut std::ffi::c_void,
            )
        };
        // Safety: the one native above points at a function of its signature.
        let shim = unsafe { super::shim(env, activity, CLASS, &[native], &SHIM)? };
        env.call_static_method(
            shim,
            jni_str!("listen"),
            jni_sig!("(Landroid/app/Activity;)V"),
            &[JValue::Object(activity)],
        )?;
        Ok(())
    });
    if let Err(err) = asked {
        tracing::debug!("insets: listening: {err}");
    }
}

extern "system" fn moved<'local>(_env: EnvUnowned<'local>, _class: JClass<'local>) {
    if let Some(heard) = HEARD.get() {
        heard();
    }
}
