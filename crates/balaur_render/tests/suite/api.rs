//! The render crate without a window: components, camera state and the debug
//! line buffers. Nothing here touches a GPU, so it runs anywhere CI does.

use balaur_core::scene;
use balaur_core::{App, AppConfig, components};
use balaur_render::{
    CameraConfig2d, CameraConfig3d, ClearColorConfig, DebugLineBuffer2d, DebugLineBuffer3d,
    RenderPlugin, Renderable2d, Renderable3d, Shape3d, ViewportSnapshot3d,
};

fn app() -> App {
    let mut app = App::new(AppConfig::bare(".")).unwrap();
    balaur_plugin::load(&mut app, &mut RenderPlugin).unwrap();
    app
}

fn node(app: &App) -> balaur_core::hecs::Entity {
    let root = app.engine.root();
    scene::spawn_node(&mut app.engine.world_mut(), "N", root)
}

#[test]
fn the_plugin_registers_its_components() {
    let app = app();
    let names = components::names(&app.engine);
    for expected in [
        "shape3d",
        "shape2d",
        "shape2d",
        "camera3d",
        "camera2d",
        "tilemap",
        "particles2d",
    ] {
        assert!(
            names.contains(&expected.to_string()),
            "`{expected}` is not registered"
        );
    }
}

#[test]
fn the_plugin_inserts_the_resources_a_frame_reads() {
    let app = app();
    assert!(app.engine.try_resource::<ClearColorConfig>().is_some());
    assert!(app.engine.try_resource::<CameraConfig3d>().is_some());
    assert!(app.engine.try_resource::<CameraConfig2d>().is_some());
    assert!(app.engine.try_resource::<DebugLineBuffer3d>().is_some());
    assert!(app.engine.try_resource::<DebugLineBuffer2d>().is_some());
    assert!(app.engine.try_resource::<ViewportSnapshot3d>().is_some());
}

#[test]
fn a_shape_component_puts_a_renderable_on_the_node() {
    let app = app();
    let e = node(&app);
    let params: toml::Value =
        toml::from_str("shape = { kind = \"sphere\", radius = 2.0 }").unwrap();
    components::add(&app.engine, e, "shape3d", Some(&params)).unwrap();

    let world = app.engine.world();
    let r = world
        .get::<&Renderable3d>(e)
        .expect("no Renderable3d was added");
    assert!(
        matches!(r.shape, Shape3d::Solid(balaur_render::Solid::Ball { .. })),
        "a ball shape produced something else"
    );
}

#[test]
fn a_2d_shape_component_puts_a_2d_renderable_on_the_node() {
    let app = app();
    let e = node(&app);
    let params: toml::Value =
        toml::from_str("shape = { kind = \"circle\", radius = 1.0 }").unwrap();
    components::add(&app.engine, e, "shape2d", Some(&params)).unwrap();
    assert!(app.engine.world().get::<&Renderable2d>(e).is_ok());
}

#[test]
fn every_shape_kind_the_schema_offers_is_accepted() {
    let app = app();
    for (component, kinds) in [
        ("shape3d", ["sphere", "box"]),
        ("shape2d", ["circle", "rectangle"]),
    ] {
        for kind in kinds {
            let e = node(&app);
            let params: toml::Value =
                toml::from_str(&format!("shape = {{ kind = \"{kind}\" }}")).unwrap();
            components::add(&app.engine, e, component, Some(&params))
                .unwrap_or_else(|err| panic!("{component} kind `{kind}` rejected: {err:#}"));
        }
    }
}

#[test]
fn a_colour_reads_back_as_it_was_set() {
    let app = app();
    let e = node(&app);
    // Colour is a property of the renderable, not a component of its own.
    let params: toml::Value =
        toml::from_str("shape = { kind = \"sphere\" }\ncolor = [0.25, 0.5, 0.75, 1.0]").unwrap();
    components::add(&app.engine, e, "shape3d", Some(&params)).unwrap();

    let got = components::get(&app.engine, e, "shape3d").expect("colour reads back");
    let rgba = got
        .get("color")
        .and_then(toml::Value::as_array)
        .expect("color array");
    assert!((rgba[0].as_float().unwrap() - 0.25).abs() < 1e-6);
}

