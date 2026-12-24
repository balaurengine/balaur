//! A convex polygon cut to another: a box's round corners cut what it holds
//! (`paint::Brush::round_since`).

use egui::Pos2;

/// Under this, in points, a point is on the edge it is cut by.
const NEAR: f32 = 0.01;

/// The shortest edge a cut fill keeps, in pixels: egui moves an edge's ends
/// inwards to draw it soft, and one shorter folds over itself.
pub(crate) const SHORTEST: f32 = 2.0;

/// The part of the convex polygon `points` inside the convex `outline`, both
/// clockwise on the screen: cut by the outline's edges one at a time.
pub(crate) fn within(mut points: Vec<Pos2>, outline: &[Pos2]) -> Vec<Pos2> {
    for (at, from) in outline.iter().enumerate() {
        let along = (outline[(at + 1) % outline.len()] - *from).normalized();
        // How far inside the edge, y growing down.
        let depth = |point: Pos2| {
            let deep = along.x * (point.y - from.y) - along.y * (point.x - from.x);
            if deep.abs() < NEAR { 0.0 } else { deep }
        };
        let mut kept = Vec::with_capacity(points.len() + 1);
        for (index, point) in points.iter().enumerate() {
            let next = points[(index + 1) % points.len()];
            let (here, there) = (depth(*point), depth(next));
            if here >= 0.0 {
                kept.push(*point);
            }
            if (here > 0.0 && there < 0.0) || (here < 0.0 && there > 0.0) {
                kept.push(point.lerp(next, here / (here - there)));
            }
        }
        points = kept;
    }
    points
}

/// The convex polygon `points` without its edges under `least`: of such an
/// edge's two ends the one where the outline turns less goes.
pub(crate) fn without_short_edges(mut points: Vec<Pos2>, least: f32) -> Vec<Pos2> {
    while points.len() > 3 {
        let count = points.len();
        let Some(at) = (0..count).find(|&at| points[at].distance(points[(at + 1) % count]) < least)
        else {
            break;
        };
        let turn = |at: usize| {
            let into = points[at] - points[(at + count - 1) % count];
            let out = points[(at + 1) % count] - points[at];
            1.0 - into.normalized().dot(out.normalized())
        };
        let next = (at + 1) % count;
        // Two points in one place turn by nothing between them: either goes.
        points.remove(if turn(at) < turn(next) { at } else { next });
    }
    points
}
