//! The small controls: a spinner, the radio a grouped checkbox is, and a
//! switch with its words.

#[allow(unused_imports, reason = "each suite uses part of the shared helpers")]
use crate::support::*;

/// Every disc a pass painted, nested shapes included: centre and radius.
fn discs(out: &egui::FullOutput) -> Vec<(egui::Pos2, f32)> {
    fn walk(shape: &egui::Shape, into: &mut Vec<(egui::Pos2, f32)>) {
        match shape {
            egui::epaint::Shape::Circle(c) => into.push((c.center, c.radius)),
            egui::epaint::Shape::Vec(inner) => inner.iter().for_each(|one| walk(one, into)),
            _ => {}
        }
    }
    let mut painted = Vec::new();
    for clipped in &out.shapes {
        walk(&clipped.shape, &mut painted);
    }
    painted
}

// A spinner is as big as its role says and turns on the engine's clock under
// a fixed step: the same frame twice is the same picture, a later one is not.
#[test]
fn a_spinner_turns_with_the_engine_clock_at_its_role_s_size() {
    let (dir, mut app) = app();
    app.set_fixed_dt(Some(1.0 / 60.0));
    std::fs::create_dir_all(dir.path().join("themes")).unwrap();
    std::fs::write(
        dir.path().join("themes/spin.toml"),
        "type = \"widget_theme\"\n\n[roles.small]\nheight = 16\n",
    )
    .unwrap();
    let plain = add_widget(
        &app,
        &toml::toml! { kind = "spinner" theme = "themes/spin.toml" x = 20.0 y = 20.0 }.into(),
    );
    let small = add_widget(
        &app,
        &toml::toml! { kind = "spinner" role = "small" theme = "themes/spin.toml" x = 80.0 y = 20.0 }
            .into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let side = |node| balaur_ui::widget_rect(node).expect("it drew").size();
    assert_eq!(side(plain), egui::vec2(24.0, 24.0), "daisyUI's loading-md");
    assert_eq!(side(small), egui::vec2(16.0, 16.0));
    let ends = |out: &egui::FullOutput| {
        let mut ends = discs(out);
        ends.sort_by(|a, b| a.0.x.total_cmp(&b.0.x));
        ends
    };
    let first = ends(&pass(&app, &ctx, vec![]));
    assert_eq!(first.len(), 4, "two round ends each: {first:?}");
    assert_eq!(
        first,
        ends(&pass(&app, &ctx, vec![])),
        "the engine has not stepped"
    );
    app.tick(0.2);
    assert_ne!(first, ends(&pass(&app, &ctx, vec![])), "it turned");
}

// A checkbox in a radio group is a circle, and on, a dot inside a ring.
#[test]
fn a_checkbox_in_a_radio_group_is_round() {
    let (_dir, app) = app();
    let on = add_widget(
        &app,
        &toml::toml! { kind = "checkbox" text = "Small" x = 20.0 y = 20.0 widget_check = { radio_group = "size", checked = true } }
            .into(),
    );
    add_widget(
        &app,
        &toml::toml! { kind = "checkbox" text = "Ticked" x = 20.0 y = 80.0 widget_check = { checked = true } }
            .into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let row = balaur_ui::widget_rect(on).expect("it drew");
    let inside = discs(&out)
        .into_iter()
        .filter(|(centre, _)| row.contains(*centre))
        .count();
    assert_eq!(inside, 2, "a ring and a dot on the radio");
    assert!(
        discs(&out).iter().all(|(centre, _)| centre.y < 60.0),
        "and none on a plain ticked box"
    );
}

// A switch draws its caption after its track, as a checkbox does, and is
// measured with it.
#[test]
fn a_switch_draws_its_caption_after_its_track() {
    let (_dir, app) = app();
    let bare = add_widget(
        &app,
        &toml::toml! { kind = "switch" x = 20.0 y = 20.0 }.into(),
    );
    let worded = add_widget(
        &app,
        &toml::toml! { kind = "switch" text = "Sounds" x = 20.0 y = 80.0 }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let width = |node| balaur_ui::widget_rect(node).expect("it drew").width();
    assert!(
        width(worded) > width(bare) + 30.0,
        "{} beside {}",
        width(worded),
        width(bare)
    );
    let (_, at) = texts(&out)
        .into_iter()
        .find(|(text, _)| text == "Sounds")
        .expect("the caption is drawn");
    assert!(at.x > balaur_ui::widget_rect(bare).expect("it drew").right() - 1.0);
}

// An icon is named in the theme's icon font: a button's, a row's and a
// mark's draw the glyph the font calls that, and a name the font has no
// glyph for draws nothing.
#[test]
fn icons_are_named_in_the_theme_s_icon_font() {
    let (dir, app) = app_with_editor_fonts();
    std::fs::create_dir_all(dir.path().join("themes")).unwrap();
    std::fs::write(
        dir.path().join("themes/icons.toml"),
        "type = \"widget_theme\"\n\n[fonts]\nicon = \"fonts/Phosphor.ttf\"\n",
    )
    .unwrap();
    add_widget(
        &app,
        &toml::toml! { kind = "button" text = "Add" theme = "themes/icons.toml" x = 20.0 y = 20.0 widget_button = { icon = "plus" } }
            .into(),
    );
    add_widget(
        &app,
        &toml::toml! {
            kind = "list" theme = "themes/icons.toml" x = 20.0 y = 80.0 width = 200.0 height = 60.0
            widget_rows = { row_height = 20.0, items = [{ label = "Assets", key = "a", icon = "folder", marks = [{ name = "lock", icon = "lock" }] }] }
        }
        .into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let drawn: Vec<String> = texts(&pass(&app, &ctx, vec![]))
        .into_iter()
        .map(|(text, _)| text)
        .collect();
    for (name, glyph) in [
        ("plus", "\u{E3D4}"),
        ("folder", "\u{E24A}"),
        ("lock", "\u{E2FA}"),
    ] {
        assert!(
            drawn.iter().any(|text| text == glyph),
            "{name} did not draw: {drawn:?}"
        );
    }
}

// A `loading` button draws a spinner before its caption, in place of its
// icon and at the icon's size, as daisyUI's loading button.
#[test]
fn a_loading_button_spins_before_its_caption() {
    let (_dir, app) = app();
    let idle = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "Save" x = 20.0 y = 20.0 }.into(),
    );
    let busy = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "Save" x = 20.0 y = 80.0 widget_button = { loading = true } }
            .into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let rect = |node| balaur_ui::widget_rect(node).expect("it drew");
    let (idle, busy) = (rect(idle), rect(busy));
    let ends: Vec<(egui::Pos2, f32)> = discs(&out)
        .into_iter()
        .filter(|(centre, _)| busy.contains(*centre))
        .collect();
    assert_eq!(ends.len(), 2, "the ring's two round ends: {ends:?}");
    assert!(
        ends.iter().all(|(centre, _)| centre.x < busy.center().x),
        "before the caption"
    );
    assert!(
        discs(&out)
            .iter()
            .all(|(centre, _)| !idle.contains(*centre))
    );
    assert!(busy.width() > idle.width(), "the spinner takes its room");
}

// A card in a list that names a `sheet` shows its `region` of it, in the
// picture's own pixels, as an atlas picker shows its tiles.
#[test]
fn a_card_shows_its_region_of_the_list_s_sheet() {
    let (dir, app) = app();
    let mut sheet = image::RgbaImage::new(32, 16);
    for (x, _, pixel) in sheet.enumerate_pixels_mut() {
        *pixel = if x < 16 {
            image::Rgba([255, 0, 0, 255])
        } else {
            image::Rgba([0, 0, 255, 255])
        };
    }
    sheet.save(dir.path().join("sheet.png")).unwrap();
    add_widget(
        &app,
        &toml::toml! {
            kind = "list" x = 0.0 y = 0.0 width = 240.0 height = 120.0
            widget_list = { sheet = "sheet.png", grid_columns = "repeat(2, 1fr)" }
            widget_rows = { items = [{ label = "left", region = [0.0, 0.0, 16.0, 16.0] }, { label = "right", region = [16.0, 0.0, 16.0, 16.0] }] }
        }
        .into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    // A picture's quad spans its region's whole height; a glyph's is a sliver
    // of the atlas.
    let mut faces: Vec<egui::Rect> = glyphs(&pass(&app, &ctx, vec![]))
        .into_iter()
        .filter(|(_, uv)| uv.height() > 0.9)
        .map(|(_, uv)| uv)
        .collect();
    faces.sort_by(|a, b| a.min.x.total_cmp(&b.min.x));
    assert_eq!(faces.len(), 2, "{faces:?}");
    assert!(faces[0].min.x.abs() < 0.01 && (faces[0].max.x - 0.5).abs() < 0.01);
    assert!((faces[1].min.x - 0.5).abs() < 0.01 && (faces[1].max.x - 1.0).abs() < 0.01);
}

// A button that is one glyph is square: its role's height both ways,
// whatever side padding a captioned button of the role takes.
#[test]
fn a_button_that_is_one_glyph_is_square() {
    let (dir, app) = app_with_editor_fonts();
    std::fs::create_dir_all(dir.path().join("themes")).unwrap();
    std::fs::write(
        dir.path().join("themes/square.toml"),
        "type = \"widget_theme\"\n\n[fonts]\nicon = \"fonts/Phosphor.ttf\"\n\n[button]\nheight = 30\npadding_x = 14\n",
    )
    .unwrap();
    let mark = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "" theme = "themes/square.toml" x = 20.0 y = 20.0 widget_button = { icon = "x-bold" } }
            .into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    pass(&app, &ctx, vec![]);
    let rect = balaur_ui::widget_rect(mark).expect("it drew");
    assert!(
        (rect.width() - 30.0).abs() < 0.6 && (rect.height() - 30.0).abs() < 0.6,
        "{rect:?}"
    );
}

// A list's rows are as far apart as its theme says where the list states no
// `row_height` of its own.
#[test]
fn a_list_takes_its_row_pitch_from_its_theme() {
    let (dir, app) = app();
    std::fs::create_dir_all(dir.path().join("themes")).unwrap();
    std::fs::write(
        dir.path().join("themes/rows.toml"),
        "type = \"widget_theme\"\n\n[list]\nrow_height = 31\n",
    )
    .unwrap();
    add_widget(
        &app,
        &toml::toml! {
            kind = "list" theme = "themes/rows.toml" x = 20.0 y = 20.0 width = 200.0 height = 200.0
            widget_rows = { items = [{ label = "One", key = "a" }, { label = "Two", key = "b" }] }
        }
        .into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let drawn = texts(&pass(&app, &ctx, vec![]));
    let at = |label: &str| {
        drawn
            .iter()
            .find(|(text, _)| text == label)
            .expect(label)
            .1
            .y
    };
    let pitch = at("Two") - at("One");
    assert!((pitch - 31.0).abs() < 0.6, "the rows are {pitch} apart");
}

// A one-glyph button's ink sits in the middle of its box: the icon face's
// bearings are its outlines', so nothing is drawn off to one side.
#[test]
fn a_lone_glyph_is_drawn_in_the_middle_of_its_button() {
    let (dir, app) = app_with_editor_fonts();
    std::fs::create_dir_all(dir.path().join("themes")).unwrap();
    std::fs::write(
        dir.path().join("themes/square.toml"),
        "type = \"widget_theme\"\n\n[fonts]\nicon = \"fonts/Phosphor.ttf\"\n\n[button]\nheight = 30\n",
    )
    .unwrap();
    let mark = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "" theme = "themes/square.toml" x = 20.0 y = 20.0 widget_button = { icon = "stop" } }
            .into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let rect = balaur_ui::widget_rect(mark).expect("it drew");
    let ink = out
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::epaint::Shape::Text(t) => Some(t.galley.mesh_bounds.translate(t.pos.to_vec2())),
            _ => None,
        })
        .expect("the glyph is drawn");
    assert!(
        (ink.center().x - rect.center().x).abs() < 1.0,
        "ink {ink:?} in {rect:?}"
    );
}

