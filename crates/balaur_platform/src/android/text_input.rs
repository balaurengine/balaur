//! The keyboard a field asks for, through a view that adopts an
//! `InputConnection`: `org.balaur.platform.TextInput` in the template's
//! `classes.dex`. NativeActivity takes key events only, so without it a
//! keyboard cannot compose, label its Return key or fill anything in.

use std::sync::{Mutex, OnceLock, PoisonError};

use jni::objects::{JClass, JString, JValue};
use jni::refs::Global;
use jni::sys::jint;
use jni::{EnvUnowned, NativeMethod, jni_sig, jni_str};

const CLASS: &str = "org.balaur.platform.TextInput";

static SHIM: OnceLock<Global<JClass<'static>>> = OnceLock::new();

/// What the keyboard did since the game last asked, in order.
static EDITS: Mutex<Vec<TextEdit>> = Mutex::new(Vec::new());

/// One thing the keyboard did to the field it types into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextEdit {
    /// Text typed with nothing being composed.
    Text(String),
    /// What was being composed, settled as this text.
    Commit(String),
    /// What is being composed so far, shown in place; empty drops it.
    Compose(String),
    Backspace,
    Delete,
    /// Return, whatever its label says.
    Enter,
}

/// Raise the keyboard for a field holding `input` (`text`, `email`,
/// `password`, as a scene writes it), its Return key labelled `enter`.
pub fn show_keyboard(input: &str, enter: &str, multiline: bool) {
    let asked = super::with_activity(|env, activity| {
        let shim = shim(env, activity)?;
        let input = env.new_string(input)?;
        let enter = env.new_string(enter)?;
        env.call_static_method(
            shim,
            jni_str!("show"),
            jni_sig!("(Landroid/app/Activity;Ljava/lang/String;Ljava/lang/String;Z)V"),
            &[
                JValue::Object(activity),
                JValue::Object(&input),
                JValue::Object(&enter),
                JValue::Bool(multiline),
            ],
        )?;
        Ok(())
    });
    if let Err(err) = asked {
        tracing::debug!("text input: showing: {err}");
    }
}

/// Put the keyboard away.
pub fn hide_keyboard() {
    let asked = super::with_activity(|env, activity| {
        let shim = shim(env, activity)?;
        env.call_static_method(
            shim,
            jni_str!("hide"),
            jni_sig!("(Landroid/app/Activity;)V"),
            &[JValue::Object(activity)],
        )?;
        Ok(())
    });
    if let Err(err) = asked {
        tracing::debug!("text input: hiding: {err}");
    }
}

/// What the keyboard did since the last call, in order.
pub fn take_text_edits() -> Vec<TextEdit> {
    std::mem::take(&mut *EDITS.lock().unwrap_or_else(PoisonError::into_inner))
}

fn shim<'cache>(
    env: &mut jni::Env<'_>,
    activity: &jni::objects::JObject<'_>,
) -> jni::errors::Result<&'cache Global<JClass<'static>>> {
    // Safety: `typed` takes the JNI environment, the class (a static
    // method), an int and a string, as its signature says.
    let native = unsafe {
        NativeMethod::from_raw_parts(
            jni_str!("typed"),
            jni_str!("(ILjava/lang/String;)V"),
            typed as *mut std::ffi::c_void,
        )
    };
    // Safety: the one native above points at a function of its signature.
    unsafe { super::shim(env, activity, CLASS, &[native], &SHIM) }
}

/// The shim's `what` codes, as `TextInput.java` numbers them.
const TEXT: jint = 0;
const COMMIT: jint = 1;
const COMPOSE: jint = 2;
const BACKSPACE: jint = 3;
const DELETE: jint = 4;
const ENTER: jint = 5;

extern "system" fn typed<'local>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    what: jint,
    text: JString<'local>,
) {
    env.with_env(|env| -> jni::errors::Result<()> {
        let text = if text.is_null() {
            None
        } else {
            Some(text.try_to_string(env)?)
        };
        let mut composing = COMPOSING.lock().unwrap_or_else(PoisonError::into_inner);
        let edit = match what {
            TEXT => TextEdit::Text(text.unwrap_or_default()),
            // Settled as given, or as it stood when none is given.
            COMMIT => TextEdit::Commit(text.unwrap_or_else(|| std::mem::take(&mut *composing))),
            COMPOSE => {
                let text = text.unwrap_or_default();
                composing.clone_from(&text);
                TextEdit::Compose(text)
            }
            BACKSPACE => TextEdit::Backspace,
            DELETE => TextEdit::Delete,
            ENTER => TextEdit::Enter,
            _ => return Ok(()),
        };
        if matches!(edit, TextEdit::Commit(_)) {
            composing.clear();
        }
        EDITS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(edit);
        Ok(())
    })
    .resolve::<jni::errors::LogErrorAndDefault>();
    balaur_core::wake::wake();
}

/// What is being composed, which a composition settled with no text settles as.
static COMPOSING: Mutex<String> = Mutex::new(String::new());
