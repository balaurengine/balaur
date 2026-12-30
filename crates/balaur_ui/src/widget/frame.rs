//! How a widget's frame is painted from its style: a shadow, a fill or a
//! gradient, and an outline, solid, dashed or banded side by side.

use egui::Color32;

use crate::widget::paint;
use crate::widget::theme::Style;

/// A fill and its outline in dashes along the inside of its edge, round its
/// corners: six on, five off, as a guide over a picture is drawn.
fn dashed_frame(
    rect: egui::Rect,
    radius: egui::CornerRadius,
    fill: Color32,
    stroke: egui::Stroke,
) -> crate::widget::paint::Shape {
    let mut path = paint::edge_corners(rect, radius, stroke.width).concat();
    path.extend(path.first().copied());
    let mut shapes = vec![paint::filled(rect, radius, fill)];
    shapes.extend(paint::dashed(&path, stroke, 6.0, 5.0));
    paint::group(shapes)
}

/// A frame's fill and outline over `rect`. The outline is the style's stroke
/// at `stroke_width`, unless the widget states a `border`: then it fills that
/// band, side by side, which is the band the layout kept clear.
pub(crate) fn frame_shape(
    rect: egui::Rect,
    radius: egui::CornerRadius,
    fill: Color32,
    style: &Style,
) -> crate::widget::paint::Shape {
    let shadows = style.shadows.as_deref().unwrap_or(&[]);
    if style.gradient.is_none() && shadows.is_empty() {
        return outlined(rect, radius, fill, style);
    }
    let mut layers = Vec::new();
    // CSS draws the first shadow on top, so the list is laid from its end.
    for s in shadows.iter().rev().filter(|s| !s.inset) {
        layers.push(paint::shadow(
            rect,
            radius,
            egui::vec2(s.x, s.y),
            s.blur,
            s.spread,
            s.color,
        ));
    }
    let insets = shadows.iter().rev().filter(|s| s.inset);
    match &style.gradient {
        Some(g) => layers.push(paint::gradient(rect, radius, g)),
        None if !shadows.iter().any(|s| s.inset) => {
            layers.push(outlined(rect, radius, fill, style));
            return paint::stack(layers);
        }
        None => layers.push(paint::filled(rect, radius, fill)),
    }
    // Inside the edge, as CSS's inset shadow sits inside the border.
    let [left, top, right, bottom] = edge_sides(style);
    let inside = egui::Rect::from_min_max(
        rect.min + egui::vec2(left, top),
        rect.max - egui::vec2(right, bottom),
    );
    let inner = paint::grow_corners(radius, -left.max(top).max(right).max(bottom));
    for s in insets {
        layers.push(paint::inset_shadow(
            inside,
            inner,
            egui::vec2(s.x, s.y),
            s.blur,
            s.spread,
            s.color,
        ));
    }
    layers.push(outlined(rect, radius, Color32::TRANSPARENT, style));
    paint::stack(layers)
}

/// How wide the edge is on each side, left, top, right and bottom: the
/// widget's `border` band, else the stroke all round, else none.
fn edge_sides(style: &Style) -> [f32; 4] {
    match (style.stroke, style.border) {
        (None, _) => [0.0; 4],
        (Some(_), Some(sides)) => sides,
        (Some(_), None) => [style.stroke_px(); 4],
    }
}

/// The runs of an edge drawn on some sides only, `sides` as
/// [`edge_sides`] gives them: each a path along the sides that follow one
/// another, round the corner between two and square at an end. `None` where
/// the sides drawn are not of one width.
fn edge_runs(
    rect: egui::Rect,
    radius: egui::CornerRadius,
    [left, top, right, bottom]: [f32; 4],
) -> Option<(f32, Vec<Vec<egui::Pos2>>)> {
    // Clockwise, each side between the corner of its index and the next.
    let sides = [top, right, bottom, left];
    let width = sides.into_iter().fold(0.0_f32, f32::max);
    let drawn = sides.map(|side| side > 0.0);
    #[allow(clippy::float_cmp, reason = "sides stated alike, not measured")]
    if width <= 0.0 || sides.into_iter().any(|side| side > 0.0 && side != width) {
        return None;
    }
    let edge = rect.shrink(width / 2.0);
    let ends = [
        (
            egui::pos2(rect.min.x, edge.min.y),
            egui::pos2(rect.max.x, edge.min.y),
        ),
        (
            egui::pos2(edge.max.x, rect.min.y),
            egui::pos2(edge.max.x, rect.max.y),
        ),
        (
            egui::pos2(rect.max.x, edge.max.y),
            egui::pos2(rect.min.x, edge.max.y),
        ),
        (
            egui::pos2(edge.min.x, rect.max.y),
            egui::pos2(edge.min.x, rect.min.y),
        ),
    ];
    let corners = paint::edge_corners(rect, radius, width);
    let mut runs = Vec::new();
    for start in (0..4).filter(|&side| drawn[side] && !drawn[(side + 3) % 4]) {
        let mut path = vec![ends[start].0];
        let mut side = start;
        while drawn[(side + 1) % 4] {
            side = (side + 1) % 4;
            path.extend_from_slice(&corners[side]);
        }
        path.push(ends[side].1);
        runs.push(path);
    }
    Some((width, runs))
}