// A role's `flex_direction = "column"` stacks a button's caption under its
// icon, as a tab bar's tab: the icon in the upper half, and the box as wide
// as the wider part rather than both side by side.
#[test]
fn a_column_button_draws_its_caption_under_its_icon() {
    let (dir, app) = app_with_editor_fonts();
    std::fs::create_dir_all(dir.path().join("themes")).unwrap();
    std::fs::write(
        dir.path().join("themes/tab.toml"),
        "type = \"widget_theme\"\n\n[fonts]\nicon = \"fonts/Phosphor.ttf\"\n\n[roles.tab]\nflex_direction = \"column\"\nheight = 60\n\n[roles.side]\nheight = 60\n",
    )
    .unwrap();
    let place = |role: &str, y: f64| {
        add_widget(
            &app,
            &toml::toml! { kind = "button" role = role text = "Games" theme = "themes/tab.toml" x = 20.0 y = y widget_button = { icon = "stop" } }
                .into(),
        )
    };
    let tab = place("tab", 20.0);
    let side = place("side", 120.0);
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let rect = |node| balaur_ui::widget_rect(node).expect("it drew");
    let (tab, side) = (rect(tab), rect(side));
    let icon = out
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::epaint::Shape::Text(t) if tab.contains(t.pos) => {
                Some(t.galley.rect.translate(t.pos.to_vec2()))
            }
            _ => None,
        })
        .expect("the icon is drawn");
    assert!(
        icon.center().y < tab.center().y - 2.0,
        "icon {icon:?} over the caption in {tab:?}"
    );
    assert!(tab.width() < side.width(), "{tab:?} narrower than {side:?}");
}

