//! Per-thread values for a library with more of them than the system lends.
//!
//! Android lends a process 128 `pthread` keys, shared with the system's own
//! libraries and the graphics driver, and Rust takes one there for every
//! `thread_local!` it reaches: past the last one the process aborts. A
//! [`ThreadSlots`] takes one key and keeps [`SLOTS`] values a thread behind
//! it. `balaur_android` links every `pthread_*specific` call of `libmain.so`
//! to one, so a `thread_local!` anywhere in it, a dependency's too, costs a
//! slot here.
//!
//! It runs under `thread_local!`, so nothing in it may use one: atomics and
//! the system's allocator, no lock and no log.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};

/// The values one thread can hold, 16 KB on a 64-bit system. `package_runtime.sh`
/// reads this line and fails a library whose statics come near it.
pub const SLOTS: usize = 1024;

/// How often a thread's end goes over its values, for those a destructor set
/// again. `PTHREAD_DESTRUCTOR_ITERATIONS` is 4 everywhere.
const ROUNDS: usize = 4;

pub type Destructor = unsafe extern "C" fn(*mut c_void);

/// The system's own keys, of which a [`ThreadSlots`] takes one.
#[derive(Clone, Copy)]
pub struct SystemKeys {
    pub create: fn(Destructor) -> Option<usize>,
    pub delete: fn(usize),
    pub get: fn(usize) -> *mut c_void,
    /// Whether the system took the value.
    pub set: fn(usize, *mut c_void) -> bool,
}

/// One thread's values, allocated as it sets its first.
struct Held {
    owner: &'static ThreadSlots,
    values: [Value; SLOTS],
}

/// A value, and its slot's turn when it was set: any other turn's is null.
struct Value {
    turn: Cell<usize>,
    value: Cell<*mut c_void>,
}

struct Slot {
    /// Up by one as the slot is lent and again as it comes back, so an odd
    /// turn is a lent slot.
    turn: AtomicUsize,
    destructor: AtomicPtr<()>,
}

pub struct ThreadSlots {
    system: SystemKeys,
    /// The system's key, plus one; 0 until the first call.
    key: AtomicUsize,
    /// The first is never lent: Rust gives a key 0 back and asks for another.
    slots: [Slot; SLOTS],
}

impl ThreadSlots {
    #[must_use]
    pub const fn new(system: SystemKeys) -> Self {
        Self {
            system,
            key: AtomicUsize::new(0),
            slots: [const {
                Slot {
                    turn: AtomicUsize::new(0),
                    destructor: AtomicPtr::new(ptr::null_mut()),
                }
            }; SLOTS],
        }
    }

    /// A slot that is null on every thread; `None` with all of them lent.
    pub fn create(&'static self, destructor: Option<Destructor>) -> Option<usize> {
        self.system_key()?;
        let destructor = destructor.map_or(ptr::null_mut(), |run| run as *mut ());
        self.slots
            .iter()
            .enumerate()
            .skip(1)
            .find_map(|(at, slot)| {
                let turn = slot.turn.load(Ordering::Relaxed);
                let lent = turn % 2 == 0
                    && slot
                        .turn
                        .compare_exchange(turn, turn + 1, Ordering::AcqRel, Ordering::Relaxed)
                        .is_ok();
                lent.then(|| {
                    slot.destructor.store(destructor, Ordering::Release);
                    at
                })
            })
    }

    /// The slot comes back, its values gone with no destructor run. Whether
    /// it was lent.
    pub fn delete(&self, slot: usize) -> bool {
        let Some((turn, slot)) = self.lent(slot) else {
            return false;
        };
        slot.turn
            .compare_exchange(turn, turn + 1, Ordering::AcqRel, Ordering::Relaxed)
            .is_ok()
    }

    /// A lent slot and its turn.
    fn lent(&self, slot: usize) -> Option<(usize, &Slot)> {
        let slot = self.slots.get(slot)?;
        let turn = slot.turn.load(Ordering::Acquire);
        (turn % 2 == 1).then_some((turn, slot))
    }

