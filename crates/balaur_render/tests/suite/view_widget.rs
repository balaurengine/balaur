//! A `camera2d` naming a `view` widget draws into that widget's box, where
//! the layout put it, and nowhere else in the window. On a real GPU; a
//! machine with none skips.

use std::cell::RefCell;
use std::fmt::Write as _;
use std::rc::Rc;

use balaur::{AppConfig, standard_app};
use balaur_core::{Stage, components, scene};

use crate::film::gpu_present;

/// A 160 by 80 view at the window's top left, its camera on a red square at
/// the world's origin; a blue square far off that only a window-wide 2D
/// camera would show.
const SCENE: &str = r#"
[[nodes]]
id = "n_root"
name = "Root"

[[nodes]]
id = "n_view"
name = "View"
parent = "n_root"

[nodes.widget]
kind = "view"
anchor = "top_left"
x = 0
y = 0
width = 160
height = 80

[[nodes]]
id = "n_camera"
name = "Camera"
parent = "n_root"

[nodes.camera2d]
pixels_per_unit = 20.0
hidpi = false
view = "../View"

[[nodes]]
id = "n_square"
name = "Square"
parent = "n_root"

[nodes.shape2d]
color = [1.0, 0.0, 0.0, 1.0]
shape = { kind = "rectangle", size = [1.0, 1.0] }
"#;

const SIDE: u32 = 320;

fn shot() -> image::RgbaImage {
    shot_of(SCENE, None)
}

/// The window the frame `scene` is switched to, and the pipelines the run built
/// after its first picture.
fn shot_as_it_opens(scene: &str) -> (image::RgbaImage, u32) {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "project.toml",
        "[application]\nname = \"view\"\nmain_scene = \"scenes/main.toml\"\n",
    );
    write(
        "scenes/main.toml",
        "[[nodes]]\nid = \"n_root\"\nname = \"Root\"\n",
    );
    write("scenes/view.toml", scene);
    let mut config = AppConfig::dev(dir.path().to_string_lossy().as_ref());
    config.watch = false;
    let mut app = standard_app(config).unwrap();
    app.load_project().unwrap();
    let path = dir.path().join("view.png");
    let mut frame = 0;
    app.add_system(Stage::Update, {
        let path = path.clone();
        move |eng, _| {
            frame += 1;
            if frame == 5 {
                balaur_core::scene_switch::request(eng, "scenes/view.toml");
                balaur_render::request_screenshot(eng, path.clone());
            }
            if frame == 8 {
                eng.request_quit();
            }
        }
    });
    let before = balaur_core::timings::later_pipelines();
    balaur_render::kiss3d_backend::run_offscreen(app, "view", SIDE, SIDE).unwrap();
    let built = balaur_core::timings::later_pipelines() - before;
    (image::open(&path).unwrap().to_rgba8(), built)
}

/// The window at the sixth frame of `scene`; with `resized`, the view made taller at
/// that frame, so its surface is made again the frame it is pictured.
fn shot_of(scene: &str, resized: Option<f64>) -> image::RgbaImage {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("scenes")).unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"view\"\nmain_scene = \"scenes/main.toml\"\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("scenes/main.toml"), scene).unwrap();
    let mut config = AppConfig::dev(dir.path().to_string_lossy().as_ref());
    config.watch = false;
    let mut app = standard_app(config).unwrap();
    app.load_project().unwrap();
    let frame = Rc::new(RefCell::new(0u64));
    if let Some(height) = resized {
        let frame = frame.clone();
        app.add_system(Stage::Update, move |eng, _| {
            if *frame.borrow() == 5 {
                let view = scene::find_node(&eng.world(), eng.root(), "Root/View").unwrap();
                let tall = toml::Value::Float(height);
                components::set_property(eng, view, "widget", "height", &tall).unwrap();
            }
        });
    }
    let path = dir.path().join("view.png");
    {
        let path = path.clone();
        app.add_system(Stage::Last, move |eng, _| {
            let now = {
                let mut frame = frame.borrow_mut();
                *frame += 1;
                *frame
            };
            if now == 6 {
                balaur_render::request_screenshot(eng, path.clone());
            }
            if now == 8 {
                eng.request_quit();
            }
        });
    }
    balaur_render::kiss3d_backend::run_offscreen(app, "view", SIDE, SIDE).unwrap();
    image::open(&path).unwrap().to_rgba8()
}