// A picker's button: its words, then a chevron a gap after them, as wide as
// both. The glyph is the icon font's, drawn right of the caption.
#[test]
fn a_trailing_icon_is_drawn_after_the_caption() {
    let (dir, app) = app_with_editor_fonts();
    std::fs::create_dir_all(dir.path().join("themes")).unwrap();
    std::fs::write(
        dir.path().join("themes/pick.toml"),
        "type = \"widget_theme\"\n\n[fonts]\nicon = \"fonts/Phosphor.ttf\"\n",
    )
    .unwrap();
    let place = |trailing: &str, y: f64| {
        add_widget(
            &app,
            &toml::toml! { kind = "button" text = "French" theme = "themes/pick.toml" x = 20.0 y = y widget_button = { trailing_icon = trailing } }
                .into(),
        )
    };
    let plain = place("", 20.0);
    let chevron = place("stop", 120.0);
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let rect = |node| balaur_ui::widget_rect(node).expect("it drew");
    let (plain, chevron) = (rect(plain), rect(chevron));
    assert!(
        chevron.width() > plain.width() + 6.0,
        "{chevron:?} holds the glyph beside the words of {plain:?}"
    );
    let glyph = out
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::epaint::Shape::Text(t) if chevron.contains(t.pos) => {
                Some(t.galley.rect.translate(t.pos.to_vec2()))
            }
            _ => None,
        })
        .max_by(|a, b| a.min.x.total_cmp(&b.min.x))
        .expect("the glyph is drawn");
    assert!(
        glyph.min.x > chevron.center().x,
        "the glyph {glyph:?} sits after the words in {chevron:?}"
    );
}

