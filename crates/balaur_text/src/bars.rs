//! The bars a laid-out line draws with its glyphs: the boxes `[background]`
//! fills behind them, and underlines, strikethroughs and overlines.

use egui::{Color32, Rect, pos2};

use crate::markup;

/// The boxes behind one laid-out line's marked runs, each from over its
/// tallest glyph to under its lowest.
pub(crate) fn backgrounds(
    run: &cosmic_text::LayoutRun<'_>,
    parsed: &markup::Markup,
) -> Vec<(Rect, Option<Color32>)> {
    // The box over and under the baseline, in ems.
    const OVER: f32 = 1.0;
    const UNDER: f32 = 0.34;
    let mut boxes: Vec<(Rect, Option<Color32>)> = Vec::new();
    let mut last = None;
    for glyph in run.glyphs {
        let color = parsed.spans.get(glyph.metadata).and_then(|s| s.background);
        if color.is_some() {
            let rect = Rect::from_min_max(
                pos2(glyph.x, run.line_y - glyph.font_size * OVER),
                pos2(glyph.x + glyph.w, run.line_y + glyph.font_size * UNDER),
            );
            match boxes.last_mut() {
                Some((along, _)) if last == color => *along = along.union(rect),
                _ => boxes.push((rect, color)),
            }
        }
        last = color;
    }
    boxes
}

/// The underline, strikethrough and overline bars of one laid-out line, with
/// the colour each names: placed the way cosmic-text's own renderer places
/// them (`render.rs`), from the face's metrics.
pub(crate) fn decorations(run: &cosmic_text::LayoutRun<'_>) -> Vec<(Rect, Option<Color32>)> {
    let colour = |c: Option<cosmic_text::Color>| {
        c.map(|c| Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), c.a()))
    };
    let mut bars = Vec::new();
    for span in run.decorations {
        let glyphs = &run.glyphs[span.glyph_range.clone()];
        // Min and max over every glyph, since a right-to-left run is stored
        // right to left.
        let (left, right) = glyphs
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(l, r), g| {
                (l.min(g.x), r.max(g.x + g.w))
            });
        if right <= left {
            continue;
        }
        let data = &span.data;
        let lines = &data.text_decoration;
        let size = span.font_size;
        let thick = |metrics: &cosmic_text::DecorationMetrics| (metrics.thickness * size).max(1.0);
        let bar = |y: f32, height: f32| Rect::from_min_max(pos2(left, y), pos2(right, y + height));
        let under = thick(&data.underline_metrics);
        let under_y = run.line_y - data.underline_metrics.offset * size;
        let under_colour = colour(lines.underline_color_opt.or(span.color_opt));
        match lines.underline {
            cosmic_text::UnderlineStyle::None => {}
            cosmic_text::UnderlineStyle::Single => bars.push((bar(under_y, under), under_colour)),
            cosmic_text::UnderlineStyle::Double => {
                bars.push((bar(under_y, under), under_colour));
                bars.push((bar(under_y + under * 2.0, under), under_colour));
            }
        }
        if lines.strikethrough {
            let height = thick(&data.strikethrough_metrics);
            let y = run.line_y - data.strikethrough_metrics.offset * size;
            bars.push((
                bar(y, height),
                colour(lines.strikethrough_color_opt.or(span.color_opt)),
            ));
        }
        if lines.overline {
            let y = (run.line_y - data.ascent * size).max(run.line_top);
            bars.push((
                bar(y, under),
                colour(lines.overline_color_opt.or(span.color_opt)),
            ));
        }
    }
    bars
}