fn red(p: image::Rgba<u8>) -> bool {
    p.0[0] > 150 && p.0[1] < 90 && p.0[2] < 90
}

#[test]
fn a_camera_draws_into_the_view_widget_it_names() {
    if !gpu_present() {
        return;
    }
    let picture = shot();
    let reds: Vec<(u32, u32)> = picture
        .enumerate_pixels()
        .filter(|(_, _, p)| red(**p))
        .map(|(x, y, _)| (x, y))
        .collect();
    assert!(!reds.is_empty(), "the view drew nothing");
    // The square is a unit at 20 pixels, in the middle of the 160 by 80 box.
    let (x0, x1) = (
        reds.iter().map(|r| r.0).min().unwrap(),
        reds.iter().map(|r| r.0).max().unwrap(),
    );
    let (y0, y1) = (
        reds.iter().map(|r| r.1).min().unwrap(),
        reds.iter().map(|r| r.1).max().unwrap(),
    );
    assert!(
        x1 < 160 && y1 < 80,
        "drawn outside the view's box: x {x0}..{x1}, y {y0}..{y1}"
    );
    let (cx, cy) = ((x0 + x1) as f32 / 2.0, (y0 + y1) as f32 / 2.0);
    assert!(
        (cx - 80.0).abs() < 3.0 && (cy - 40.0).abs() < 3.0,
        "not in the box's middle: {cx}, {cy}"
    );
    assert!(
        (x1 - x0) as f32 >= 17.0 && (x1 - x0) as f32 <= 22.0,
        "not a unit at 20 pixels: {}",
        x1 - x0
    );
}

#[test]
fn a_view_resized_still_draws_the_frame_it_is_resized() {
    if !gpu_present() {
        return;
    }
    // The frame's shapes were made with the surface before; freed under them,
    // the view showed nothing that frame (egui: "Missing texture").
    let picture = shot_of(SCENE, Some(100.0));
    assert!(
        picture.enumerate_pixels().any(|(_, _, p)| red(*p)),
        "the view drew nothing the frame it was resized"
    );
}

#[test]
fn a_scene_only_views_show_is_never_drawn_over_the_window() {
    if !gpu_present() {
        return;
    }
    // The scene is built after the frame's systems ran, its cameras among them.
    let (picture, _) = shot_as_it_opens(SCENE);
    let outside = picture
        .enumerate_pixels()
        .filter(|(x, y, p)| (*x >= 160 || *y >= 80) && red(**p))
        .count();
    assert_eq!(outside, 0, "the window drew the view's scene as it opened");
}

#[test]
fn a_scene_of_many_polygons_compiles_what_one_does() {
    if !gpu_present() {
        return;
    }
    let polygons = |count: usize| {
        let mut scene = SCENE.to_string();
        for i in 0..count {
            let _ = write!(
                scene,
                "\n[[nodes]]\nid = \"n_part{i}\"\nname = \"Part{i}\"\nparent = \"n_root\"\n\
                 [nodes.polygon.mesh]\npositions = [[0, 0], [1, 0], [1, 1]]\n"
            );
        }
        shot_as_it_opens(&scene).1
    };
    let (none, one, many) = (polygons(0), polygons(1), polygons(4));
    assert!(one > none, "a polygon has a pipeline of its own");
    assert_eq!(many, one, "each polygon compiled its own");
}

#[test]
fn a_view_draws_light_colours_as_they_are_with_no_environment() {
    if !gpu_present() {
        return;
    }
    for (hex, rgb) in [("#F8F8F8", [248, 248, 248]), ("#D6E4F3", [214, 228, 243])] {
        let scene = SCENE
            .replace(
                "color = [1.0, 0.0, 0.0, 1.0]",
                &format!("color = \"{hex}\""),
            )
            .replace("size = [1.0, 1.0]", "size = [4.0, 2.0]");
        assert!(scene.contains(hex) && scene.contains("[4.0, 2.0]"));
        let picture = shot_of(&scene, None);
        let drawn = picture.get_pixel(80, 40).0;
        let off = (0..3).map(|i| drawn[i].abs_diff(rgb[i])).max().unwrap();
        assert!(off <= 1, "{hex} drew as {drawn:?}");
    }
}