// A Start button's price: the trailing words worn as a chip of the role
// `trailing_role` names, on its fill inside its padding, after the caption,
// and the button as wide as both.
#[test]
fn a_trailing_role_wears_the_trailing_part_as_a_chip() {
    let (dir, app) = app_with_editor_fonts();
    std::fs::create_dir_all(dir.path().join("themes")).unwrap();
    std::fs::write(
        dir.path().join("themes/price.toml"),
        "type = \"widget_theme\"\n\n[fonts]\nicon = \"fonts/Phosphor.ttf\"\n\n\
         [roles.price]\nfill = \"#ffcc00\"\ntext_color = \"#112233\"\npadding_x = 6\npadding_y = 2\n",
    )
    .unwrap();
    let place = |role: &str, y: f64| {
        add_widget(
            &app,
            &toml::toml! { kind = "button" text = "Start" theme = "themes/price.toml" x = 20.0 y = y widget_button = { trailing = "100", trailing_role = role } }
                .into(),
        )
    };
    let bare = place("", 20.0);
    let chip = place("price", 120.0);
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let rect = |node| balaur_ui::widget_rect(node).expect("it drew");
    let (bare, chip) = (rect(bare), rect(chip));
    let gold = egui::Color32::from_rgb(0xff, 0xcc, 0x00);
    let pill = out
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::epaint::Shape::Rect(r) if r.fill == gold && chip.contains_rect(r.rect) => {
                Some(r.rect)
            }
            _ => None,
        })
        .expect("the chip's fill is drawn inside the button, which measured room for it");
    assert!(
        !out.shapes.iter().any(|s| matches!(&s.shape,
            egui::epaint::Shape::Rect(r) if r.fill == gold && bare.contains_rect(r.rect))),
        "no chip on {bare:?}, which names no role"
    );
    assert!(
        pill.center().x > chip.center().x,
        "the chip {pill:?} sits after the caption in {chip:?}"
    );
    let ink = egui::Color32::from_rgb(0x11, 0x22, 0x33);
    let words = out.shapes.iter().any(|s| match &s.shape {
        egui::epaint::Shape::Text(t) => {
            pill.contains(t.pos + t.galley.rect.center().to_vec2()) && t.fallback_color == ink
        }
        _ => false,
    });
    assert!(words, "the price is drawn on the chip in the role's ink");
}

