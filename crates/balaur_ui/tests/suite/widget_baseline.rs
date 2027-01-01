//! A row or a grid with `align_items = "baseline"`: the letters of each
//! child's first line stand on one line, whatever their sizes.

use crate::support::*;
use crate::widget_layout::close;

/// Where the letters of each child stand, left to right: the bottom of the
/// first glyph each one drew. `H` has nothing under its baseline.
fn stands(container: &toml::Value, children: &[toml::Value]) -> Vec<f32> {
    let (_dir, app) = app_with_editor_fonts();
    let root = add_widget(&app, container);
    let kids: Vec<_> = children
        .iter()
        .enumerate()
        .map(|(i, params)| add_child_widget(&app, root, &format!("c{i}"), params))
        .collect();
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let drawn = glyphs(&pass(&app, &ctx, Vec::new()));
    kids.iter()
        .map(|kid| {
            let rect = balaur_ui::widget_rect(*kid).expect("the child drew");
            drawn
                .iter()
                .map(|(glyph, _)| *glyph)
                .filter(|glyph| rect.x_range().contains(glyph.center().x))
                .min_by(|a, b| a.min.y.total_cmp(&b.min.y))
                .expect("the child drew a letter")
                .max
                .y
        })
        .collect()
}

fn row() -> toml::Value {
    toml::toml! {
        kind = "row" x = 0.0 y = 0.0 width = 600.0 padding = 0.0
        widget_layout = { gap = [8.0, 0.0], align_items = "baseline" }
    }
    .into()
}

fn level(stands: &[f32]) -> bool {
    stands.iter().all(|at| close(*at, stands[0]))
}

#[test]
fn labels_of_two_sizes_stand_on_one_line() {
    let at = stands(
        &row(),
        &[
            toml::toml! { kind = "label" text = "H" font_size = 16.0 }.into(),
            toml::toml! { kind = "label" text = "H" font_size = 60.0 }.into(),
        ],
    );
    assert!(level(&at), "{at:?}");
}

#[test]
fn a_label_s_padding_and_its_wrapped_lines_keep_its_first_line_level() {
    let at = stands(
        &row(),
        &[
            toml::toml! { kind = "label" text = "H" font_size = 40.0 }.into(),
            toml::toml! { kind = "label" text = "H" font_size = 16.0 padding = [0.0, 30.0, 0.0, 4.0] }.into(),
            toml::toml! { kind = "label" text = "H H H" font_size = 20.0 width = 24.0 widget_text = { wrap = true } }.into(),
        ],
    );
    assert!(level(&at), "{at:?}");
}

#[test]
fn a_button_s_caption_stands_with_a_label_s() {
    let at = stands(
        &row(),
        &[
            toml::toml! { kind = "label" text = "H" font_size = 48.0 }.into(),
            toml::toml! { kind = "button" text = "H" font_size = 14.0 }.into(),
            toml::toml! { kind = "button" text = "H" font_size = 14.0 height = 50.0 }.into(),
        ],
    );
    assert!(level(&at), "{at:?}");
}

#[test]
fn a_row_in_a_row_stands_by_its_first_child() {
    let (_dir, app) = app_with_editor_fonts();
    let root = add_widget(&app, &row());
    let big = add_child_widget(
        &app,
        root,
        "big",
        &toml::toml! { kind = "label" text = "H" font_size = 60.0 }.into(),
    );
    let inner = add_child_widget(
        &app,
        root,
        "inner",
        &toml::toml! { kind = "row" padding = 0.0 widget_layout = { align_items = "baseline" } }
            .into(),
    );
    let small = add_child_widget(
        &app,
        inner,
        "small",
        &toml::toml! { kind = "label" text = "H" font_size = 16.0 }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let drawn = glyphs(&pass(&app, &ctx, Vec::new()));
    let stand = |kid| {
        let rect = balaur_ui::widget_rect(kid).expect("drew");
        let glyph = drawn
            .iter()
            .find(|(glyph, _)| rect.x_range().contains(glyph.center().x));
        glyph.expect("a letter").0.max.y
    };
    assert!(
        close(stand(big), stand(small)),
        "{} and {}",
        stand(big),
        stand(small)
    );
}

#[test]
fn a_grid_s_cells_stand_on_one_line() {
    let grid = toml::toml! {
        kind = "grid" x = 0.0 y = 0.0 width = 400.0 padding = 0.0
        widget_grid = { grid_columns = "auto 1fr" }
        widget_layout = { gap = [8.0, 0.0], align_items = "baseline" }
    };
    let at = stands(
        &grid.into(),
        &[
            toml::toml! { kind = "label" text = "H" font_size = 44.0 }.into(),
            toml::toml! { kind = "label" text = "H" font_size = 14.0 }.into(),
        ],
    );
    assert!(level(&at), "{at:?}");
}

#[test]
fn a_child_with_no_text_stands_on_its_bottom_edge() {
    let (_dir, app) = app_with_editor_fonts();
    let root = add_widget(&app, &row());
    let word = add_child_widget(
        &app,
        root,
        "word",
        &toml::toml! { kind = "label" text = "H" font_size = 60.0 }.into(),
    );
    let bar = add_child_widget(
        &app,
        root,
        "bar",
        &toml::toml! { kind = "panel" width = 20.0 height = 10.0 }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let drawn = glyphs(&pass(&app, &ctx, Vec::new()));
    let across = balaur_ui::widget_rect(word).expect("drew").x_range();
    let letter = drawn.iter().find(|(at, _)| across.contains(at.center().x));
    let stands = letter.expect("a letter").0.max.y;
    let bottom = balaur_ui::widget_rect(bar).expect("drew").max.y;
    assert!(close(stands, bottom), "{stands} and {bottom}");
}