/// What `view_point` answers for `ats` in `scene`'s view, six frames in.
fn view_points(scene: &str, ats: [[f32; 2]; 2]) -> Vec<Option<[f32; 2]>> {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("scenes")).unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"view\"\nmain_scene = \"scenes/main.toml\"\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("scenes/main.toml"), scene).unwrap();
    let mut config = AppConfig::dev(dir.path().to_string_lossy().as_ref());
    config.watch = false;
    let mut app = standard_app(config).unwrap();
    app.load_project().unwrap();
    let seen = Rc::new(RefCell::new(Vec::new()));
    {
        let seen = seen.clone();
        let frame = Rc::new(RefCell::new(0u64));
        app.add_system(Stage::Last, move |eng, _| {
            *frame.borrow_mut() += 1;
            if *frame.borrow() == 6 {
                let camera = scene::find_node(&eng.world(), eng.root(), "Root/Camera").unwrap();
                for at in ats {
                    seen.borrow_mut()
                        .push(balaur_render::view_point(eng, camera, at));
                }
                eng.request_quit();
            }
        });
    }
    balaur_render::kiss3d_backend::run_offscreen(app, "view", SIDE, SIDE).unwrap();
    seen.take()
}

fn near(got: Option<[f32; 2]>, want: [f32; 2]) -> bool {
    got.is_some_and(|[x, y]| (x - want[0]).abs() < 0.05 && (y - want[1]).abs() < 0.05)
}

#[test]
fn a_point_of_a_view_is_the_world_point_its_camera_shows_there() {
    if !gpu_present() {
        return;
    }
    let seen = view_points(SCENE, [[80.0, 40.0], [100.0, 20.0]]);
    // The box's middle is the camera's, and 20 design pixels a unit.
    assert!(near(seen[0], [0.0, 0.0]), "{:?}", seen[0]);
    assert!(near(seen[1], [1.0, 1.0]), "{:?}", seen[1]);
}

#[test]
fn a_point_of_a_view_drawn_moved_is_found_where_it_was_drawn() {
    if !gpu_present() {
        return;
    }
    let moved = SCENE.replace(
        "y = 0\nwidth = 160",
        "y = 0\noffset = [40.0, 0.0]\nwidth = 160",
    );
    assert!(moved.contains("offset"));
    let seen = view_points(&moved, [[120.0, 40.0], [140.0, 20.0]]);
    assert!(near(seen[0], [0.0, 0.0]), "{:?}", seen[0]);
    assert!(near(seen[1], [1.0, 1.0]), "{:?}", seen[1]);
}

/// The view's scene at `zoom` pixels a unit, the red square held on the
/// screen at 10 a side.
fn held_scene(zoom: f64) -> String {
    SCENE
        .replace(
            "pixels_per_unit = 20.0",
            &format!("pixels_per_unit = {zoom:?}"),
        )
        .replace(
            "size = [1.0, 1.0] }",
            "size = [10.0, 10.0] }\non_screen = true",
        )
}

/// How wide, in pixels, the red the picture holds runs.
fn red_width(picture: &image::RgbaImage) -> u32 {
    let xs: Vec<u32> = picture
        .enumerate_pixels()
        .filter(|(_, _, p)| red(**p))
        .map(|(x, _, _)| x)
        .collect();
    xs.iter().max().unwrap_or(&0) - xs.iter().min().unwrap_or(&0) + 1
}

#[test]
fn a_shape_held_on_the_screen_keeps_its_size_at_every_zoom() {
    if !gpu_present() {
        return;
    }
    for zoom in [20.0, 40.0] {
        let wide = red_width(&shot_of(&held_scene(zoom), None));
        assert!(
            (9..=12).contains(&wide),
            "10 design pixels at zoom {zoom}: {wide}"
        );
    }
}

