//! A role's look on a control: the theme a subtree wears, a button's face and
//! its picture's plate, cut and size.

#[allow(unused_imports, reason = "each suite uses part of the shared helpers")]
use crate::support::*;

/// The roles the face tests read.
fn face_theme(dir: &std::path::Path) {
    std::fs::create_dir_all(dir.join("themes")).unwrap();
    std::fs::write(
        dir.join("themes/face.toml"),
        "type = \"widget_theme\"\n\n[fonts]\nicon = \"fonts/Phosphor.ttf\"\n\n[roles.row]\ntext_align = \"start\"\n\n[roles.mark]\nicon_fill = \"#ffffff\"\n\n[roles.avatar]\nicon_corner_radius = \"full\"\n\n[roles.choice]\nicon_align = \"edge\"\npadding_x = 10\n",
    )
    .unwrap();
}

/// The parts of a button's face drawn in `within`, in the order they are
/// painted: a picture a textured box, a caption a mesh or a galley.
fn face_parts(out: &egui::FullOutput, within: egui::Rect) -> Vec<egui::Rect> {
    out.shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::epaint::Shape::Rect(r) if r.brush.is_some() => Some(r.rect),
            egui::epaint::Shape::Mesh(m) => Some(m.calc_bounds()),
            egui::epaint::Shape::Text(t) => Some(t.visual_bounding_rect()),
            _ => None,
        })
        .filter(|rect| rect.is_positive() && within.contains_rect(*rect))
        .collect()
}

// A scroll is solved as a tree of its own; measuring a leaf in it must resolve the ancestor's
// theme, or the themeless look is cached and drawn.
#[test]
fn a_widget_under_a_scroll_keeps_its_ancestor_s_theme() {
    let (dir, app) = app_with_editor_fonts();
    std::fs::create_dir_all(dir.path().join("themes")).unwrap();
    std::fs::write(
        dir.path().join("themes/ink.toml"),
        "type = \"widget_theme\"\n\n[fonts]\nicon = \"fonts/Phosphor.ttf\"\n\n[colors]\nmark = \"#5b6670\"\n\n[roles.transport]\nwidth = 26\nheight = 26\ntext_color = \"mark\"\n",
    )
    .unwrap();
    let icon = "\u{e1dc}";
    let root = add_widget(
        &app,
        &toml::toml! { kind = "column" theme = "themes/ink.toml" x = 0.0 y = 0.0 width = 300.0 height = 120.0 }
            .into(),
    );
    let kid = |parent, name: &str, params: toml::Value| {
        let node = balaur::scene::spawn_node(&mut app.engine.world_mut(), name, parent);
        add_widget_to(&app, node, &params);
        node
    };
    let scroll = kid(
        root,
        "Scroll",
        toml::toml! { kind = "scroll" grow = 1 }.into(),
    );
    let strip = kid(
        scroll,
        "Strip",
        toml::toml! { kind = "row" grow = 1 }.into(),
    );
    kid(
        strip,
        "Mark",
        toml::toml! { kind = "button" text = "" role = "transport" widget_button = { icon = "cursor" } }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let ink = out
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::epaint::Shape::Text(text) if text.galley.text() == icon => {
                Some(text.fallback_color)
            }
            _ => None,
        })
        .expect("the glyph drew");
    assert_eq!(
        ink,
        egui::Color32::from_rgb(0x5b, 0x66, 0x70),
        "the glyph took no theme"
    );
}

#[test]
fn a_role_puts_a_button_s_face_at_its_left_edge() {
    let (dir, app) = app_with_editor_fonts();
    face_theme(dir.path());
    let icon = "\u{e1dc}";
    let left = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "go" width = 200.0 role = "row" theme = "themes/face.toml" x = 0.0 y = 0.0 widget_button = { icon = "cursor" } }
            .into(),
    );
    let _middle = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "go" width = 200.0 theme = "themes/face.toml" x = 0.0 y = 100.0 widget_button = { icon = "cursor" } }
            .into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let at = |upper: bool| {
        texts(&out)
            .into_iter()
            .find(|(t, p)| t == icon && (p.y < 50.0) == upper)
            .map(|(_, p)| p.x)
            .expect("the icon drew")
    };
    let edge = root_rect(&ctx, left).min.x;
    assert!(
        at(true) - edge < 20.0,
        "the row's face is not at its edge: {}",
        at(true)
    );
    assert!(
        at(false) > at(true) + 40.0,
        "the plain button is not centred"
    );
}