// The words of a chip in its role's own weight, whatever the button's.
#[test]
fn a_trailing_chips_words_draw_in_its_roles_weight() {
    let (dir, app) = app_with_editor_fonts();
    std::fs::create_dir_all(dir.path().join("themes")).unwrap();
    std::fs::write(
        dir.path().join("themes/price.toml"),
        "type = \"widget_theme\"\n\n[roles.plain]\nfont_size = 12\n\n[roles.bold]\nfont_size = 12\nfont_weight = 700\n",
    )
    .unwrap();
    for (role, words, y) in [("plain", "100", 20.0), ("bold", "200", 80.0)] {
        add_widget(
            &app,
            &toml::toml! { kind = "button" text = "Buy" theme = "themes/price.toml" x = 20.0 y = y widget_button = { trailing = words, trailing_role = role } }
                .into(),
        );
    }
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let face = |words: &str| {
        out.shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::epaint::Shape::Text(t) if t.galley.text() == words => {
                    Some(t.galley.job.sections[0].format.font_id.family.clone())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("no {words} in {:?}", texts(&out)))
    };
    assert_ne!(face("200"), face("100"), "700 is another face than regular");
}

// An outlined badge at a button's end: the role's stroke round the chip,
// inside its box.
#[test]
fn a_trailing_chip_is_outlined_in_its_roles_stroke() {
    let (dir, app) = app_with_editor_fonts();
    std::fs::create_dir_all(dir.path().join("themes")).unwrap();
    std::fs::write(
        dir.path().join("themes/tag.toml"),
        "type = \"widget_theme\"\n\n[roles.tag]\nstroke = \"#ffcc00\"\nstroke_width = 1.5\npadding_x = 6\npadding_y = 2\n",
    )
    .unwrap();
    let button = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "Download" theme = "themes/tag.toml" x = 20.0 y = 20.0 widget_button = { trailing = "Free account", trailing_role = "tag" } }
            .into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let button = balaur_ui::widget_rect(button).expect("it drew");
    let gold = egui::Color32::from_rgb(0xff, 0xcc, 0x00);
    let edge = out
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::epaint::Shape::Rect(r) if r.stroke.color == gold => {
                Some((r.rect, r.stroke.width))
            }
            _ => None,
        })
        .expect("the chip's edge is drawn");
    assert!(button.contains_rect(edge.0), "{edge:?} inside {button:?}");
    assert!((edge.1 - 1.5).abs() < 0.01, "as wide as the role says");
}

// A button that is its trailing chip alone, a level's badge, wears it
// centred: no gap is kept before it with nothing there.
#[test]
fn a_button_that_is_its_trailing_chip_alone_wears_it_centred() {
    let (dir, app) = app_with_editor_fonts();
    std::fs::create_dir_all(dir.path().join("themes")).unwrap();
    std::fs::write(
        dir.path().join("themes/level.toml"),
        "type = \"widget_theme\"\n\n[roles.level]\nfill = \"#ffcc00\"\npadding_x = 4\npadding_y = 1\n",
    )
    .unwrap();
    let chip = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "" theme = "themes/level.toml" x = 20.0 y = 20.0 widget_button = { trailing = "A1", trailing_role = "level" } }
            .into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let button = balaur_ui::widget_rect(chip).expect("it drew");
    let gold = egui::Color32::from_rgb(0xff, 0xcc, 0x00);
    let pill = out
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::epaint::Shape::Rect(r) if r.fill == gold => Some(r.rect),
            _ => None,
        })
        .expect("the chip's fill is drawn");
    assert!(
        (pill.center().x - button.center().x).abs() < 0.6,
        "the chip {pill:?} stands in the middle of {button:?}"
    );
}
