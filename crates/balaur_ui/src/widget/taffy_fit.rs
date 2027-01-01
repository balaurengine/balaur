//! What a `fit` container needs and what it can give, in the tree a solve
//! laid out: the step each settles on, one inside another first.

use std::rc::Rc;

use taffy::prelude::*;

use crate::vocabulary::words as w;
use crate::widget::arena::Placed;
use crate::widget::class_words::fit_list;
use crate::widget::measure::Measure;
use crate::widget::taffy::{Held, Rects};
use crate::widget::theme::WidgetTheme;

/// How much less room along `row`'s axis the outermost `fit` containers
/// running that way in the box at `index` can take: `None` while one has a
/// step not yet measured. One running across gives no room this way.
pub(super) fn fits_give(arena: &[Placed], index: usize, rects: &Rects, row: bool) -> Option<f32> {
    let mut total = 0.0;
    let mut stack = vec![index];
    while let Some(at) = stack.pop() {
        if !rects.get(&at).is_some_and(|rect| rect.width() > 0.0) {
            continue;
        }
        let placed = &arena[at];
        let along = (placed.widget.kind == w::ROW) == row;
        let fits = along
            && placed
                .look
                .borrow()
                .resting_style()
                .is_some_and(|style| !fit_list(&placed.widget, &style).is_empty());
        if fits {
            total += crate::widget::class_words::gives(placed.entity.to_bits().get())?;
            continue;
        }
        stack.extend(&placed.children);
    }
    Some(total)
}

/// Settle every fit container this solve laid out on the step its room
/// holds (`class_words::settle`). `true` when one moved.
///
/// A fit container inside another gives way first: the innermost settle
/// before what holds them, which keeps its step while one still moves and
/// then counts them at the least they can be (`fits_give`).
pub(super) fn settle_fits(
    held: &Held,
    arena: &[Placed],
    rects: &Rects,
    theme: &Rc<WidgetTheme>,
    measure: &mut Measure<'_>,
) -> bool {
    let mut moved = false;
    // The arena holds a parent before its children.
    let mut inner_first: Vec<usize> = rects.keys().copied().collect();
    inner_first.sort_unstable_by(|a, b| b.cmp(a));
    let mut moving = Vec::new();
    for index in &inner_first {
        let placed = &arena[*index];
        let bits = placed.entity.to_bits().get();
        let Some(style) = placed.look.borrow().resting_style() else {
            continue;
        };
        let list = fit_list(&placed.widget, &style);
        if list.is_empty() {
            crate::widget::class_words::forget(bits);
            continue;
        }
        if !placed.visible {
            continue;
        }
        if moving.iter().any(|inner| holds(arena, *index, *inner)) {
            continue;
        }
        let Some(node) = [(bits, false), (bits, true)]
            .iter()
            .find_map(|key| held.nodes.get(key))
            .map(|kept| kept.id)
        else {
            continue;
        };
        let (Ok(layout), Ok(own)) = (held.tree.layout(node), held.tree.style(node)) else {
            continue;
        };
        let row = runs_across(own.flex_direction);
        let room = along(layout.size, row) - sides(layout.padding, row) - sides(layout.border, row);
        let gap = crate::widget::arrange::gap_of(&placed.widget, &style);
        let need = content_need(
            held,
            arena,
            (*index, node),
            (row, axis(gap, row)),
            theme,
            measure,
        );
        let give = placed
            .children
            .iter()
            .try_fold(0.0, |total, child| {
                Some(total + fits_give(arena, *child, rects, row)?)
            })
            .unwrap_or(0.0);
        let words = crate::widget::class_words::words_of(list);
        crate::widget::class_words::note_cut(bits, measure.cuttable(*index, theme));
        if crate::widget::class_words::settle(bits, &words, room, need - give) {
            moved = true;
            moving.push(*index);
        }
    }
    moved
}