/// The fill and outline half of [`frame_shape`].
fn outlined(
    rect: egui::Rect,
    radius: egui::CornerRadius,
    fill: Color32,
    style: &Style,
) -> crate::widget::paint::Shape {
    let Some(color) = style.stroke else {
        return paint::filled(rect, radius, fill);
    };
    let [left, top, right, bottom] = edge_sides(style);
    #[allow(clippy::float_cmp, reason = "four sides stated alike, not measured")]
    if left == top && top == right && right == bottom && style.dashed == Some(true) {
        return dashed_frame(rect, radius, fill, egui::Stroke::new(left, color));
    }
    #[allow(clippy::float_cmp, reason = "four sides stated alike, not measured")]
    if left == top && top == right && right == bottom {
        return paint::rect(
            rect,
            radius,
            fill,
            egui::Stroke::new(left, color),
            egui::StrokeKind::Inside,
        );
    }
    if let Some((width, runs)) = edge_runs(rect, radius, [left, top, right, bottom]) {
        let mut shapes = vec![paint::filled(rect, radius, fill)];
        let stroke = egui::Stroke::new(width, color);
        for run in runs {
            if style.dashed == Some(true) {
                shapes.extend(paint::dashed(&run, stroke, 6.0, 5.0));
            } else {
                shapes.push(paint::line(run, stroke));
            }
        }
        return paint::group(shapes);
    }
    // Sides of different widths: egui strokes all four alike, so each band is
    // its own strip, square at the corners.
    let strips = [
        egui::Rect::from_min_max(rect.min, egui::pos2(rect.min.x + left, rect.max.y)),
        egui::Rect::from_min_max(rect.min, egui::pos2(rect.max.x, rect.min.y + top)),
        egui::Rect::from_min_max(egui::pos2(rect.max.x - right, rect.min.y), rect.max),
        egui::Rect::from_min_max(egui::pos2(rect.min.x, rect.max.y - bottom), rect.max),
    ];
    let mut shapes = vec![paint::filled(rect, radius, fill)];
    shapes.extend(
        strips
            .into_iter()
            .filter(egui::Rect::is_positive)
            .map(|strip| paint::filled(strip, 0.0, color)),
    );
    paint::group(shapes)
}

#[cfg(test)]
mod tests {
    use egui::Color32;

    use super::{edge_runs, outlined};
    use crate::widget::paint;
    use crate::widget::theme::Style;

    fn runs(sides: [f32; 4]) -> Option<(f32, Vec<Vec<egui::Pos2>>)> {
        let rect = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(100.0, 40.0));
        edge_runs(rect, egui::CornerRadius::same(12), sides)
    }

    #[test]
    fn a_tab_s_edge_runs_round_its_two_lower_corners() {
        let (width, found) = runs([1.0, 0.0, 1.0, 1.0]).expect("one width");
        assert!((width - 1.0).abs() < f32::EPSILON);
        assert_eq!(found.len(), 1, "one path down, along and up: {found:?}");
        let path = &found[0];
        assert_eq!(path[0], egui::pos2(99.5, 0.0));
        assert_eq!(path[path.len() - 1], egui::pos2(0.5, 0.0));
        let corner = egui::pos2(100.0, 40.0);
        assert!(
            path.iter().all(|at| at.distance(corner) > 4.0),
            "the path cuts the round corner: {path:?}"
        );
    }

    #[test]
    fn two_sides_apart_are_two_straight_runs() {
        let (_, found) = runs([2.0, 0.0, 2.0, 0.0]).expect("one width");
        assert_eq!(found.iter().map(Vec::len).collect::<Vec<_>>(), [2, 2]);
    }

    #[test]
    fn a_dashed_edge_on_one_side_draws_its_dashes() {
        let rect = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(26.0, 40.0));
        let lines = |dashed| {
            let style = Style {
                stroke: Some(Color32::RED),
                border: Some([0.0, 0.0, 0.0, 2.0]),
                dashed: Some(dashed),
                ..Style::default()
            };
            let shape = outlined(rect, egui::CornerRadius::ZERO, Color32::TRANSPARENT, &style);
            let paint::Shape::Vec(shapes) = shape else {
                panic!("a fill and its edge");
            };
            shapes.len() - 1
        };
        assert_eq!(lines(false), 1);
        assert_eq!(lines(true), 3, "6 on, 5 off along 26");
    }

    #[test]
    fn sides_of_two_widths_are_no_runs() {
        assert!(runs([1.0, 0.0, 1.0, 3.0]).is_none());
        assert!(runs([0.0; 4]).is_none());
    }
}
