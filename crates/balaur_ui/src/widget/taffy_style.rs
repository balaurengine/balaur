//! A widget's layout words as taffy's style: its axis, alignment, wrap,
//! overflow, box, flex share and grid, for [`super::taffy`] to solve.

use taffy::prelude::*;
use taffy::style::{Contain, Direction, Overflow};

use crate::vocabulary::words as w;
use crate::widget::node::Widget;

/// Which axis a container stacks along, from its kind; `reverse` runs a row
/// or a column from its far end.
fn direction(kind: &str, reverse: bool) -> FlexDirection {
    let reverse = reverse && matches!(kind, w::ROW | w::COLUMN);
    match (kind, reverse) {
        (w::ROW, false) => FlexDirection::Row,
        (w::ROW, true) => FlexDirection::RowReverse,
        (_, false) => FlexDirection::Column,
        (_, true) => FlexDirection::ColumnReverse,
    }
}

/// `safe` qualifies a position only; taffy stops stretching a stretch that
/// carries either word.
fn safety(safe: bool, positional: bool) -> taffy::style::AlignmentSafety {
    match (positional, safe) {
        (false, _) => taffy::style::AlignmentSafety::Default,
        (true, true) => taffy::style::AlignmentSafety::Safe,
        (true, false) => taffy::style::AlignmentSafety::Unsafe,
    }
}

/// An `align_items`, `align_self` or `justify_self` word; `None` for `auto`.
pub(crate) fn align_of(word: &str, safe: bool) -> Option<AlignItems> {
    use taffy::style::AlignItemsKeyword as K;
    let keyword = match word {
        w::AUTO => return None,
        w::START => K::Start,
        w::CENTER => K::Center,
        w::END => K::End,
        w::BASELINE => K::Baseline,
        _ => K::Stretch,
    };
    Some(AlignItems {
        keyword,
        safety: safety(safe, !matches!(keyword, K::Stretch | K::Baseline)),
    })
}

pub(crate) fn content_of(word: &str, safe: bool) -> AlignContent {
    use taffy::style::AlignContentKeyword as K;
    let keyword = match word {
        w::CENTER => K::Center,
        w::STRETCH => K::Stretch,
        w::BETWEEN => K::SpaceBetween,
        w::AROUND => K::SpaceAround,
        w::EVENLY => K::SpaceEvenly,
        // The flex ends, which a `reverse` or a `wrap_reverse` turns round.
        w::END => K::FlexEnd,
        _ => K::FlexStart,
    };
    AlignContent {
        keyword,
        safety: safety(
            safe,
            matches!(keyword, K::Center | K::FlexStart | K::FlexEnd),
        ),
    }
}

/// How a container wraps its children, from its `wrap_children` word.
fn wrap_of(word: &str) -> FlexWrap {
    use crate::vocabulary::words::wrapping as wr;
    match word {
        wr::WRAP => FlexWrap::Wrap,
        wr::WRAP_REVERSE => FlexWrap::WrapReverse,
        wr::BALANCE => FlexWrap::Balance,
        wr::BALANCE_REVERSE => FlexWrap::BalanceReverse,
        _ => FlexWrap::NoWrap,
    }
}

fn overflow_of(word: &str) -> Overflow {
    use crate::vocabulary::words::overflow as o;
    match word {
        o::CLIP => Overflow::Clip,
        o::HIDDEN => Overflow::Hidden,
        o::SCROLL => Overflow::Scroll,
        _ => Overflow::Visible,
    }
}

/// An `absolute` child's distance from one edge; below zero leaves it free.
fn inset_of(px: f32) -> LengthPercentageAuto {
    if px >= 0.0 { length(px) } else { auto() }
}

/// A length in design pixels as taffy takes it, or `auto` for zero — which is
/// what "hug your content" has always meant here.
pub(crate) fn size_or_auto(px: f32) -> Dimension {
    if px > 0.0 { length(px) } else { auto() }
}

/// A floor in design pixels, or none.
///
/// Zero rather than `auto`: CSS gives a flex item an automatic minimum of its
/// own content, so a panel holding a long log would refuse to be narrower
/// than the log and push its neighbours off the row. Nothing here has ever
/// had that floor, and `min_width` is how a scene asks for one.
pub(crate) fn floor_or_none(px: f32) -> LengthPercentageAuto {
    if px > 0.0 { length(px) } else { length(0.0) }
}