// A line through its own points that crosses itself, as a coast may, is
// stroked as it is: nothing fills it, so nothing refuses it.
#[test]
fn a_line_through_its_own_points_draws_where_it_crosses_itself() {
    if !gpu_present() {
        return;
    }
    let scene = SCENE.replace(
        "[nodes.shape2d]\ncolor = [1.0, 0.0, 0.0, 1.0]\nshape = { kind = \"rectangle\", size = [1.0, 1.0] }",
        "[nodes.line2d]\ncolor = [1.0, 0.0, 0.0, 1.0]\nwidth = 0.2\npoints = [[-1.0, -1.0], [1.0, 1.0], [1.0, -1.0], [-1.0, 1.0]]",
    );
    assert!(scene.contains("points"));
    let picture = shot_of(&scene, None);
    assert!(red(*picture.get_pixel(80, 40)), "nothing where it crosses");
    assert!(
        red(*picture.get_pixel(100, 40)),
        "nothing along its right side"
    );
}

// A shape held on the screen sits its `offset` in the screen's pixels from
// its node at every zoom.
#[test]
fn a_shape_held_on_the_screen_sits_its_offset_off_at_every_zoom() {
    if !gpu_present() {
        return;
    }
    for zoom in [20.0, 40.0] {
        let scene =
            held_scene(zoom).replace("on_screen = true", "on_screen = true\noffset = [30.0, 0.0]");
        assert!(scene.contains("offset"));
        let picture = shot_of(&scene, None);
        let xs: Vec<u32> = picture
            .enumerate_pixels()
            .filter(|(_, _, p)| red(**p))
            .map(|(x, _, _)| x)
            .collect();
        let middle = (xs.iter().min().unwrap_or(&0) + xs.iter().max().unwrap_or(&0)) as f32 / 2.0;
        assert!(
            (middle - 110.0).abs() < 2.0,
            "30 pixels right of 80 at zoom {zoom}: {middle}"
        );
    }
}

#[test]
fn a_line_s_width_held_on_the_screen_follows_the_zoom_between_frames() {
    if !gpu_present() {
        return;
    }
    let scene = format!(
        "{SCENE}\n[[nodes]]\nid = \"n_line\"\nname = \"Line\"\nparent = \"n_root\"\n\n[nodes.line2d]\nmesh = \"outline\"\nwidth = 4.0\nwidth_on_screen = true\n"
    );
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("scenes")).unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"view\"\nmain_scene = \"scenes/main.toml\"\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("scenes/main.toml"), scene).unwrap();
    let mut config = AppConfig::dev(dir.path().to_string_lossy().as_ref());
    config.watch = false;
    let mut app = standard_app(config).unwrap();
    app.load_project().unwrap();
    let widths = Rc::new(RefCell::new(Vec::new()));
    {
        let widths = widths.clone();
        let frame = Rc::new(RefCell::new(0u64));
        app.add_system(Stage::Last, move |eng, _| {
            *frame.borrow_mut() += 1;
            let now = *frame.borrow();
            let line = scene::find_node(&eng.world(), eng.root(), "Root/Line").unwrap();
            let width = match &eng
                .world()
                .get::<&balaur_render::Renderable2d>(line)
                .unwrap()
                .shape
            {
                balaur_render::Shape2d::Polyline(stroke) => stroke.width,
                _ => 0.0,
            };
            if now == 4 || now == 8 {
                widths.borrow_mut().push(width);
            }
            if now == 4 {
                let camera = scene::find_node(&eng.world(), eng.root(), "Root/Camera").unwrap();
                components::set_property(
                    eng,
                    camera,
                    "camera2d",
                    "pixels_per_unit",
                    &toml::Value::Float(40.0),
                )
                .unwrap();
            }
            if now == 8 {
                eng.request_quit();
            }
        });
    }
    balaur_render::kiss3d_backend::run_offscreen(app, "view", SIDE, SIDE).unwrap();
    let widths = widths.borrow();
    assert!(
        (widths[0] - 0.2).abs() < 1e-4,
        "4 pixels at 20 a unit: {widths:?}"
    );
    assert!((widths[1] - 0.1).abs() < 1e-4, "and at 40: {widths:?}");
}
