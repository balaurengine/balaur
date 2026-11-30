//! A node's `drop_shadow2d` lays a copy of its subtree's picture, in one
//! colour, moved and blurred, under the whole subtree, in the window and in a
//! `view`. On a real GPU; a machine with none skips.

use balaur::{AppConfig, standard_app};
use balaur_core::Stage;

use crate::film::gpu_present;

/// A rig of two squares, red then green side by side, whose shadow falls 0.6
/// to the left, sharp: the green square's copy lands where the red one is.
/// Above it a white square glowing blue, blurred 0.2 (ten pixels' deviation).
/// To the left a small white square casting blue 0.4 right, inside a node
/// casting red 0.4 down: the red copies the square and its blue shadow both.
const NODES: &str = r#"
[[nodes]]
id = "n_outer"
name = "Outer"
parent = "n_root"

[nodes.transform]
position = [-1.2, 0.0, 0.0]

[nodes."drop_shadow2d"]
color = [1.0, 0.0, 0.0, 1.0]
offset = [0.0, -0.4]

[[nodes]]
id = "n_inner"
name = "Inner"
parent = "n_outer"

[nodes."drop_shadow2d"]
color = [0.0, 0.0, 1.0, 1.0]
offset = [0.4, 0.0]

[[nodes]]
id = "n_small"
name = "Small"
parent = "n_inner"

[nodes.shape2d]
color = [1.0, 1.0, 1.0, 1.0]
shape = { kind = "rectangle", size = [0.3, 0.3] }

[[nodes]]
id = "n_rig"
name = "Rig"
parent = "n_root"

[nodes.transform]
position = [0.0, -0.8, 0.0]

[nodes."drop_shadow2d"]
color = [0.0, 0.0, 1.0, 1.0]
offset = [-0.6, 0.0]

[[nodes]]
id = "n_left"
name = "Left"
parent = "n_rig"

[nodes.transform]
position = [-0.3, 0.0, 0.0]

[nodes.shape2d]
color = [1.0, 0.0, 0.0, 1.0]
shape = { kind = "rectangle", size = [0.6, 0.6] }

[[nodes]]
id = "n_right"
name = "Right"
parent = "n_rig"

[nodes.transform]
position = [0.3, 0.0, 0.0]

[nodes.shape2d]
color = [0.0, 1.0, 0.0, 1.0]
shape = { kind = "rectangle", size = [0.6, 0.6] }

[[nodes]]
id = "n_glow"
name = "Glow"
parent = "n_root"

[nodes.transform]
position = [0.0, 0.8, 0.0]

[nodes."drop_shadow2d"]
color = [0.0, 0.0, 1.0, 1.0]
blur = 0.2

[[nodes]]
id = "n_dot"
name = "Dot"
parent = "n_glow"

[nodes.shape2d]
color = [1.0, 1.0, 1.0, 1.0]
shape = { kind = "rectangle", size = [0.6, 0.6] }
"#;

/// The window's own 2D camera.
const IN_THE_WINDOW: &str = r#"
[[nodes]]
id = "n_root"
name = "Root"

[nodes.camera2d]
pixels_per_unit = 100.0
hidpi = false
"#;

/// A camera drawing into a view the window's size.
const IN_A_VIEW: &str = r#"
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
width = 320
height = 320

[[nodes]]
id = "n_camera"
name = "Camera"
parent = "n_root"

[nodes.camera2d]
pixels_per_unit = 100.0
hidpi = false
view = "../View"
"#;

const SIDE: u32 = 320;
/// The rig's middle row, and the glowing square's, in the picture's pixels.
const RIG_ROW: u32 = 240;
const GLOW_ROW: u32 = 80;

fn shot(camera: &str) -> image::RgbaImage {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("scenes")).unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"drop_shadow\"\nmain_scene = \"scenes/main.toml\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("scenes/main.toml"),
        format!("{camera}\n{NODES}"),
    )
    .unwrap();
    let mut config = AppConfig::dev(dir.path().to_string_lossy().as_ref());
    config.watch = false;
    let mut app = standard_app(config).unwrap();
    app.load_project().unwrap();
    let path = dir.path().join("shot.png");
    let mut frame = 0u32;
    {
        let path = path.clone();
        app.add_system(Stage::Last, move |eng, _| {
            frame += 1;
            if frame == 4 {
                balaur_render::request_screenshot(eng, path.clone());
            }
            if frame == 6 {
                eng.request_quit();
            }
        });
    }
    balaur_render::kiss3d_backend::run_offscreen(app, "drop_shadow", SIDE, SIDE).unwrap();
    image::open(&path).unwrap().to_rgba8()
}

fn rgb(picture: &image::RgbaImage, x: u32, y: u32) -> [u8; 3] {
    let [r, g, b, _] = picture.get_pixel(x, y).0;
    [r, g, b]
}

#[track_caller]
fn assert_near(picture: &image::RgbaImage, (x, y): (u32, u32), wanted: [u8; 3], what: &str) {
    let got = rgb(picture, x, y);
    let near = (0..3).all(|c| got[c].abs_diff(wanted[c]) <= 6);
    assert!(near, "{what}: wanted {wanted:?}, the picture holds {got:?}");
}

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];

#[track_caller]
fn assert_shadows(picture: &image::RgbaImage) {
    // The red square spans 100 to 160 across, the green 160 to 220, and the
    // shadow of both 40 to 160: the green one's copy lies under the red one.
    assert_near(picture, (70, RIG_ROW), BLUE, "the red square's shadow");
    assert_near(
        picture,
        (130, RIG_ROW),
        RED,
        "the red square, over the green one's shadow",
    );
    assert_near(picture, (190, RIG_ROW), GREEN, "the green square");
    let sky = rgb(picture, 4, 4);
    assert_near(picture, (240, RIG_ROW), sky, "right of the rig, no shadow");
    // The white square spans 130 to 190 across; its glow fades out from its
    // edge and is gone four deviations on.
    assert_near(
        picture,
        (160, GLOW_ROW),
        [255, 255, 255],
        "the glowing square",
    );
    let blue_at = |x: u32| {
        let [r, _, b, _] = picture.get_pixel(x, GLOW_ROW).0;
        i32::from(b) - i32::from(r)
    };
    let (near, far, gone) = (blue_at(193), blue_at(205), blue_at(240));
    assert!(
        near > far && far > gone,
        "the glow fades away from the edge: {near}, {far}, {gone}"
    );
    assert!(near > 60, "the glow is strong at the edge: {near}");
    assert_near(picture, (240, GLOW_ROW), sky, "past the glow");
    // The small square spans 25 to 55 across and 145 to 175 down; the inner
    // shadow 65 to 95 across, and the outer one both of them 40 lower.
    assert_near(picture, (40, 160), [255, 255, 255], "the small square");
    assert_near(picture, (80, 160), BLUE, "the inner shadow");
    assert_near(picture, (40, 195), RED, "the outer shadow of the square");
    assert_near(picture, (80, 195), RED, "the outer shadow of the inner one");
}

#[test]
fn a_drop_shadow_lies_under_its_whole_subtree_as_one_picture_in_the_window() {
    if !gpu_present() {
        return;
    }
    assert_shadows(&shot(IN_THE_WINDOW));
}

#[test]
fn a_drop_shadow_lies_under_its_subtree_in_a_view_as_in_the_window() {
    if !gpu_present() {
        return;
    }
    assert_shadows(&shot(IN_A_VIEW));
}
