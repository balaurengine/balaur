//! The tree in order, kept until its shape moves: what a per-frame pass
//! sorts the few nodes it wants by, instead of walking every node.

use std::cell::{OnceCell, RefCell};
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
    /// How far under the root each of `order` is.
    depth: Vec<u32>,
    rank: DetHashMap<Entity, u32>,
    /// Each node's place when it comes after its children, built when asked.
    after: OnceCell<DetHashMap<Entity, u32>>,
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
        self.after
            .get_or_init(|| {
                let mut after = DetHashMap::default();
                // The nodes whose children are still being read, each with
                // its depth: one is done once a node no deeper comes up.
                let mut open: Vec<(Entity, u32)> = Vec::new();
                let done = |after: &mut DetHashMap<Entity, u32>, entity| {
                    let next = u32::try_from(after.len()).unwrap_or(u32::MAX);
                    after.insert(entity, next);
                };
                for (&entity, &depth) in self.order.iter().zip(&self.depth) {
                    while let Some((above, _)) = open.pop_if(|(_, at)| *at >= depth) {
                        done(&mut after, above);
                    }
                    open.push((entity, depth));
                }
                while let Some((above, _)) = open.pop() {
                    done(&mut after, above);
                }
                after
            })
            .get(&entity)
            .copied()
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
    let (mut order, mut depth) = (Vec::new(), Vec::new());
    let mut stack = vec![(root, 0)];
    while let Some((entity, under)) = stack.pop() {
        order.push(entity);
        depth.push(under);
        if let Ok(children) = world.get::<&Children>(entity) {
            stack.extend(children.0.iter().rev().map(|&child| (child, under + 1)));
        }
    }
    let rank = order
        .iter()
        .enumerate()
        .map(|(at, &entity)| (entity, u32::try_from(at).unwrap_or(u32::MAX)))
        .collect();
    let built = Rc::new(TreeRank {
        order,
        depth,
        rank,
        after: OnceCell::new(),
    });
    RANKED.with(|ranked| *ranked.borrow_mut() = Some((key, built.clone())));
    built
}

/// Where `entity` sits in the tree: its place among its siblings at each step
/// down from the top, so sorting these sorts nodes in tree order. It stays
/// put when a node elsewhere comes or goes.
#[must_use]
pub fn tree_place(world: &World, entity: Entity) -> Vec<u32> {
    let mut place = Vec::new();
    let mut at = entity;
    while let Ok(parent) = world.get::<&Parent>(at).map(|parent| parent.0) {
        let index = world
            .get::<&Children>(parent)
            .ok()
            .and_then(|children| children.0.iter().position(|&child| child == at))
            .unwrap_or(0);
        place.push(u32::try_from(index).unwrap_or(u32::MAX));
        at = parent;
    }
    place.reverse();
    place
}

/// Put `found` in tree order by the node each of them names.
///
/// A query hands nodes out in the order the world stores them, which a node
/// freed anywhere else moves. A system that does to them what order shows in
/// (an event, a script call, a row in a shared table) sorts them first. Each
/// is placed by its own line of parents, so a few nodes cost no walk of the
/// tree.
pub fn in_tree_order<T>(world: &World, found: &mut [T], node: impl Fn(&T) -> Entity) {
    if found.len() > 1 {
        found.sort_by_cached_key(|one| tree_place(world, node(one)));
    }
}