/// What box the sizes measure, what it keeps for content past its edge, and
/// where an `absolute` child sits. Taffy lays every node out left to right:
/// a mirrored one is the mirror image of that, which [`gather`] draws, so
/// its paddings, margins and insets swap sides with its children.
pub(crate) fn box_into(out: &mut Style, widget: &Widget, is_root: bool) {
    use crate::vocabulary::words::sizing;
    let layout = &widget.layout;
    out.box_sizing = if layout.box_sizing == sizing::CONTENT {
        BoxSizing::ContentBox
    } else {
        BoxSizing::BorderBox
    };
    out.direction = Direction::Ltr;
    out.overflow = taffy::geometry::Point {
        x: overflow_of(&layout.overflow),
        y: overflow_of(&layout.overflow),
    };
    out.scrollbar_width = layout.scrollbar_width.get();
    out.contain = match layout.contain {
        [true, true] => Contain::CONTENT,
        [true, false] => Contain::LAYOUT,
        [false, true] => Contain::PAINT,
        [false, false] => Contain::NONE,
    };
    // A root is placed by its anchor, never by taffy.
    if layout.absolute && !is_root {
        out.position = Position::Absolute;
        out.inset = Rect {
            left: inset_of(widget.inset[0]),
            top: inset_of(widget.inset[1]),
            right: inset_of(widget.inset[2]),
            bottom: inset_of(widget.inset[3]),
        };
    } else {
        // Taffy's default is static; every box holds its absolute children.
        out.position = Position::Relative;
    }
}

/// The flex fields: the direction from the kind, the wrap, and the share of
/// the line a child grows, shrinks and starts from.
pub(crate) fn flex_into(out: &mut Style, widget: &Widget) {
    let layout = &widget.layout;
    let grow = widget.grow.max(0.0);
    out.flex_direction = direction(&widget.kind, widget.reverse);
    out.flex_wrap = wrap_of(&layout.wrap_children);
    out.flex_line_count = layout.min_lines.max(1);
    out.flex_grow = grow;
    // `flex: 1 1 0` where it grows: content must not inflate the share it
    // starts from. A box that does not grow is never shrunk, but one that
    // scrolls what runs past it: giving way is what it scrolls for.
    out.flex_shrink = if layout.shrink.get() >= 0.0 {
        layout.shrink.get()
    } else if grow > 0.0 || crate::widget::node::scrolls_within(widget) {
        1.0
    } else {
        0.0
    };
    out.flex_basis = if layout.basis.get() >= 0.0 {
        length(layout.basis.get())
    } else if grow > 0.0 {
        length(0.0)
    } else {
        auto()
    };
}

/// A grid's tracks and areas, and any widget's placement in a grid above it.
/// Words that do not read were refused when the widget was applied, so a
/// failure here leaves the field at taffy's default.
pub(crate) fn grid_into(out: &mut Style, widget: &Widget) {
    use crate::widget::grid;
    let layout = &widget.layout;
    out.grid_row = grid::placement(&layout.row).unwrap_or_default();
    out.grid_column = grid::placement(&layout.column).unwrap_or_default();
    if widget.kind != w::GRID {
        return;
    }
    out.grid_template_columns = if layout.grid_columns.is_empty() {
        taffy::style_helpers::evenly_sized_tracks(2)
    } else {
        grid::template(&layout.grid_columns).unwrap_or_default()
    };
    out.grid_template_rows = grid::template(&layout.grid_rows).unwrap_or_default();
    out.grid_auto_columns = grid::auto_tracks(&layout.auto_columns).unwrap_or_default();
    out.grid_auto_rows = grid::auto_tracks(&layout.auto_rows).unwrap_or_default();
    out.grid_auto_flow = {
        use crate::vocabulary::words::flow as f;
        match layout.auto_flow.as_str() {
            f::COLUMN => GridAutoFlow::Column,
            f::ROW_DENSE => GridAutoFlow::RowDense,
            f::COLUMN_DENSE => GridAutoFlow::ColumnDense,
            _ => GridAutoFlow::Row,
        }
    };
    out.grid_template_areas = grid::areas(&layout.areas).ok().flatten();
}
