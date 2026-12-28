//! The question for the microphone: `org.balaur.platform.Microphone` in the
//! template's `classes.dex` (`java/`), asked for `microphone.start`.

use std::sync::{Mutex, OnceLock, PoisonError};

use jni::objects::{JClass, JObject, JValue};
use jni::refs::Global;
use jni::sys::jboolean;
use jni::{Env, EnvUnowned, NativeMethod, jni_sig, jni_str};

const CLASS: &str = "org.balaur.platform.Microphone";

type Answer = Box<dyn FnOnce(bool) + Send>;

/// The shim, loaded and its native method registered once.
static SHIM: OnceLock<Global<JClass<'static>>> = OnceLock::new();

/// Whoever waits for the person. One question answers them all.
static WAITING: Mutex<Vec<Answer>> = Mutex::new(Vec::new());

/// Ask for `RECORD_AUDIO` and call `answer` once with what the person said,
/// from any thread: at once when they said yes before, and no in a game whose
/// manifest does not declare it.
pub fn ask_microphone(answer: impl FnOnce(bool) + Send + 'static) {
    waiting().push(Box::new(answer));
    let asked = super::with_activity(|env, activity| {
        let shim = load(env, activity)?;
        env.call_static_method(
            shim,
            jni_str!("request"),
            jni_sig!("(Landroid/app/Activity;)V"),
            &[JValue::Object(activity)],
        )?;
        Ok(())
    });
    if let Err(err) = asked {
        tracing::error!("asking for the microphone: {err}");
        tell(false);
    }
}

/// Whether the person said yes to `RECORD_AUDIO`, asking nobody.
pub fn microphone_allowed() -> bool {
    const GRANTED: i32 = 0;
    let told = super::with_activity(|env, activity| {
        let name = env.new_string("android.permission.RECORD_AUDIO")?;
        env.call_method(
            activity,
            jni_str!("checkSelfPermission"),
            jni_sig!("(Ljava/lang/String;)I"),
            &[JValue::Object(&name)],
        )?
        .i()
    });
    told.is_ok_and(|told| told == GRANTED)
}

fn waiting() -> std::sync::MutexGuard<'static, Vec<Answer>> {
    WAITING.lock().unwrap_or_else(PoisonError::into_inner)
}

fn tell(allowed: bool) {
    // Taken first: an answer may ask again.
    let waiting = std::mem::take(&mut *waiting());
    for answer in waiting {
        answer(allowed);
    }
}

fn load<'cache>(
    env: &mut Env<'_>,
    activity: &JObject<'_>,
) -> jni::errors::Result<&'cache Global<JClass<'static>>> {
    // Safety: `answered` takes the JNI environment, the class (a static method)
    // and a boolean, as its signature says.
    let native = unsafe {
        NativeMethod::from_raw_parts(
            jni_str!("answered"),
            jni_str!("(Z)V"),
            answered as *mut std::ffi::c_void,
        )
    };
    // Safety: as above.
    unsafe { super::shim(env, activity, CLASS, &[native], &SHIM) }
}

extern "system" fn answered<'local>(
    _env: EnvUnowned<'local>,
    _class: JClass<'local>,
    allowed: jboolean,
) {
    tell(allowed);
}