#[test]
fn removing_a_shape_takes_the_renderable_with_it() {
    let app = app();
    let e = node(&app);
    let params: toml::Value = toml::from_str("shape = { kind = \"sphere\" }").unwrap();
    components::add(&app.engine, e, "shape3d", Some(&params)).unwrap();
    components::remove(&app.engine, e, "shape3d").unwrap();
    assert!(app.engine.world().get::<&Renderable3d>(e).is_err());
}

#[test]
fn debug_lines_accumulate_and_can_be_cleared() {
    let app = app();
    let lines = app.engine.resource::<DebugLineBuffer3d>();
    assert!(lines.borrow().lines.is_empty(), "the buffer starts empty");
    lines.borrow_mut().lines.push(Default::default());
    assert_eq!(lines.borrow().lines.len(), 1);
    lines.borrow_mut().lines.clear();
    assert!(lines.borrow().lines.is_empty());

    let lines_2d = app.engine.resource::<DebugLineBuffer2d>();
    assert!(lines_2d.borrow().lines.is_empty());
}

// With no windowed backend nothing drains the buffers as it draws, so the
// plugin's own Render-stage system has to, or every `render.draw_line` in a
// headless run leaks a `Vec` entry per frame.
#[test]
fn a_headless_frame_empties_the_debug_line_buffers() {
    let mut app = app();
    for _ in 0..3 {
        app.engine
            .resource::<DebugLineBuffer3d>()
            .borrow_mut()
            .lines
            .push(Default::default());
        app.engine
            .resource::<DebugLineBuffer2d>()
            .borrow_mut()
            .lines
            .push(Default::default());
        app.tick(1.0 / 60.0);
    }
    assert!(
        app.engine
            .resource::<DebugLineBuffer3d>()
            .borrow()
            .lines
            .is_empty(),
        "3D debug lines survived a headless frame"
    );
    assert!(
        app.engine
            .resource::<DebugLineBuffer2d>()
            .borrow()
            .lines
            .is_empty(),
        "2D debug lines survived a headless frame"
    );
}

// The windowed backend drains as it draws, so the fallback must stand down
// while it says it is present, or the frame's lines vanish before the draw.
#[test]
fn a_windowed_backend_keeps_the_fallback_off_its_buffers() {
    let mut app = app();
    app.engine.insert_resource(balaur_render::WindowedBackend);
    app.engine
        .resource::<DebugLineBuffer3d>()
        .borrow_mut()
        .lines
        .push(Default::default());
    app.tick(1.0 / 60.0);
    assert_eq!(
        app.engine
            .resource::<DebugLineBuffer3d>()
            .borrow()
            .lines
            .len(),
        1,
        "the fallback drained lines the backend was going to draw"
    );
}

#[test]
fn ticking_a_headless_app_with_render_does_not_panic() {
    let mut app = app();
    let e = node(&app);
    let params: toml::Value = toml::from_str("shape = { kind = \"sphere\" }").unwrap();
    components::add(&app.engine, e, "shape3d", Some(&params)).unwrap();
    for _ in 0..10 {
        app.tick(1.0 / 60.0);
    }
}

// Every 3D kind the schema offers has to survive `add`, land the right
// variant, and come back out of `get` — a shape you can write but not read
// is a shape the editor loses.
#[test]
fn every_3d_shape_kind_round_trips() {
    for (source, expected) in [
        ("shape = { kind = \"sphere\", radius = 2.0 }", "sphere"),
        ("shape = { kind = \"box\" }", "box"),
        (
            "shape = { kind = \"capsule\", radius = 0.5, height = 2.0 }",
            "capsule",
        ),
        (
            "shape = { kind = \"cylinder\", radius = 0.5, height = 2.0 }",
            "cylinder",
        ),
        (
            "shape = { kind = \"cone\", radius = 0.5, height = 2.0 }",
            "cone",
        ),
        ("shape = { kind = \"plane\" }", "plane"),
    ] {
        let app = app();
        let e = node(&app);
        let params: toml::Value = toml::from_str(source).unwrap();
        components::add(&app.engine, e, "shape3d", Some(&params))
            .unwrap_or_else(|why| panic!("{expected} did not apply: {why:#}"));
        let back = components::get(&app.engine, e, "shape3d")
            .unwrap_or_else(|| panic!("{expected} produced nothing to read back"));
        assert_eq!(
            back["shape"].get("kind").and_then(toml::Value::as_str),
            Some(expected),
            "{expected} read back as something else"
        );
    }
}

