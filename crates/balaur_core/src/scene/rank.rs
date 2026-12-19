//! The tree in order, kept until its shape moves: what a per-frame pass
//! sorts the few nodes it wants by, instead of walking every node.

use std::cell::RefCell;
use std::rc::Rc;

use hecs::{Entity, World};

use super::{Children, Parent, shape_revision};
use crate::collections::DetHashMap;

/// Every node under a root in tree order, a node before its children and a
/// child's subtree before the next child's, with each node's place in it.
///
/// What a per-frame pass that wants its nodes in tree order sorts by: it
/// queries the few nodes holding its component and sorts them by
/// [`TreeRank::of`], rather than walking every node of the tree to find them.
/// Built once and kept until [`shape_revision`] moves.
pub struct TreeRank {
    order: Vec<Entity>,
    rank: DetHashMap<Entity, u32>,
    /// Each of `order`'s place when a node comes after its children.
    after: Vec<u32>,
}

impl TreeRank {
    /// Where `entity` stands in tree order; `None` for one not under the root.
    #[must_use]
    pub fn of(&self, entity: Entity) -> Option<u32> {
        self.rank.get(&entity).copied()
    }

    /// Where `entity` stands when every node comes after its children and
    /// siblings keep their order, the order scripts are set up and run in;
    /// `None` for one not under the root.
    #[must_use]
    pub fn children_first(&self, entity: Entity) -> Option<u32> {
        let at = usize::try_from(self.of(entity)?).ok()?;
        self.after.get(at).copied()
    }

    /// Every node under the root, the root first, in tree order. A node freed
    /// since may still be in it, and is skipped by asking the world.
    #[must_use]
    pub fn order(&self) -> &[Entity] {
        &self.order
    }

    /// `found` in tree order, dropping any not under the root.
    #[must_use]
    pub fn sorted(&self, found: impl IntoIterator<Item = Entity>) -> Vec<Entity> {
        let mut ranked: Vec<(u32, Entity)> = found
            .into_iter()
            .filter_map(|entity| self.of(entity).map(|rank| (rank, entity)))
            .collect();
        ranked.sort_unstable_by_key(|(rank, _)| *rank);
        ranked.into_iter().map(|(_, entity)| entity).collect()
    }
}

/// A node to read, or the place in the order of one whose children are read.
enum Step {
    Enter(Entity),
    Leave(usize),
}

/// Which world, root and tree shape a ranking was built for.
type RankedFor = (usize, Entity, u64);

thread_local! {
    /// The last ranking built, and what it was built for.
    static RANKED: RefCell<Option<(RankedFor, Rc<TreeRank>)>> = const { RefCell::new(None) };
}

/// The tree under `root` in order, built when [`shape_revision`] moved
/// since the last call for this world and root, kept otherwise.
#[must_use]
pub fn tree_rank(world: &World, root: Entity) -> Rc<TreeRank> {
    let key = (std::ptr::from_ref(world) as usize, root, shape_revision());
    if let Some(kept) = RANKED.with(|ranked| {
        ranked
            .borrow()
            .as_ref()
            .filter(|(at, _)| *at == key)
            .map(|(_, rank)| Rc::clone(rank))
    }) {
        return kept;
    }
    let (mut order, mut after) = (Vec::new(), Vec::new());
    let mut left = 0;
    let mut stack = vec![Step::Enter(root)];
    while let Some(step) = stack.pop() {
        match step {
            Step::Enter(entity) => {
                stack.push(Step::Leave(order.len()));
                order.push(entity);
                after.push(0);
                if let Ok(children) = world.get::<&Children>(entity) {
                    stack.extend(children.0.iter().rev().copied().map(Step::Enter));
                }
            }
            Step::Leave(at) => {
                after[at] = left;
                left += 1;
            }
        }
    }
    let rank = order
        .iter()
        .enumerate()
        .map(|(at, &entity)| (entity, u32::try_from(at).unwrap_or(u32::MAX)))
        .collect();
    let built = Rc::new(TreeRank { order, rank, after });
    RANKED.with(|ranked| *ranked.borrow_mut() = Some((key, built.clone())));
    built
}

/// Where a node sits: every node of the tree before any outside it, as a
/// plugin may make one, and those by the stable id at their top. Sorting
/// these sorts nodes the same whatever order the world stores them in, and
/// one stays put when a node elsewhere comes or goes.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    /// The id at the top of a node outside the tree; empty for one with no
    /// id, which is all this can say of it.
    outside: Option<String>,
    /// Its place among its siblings at each step down from the top.
    path: Vec<u32>,
}

impl Place {
    #[must_use]
    pub fn of(world: &World, entity: Entity) -> Self {
        let mut path = Vec::new();
        let mut at = entity;
        while let Ok(parent) = world.get::<&Parent>(at).map(|parent| parent.0) {
            let index = world
                .get::<&Children>(parent)
                .ok()
                .and_then(|children| children.0.iter().position(|&child| child == at))
                .unwrap_or(0);
            path.push(u32::try_from(index).unwrap_or(u32::MAX));
            at = parent;
        }
        path.reverse();
        // The engine's root alone carries the counter ids come from.
        let outside = world
            .get::<&crate::ids::IdAllocator>(at)
            .is_err()
            .then(|| crate::ids::of(world, at).unwrap_or_default());
        Self { outside, path }
    }

    /// The same place in an order that puts a node after its children, the
    /// one scripts run in.
    #[must_use]
    pub fn children_first(mut self) -> Self {
        self.path.push(u32::MAX);
        self
    }
}

/// The nodes holding `Q`, in [`Place`] order, the tree's, each with what
/// `pick` took of it; one it answers `None` for is left out.
///
/// A query hands nodes out in the order the world stores them, which a node
/// freed anywhere else moves. A system that does to them what order shows in
/// (an event, a script call, a row in a shared table) finds them here, so
/// `pick` reads and writes its own node alone and the rest is done to what
/// this returns. Each is placed by its own line of parents, so a few nodes
/// cost no walk of the tree.
pub fn query_in_tree_order<Q: hecs::Query, T>(
    world: &World,
    mut pick: impl FnMut(Entity, Q::Item<'_>) -> Option<T>,
) -> Vec<(Entity, T)> {
    let mut found = Vec::new();
    // order: sorted below.
    for (entity, held) in &mut world.query::<(Entity, Q)>() {
        if let Some(picked) = pick(entity, held) {
            found.push((entity, picked));
        }
    }
    if found.len() > 1 {
        found.sort_by_cached_key(|(entity, _)| Place::of(world, *entity));
    }
    found
}
