//! Where a `multimesh2d` puts its copies on the screen, those a script placed
//! included. On a real GPU; a machine with none skips.

use std::cell::RefCell;
use std::rc::Rc;

use balaur::{AppConfig, standard_app};
use balaur_core::Stage;

use crate::film::gpu_present;

const SIDE: u16 = 128;

/// Red squares ten pixels wide standing on their origin, on black.
fn scene(node: &str, instances: &str) -> String {
    format!(
        r##"
[[nodes]]
id = "n_root"
name = "Root"

[[nodes]]
id = "n_camera"
name = "Camera"
parent = "n_root"
camera2d = {{ pixels_per_unit = 1.0, hidpi = false }}

[[nodes]]
id = "n_copies"
name = "Copies"
parent = "n_root"
script = {{ source = "scripts/copies.bs" }}
{node}

[nodes.multimesh2d]
color = "#ff0000"
source = {{ type = "multimesh", mesh = {{ type = "mesh", positions = [[-5.0, 0.0], [5.0, 0.0], [5.0, 10.0], [-5.0, 10.0]], indices = [[0, 1, 2], [0, 2, 3]] }}, instances = {instances} }}
"##
    )
}

/// The window once `script` has had a frame and the frames after it to show.
fn shot(scene: &str, script: &str) -> image::RgbaImage {
    let dir = tempfile::tempdir().unwrap();
    for folder in ["scenes", "scripts"] {
        std::fs::create_dir_all(dir.path().join(folder)).unwrap();
    }
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"copies\"\nmain_scene = \"scenes/main.toml\"\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("scenes/main.toml"), scene).unwrap();
    std::fs::write(dir.path().join("scripts/copies.bs"), script).unwrap();
    let mut config = AppConfig::dev(dir.path().to_string_lossy().as_ref());
    config.watch = false;
    let mut app = standard_app(config).unwrap();
    app.load_project().unwrap();
    let frame = Rc::new(RefCell::new(0u64));
    let path = dir.path().join("copies.png");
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
    balaur_render::kiss3d_backend::run_offscreen(app, "copies", SIDE.into(), SIDE.into()).unwrap();
    image::open(&path).unwrap().to_rgba8()
}

/// Whether a copy covers the point, in units from the middle with y up.
fn red(picture: &image::RgbaImage, x: i32, y: i32) -> bool {
    let half = i32::from(SIDE) / 2;
    let at = picture.get_pixel((half + x) as u32, (half - y) as u32);
    at.0[0] > 200 && at.0[1] < 40
}

const PLACES_TWO: &str = "pub class Copies { node: Node, frames: int }\n\
     impl Copies {\n    pub fn update(dt: float) {\n        self.frames += 1;\n        \
     if self.frames == 3 {\n            self.node.multimesh2d.set_instance_count(2);\n            \
     self.node.multimesh2d.set_instance_transform(0, Transform2d { x: vec2(1.0, 0.0), y: vec2(0.0, 1.0), origin: vec2(-40.0, 0.0) });\n            \
     self.node.multimesh2d.set_instance_transform(1, Transform2d { x: vec2(2.0, 0.0), y: vec2(0.0, 2.0), origin: vec2(30.0, 20.0) });\n        }\n    }\n}\n";
const PLACES_NONE: &str = "pub class Copies { node: Node }\n";

#[test]
fn copies_a_script_places_draw_where_it_put_them() {
    if !gpu_present() {
        return;
    }
    for before in ["[]", "[{}]"] {
        let picture = shot(&scene("", before), PLACES_TWO);
        assert!(red(&picture, -40, 5), "the first, from {before}");
        assert!(red(&picture, 30, 25), "the second, from {before}");
        assert!(red(&picture, 38, 36), "it is twice as large, from {before}");
        assert!(
            !red(&picture, 0, 5),
            "none is left where they began, from {before}"
        );
    }
}

#[test]
fn copies_lean_with_their_node() {
    if !gpu_present() {
        return;
    }
    let node = "transform = { skew = 45.0 }";
    let one = "[{ position = [20.0, 0.0, 0.0], scale = [1.0, 4.0, 1.0] }]";
    let upright = shot(&scene("", one), PLACES_NONE);
    let leaning = shot(&scene(node, one), PLACES_NONE);
    assert!(red(&upright, 20, 30) && red(&upright, 20, 3));
    assert!(red(&leaning, 20, 1), "its foot stays");
    assert_ne!(
        red(&leaning, 20, 26),
        red(&upright, 20, 26),
        "its top does not"
    );
}
