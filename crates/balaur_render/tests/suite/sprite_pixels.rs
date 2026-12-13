//! What a sprite puts on the screen: a straight-alpha picture's clear pixels
//! leave what is under it, in the window and in a `view`, and a node's tint
//! colours it. On a real GPU; a machine with none skips.

use std::cell::RefCell;
use std::rc::Rc;

use balaur::{AppConfig, standard_app};
use balaur_core::Stage;

use crate::film::gpu_present;

const SIDE: u32 = 128;
const GLOW: u32 = 64;
const SKY: [u8; 3] = [0x20, 0x40, 0x80];

/// A blue sky, then over it a sprite of a white disc whose alpha falls from
/// whole in its middle to none at its edge, white right to that edge: the
/// light a lit thing at sea is drawn with. A camera at 100 pixels to the unit
/// draws the picture's pixels as the screen's.
fn scene(camera: &str, node: &str, sprite: &str) -> String {
    format!(
        r##"
[[nodes]]
id = "n_root"
name = "Root"

{camera}

[[nodes]]
id = "n_sky"
name = "Sky"
parent = "n_root"

[nodes.shape2d]
color = "#204080"
shape = {{ kind = "rectangle", size = [10.0, 10.0] }}

[[nodes]]
id = "n_glow"
name = "Glow"
parent = "n_root"
{node}

[nodes.sprite]
texture = "art/glow.png"
{sprite}
"##
    )
}

const WINDOW_CAMERA: &str = r#"
[[nodes]]
id = "n_camera"
name = "Camera"
parent = "n_root"

[nodes.camera2d]
pixels_per_unit = 100.0
hidpi = false
"#;

/// The same camera drawing into a view over the whole window.
const VIEW_CAMERA: &str = r#"
[[nodes]]
id = "n_view"
name = "View"
parent = "n_root"

[nodes.widget]
kind = "view"
anchor = "top_left"
x = 0
y = 0
width = 128
height = 128

[[nodes]]
id = "n_camera"
name = "Camera"
parent = "n_root"

[nodes.camera2d]
pixels_per_unit = 100.0
hidpi = false
view = "../View"
"#;

/// The glow's picture: white everywhere, its alpha the disc's.
fn glow_png() -> Vec<u8> {
    let half = GLOW as f32 / 2.0;
    let picture = image::RgbaImage::from_fn(GLOW, GLOW, |x, y| {
        let (dx, dy) = (x as f32 + 0.5 - half, y as f32 + 0.5 - half);
        let r = (dx * dx + dy * dy).sqrt() / half;
        let alpha = (1.0 - r).clamp(0.0, 1.0);
        image::Rgba([255, 255, 255, (alpha * 255.0).round() as u8])
    });
    let mut png = Vec::new();
    picture
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    png
}

/// A whole red square the glow's size, for a script to decode.
fn red_png() -> Vec<u8> {
    let picture = image::RgbaImage::from_pixel(GLOW, GLOW, image::Rgba([255, 0, 0, 255]));
    let mut png = Vec::new();
    picture
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    png
}

/// The window at the sixth frame of `scene`.
fn shot(scene: &str, script: Option<&str>) -> image::RgbaImage {
    let dir = tempfile::tempdir().unwrap();
    for folder in ["scenes", "art", "scripts"] {
        std::fs::create_dir_all(dir.path().join(folder)).unwrap();
    }
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"glow\"\nmain_scene = \"scenes/main.toml\"\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("scenes/main.toml"), scene).unwrap();
    std::fs::write(dir.path().join("art/glow.png"), glow_png()).unwrap();
    std::fs::write(dir.path().join("art/red.png"), red_png()).unwrap();
    if let Some(script) = script {
        std::fs::write(dir.path().join("scripts/tint.bs"), script).unwrap();
    }
    let mut config = AppConfig::dev(dir.path().to_string_lossy().as_ref());
    config.watch = false;
    let mut app = standard_app(config).unwrap();
    app.load_project().unwrap();
    let frame = Rc::new(RefCell::new(0u64));
    let path = dir.path().join("glow.png");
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
    balaur_render::kiss3d_backend::run_offscreen(app, "glow", SIDE, SIDE).unwrap();
    image::open(&path).unwrap().to_rgba8()
}

fn off(got: image::Rgba<u8>, wanted: [u8; 3]) -> u8 {
    (0..3).map(|c| got.0[c].abs_diff(wanted[c])).max().unwrap()
}

