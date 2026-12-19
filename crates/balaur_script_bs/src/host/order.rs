//! The order script passes run in: a node's children before it and siblings
//! as the tree has them, however the scripts came to be attached.

use super::{BsHost, Instance};
use balaur_core::scene;
use balaur_script::NodeId;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Every script instance, kept in pass order.
///
/// The list is private so that nothing walks it in the order scripts were
/// attached, which two runs of one scene need not share: a restore, a reload
/// and a node spawned late each attach in another. [`BsHost::read_instances`]
/// is the one way to read it, and it sorts first when something moved.
#[derive(Default)]
pub(super) struct Roster {
    list: RefCell<Vec<Rc<Instance>>>,
    /// The [`scene::order_revision`] the list was sorted at; none once an
    /// instance joined since.
    sorted: Cell<Option<u64>>,
}

impl Roster {
    pub(super) fn push(&self, made: Rc<Instance>) {
        self.list.borrow_mut().push(made);
        self.sorted.set(None);
    }

    /// Drop `node`'s instance. The rest keep their order.
    pub(super) fn remove(&self, node: u64) {
        self.list.borrow_mut().retain(|inst| inst.node != node);
    }

    pub(super) fn len(&self) -> usize {
        self.list.borrow().len()
    }
}

impl BsHost {
    /// Every instance in pass order: handles, so the scripts a pass calls may
    /// attach and free others while it runs.
    pub(super) fn instances(&self) -> Vec<Rc<Instance>> {
        // copy: handles, as the doc says.
        self.read_instances(<[_]>::to_vec)
    }

    /// What `read` makes of every instance in pass order. It borrows the
    /// list, so it calls no script: one that attached another would find the
    /// list held.
    pub(super) fn read_instances<R>(&self, read: impl FnOnce(&[Rc<Instance>]) -> R) -> R {
        self.settle_order();
        read(&self.inner.instances.list.borrow())
    }

    /// Put the instances in pass order, when a script was attached or a node
    /// took another place since the last ask: a reader of a list kept from
    /// this one asks first. Sorted by the tree's kept ranking; an instance
    /// whose node is outside the tree, as a plugin may make one, comes last,
    /// where [`scene::Place`] puts it.
    pub(super) fn settle_order(&self) {
        let roster = &self.inner.instances;
        let now = scene::order_revision();
        if roster.sorted.replace(Some(now)) == Some(now) || roster.len() < 2 {
            return;
        }
        let engine = &self.inner.engine;
        let world = engine.world();
        let rank = scene::tree_rank(&world, engine.root());
        let place = |inst: &Rc<Instance>| {
            let entity = balaur_core::entity_of(NodeId(inst.node)).ok();
            // `Ok` sorts before `Err`: the tree, then the nodes outside it.
            entity
                .and_then(|entity| rank.children_first(entity))
                .ok_or_else(|| entity.map(|e| scene::Place::of(&world, e).children_first()))
        };
        let mut list = roster.list.borrow_mut();
        if !list.is_sorted_by_key(place) {
            list.sort_by_cached_key(place);
            drop(list);
            self.forget_tickers();
        }
    }
}