/// Whether the box at `outer` holds the one at `inner`, at any depth.
fn holds(arena: &[Placed], outer: usize, inner: usize) -> bool {
    arena[outer]
        .children
        .iter()
        .any(|child| *child == inner || holds(arena, *child, inner))
}

fn runs_across(direction: FlexDirection) -> bool {
    matches!(direction, FlexDirection::Row | FlexDirection::RowReverse)
}

fn along(size: Size<f32>, row: bool) -> f32 {
    if row { size.width } else { size.height }
}

fn axis(vector: egui::Vec2, row: bool) -> f32 {
    if row { vector.x } else { vector.y }
}

fn sides(edges: Rect<f32>, row: bool) -> f32 {
    if row {
        edges.left + edges.right
    } else {
        edges.top + edges.bottom
    }
}

/// What a container's children need along `row`'s axis on one line, with
/// `gap` between each two: a child that keeps its size at what it was laid
/// out at, and one that gives way (it grows, or shrinks for a cut) at what
/// it holds, since the layout may have squeezed or stretched it.
fn content_need(
    held: &Held,
    arena: &[Placed],
    (index, node): (usize, NodeId),
    (row, gap): (bool, f32),
    theme: &Rc<WidgetTheme>,
    measure: &mut Measure<'_>,
) -> f32 {
    let mut total = 0.0;
    let mut count = 0_u16;
    let laid = arena[index]
        .children
        .iter()
        .filter(|child| !crate::widget::kinds::in_title_bar(arena, index, **child));
    for (slot, child) in laid.enumerate() {
        let Ok(kid) = held.tree.child_at_index(node, slot) else {
            continue;
        };
        let (Ok(style), Ok(layout)) = (held.tree.style(kid), held.tree.layout(kid)) else {
            continue;
        };
        if style.display == Display::None || style.position == Position::Absolute {
            continue;
        }
        let gives = style.flex_grow > 0.0 || style.flex_shrink > 0.0;
        let size = if gives {
            natural(held, arena, (*child, kid), row, theme, measure)
        } else {
            along(layout.size, row)
        };
        let margin = if row {
            layout.margin.left + layout.margin.right
        } else {
            layout.margin.top + layout.margin.bottom
        };
        total += size + margin;
        count += 1;
    }
    total + gap * f32::from(count.saturating_sub(1))
}

/// What one widget holds along `row`'s axis, its padding and border in, at
/// least its `min_width` (or height), and its stated size where it states one.
fn natural(
    held: &Held,
    arena: &[Placed],
    (index, node): (usize, NodeId),
    row: bool,
    theme: &Rc<WidgetTheme>,
    measure: &mut Measure<'_>,
) -> f32 {
    let widget = &arena[index].widget;
    let stated = if row { widget.width } else { widget.height };
    if stated > 0.0 {
        return stated;
    }
    let at = crate::widget::arena::theme_at(measure.eng, arena, index, theme);
    let look = crate::widget::arena::look_of(arena, index, &at);
    let (floor, _) = crate::widget::arrange::bounds_of(widget, &look.style);
    let least = if row { floor.x } else { floor.y };
    let Ok(layout) = held.tree.layout(node) else {
        return least;
    };
    let edge = sides(layout.padding, row) + sides(layout.border, row);
    let inner = if held.tree.child_count(node) == 0 {
        axis(measure.leaf(index, &at), row)
    } else {
        let same_way = held
            .tree
            .style(node)
            .is_ok_and(|own| runs_across(own.flex_direction) == row);
        if same_way {
            let gap = axis(crate::widget::arrange::gap_of(widget, &look.style), row);
            content_need(held, arena, (index, node), (row, gap), theme, measure)
        } else {
            // Across its run: as much as its biggest child.
            let mut most = 0.0_f32;
            for slot in 0..held.tree.child_count(node) {
                if let Ok(kid) = held.tree.child_at_index(node, slot)
                    && let Ok(laid) = held.tree.layout(kid)
                {
                    most = most.max(along(laid.size, row));
                }
            }
            most
        }
    };
    (inner + edge).max(least)
}