#[test]
fn a_sprite_s_clear_pixels_leave_what_is_under_it() {
    if !gpu_present() {
        return;
    }
    let middle = SIDE / 2;
    for (camera, where_) in [(WINDOW_CAMERA, "the window"), (VIEW_CAMERA, "a view")] {
        let picture = shot(&scene(camera, "", ""), None);
        let lit = picture.get_pixel(middle, middle);
        assert!(
            off(*lit, [255, 255, 255]) <= 8,
            "{where_}: the glow's middle is {lit:?}"
        );
        // Half way out the disc is about half white over the sky.
        let half = picture.get_pixel(middle + GLOW / 4, middle);
        let between = (0..3).all(|c| half.0[c] > SKY[c] + 40 && half.0[c] < 245);
        assert!(between, "{where_}: half way out drew as {half:?}");
    }
    // Drawn plain, in a colour at half, laid over, and scaled up: inside the
    // picture's box past the disc its alpha is 0, so what is under it, the
    // sky or, in a view with none, the window under the view.
    let ways = [
        ("", "", GLOW / 2),
        ("", "color = [1.0, 0.9, 0.6, 0.5]", GLOW / 2),
        ("overlay = [1.0, 0.784, 0.235, 0.6]", "", GLOW / 2),
        (
            "[nodes.transform]\nscale = [1.5, 1.5, 1.0]",
            "",
            GLOW * 3 / 4,
        ),
    ];
    let skies = [
        (WINDOW_CAMERA, true, "the window"),
        (VIEW_CAMERA, true, "a view"),
        (VIEW_CAMERA, false, "a view with no sky"),
    ];
    for (camera, drawn, where_) in skies {
        for (node, sprite, half) in ways {
            let mut scene = scene(camera, node, sprite);
            if !drawn {
                let sky = scene.find("[[nodes]]\nid = \"n_sky\"").unwrap();
                let glow = scene.find("[[nodes]]\nid = \"n_glow\"").unwrap();
                scene.replace_range(sky..glow, "");
            }
            let picture = shot(&scene, None);
            let corner = middle - half + 2;
            let clear = picture.get_pixel(corner, corner);
            let away = picture.get_pixel(2, 2);
            assert!(
                !drawn || off(*away, SKY) <= 2,
                "{where_}: the sky is {away:?}"
            );
            assert!(
                off(*clear, [away.0[0], away.0[1], away.0[2]]) <= 2,
                "{where_}, {node} {sprite}: a clear pixel drew as {clear:?} over {away:?}"
            );
        }
    }
}

#[test]
fn a_tint_set_on_a_drawn_sprite_colours_it() {
    if !gpu_present() {
        return;
    }
    let script = "pub class Tint { node: Node, frames: int }\n\
         impl Tint {\n    pub fn update(dt: float) {\n        self.frames += 1;\n        \
         if self.frames == 3 {\n            self.node.set_tint(color(1.0, 0.0, 0.0, 1.0));\n        }\n    }\n}\n";
    let sprite = "script = { source = \"scripts/tint.bs\" }";
    let picture = shot(&scene(WINDOW_CAMERA, sprite, ""), Some(script));
    let middle = picture.get_pixel(SIDE / 2, SIDE / 2);
    // The disc's middle is not quite whole, so a little sky shows through.
    assert!(
        off(*middle, [255, 0, 0]) <= 32,
        "the tinted glow drew as {middle:?}"
    );
}

#[test]
fn a_sprite_draws_a_picture_a_script_decoded() {
    if !gpu_present() {
        return;
    }
    let script = "pub class Tint { node: Node }\n\
         impl Tint {\n    pub fn init() {\n        \
         let red = image::decode(fs::read_bytes(\"art/red.png\").unwrap()).unwrap();\n        \
         self.node.sprite.texture = red.name;\n    }\n}\n";
    let sprite = "script = { source = \"scripts/tint.bs\" }";
    let picture = shot(&scene(WINDOW_CAMERA, sprite, ""), Some(script));
    let corner = picture.get_pixel(SIDE / 2 - GLOW / 2 + 2, SIDE / 2 - GLOW / 2 + 2);
    assert!(
        off(*corner, [255, 0, 0]) <= 4,
        "the decoded picture's corner drew as {corner:?}"
    );
}