    /// This thread's value in `slot`, null until it sets one.
    pub fn get(&'static self, slot: usize) -> *mut c_void {
        let Some((turn, _)) = self.lent(slot) else {
            return ptr::null_mut();
        };
        self.held()
            .map(|held| &held.values[slot])
            .filter(|kept| kept.turn.get() == turn)
            .map_or(ptr::null_mut(), |kept| kept.value.get())
    }

    /// Whether `slot` holds `value` now: not one that is not lent, nor with
    /// no memory for the thread's first.
    pub fn set(&'static self, slot: usize, value: *mut c_void) -> bool {
        let Some((turn, _)) = self.lent(slot) else {
            return false;
        };
        let held = match self.held() {
            Some(held) => held,
            None if value.is_null() => return true,
            None => match self.hold() {
                Some(held) => held,
                None => return false,
            },
        };
        held.values[slot].turn.set(turn);
        held.values[slot].value.set(value);
        true
    }

    fn held(&'static self) -> Option<&'static Held> {
        let key = self.key.load(Ordering::Acquire).checked_sub(1)?;
        // SAFETY: the key holds null or this thread's `Held`, which `end`
        // frees after it has set the key to null.
        unsafe { (self.system.get)(key).cast::<Held>().as_ref() }
    }

    #[allow(
        clippy::cast_ptr_alignment,
        reason = "allocated with `Held`'s own layout, so aligned for one"
    )]
    fn hold(&'static self) -> Option<&'static Held> {
        let key = self.system_key()?;
        // SAFETY: `Held` has a size, zeroes are a value no turn set, and the
        // owner is written before anything reads it.
        let held = unsafe {
            let held = System.alloc_zeroed(Layout::new::<Held>()).cast::<Held>();
            if held.is_null() {
                return None;
            }
            (&raw mut (*held).owner).write(self);
            held
        };
        if !(self.system.set)(key, held.cast()) {
            // SAFETY: allocated above by the same allocator, and kept nowhere.
            unsafe { System.dealloc(held.cast(), Layout::new::<Held>()) };
            return None;
        }
        // SAFETY: written above, and this thread's until `end`.
        unsafe { held.as_ref() }
    }

    /// The one key, made by whichever thread asks first.
    fn system_key(&self) -> Option<usize> {
        if let Some(key) = self.key.load(Ordering::Acquire).checked_sub(1) {
            return Some(key);
        }
        let made = (self.system.create)(end)?;
        match self
            .key
            .compare_exchange(0, made + 1, Ordering::AcqRel, Ordering::Acquire)
        {
            Ok(_) => Some(made),
            Err(first) => {
                (self.system.delete)(made);
                Some(first - 1)
            }
        }
    }
}

/// A thread's end: each value's destructor, then the values themselves.
unsafe extern "C" fn end(held: *mut c_void) {
    // SAFETY: the system hands over what `hold` gave it, once.
    let table = unsafe { &*held.cast::<Held>() };
    let slots = table.owner;
    let Some(key) = slots.key.load(Ordering::Acquire).checked_sub(1) else {
        return;
    };
    // The system cleared the key; a destructor reads and sets the others.
    (slots.system.set)(key, held);
    for _ in 0..ROUNDS {
        let mut ran = false;
        for (kept, slot) in table.values.iter().zip(&slots.slots) {
            let destructor = slot.destructor.load(Ordering::Acquire);
            let lent = kept.turn.get() == slot.turn.load(Ordering::Acquire);
            if !lent || kept.value.get().is_null() || destructor.is_null() {
                continue;
            }
            let value = kept.value.replace(ptr::null_mut());
            // SAFETY: a slot with a turn was lent by `create`, the one writer
            // of a `Destructor` here, and its value is what that takes.
            unsafe {
                let destructor: Destructor = std::mem::transmute(destructor);
                destructor(value);
            }
            ran = true;
        }
        if !ran {
            break;
        }
    }
    (slots.system.set)(key, ptr::null_mut());
    // SAFETY: allocated in `hold` with this layout, and no longer reachable.
    unsafe { System.dealloc(held.cast(), Layout::new::<Held>()) };
}
