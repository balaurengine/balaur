//! A role's look on a control: the theme a subtree wears, a button's face and
//! its picture's plate, cut and size.

#[allow(unused_imports, reason = "each suite uses part of the shared helpers")]
use crate::support::*;

/// The roles the face tests read.
fn face_theme(dir: &std::path::Path) {
    std::fs::create_dir_all(dir.join("themes")).unwrap();
    std::fs::write(
        dir.join("themes/face.toml"),
        "type = \"widget_theme\"\n\n[fonts]\nicon = \"fonts/Phosphor.ttf\"\n\n[roles.row]\ntext_align = \"start\"\n\n[roles.mark]\nicon_fill = \"#ffffff\"\n\n[roles.avatar]\nicon_corner_radius = \"full\"\n",
    )
    .unwrap();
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