// Trailing text sits after the caption and widens a button that hugs its
// content: a menu's caret, or a row's shortcut against its far edge.
#[test]
fn trailing_text_widens_a_button_and_draws() {
    let (_dir, app) = app();
    let plain = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "Open" x = 0.0 y = 0.0 }.into(),
    );
    let tailed = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "Open" x = 0.0 y = 100.0 widget_button = { trailing = "⌘K" } }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let (narrow, wide) = (root_rect(&ctx, plain), root_rect(&ctx, tailed));
    assert!(
        wide.width() > narrow.width() + 10.0,
        "{narrow:?} vs {wide:?}"
    );
    let shortcut = texts(&out).into_iter().find(|(t, _)| t == "⌘K");
    let (_, pos) = shortcut.expect("the trailing text drew");
    assert!(
        pos.x > wide.center().x,
        "the trailing text is not on the far side"
    );
}

// A button's picture draws on the disc its role asks for, and the button is
// measured wide enough to hold it.
#[test]
fn a_picture_sits_on_its_role_s_plate() {
    let (dir, app) = app();
    face_theme(dir.path());
    let mut mark = image::RgbaImage::new(8, 8);
    for pixel in mark.pixels_mut() {
        *pixel = image::Rgba([0, 0, 0, 255]);
    }
    mark.save(dir.path().join("mark.png")).unwrap();
    let bare = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "B" theme = "themes/face.toml" x = 0.0 y = 0.0 }
            .into(),
    );
    let pictured = add_widget(
        &app,
        &toml::toml! { kind = "button" text = "B" role = "mark" theme = "themes/face.toml" x = 0.0 y = 100.0 widget_button = { image = "mark.png" } }
            .into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let (without, with) = (root_rect(&ctx, bare), root_rect(&ctx, pictured));
    assert!(
        with.width() > without.width() + 8.0,
        "{without:?} vs {with:?}"
    );
    let plate = out.shapes.iter().any(|s| match &s.shape {
        egui::epaint::Shape::Rect(r) => {
            r.fill == egui::Color32::WHITE && with.contains_rect(r.rect)
        }
        _ => false,
    });
    assert!(plate, "no white disc under the picture");
}

