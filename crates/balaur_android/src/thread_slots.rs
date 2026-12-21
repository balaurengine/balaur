//! Every `pthread` key of this library, out of one of the system's
//! (`balaur_platform::thread_slots` says why). `build.rs` has the linker
//! send each call to its `__wrap_` here and `__real_` to the system.

use std::ffi::{c_int, c_uint, c_void};

use balaur::platform::thread_slots::{Destructor, SystemKeys, ThreadSlots};

const EAGAIN: c_int = 11;
const EINVAL: c_int = 22;

unsafe extern "C" {
    fn __real_pthread_key_create(key: *mut c_int, destructor: Option<Destructor>) -> c_int;
    fn __real_pthread_key_delete(key: c_int) -> c_int;
    fn __real_pthread_getspecific(key: c_int) -> *mut c_void;
    fn __real_pthread_setspecific(key: c_int, value: *const c_void) -> c_int;
}

// SAFETY, for the four: the system's own calls, on a key it gave.
static SLOTS: ThreadSlots = ThreadSlots::new(SystemKeys {
    create: |destructor| {
        let mut key = 0;
        let failed = unsafe { __real_pthread_key_create(&raw mut key, Some(destructor)) };
        (failed == 0).then_some(slot(key))
    },
    delete: |key| {
        unsafe { __real_pthread_key_delete(key_of(key)) };
    },
    get: |key| unsafe { __real_pthread_getspecific(key_of(key)) },
    set: |key, value| unsafe { __real_pthread_setspecific(key_of(key), value) == 0 },
});

fn slot(key: c_int) -> usize {
    key.cast_unsigned() as usize
}

/// Back from [`slot`]: the system's own keys have the top bit set.
fn key_of(slot: usize) -> c_int {
    (slot as c_uint).cast_signed()
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __wrap_pthread_key_create(
    key: *mut c_int,
    destructor: Option<Destructor>,
) -> c_int {
    let Some(made) = SLOTS.create(destructor) else {
        return EAGAIN;
    };
    // SAFETY: the caller's own `key`, as `pthread_key_create` takes it.
    unsafe { key.write(key_of(made)) };
    0
}

#[unsafe(no_mangle)]
extern "C" fn __wrap_pthread_key_delete(key: c_int) -> c_int {
    if SLOTS.delete(slot(key)) { 0 } else { EINVAL }
}

#[unsafe(no_mangle)]
extern "C" fn __wrap_pthread_getspecific(key: c_int) -> *mut c_void {
    SLOTS.get(slot(key))
}

#[unsafe(no_mangle)]
extern "C" fn __wrap_pthread_setspecific(key: c_int, value: *const c_void) -> c_int {
    if SLOTS.set(slot(key), value.cast_mut()) {
        0
    } else {
        EINVAL
    }
}
