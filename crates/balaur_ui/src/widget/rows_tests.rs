//! How far a tree row sits in for its depth.

use crate::widget::rows::indent_step;

#[test]
fn a_shallow_tree_level_indents_half_a_row() {
    assert_eq!(indent_step(30.0, 2, 300.0), 15.0);
}

#[test]
fn a_deep_row_gives_its_levels_at_most_four_tenths_of_its_width() {
    let depth = 12;
    let indent = indent_step(30.0, depth, 300.0);
    assert!((indent * depth as f32 - 120.0).abs() < 1e-3, "{indent}");
}
