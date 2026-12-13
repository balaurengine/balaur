//! The network held on or off whatever the OS says, for a test or a game's
//! own offline setting.
//!
//! The platform's `device::set_network` sets it. Every engine socket reads
//! it: a request or a connection started while it is off fails with the
//! `offline` cause, and the ones open when it goes off end as a dropped link
//! does. Each socket's pump notices a cut by [`cuts`] moving.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::engine::Engine;

#[derive(Default)]
struct Hold {
    /// `Some(online)` while held, `None` while the OS's word stands.
    held: Option<bool>,
    /// How many times the network has been held off, shared with every
    /// [`Watch`] so a link with no engine at hand can tell.
    cuts: Arc<AtomicU64>,
}

/// What a link holds to learn that the network was held off after it began.
#[derive(Clone, Debug, Default)]
pub struct Watch {
    cuts: Arc<AtomicU64>,
    seen: u64,
}

impl Watch {
    /// Whether the network has been held off since this watch was made.
    #[must_use]
    pub fn cut(&self) -> bool {
        self.cuts.load(Ordering::Relaxed) != self.seen
    }
}

/// A [`Watch`] from now on.
#[must_use]
pub fn watch(eng: &Engine) -> Watch {
    let cuts = hold_of(eng).borrow().cuts.clone();
    let seen = cuts.load(Ordering::Relaxed);
    Watch { cuts, seen }
}

fn hold_of(eng: &Engine) -> std::rc::Rc<std::cell::RefCell<Hold>> {
    if eng.try_resource::<Hold>().is_none() {
        eng.insert_resource(Hold::default());
    }
    eng.resource::<Hold>()
}

/// Hold the network on or off, or let the OS's word stand again with
/// `None`. Answers whether the hold changed.
pub fn hold(eng: &Engine, wanted: Option<bool>) -> bool {
    let shared = hold_of(eng);
    let mut now = shared.borrow_mut();
    if now.held == wanted {
        return false;
    }
    if wanted == Some(false) {
        now.cuts.fetch_add(1, Ordering::Relaxed);
    }
    now.held = wanted;
    true
}

/// `Some(online)` while the network is held, `None` while the OS decides.
#[must_use]
pub fn held(eng: &Engine) -> Option<bool> {
    eng.try_resource::<Hold>()?.borrow().held
}

/// Whether the network is held off: a socket started now fails `offline`.
#[must_use]
pub fn is_held_off(eng: &Engine) -> bool {
    held(eng) == Some(false)
}

/// How many times the network has been held off. A socket's pump keeps the
/// count it last saw and drops what is open when it moves.
#[must_use]
pub fn cuts(eng: &Engine) -> u64 {
    eng.try_resource::<Hold>()
        .map_or(0, |hold| hold.borrow().cuts.load(Ordering::Relaxed))
}

/// The error a socket started while the network is held off fails with.
#[must_use]
pub fn held_off_reason() -> String {
    "the network is held off (`device::set_network`)".into()
}
