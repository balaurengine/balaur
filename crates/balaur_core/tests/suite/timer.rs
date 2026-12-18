//! Timers that run out on one step, and the order their `timeout`s go out in.

use std::cell::RefCell;
use std::rc::Rc;

use balaur_core::events::{self, Observed};
use balaur_core::{App, AppConfig, fixed_dt, scene, timer};

use super::rest::timer_on;

#[test]
fn timers_that_run_out_together_ring_in_tree_order() {
    let mut app = App::new(AppConfig::bare(".")).unwrap();
    let wait = f64::from(fixed_dt()) * 1.5;
    let first = timer_on(&app, "First", wait, true);
    let second = timer_on(&app, "Second", wait, true);
    // The tree now reads `second` first; the world still stores it last.
    scene::move_child_to(&app.engine.world(), app.engine.root(), second, 0);

    let rang = Rc::new(RefCell::new(Vec::new()));
    let heard = rang.clone();
    events::observe(
        &app.engine,
        timer::TIMEOUT,
        None,
        move |_, event: &Observed<'_>| heard.borrow_mut().push(event.target),
    );
    app.tick(fixed_dt() * 2.0);
    assert_eq!(*rang.borrow(), [second, first]);
}
