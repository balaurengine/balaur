//! The `[application] splash`: over everything for its seconds, and for as
//! long after that as a script keeps reporting a load.

#[allow(unused_imports, reason = "each suite uses part of the shared helpers")]
use crate::support::*;
use balaur::{AppConfig, standard_app};

#[test]
fn the_splash_covers_the_screen_for_its_seconds_and_no_longer() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"w\"\nmain_scene = \"main.toml\"\nsplash = \"splash.png\"\nsplash_seconds = 0.5\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("main.toml"), "").unwrap();
    let mut picture = image::RgbaImage::new(4, 4);
    for pixel in picture.pixels_mut() {
        *pixel = image::Rgba([0, 0, 255, 255]);
    }
    picture.save(dir.path().join("splash.png")).unwrap();
    let mut config = AppConfig::dev(dir.path().to_string_lossy().as_ref());
    config.watch = false;
    let mut app = standard_app(config).unwrap();
    app.load_project().unwrap();
    let ctx = egui::Context::default();
    let ground = balaur_ui::splash_ground(&app.engine).expect("a splash is named");
    let covers = |out: &egui::FullOutput| {
        out.shapes.iter().any(|s| match &s.shape {
            egui::Shape::Rect(rect) => {
                rect.rect.width() >= 640.0 && rect.rect.height() >= 480.0 && rect.fill == ground
            }
            _ => false,
        })
    };
    pass(&app, &ctx, vec![]);
    let early = pass(&app, &ctx, vec![]);
    assert!(
        covers(&early),
        "the splash did not cover the screen at the start"
    );
    let pictures = early
        .shapes
        .iter()
        .filter(|s| matches!(s.shape, egui::Shape::Mesh(_)))
        .count();
    assert!(pictures >= 1, "the picture itself was not drawn");
    for _ in 0..40 {
        app.tick(1.0 / 60.0);
    }
    let late = pass(&app, &ctx, vec![]);
    assert!(!covers(&late), "the splash outstayed its seconds");
}

// Reporting a load is what holds the splash: there is no setting for it, so a
// run that reports nothing can never hang on its own first frame.
#[test]
fn a_reported_load_holds_the_splash_and_loaded_lets_it_go() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"w\"\nmain_scene = \"main.toml\"\nsplash = \"splash.png\"\nsplash_seconds = 0.1\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("main.toml"), "").unwrap();
    let mut picture = image::RgbaImage::new(4, 4);
    for pixel in picture.pixels_mut() {
        *pixel = image::Rgba([0, 0, 255, 255]);
    }
    picture.save(dir.path().join("splash.png")).unwrap();
    let mut config = AppConfig::dev(dir.path().to_string_lossy().as_ref());
    config.watch = false;
    let mut app = standard_app(config).unwrap();
    app.load_project().unwrap();
    let ctx = egui::Context::default();
    let ground = balaur_ui::splash_ground(&app.engine).expect("a splash is named");
    let covers = |out: &egui::FullOutput| {
        out.shapes.iter().any(|s| match &s.shape {
            egui::Shape::Rect(rect) => {
                rect.rect.width() >= 640.0 && rect.rect.height() >= 480.0 && rect.fill == ground
            }
            _ => false,
        })
    };
    app.engine.insert_resource(balaur_ui::Loading {
        progress: 0.5,
        label: String::new(),
        done: false,
    });
    for _ in 0..40 {
        app.tick(1.0 / 60.0);
    }
    let held = pass(&app, &ctx, vec![]);
    assert!(
        covers(&held),
        "the splash went while a load was still being reported"
    );
    app.engine
        .resource::<balaur_ui::Loading>()
        .borrow_mut()
        .done = true;
    let freed = pass(&app, &ctx, vec![]);
    assert!(!covers(&freed), "the splash stayed after the load was done");
}

// The theme's ground under the picture, and `splash_size` across its longer
// side: what each launch screen an export writes draws too, in the same place.
#[test]
fn the_splash_sits_centred_on_the_themes_ground_at_its_size() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"w\"\nmain_scene = \"main.toml\"\nsplash = \"splash.png\"\n\
         splash_size = 96\n[ui]\ntheme = \"light.toml\"\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("main.toml"), "").unwrap();
    std::fs::write(
        dir.path().join("light.toml"),
        "type = \"widget_theme\"\n[colors]\nbackground = \"#F8F8F8\"\n",
    )
    .unwrap();
    image::RgbaImage::from_pixel(400, 200, image::Rgba([0, 0, 255, 255]))
        .save(dir.path().join("splash.png"))
        .unwrap();
    let mut config = AppConfig::dev(dir.path().to_string_lossy().as_ref());
    config.watch = false;
    let mut app = standard_app(config).unwrap();
    app.load_project().unwrap();
    let ground = balaur_ui::splash_ground(&app.engine).unwrap();
    let theme = balaur_ui::ThemeTokens::from_doc(&toml::Value::Table(
        "[colors]\nbackground = \"#F8F8F8\"\n".parse().unwrap(),
    ));
    assert_eq!(ground, theme.color("bg_app", egui::Color32::GRAY));
    let ctx = egui::Context::default();
    let first = pass(&app, &ctx, vec![]);
    let filled = first.shapes.iter().any(|s| match &s.shape {
        egui::Shape::Rect(rect) => rect.rect.width() >= 640.0 && rect.fill == ground,
        _ => false,
    });
    assert!(filled, "the first frame is the theme's ground");
    let picture = first
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Mesh(mesh) => Some(mesh.calc_bounds()),
            _ => None,
        })
        .expect("the picture is drawn on the first frame");
    assert!((picture.width() - 96.0).abs() < 0.5, "{picture:?}");
    assert!((picture.height() - 48.0).abs() < 0.5, "{picture:?}");
    let screen = ctx.viewport_rect();
    assert!((picture.center() - screen.center()).length() < 0.5);
}