// `icon_corner_radius = "full"` cuts a button's picture to a circle, with no
// disc under it.
#[test]
fn a_role_cuts_a_button_s_picture_round() {
    let (dir, app) = app();
    face_theme(dir.path());
    image::RgbaImage::from_pixel(8, 8, image::Rgba([200, 40, 120, 255]))
        .save(dir.path().join("icon.png"))
        .unwrap();
    let button = |role: &str| {
        let params = toml::toml! { kind = "button" text = "B" role = role theme = "themes/face.toml" x = 0.0 y = 0.0 widget_button = { image = "icon.png" } };
        add_widget(&app, &params.into())
    };
    let round = button("avatar");
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let within = root_rect(&ctx, round);
    let cut: Vec<_> = out
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::epaint::Shape::Rect(r) if r.brush.is_some() && within.contains_rect(r.rect) => {
                Some(r.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(cut.len(), 1, "one picture drawn as a textured box");
    let side = cut[0].rect.width().min(cut[0].rect.height());
    assert!(side > 0.0, "the picture has a size: {:?}", cut[0].rect);
    assert!(
        (f32::from(cut[0].corner_radius.nw) - side / 2.0).abs() <= 1.0,
        "a circle: corners {:?} on a side of {side}",
        cut[0].corner_radius
    );
    let plates = out.shapes.iter().filter(|s| match &s.shape {
        egui::epaint::Shape::Rect(r) => {
            r.brush.is_none() && r.fill == egui::Color32::WHITE && within.contains_rect(r.rect)
        }
        _ => false,
    });
    assert_eq!(plates.count(), 0, "no disc under a cut picture");
}

// `icon_align = "edge"` keeps a button's picture at its start edge and its
// caption in the middle of the whole button.
#[test]
fn a_role_keeps_a_button_s_picture_at_its_edge() {
    let (dir, app) = app();
    face_theme(dir.path());
    image::RgbaImage::from_pixel(8, 8, image::Rgba([200, 40, 120, 255]))
        .save(dir.path().join("icon.png"))
        .unwrap();
    let params = toml::toml! { kind = "button" text = "B" role = "choice" theme = "themes/face.toml" x = 0.0 y = 0.0 width = 300.0 height = 40.0 widget_button = { image = "icon.png" } };
    let button = add_widget(&app, &params.into());
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let within = root_rect(&ctx, button);
    let [picture, caption] = face_parts(&out, within)[..] else {
        panic!("a picture and a caption in {within:?}");
    };
    assert!(
        (picture.min.x - within.min.x - 10.0).abs() <= 1.0,
        "at the start edge: {picture:?} in {within:?}"
    );
    assert!(
        (caption.center().x - within.center().x).abs() <= 2.0,
        "in the middle: {caption:?} in {within:?}"
    );
}

// A stacked button's picture stands over its caption, both in the middle.
#[test]
fn a_stacked_button_draws_its_picture_over_its_caption() {
    let (dir, app) = app();
    std::fs::create_dir_all(dir.path().join("themes")).unwrap();
    std::fs::write(
        dir.path().join("themes/tile.toml"),
        "type = \"widget_theme\"\n\n[roles.tile]\nflex_direction = \"column\"\nicon_size = 40\n",
    )
    .unwrap();
    image::RgbaImage::from_pixel(8, 8, image::Rgba([200, 40, 120, 255]))
        .save(dir.path().join("icon.png"))
        .unwrap();
    let params = toml::toml! { kind = "button" text = "B" role = "tile" theme = "themes/tile.toml" x = 0.0 y = 0.0 width = 120.0 height = 120.0 widget_button = { image = "icon.png" } };
    let button = add_widget(&app, &params.into());
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let within = root_rect(&ctx, button);
    let [picture, caption] = face_parts(&out, within)[..] else {
        panic!("a picture and a caption in {within:?}");
    };
    assert!(
        (picture.center().x - within.center().x).abs() <= 1.0,
        "in the middle: {picture:?} in {within:?}"
    );
    assert!(
        caption.min.y >= picture.max.y - 1.0,
        "under the picture: {caption:?} under {picture:?}"
    );
}

// An editor draws the game it edits under its own widgets: the game's start
// from the game's `[ui] theme`, so they look as they do when it runs.
#[test]
fn played_content_starts_from_its_own_project_s_theme() {
    let (dir, app) = app();
    let game = tempfile::tempdir().unwrap();
    let card = |fill: &str| format!("type = \"widget_theme\"\n\n[roles.card]\nfill = \"{fill}\"\n");
    for (root, name, fill) in [
        (dir.path(), "host", "#ff0000"),
        (game.path(), "game", "#00ff00"),
    ] {
        std::fs::create_dir_all(root.join("themes")).unwrap();
        std::fs::write(root.join(format!("themes/{name}.toml")), card(fill)).unwrap();
    }
    std::fs::write(
        game.path().join("project.toml"),
        "[ui]\ntheme = \"themes/game.toml\"\n",
    )
    .unwrap();
    balaur_core::settings::set(
        &app.engine,
        "ui/theme",
        toml::Value::String("themes/host.toml".into()),
    );
    let host = add_widget(
        &app,
        &toml::toml! { kind = "column" x = 0.0 y = 0.0 width = 400.0 height = 400.0 }.into(),
    );
    let tool = add_child_widget(
        &app,
        host,
        "Tool",
        &toml::toml! { kind = "panel" role = "card" width = 60.0 height = 60.0 }.into(),
    );
    let mirror = balaur::scene::spawn_node(&mut app.engine.world_mut(), "Game", host);
    app.engine.set_debug_scope(Some(mirror));
    balaur_core::project::set_content_root(&app.engine, &game.path().to_string_lossy());
    let played = add_child_widget(
        &app,
        mirror,
        "Card",
        &toml::toml! { kind = "panel" role = "card" width = 60.0 height = 60.0 }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let fill_in = |entity| {
        let at = balaur_ui::widget_rect(entity).expect("the widget was placed");
        out.shapes.iter().find_map(|s| match &s.shape {
            egui::epaint::Shape::Rect(r) if at.contains_rect(r.rect) && r.fill.a() > 0 => {
                Some(r.fill)
            }
            _ => None,
        })
    };
    assert_eq!(
        fill_in(tool),
        Some(egui::Color32::RED),
        "the host's card wears the host's theme"
    );
    assert_eq!(
        fill_in(played),
        Some(egui::Color32::GREEN),
        "the game's card wears the game's theme"
    );
}

// `icon_size` sizes a button's glyph apart from its caption; below zero the
// glyph takes the caption's size.
#[test]
fn a_button_s_icon_size_sizes_its_glyph() {
    let (dir, app) = app_with_editor_fonts();
    face_theme(dir.path());
    // Phosphor's `cursor`, asked for by name and drawn as its character.
    let icon = "\u{e1dc}";
    add_widget(
        &app,
        &toml::toml! { kind = "button" text = "go" theme = "themes/face.toml" x = 0.0 y = 0.0 widget_button = { icon = "cursor", icon_size = 24.0 } }
            .into(),
    );
    add_widget(
        &app,
        &toml::toml! { kind = "button" text = "go" theme = "themes/face.toml" x = 0.0 y = 100.0 widget_button = { icon = "cursor" } }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let mut sizes: Vec<f32> = out
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::epaint::Shape::Text(text) if text.galley.text() == icon => {
                Some(text.galley.job.sections[0].format.font_id.size)
            }
            _ => None,
        })
        .collect();
    sizes.sort_by(f32::total_cmp);
    assert_eq!(sizes.len(), 2, "both glyphs drew: {sizes:?}");
    assert!(
        (sizes[1] - 24.0).abs() < 0.01,
        "the stated size did not hold: {sizes:?}"
    );
    assert!(
        sizes[0] < 24.0,
        "the unstated glyph did not take its caption's size: {sizes:?}"
    );
}

// A role's box smaller than its glyph: the glyph stands over the box's middle,
// the box where its row put it, not grown down and right from its top left.
#[test]
fn a_glyph_larger_than_its_button_stands_over_its_middle() {
    let (dir, app) = app_with_editor_fonts();
    std::fs::create_dir_all(dir.path().join("themes")).unwrap();
    std::fs::write(
        dir.path().join("themes/small.toml"),
        "type = \"widget_theme\"\n\n[fonts]\nicon = \"fonts/Phosphor.ttf\"\n\n[roles.small]\npadding_x = 0\nwidth = 16\nheight = 16\nicon_size = 24\n",
    )
    .unwrap();
    let icon = "\u{e1dc}";
    let row = add_widget(
        &app,
        &toml::toml! { kind = "row" theme = "themes/small.toml" x = 0.0 y = 0.0 width = 200.0 height = 40.0 widget_layout = { align_items = "center" } }
            .into(),
    );
    let node = balaur::scene::spawn_node(&mut app.engine.world_mut(), "Small", row);
    add_widget_to(
        &app,
        node,
        &toml::toml! { kind = "button" text = "" role = "small" widget_button = { icon = "cursor" } }.into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let glyph = out
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::epaint::Shape::Text(text) if text.galley.text() == icon => {
                Some(text.galley.rect.translate(text.pos.to_vec2()))
            }
            _ => None,
        })
        .expect("the glyph drew");
    let button = balaur_ui::widget_rect(node).expect("it drew");
    assert!(
        (button.height() - 16.0).abs() < 0.5 && (button.center().y - 20.0).abs() < 0.5,
        "the button {button:?} keeps its 16 in the middle of its 40 row"
    );
    assert!(
        (glyph.center() - button.center()).length() < 0.6,
        "the glyph {glyph:?} stands over the middle of {button:?}"
    );
}

// A dot under a control's height: its fill is the 10 its role sets, not a
// pill grown down to the height a control is clicked at.
#[test]
fn a_dot_under_a_control_s_height_keeps_its_box() {
    let (dir, app) = app_with_editor_fonts();
    std::fs::create_dir_all(dir.path().join("themes")).unwrap();
    std::fs::write(
        dir.path().join("themes/dot.toml"),
        "type = \"widget_theme\"\n\n[roles.dot]\nfill = \"#ff0000\"\ncorner_radius = \"full\"\npadding_x = 0\nwidth = 10\nheight = 10\n",
    )
    .unwrap();
    add_widget(
        &app,
        &toml::toml! { kind = "button" text = "" role = "dot" theme = "themes/dot.toml" x = 20.0 y = 20.0 interactive = false }
            .into(),
    );
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let red = egui::Color32::from_rgb(0xff, 0x00, 0x00);
    let dot = out
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::epaint::Shape::Rect(r) if r.fill == red => Some(r.rect),
            _ => None,
        })
        .expect("the dot's fill is drawn");
    assert!(
        (dot.width() - 10.0).abs() < 0.5 && (dot.height() - 10.0).abs() < 0.5,
        "the dot {dot:?} keeps its 10 by 10"
    );
}
