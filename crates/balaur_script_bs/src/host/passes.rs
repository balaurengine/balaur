//! A method on every instance, and a frame's hooks on the instances that
//! declare them, kept between frames.

use std::rc::Rc;

use super::{BsHost, Instance, Value};

/// The instances whose script declares a hook the engine calls every frame
/// (`update`, first) or every fixed step (`fixed_update`), in pass order;
/// `None` until asked for, and again once an instance comes, goes or takes
/// another place, or a file is built. A screen of a thousand nodes has three
/// that tick, and a pass over all of them to find the three costs more than
/// the three do.
#[derive(Default)]
pub(super) struct Tickers([Option<Rc<[Rc<Instance>]>>; 2]);

impl BsHost {
    // `method` on every instance nothing holds.
    pub(super) fn each(&self, method: &str, args: &[Value], sync_only: bool) {
        self.pass(self.instances(), method, args, sync_only);
    }

    // The frame hook `method`, `update` or `fixed_update`, on every instance
    // that declares it and nothing holds.
    pub(super) fn each_frame(&self, method: &str, args: &[Value]) {
        let declared = self.tickers(method);
        if !declared.is_empty() {
            // copy: handles; the scripts called may add instances.
            self.pass(declared.to_vec(), method, args, true);
        }
    }

    // `method` on those of `all` nothing holds.
    fn pass(&self, mut all: Vec<Rc<Instance>>, method: &str, args: &[Value], sync_only: bool) {
        let holds = self.holds();
        all.retain(|inst| self.ticks(inst.node, holds) && !self.stopped_in(&inst.path));
        self.each_of(&all, method, args, sync_only);
    }

    // The instances whose script declares the frame hook `method` as one the
    // engine calls: `pub`, and not async (`each_of`). Read from every instance
    // once, then kept until `forget_tickers`.
    fn tickers(&self, method: &str) -> Rc<[Rc<Instance>]> {
        // A node moved since the lists were kept puts them out of order.
        self.settle_order();
        let hook = usize::from(method == balaur_core::hooks::FIXED_UPDATE);
        if let Some(kept) = &self.inner.tickers.borrow().0[hook] {
            return Rc::clone(kept);
        }
        let found: Rc<[Rc<Instance>]> = {
            let files = self.inner.files.borrow();
            let declares = |inst: &&Rc<Instance>| {
                files
                    .get(&inst.path)
                    .and_then(|file| file.method(method))
                    .is_some_and(|found| !found.is_async)
            };
            // copy: a handle to each that declares it, kept for the frames after.
            self.read_instances(|all| all.iter().filter(declares).cloned().collect())
        };
        self.inner.tickers.borrow_mut().0[hook] = Some(Rc::clone(&found));
        found
    }

    // What `tickers` was read from changed: an instance came, went or took
    // another place, or a file was built.
    pub(super) fn forget_tickers(&self) {
        *self.inner.tickers.borrow_mut() = Tickers::default();
    }
}
