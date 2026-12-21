//! `ThreadSlots` over this system's own `pthread` keys.

use std::cell::Cell;
use std::ffi::{c_int, c_void};
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};

use balaur_platform::thread_slots::{Destructor, SLOTS, SystemKeys, ThreadSlots};

#[cfg(target_vendor = "apple")]
type Key = std::ffi::c_ulong;
#[cfg(not(target_vendor = "apple"))]
type Key = std::ffi::c_uint;

unsafe extern "C" {
    fn pthread_key_create(key: *mut Key, destructor: Option<Destructor>) -> c_int;
    fn pthread_key_delete(key: Key) -> c_int;
    fn pthread_getspecific(key: Key) -> *mut c_void;
    fn pthread_setspecific(key: Key, value: *const c_void) -> c_int;
}

/// How many of the system's keys these tests hold.
static TAKEN: AtomicUsize = AtomicUsize::new(0);

// SAFETY, for the four: the system's own calls, on a key it gave.
const SYSTEM: SystemKeys = SystemKeys {
    create: |destructor| {
        let mut key = 0;
        let failed = unsafe { pthread_key_create(&raw mut key, Some(destructor)) };
        TAKEN.fetch_add(1, Ordering::SeqCst);
        (failed == 0).then_some(key as usize)
    },
    delete: |key| {
        unsafe { pthread_key_delete(key as Key) };
        TAKEN.fetch_sub(1, Ordering::SeqCst);
    },
    get: |key| unsafe { pthread_getspecific(key as Key) },
    set: |key, value| unsafe { pthread_setspecific(key as Key, value) == 0 },
};

fn slots() -> &'static ThreadSlots {
    Box::leak(Box::new(ThreadSlots::new(SYSTEM)))
}

fn number(value: usize) -> *mut c_void {
    ptr::without_provenance_mut(value)
}

#[test]
fn every_slot_is_lent_out_of_one_system_key() {
    let slots = slots();
    let lent: Vec<usize> = std::iter::from_fn(|| slots.create(None)).collect();
    assert_eq!(lent.len(), SLOTS - 1);
    assert!(!lent.contains(&0));
    assert_eq!(TAKEN.load(Ordering::SeqCst), 1);

    for &slot in &lent {
        assert!(slots.get(slot).is_null());
        assert!(slots.set(slot, number(slot)));
    }
    assert!(lent.iter().all(|&slot| slots.get(slot) == number(slot)));
    assert!(!slots.set(SLOTS, number(1)));
    assert!(slots.get(SLOTS).is_null());
}

#[test]
fn a_value_is_its_threads_own() {
    let slots = slots();
    let slot = slots.create(None).expect("a slot");
    assert!(slots.set(slot, number(1)));
    std::thread::scope(|scope| {
        for own in 2..10 {
            scope.spawn(move || {
                assert!(slots.get(slot).is_null());
                assert!(slots.set(slot, number(own)));
                std::thread::yield_now();
                assert_eq!(slots.get(slot), number(own));
            });
        }
    });
    assert_eq!(slots.get(slot), number(1));
}

#[test]
fn threads_asking_first_at_once_share_one_system_key() {
    let slots = slots();
    let start = std::sync::Barrier::new(16);
    let mut lent: Vec<usize> = std::thread::scope(|scope| {
        let asking: Vec<_> = (0..16)
            .map(|_| {
                scope.spawn(|| {
                    start.wait();
                    slots.create(None).expect("a slot")
                })
            })
            .collect();
        asking.into_iter().map(|one| one.join().unwrap()).collect()
    });
    lent.sort_unstable();
    lent.dedup();
    assert_eq!(lent.len(), 16);
    assert_eq!(TAKEN.load(Ordering::SeqCst), 1);
}

/// What a destructor reaches: the slots, the one it sets again, and how often
/// it ran.
struct Ending {
    slots: &'static ThreadSlots,
    slot: usize,
    other: usize,
    again: Cell<usize>,
    ran: &'static AtomicUsize,
}

unsafe extern "C" fn ending(value: *mut c_void) {
    // SAFETY: the test set a boxed `Ending`, and only the last round frees it.
    let ending = unsafe { &*value.cast::<Ending>() };
    ending.ran.fetch_add(1, Ordering::SeqCst);
    assert_eq!(ending.slots.get(ending.other), number(7));
    assert!(ending.slots.get(ending.slot).is_null());
    if ending.again.get() > 0 {
        ending.again.set(ending.again.get() - 1);
        assert!(ending.slots.set(ending.slot, value));
    } else {
        // SAFETY: made by `Box::into_raw`, and no slot holds it now.
        drop(unsafe { Box::from_raw(value.cast::<Ending>()) });
    }
}

#[test]
fn a_threads_end_runs_each_destructor_even_one_set_again() {
    static RAN: AtomicUsize = AtomicUsize::new(0);
    let slots = slots();
    let other = slots.create(None).expect("a slot");
    let slot = slots.create(Some(ending)).expect("a slot");
    let deleted = slots.create(Some(ending)).expect("a slot");
    std::thread::spawn(move || {
        assert!(slots.set(other, number(7)));
        assert!(slots.set(deleted, number(9)));
        assert!(slots.delete(deleted));
        let value = Ending {
            slots,
            slot,
            other,
            again: Cell::new(2),
            ran: &RAN,
        };
        assert!(slots.set(slot, Box::into_raw(Box::new(value)).cast()));
    })
    .join()
    .unwrap();
    assert_eq!(RAN.load(Ordering::SeqCst), 3);
}

#[test]
fn a_slot_that_came_back_is_lent_again_and_null_on_every_thread() {
    let slots = slots();
    let slot = slots.create(None).expect("a slot");
    assert!(slots.set(slot, number(1)));
    assert!(slots.delete(slot));
    assert!(!slots.delete(slot));
    assert!(slots.get(slot).is_null());
    assert!(!slots.set(slot, number(2)));

    assert_eq!(slots.create(None), Some(slot));
    assert!(slots.get(slot).is_null());
}

// Rust takes a key on each thread that first reaches a `thread_local!` at
// once, and gives all but one back.
#[test]
fn slots_taken_and_given_back_at_once_never_run_out() {
    let slots = slots();
    std::thread::scope(|scope| {
        for own in 1..9 {
            scope.spawn(move || {
                for _ in 0..SLOTS {
                    let slot = slots.create(None).expect("a slot");
                    assert!(slots.get(slot).is_null());
                    assert!(slots.set(slot, number(own)));
                    assert_eq!(slots.get(slot), number(own));
                    assert!(slots.delete(slot));
                }
            });
        }
    });
}
