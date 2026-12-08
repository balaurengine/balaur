//! Whether the device has a network: `org.balaur.platform.Connectivity` in the
//! template's `classes.dex` (`java/`), told to listen the first tick this
//! runs, answering request 0 with a `network` arrival at every change.

use std::sync::OnceLock;
use std::sync::atomic::AtomicBool;

use jni::Env;
use jni::objects::{JClass, JObject};
use jni::refs::Global;

const CLASS: &str = "org.balaur.platform.Connectivity";

/// The shim, loaded and its native method registered once.
static SHIM: OnceLock<Global<JClass<'static>>> = OnceLock::new();

/// Whether the shim was told to register its callback.
static LISTENING: AtomicBool = AtomicBool::new(false);

/// Tell the shim to register its callback, once the activity is there.
pub(crate) fn listen() {
    super::listen_once(&LISTENING, load);
}

fn load<'cache>(
    env: &mut Env<'_>,
    activity: &JObject<'_>,
) -> jni::errors::Result<&'cache Global<JClass<'static>>> {
    // Safety: `answer_native` points at a function of its own signature.
    unsafe { super::shim(env, activity, CLASS, &[super::answer_native()], &SHIM) }
}
