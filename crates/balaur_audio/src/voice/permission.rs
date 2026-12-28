//! Asking the person for the microphone, the way each system does.

use std::sync::mpsc::Sender;

use balaur_core::replay::report;

/// Windows and Linux ask nothing: a refused microphone fails its open.
#[cfg(not(any(target_vendor = "apple", target_os = "android")))]
pub(super) fn ask(reply: Sender<bool>) {
    report(&reply, true);
}

#[cfg(target_os = "android")]
pub(super) fn ask(reply: Sender<bool>) {
    balaur_platform::ask_microphone(move |allowed| report(&reply, allowed));
}

/// macOS 14 answers for the app through `AVAudioApplication`. An older one
/// asks by itself as the microphone opens, and hears silence until then.
#[cfg(target_os = "macos")]
pub(super) fn ask(reply: Sender<bool>) {
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, Bool};

    // The class comes with a framework nothing else here needs, so the first
    // question loads it.
    let Some(app) = apple::load(c"/System/Library/Frameworks/AVFAudio.framework/AVFAudio")
        .and_then(|_| AnyClass::get(c"AVAudioApplication"))
    else {
        report(&reply, true);
        return;
    };
    let answered = block2::RcBlock::new(move |allowed: Bool| report(&reply, allowed.as_bool()));
    // SAFETY: a class method of macOS 14's `AVAudioApplication` taking one
    // block of one BOOL, which it copies and calls once from any thread.
    unsafe {
        let _: () = msg_send![app, requestRecordPermissionWithCompletionHandler: &*answered];
    }
}

/// iOS answers through `BalaurMicrophone.framework`, which only an app with
/// `[voice]` carries: the App Store reads a game's own binary for the call
/// that asks, and refuses one that says no reason for it.
#[cfg(target_os = "ios")]
pub(super) fn ask(reply: Sender<bool>) {
    use std::ffi::c_void;

    type Answer = unsafe extern "C" fn(*mut c_void, bool);
    type Ask = unsafe extern "C" fn(Answer, *mut c_void);

    unsafe extern "C" fn answer(reply: *mut c_void, allowed: bool) {
        // SAFETY: the sender leaked below, handed back once.
        let reply = unsafe { Box::from_raw(reply.cast::<Sender<bool>>()) };
        report(&reply, allowed);
    }

    let asks =
        apple::load(c"@executable_path/Frameworks/BalaurMicrophone.framework/BalaurMicrophone")
            .and_then(|library| apple::symbol(library, c"balaur_ask_microphone"));
    let Some(asks) = asks else {
        // Dropping `reply` is a no.
        tracing::error!(
            "this app was exported without `[voice]`: it cannot ask for the microphone"
        );
        return;
    };
    // SAFETY: the symbol is `scripts/ios/microphone.m`'s, of this signature,
    // and it calls `answer` once with the pointer it was given.
    unsafe {
        let ask = std::mem::transmute::<*mut c_void, Ask>(asks.as_ptr());
        ask(answer, Box::into_raw(Box::new(reply)).cast());
    }
}

#[cfg(target_vendor = "apple")]
mod apple {
    use std::ffi::{CStr, c_char, c_int, c_void};
    use std::ptr::NonNull;

    unsafe extern "C" {
        fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
        #[cfg(target_os = "ios")]
        fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
    }

    const RTLD_LAZY: c_int = 1;

    /// A library loaded for the life of the process, or `None` without it.
    pub(super) fn load(path: &CStr) -> Option<NonNull<c_void>> {
        // SAFETY: a valid C string; both libraries only register classes.
        NonNull::new(unsafe { dlopen(path.as_ptr(), RTLD_LAZY) })
    }

    #[cfg(target_os = "ios")]
    pub(super) fn symbol(library: NonNull<c_void>, name: &CStr) -> Option<NonNull<c_void>> {
        // SAFETY: a library `load` opened and never closes, and a C string.
        NonNull::new(unsafe { dlsym(library.as_ptr(), name.as_ptr()) })
    }
}