// The straight part and the caps are separate: a capsule is `height` long
// plus a radius at each end, and the schema must not quietly halve it.
#[test]
fn a_capsule_keeps_the_height_it_was_given() {
    let app = app();
    let e = node(&app);
    let params: toml::Value =
        toml::from_str("shape = { kind = \"capsule\", radius = 0.25, height = 3.0 }").unwrap();
    components::add(&app.engine, e, "shape3d", Some(&params)).unwrap();
    let back = components::get(&app.engine, e, "shape3d").unwrap();
    let height = back["shape"]
        .get("height")
        .and_then(balaur_core::components::as_f64);
    assert!(
        height.is_some_and(|h| (h - 3.0).abs() < 1e-6),
        "expected the height back unchanged, got {height:?}"
    );
}

#[test]
fn every_2d_shape_kind_round_trips() {
    for (source, expected) in [
        ("shape = { kind = \"circle\", radius = 1.0 }", "circle"),
        ("shape = { kind = \"rectangle\" }", "rectangle"),
        (
            "shape = { kind = \"capsule\", radius = 0.5, height = 2.0 }",
            "capsule",
        ),
    ] {
        let app = app();
        let e = node(&app);
        let params: toml::Value = toml::from_str(source).unwrap();
        components::add(&app.engine, e, "shape2d", Some(&params))
            .unwrap_or_else(|why| panic!("{expected} did not apply: {why:#}"));
        let back = components::get(&app.engine, e, "shape2d")
            .unwrap_or_else(|| panic!("{expected} produced nothing to read back"));
        assert_eq!(
            back["shape"].get("kind").and_then(toml::Value::as_str),
            Some(expected)
        );
    }
}

// A `line2d` draws a `Shape2d` like any other, with its points in the
// sibling field — the arrangement `sprite` uses, and the reason the enum
// stays `Copy`.
#[test]
fn a_line_is_a_shape2d_that_keeps_its_reference() {
    let app = app();
    let e = node(&app);
    let params: toml::Value =
        toml::from_str("mesh = \"outline\"\nwidth = 0.5\nclosed = true").unwrap();
    components::add(&app.engine, e, "line2d", Some(&params)).unwrap();

    {
        let world = app.engine.world();
        let r = world.get::<&Renderable2d>(e).expect("no Renderable2d");
        assert!(matches!(
            r.shape,
            balaur_render::Shape2d::Polyline(stroke) if stroke.closed
        ));
        assert_eq!(r.polyline.as_deref(), Some("outline"));
    }

    let back = components::get(&app.engine, e, "line2d").expect("nothing read back");
    assert_eq!(
        back.get("mesh").and_then(toml::Value::as_str),
        Some("outline"),
        "the reference has to survive the round trip, or a save loses the points"
    );
}

// A line's own points reach what it draws and a save keeps them; a line
// that crosses itself is one, as nothing fills it.
#[test]
fn a_line_names_its_own_points_and_keeps_them() {
    let app = app();
    let e = node(&app);
    let params: toml::Value =
        toml::from_str("points = [[0.0, 0.0], [1.0, 1.0], [1.0, 0.0], [0.0, 1.0]]").unwrap();
    components::add(&app.engine, e, "line2d", Some(&params)).unwrap();
    {
        let world = app.engine.world();
        let r = world.get::<&Renderable2d>(e).expect("no Renderable2d");
        let points = r.line.as_ref().map(|style| style.points.to_vec());
        assert_eq!(
            points,
            Some(vec![[0.0, 0.0], [1.0, 1.0], [1.0, 0.0], [0.0, 1.0]])
        );
    }
    let back = components::get(&app.engine, e, "line2d").expect("nothing read back");
    assert_eq!(back["points"].as_array().map(Vec::len), Some(4));
}

