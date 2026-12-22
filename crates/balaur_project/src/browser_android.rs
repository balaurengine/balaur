//! Android's browser: a page the game opens goes to one even where the page's
//! address is a link into the game (`[android] app_links`), which a plain
//! `ACTION_VIEW` would hand straight back to it.

use jni::objects::{JObject, JValue};
use jni::{Env, JavaVM, jni_sig, jni_str};

const ACTION_VIEW: &str = "android.intent.action.VIEW";
const CATEGORY_BROWSABLE: &str = "android.intent.category.BROWSABLE";
/// `Intent.FLAG_ACTIVITY_NEW_TASK`: the context may be the application's.
const NEW_TASK: i32 = 0x1000_0000;
/// An address with no host, which a browser's filter alone matches.
const ANY_PAGE: &str = "https:";
const WEB: [&str; 2] = ["http://", "https://"];

/// Open `url`: a web page in the default browser, a `mailto:` in whatever
/// writes mail.
///
/// # Errors
/// When no activity is there yet, or no app on the device opens it.
pub(crate) fn open(url: &str) -> jni::errors::Result<()> {
    let context = ndk_context::android_context();
    if context.vm().is_null() || context.context().is_null() {
        return Err(jni::errors::Error::NullPtr("the context"));
    }
    // Safety: ndk-context's VM pointer is the process's, checked non-null.
    let vm = unsafe { JavaVM::from_raw(context.vm().cast()) };
    vm.attach_current_thread(|env| {
        let page = view(env, url)?;
        if WEB.iter().any(|scheme| url.starts_with(scheme)) {
            let browser = view(env, ANY_PAGE)?;
            let browsable = env.new_string(CATEGORY_BROWSABLE)?;
            env.call_method(
                &browser,
                jni_str!("addCategory"),
                jni_sig!("(Ljava/lang/String;)Landroid/content/Intent;"),
                &[JValue::Object(&browsable)],
            )?;
            env.call_method(
                &page,
                jni_str!("setSelector"),
                jni_sig!("(Landroid/content/Intent;)V"),
                &[JValue::Object(&browser)],
            )?;
        }
        env.call_method(
            &page,
            jni_str!("addFlags"),
            jni_sig!("(I)Landroid/content/Intent;"),
            &[JValue::Int(NEW_TASK)],
        )?;
        // Safety: ndk-context's context is a global reference kept for the
        // process, checked non-null; this never deletes it.
        let from = unsafe { JObject::from_raw(env, context.context().cast()) };
        env.call_method(
            &from,
            jni_str!("startActivity"),
            jni_sig!("(Landroid/content/Intent;)V"),
            &[JValue::Object(&page)],
        )?;
        Ok(())
    })
}

/// An `ACTION_VIEW` intent on `url`.
fn view<'local>(env: &mut Env<'local>, url: &str) -> jni::errors::Result<JObject<'local>> {
    let url = env.new_string(url)?;
    let uri = env
        .call_static_method(
            jni_str!("android/net/Uri"),
            jni_str!("parse"),
            jni_sig!("(Ljava/lang/String;)Landroid/net/Uri;"),
            &[JValue::Object(&url)],
        )?
        .l()?;
    let action = env.new_string(ACTION_VIEW)?;
    env.new_object(
        jni_str!("android/content/Intent"),
        jni_sig!("(Ljava/lang/String;Landroid/net/Uri;)V"),
        &[JValue::Object(&action), JValue::Object(&uri)],
    )
}
