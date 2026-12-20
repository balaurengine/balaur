//! The window's safe area and the keyboard moving, heard rather than asked
//! every frame: `org.balaur.platform.Insets` in the template's `classes.dex`.

use std::sync::{Mutex, OnceLock, PoisonError};

use jni::objects::{JClass, JValue};
use jni::refs::Global;
use jni::sys::jint;
use jni::{EnvUnowned, NativeMethod, jni_sig, jni_str};

const CLASS: &str = "org.balaur.platform.Insets";

static SHIM: OnceLock<Global<JClass<'static>>> = OnceLock::new();

/// What hears the insets move, set by the first [`listen_insets`].
static HEARD: OnceLock<fn()> = OnceLock::new();

/// What the system last said covers the window.
static COVERED: Mutex<Option<Covered>> = Mutex::new(None);

/// What the system draws over the window, in the window's own pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Covered {
    /// `[left, top, right, bottom]`: its bars and the display's cutout.
    pub bars: [i32; 4],
    /// How far above the bottom bar the keyboard reaches; 0 with it down.
    pub keyboard: i32,
}

/// What covers the window, from Android 15 on, where its content rect leaves
/// the bars out; `None` before, where the content rect says it.
pub fn covered() -> Option<Covered> {
    *COVERED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Call `heard` on the UI thread whenever the window's insets or layout move:
/// the safe area, the keyboard. The first call listens; any later one does
/// nothing, since the window is the process's.
pub fn listen_insets(heard: fn()) {
    if HEARD.set(heard).is_err() {
        return;
    }
    let asked = super::with_activity(|env, activity| {
        // Safety: each takes the JNI environment, the class (a static
        // method) and the arguments its signature says.
        let natives = unsafe {
            [
                NativeMethod::from_raw_parts(
                    jni_str!("moved"),
                    jni_str!("()V"),
                    moved as *mut std::ffi::c_void,
                ),
                NativeMethod::from_raw_parts(
                    jni_str!("covered"),
                    jni_str!("(IIIII)V"),
                    heard_covered as *mut std::ffi::c_void,
                ),
            ]
        };
        // Safety: the natives above point at functions of their signatures.
        let shim = unsafe { super::shim(env, activity, CLASS, &natives, &SHIM)? };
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

extern "system" fn heard_covered<'local>(
    _env: EnvUnowned<'local>,
    _class: JClass<'local>,
    left: jint,
    top: jint,
    right: jint,
    bottom: jint,
    keyboard: jint,
) {
    *COVERED.lock().unwrap_or_else(PoisonError::into_inner) = Some(Covered {
        bars: [left, top, right, bottom],
        keyboard,
    });
}
