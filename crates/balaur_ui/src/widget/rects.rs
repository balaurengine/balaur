//! The maps a solve answers in, handed back once the subtree is drawn and
//! filled again by the next solve: a pass solves once a root and again for
//! every scroll, tab, stack and fold, and each was a map grown from nothing.

use std::cell::RefCell;

use crate::widget::taffy::Rects;

thread_local! {
    /// Maps no solve holds, emptied with their room kept. As many as were
    /// ever held at once, which is how deep kinds that solve apart nest.
    static SPARE: RefCell<Vec<Rects>> = const { RefCell::new(Vec::new()) };
}

/// An empty map for a solve to fill: one handed back, else a new one.
pub(crate) fn take() -> Rects {
    SPARE
        .with(|spare| spare.borrow_mut().pop())
        .unwrap_or_default()
}

/// A map no one reads again, kept for the next [`take`] when it has room.
pub(crate) fn give_back(mut rects: Rects) {
    // A map that never grew saves no allocation, and keeping one would grow the pool.
    if rects.capacity() == 0 {
        return;
    }
    rects.clear();
    SPARE.with(|spare| spare.borrow_mut().push(rects));
}

/// Put `held` back in force where a subtree's own rects were, and keep those.
pub(crate) fn restore(rects: &mut Rects, held: Rects) {
    give_back(std::mem::replace(rects, held));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_map_handed_back_comes_out_empty_with_its_room() {
        let mut solved = take();
        solved.insert(
            3,
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(4.0, 4.0)),
        );
        let room = solved.capacity();
        give_back(solved);
        let again = take();
        assert!(
            again.is_empty(),
            "a reused map holds no rect of the last solve"
        );
        assert!(again.capacity() >= room, "the reused map keeps its room");
    }

    #[test]
    fn a_map_that_never_grew_is_not_kept() {
        let before = SPARE.with(|spare| spare.borrow().len());
        give_back(Rects::default());
        give_back(Rects::default());
        assert_eq!(SPARE.with(|spare| spare.borrow().len()), before);
    }
}