// Every join and cap, and the miter limit and taper, come back out as they
// went in, so a save keeps the look.
#[test]
fn a_line_s_stroke_survives_the_round_trip() {
    use balaur_geometry::stroke::{CAPS, JOINS};
    let app = app();
    let pairs = JOINS
        .iter()
        .flat_map(|join| CAPS.iter().map(move |cap| (join, cap)));
    for (join, cap) in pairs {
        let e = node(&app);
        let params: toml::Value = toml::from_str(&format!(
            "mesh = \"outline\"\njoin = \"{join}\"\ncap = \"{cap}\"\nmiter_limit = 2.5\ntaper = [1.0, 0.25]\nsegments = 12\ngradient = [1.0, 0.0, 0.0, 1.0]\ngradient_steps = 7"
        ))
        .unwrap();
        components::add(&app.engine, e, "line2d", Some(&params)).unwrap();
        let back = components::get(&app.engine, e, "line2d").expect("nothing read back");
        let text = |key: &str| {
            back.get(key)
                .and_then(toml::Value::as_str)
                .map(str::to_owned)
        };
        assert_eq!(text("join").as_deref(), Some(*join));
        assert_eq!(text("cap").as_deref(), Some(*cap));
        assert_eq!(
            back.get("miter_limit").and_then(toml::Value::as_float),
            Some(2.5)
        );
        let taper: Vec<f64> = back["taper"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(toml::Value::as_float)
            .collect();
        assert_eq!(taper, vec![1.0, 0.25]);
        let whole = |key: &str| back.get(key).and_then(toml::Value::as_integer);
        assert_eq!(whole("segments"), Some(12));
        assert_eq!(whole("gradient_steps"), Some(7));
    }
}

// A line's dashes reach the stroke it draws with, and a save keeps them.
#[test]
fn a_dashed_line_strokes_with_its_dashes() {
    let app = app();
    let e = node(&app);
    let params: toml::Value = toml::from_str("mesh = \"outline\"\ndashes = [0.5, 0.25]").unwrap();
    components::add(&app.engine, e, "line2d", Some(&params)).unwrap();
    let stroke = {
        let world = app.engine.world();
        let drawn = world
            .get::<&balaur_render::Renderable2d>(e)
            .expect("it draws");
        match &drawn.shape {
            balaur_render::Shape2d::Polyline(stroke) => *stroke,
            _ => panic!("a line2d draws a polyline"),
        }
    };
    let [on, off] = stroke.dashes;
    assert!(
        (on - 0.5).abs() < 1e-6 && (off - 0.25).abs() < 1e-6,
        "{on} {off}"
    );
    let back = components::get(&app.engine, e, "line2d").expect("nothing read back");
    let dashes: Vec<f64> = back["dashes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(toml::Value::as_float)
        .collect();
    assert_eq!(dashes, vec![0.5, 0.25]);
}

#[test]
fn a_line_s_width_held_on_the_screen_is_its_pixels_over_the_zoom() {
    let app = app();
    app.engine
        .resource::<balaur_render::ScreenZoom2d>()
        .borrow_mut()
        .scene = 20.0;
    let e = node(&app);
    let params: toml::Value =
        toml::from_str("mesh = \"outline\"\nwidth = 4.0\nwidth_on_screen = true").unwrap();
    components::add(&app.engine, e, "line2d", Some(&params)).unwrap();
    let world = app.engine.world();
    let drawn = world
        .get::<&balaur_render::Renderable2d>(e)
        .expect("it draws");
    let balaur_render::Shape2d::Polyline(stroke) = &drawn.shape else {
        panic!("a line2d draws a polyline");
    };
    assert!((stroke.width - 0.2).abs() < 1e-6, "{}", stroke.width);
}

// Two cameras each drawing a part of the scene into a view of its own: a
// size held on the screen is its own camera's pixels.
#[test]
fn a_size_held_on_the_screen_is_the_camera_s_that_draws_its_subtree() {
    let app = app();
    let map = node(&app);
    let pin = node(&app);
    app.engine.reparent(pin, map).unwrap();
    let elsewhere = node(&app);
    {
        let zoom = app.engine.resource::<balaur_render::ScreenZoom2d>();
        let mut zoom = zoom.borrow_mut();
        zoom.scene = 20.0;
        zoom.subtrees.insert(map, 4.0);
    }
    let params: toml::Value =
        toml::from_str("mesh = \"outline\"\nwidth = 4.0\nwidth_on_screen = true").unwrap();
    for (entity, width) in [(pin, 1.0), (elsewhere, 0.2)] {
        components::add(&app.engine, entity, "line2d", Some(&params)).unwrap();
        let world = app.engine.world();
        let drawn = world
            .get::<&balaur_render::Renderable2d>(entity)
            .expect("it draws");
        let balaur_render::Shape2d::Polyline(stroke) = &drawn.shape else {
            panic!("a line2d draws a polyline");
        };
        assert!((stroke.width - width).abs() < 1e-6, "{}", stroke.width);
    }
}

// A line held on the screen holds its dashes there too, as SVG's
// non-scaling stroke does.
#[test]
fn a_line_s_dashes_held_on_the_screen_are_its_pixels_over_the_zoom() {
    let app = app();
    app.engine
        .resource::<balaur_render::ScreenZoom2d>()
        .borrow_mut()
        .scene = 20.0;
    let e = node(&app);
    let params: toml::Value = toml::from_str(
        "mesh = \"outline\"\nwidth = 4.0\nwidth_on_screen = true\ndashes = [8.0, 4.0]",
    )
    .unwrap();
    components::add(&app.engine, e, "line2d", Some(&params)).unwrap();
    let world = app.engine.world();
    let drawn = world
        .get::<&balaur_render::Renderable2d>(e)
        .expect("it draws");
    let balaur_render::Shape2d::Polyline(stroke) = &drawn.shape else {
        panic!("a line2d draws a polyline");
    };
    let [on, off] = stroke.dashes;
    assert!(
        (on - 0.4).abs() < 1e-6 && (off - 0.2).abs() < 1e-6,
        "{on} {off}"
    );
}

// A shape's and a text's `offset` reach what they draw.
#[test]
fn a_shape_and_a_text_keep_their_offset() {
    let app = app();
    let shape = node(&app);
    let params: toml::Value = toml::from_str(
        "shape = { kind = \"circle\", radius = 4.0 }\non_screen = true\noffset = [12.0, -3.0]",
    )
    .unwrap();
    components::add(&app.engine, shape, "shape2d", Some(&params)).unwrap();
    let text = node(&app);
    let params: toml::Value =
        toml::from_str("text = \"Athens\"\non_screen = true\noffset = [12.0, -3.0]").unwrap();
    components::add(&app.engine, text, "text2d", Some(&params)).unwrap();
    let world = app.engine.world();
    let drawn = world.get::<&Renderable2d>(shape).expect("it draws");
    assert!(crate::same(drawn.offset, [12.0, -3.0]));
    let written = world
        .get::<&balaur_render::world_text::TextRenderable>(text)
        .expect("it draws");
    assert!(crate::same(written.offset, [12.0, -3.0]));
}

#[test]
fn a_text_held_on_the_screen_is_drawn_so() {
    let app = app();
    let e = node(&app);
    let params: toml::Value = toml::from_str("text = \"Athens\"\non_screen = true").unwrap();
    components::add(&app.engine, e, "text2d", Some(&params)).unwrap();
    let world = app.engine.world();
    let drawn = world
        .get::<&balaur_render::world_text::TextRenderable>(e)
        .expect("it draws");
    assert!(drawn.on_screen);
}

// An unknown kind names itself rather than silently drawing a cuboid.
#[test]
fn an_unknown_shape_kind_is_refused_by_name() {
    let app = app();
    let e = node(&app);
    let params: toml::Value = toml::from_str("shape = { kind = \"dodecahedron\" }").unwrap();
    // The component layer wraps the cause, so the name is in the chain --
    // which is the form the log prints.
    let err = format!(
        "{:#}",
        components::add(&app.engine, e, "shape3d", Some(&params))
            .expect_err("an unknown kind must not apply")
    );
    assert!(err.contains("dodecahedron"), "{err}");
}

// What a capture drew is put back every frame until it is cleared, and is
// drawn once a frame: the capture takes it out of the frame it was drawn in.
#[test]
fn a_retained_group_is_drawn_every_frame_until_cleared() {
    let mut app = app();
    // A windowed backend drains the buffers as it draws; standing in for one
    // keeps the headless clear off, so a frame's lines can be counted.
    app.engine.insert_resource(balaur_render::WindowedBackend);
    let buffer = app.engine.resource::<DebugLineBuffer3d>();
    balaur_render::retained::begin(&app.engine, "gizmo");
    buffer.borrow_mut().lines.push(Default::default());
    balaur_render::retained::end(&app.engine);
    assert_eq!(
        buffer.borrow().lines.len(),
        0,
        "the capture took its line out of the frame"
    );
    for _ in 0..2 {
        app.tick(1.0 / 60.0);
        assert_eq!(
            buffer.borrow().lines.len(),
            1,
            "a kept line is drawn every frame"
        );
        buffer.borrow_mut().lines.clear();
    }
    balaur_render::retained::clear(&app.engine, "gizmo");
    app.tick(1.0 / 60.0);
    assert_eq!(
        buffer.borrow().lines.len(),
        0,
        "a cleared key draws nothing"
    );
}
