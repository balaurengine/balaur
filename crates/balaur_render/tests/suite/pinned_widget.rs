//! A `widget_pin`ned root stands where a `camera2d` draws its node into a
//! `view`, frame after frame as the node moves; `constrain`ed, it stays in
//! the view. A second camera on the node draws its close-up into a round
//! `view` inside it. On a real GPU; a machine with none skips.

use std::cell::RefCell;
use std::rc::Rc;

use balaur::{AppConfig, standard_app};
use balaur_core::{Stage, components, scene};

use crate::film::gpu_present;

/// A 200 by 100 sea at the window's top left, 20 pixels a unit, its camera
/// at the origin; a mast at (2, -1), drawn at (140, 70); a bubble held by its
/// bottom middle on the mast, a close-up in it from a camera on the mast; a
/// second bubble held in the sea.
const SCENE: &str = r#"
[[nodes]]
id = "n_root"
name = "Root"

[[nodes]]
id = "n_sea"
name = "Sea"
parent = "n_root"

[nodes.widget]
kind = "view"
anchor = "top_left"
x = 0
y = 0
width = 200
height = 100

[[nodes]]
id = "n_camera"
name = "Camera"
parent = "n_root"

[nodes.camera2d]
pixels_per_unit = 20.0
hidpi = false
view = "../Sea"

[[nodes]]
id = "n_mast"
name = "Mast"
parent = "n_root"

[nodes.transform]
position = [2.0, -1.0, 0.0]

[nodes.shape2d]
color = [1.0, 0.0, 0.0, 1.0]
shape = { kind = "rectangle", size = [0.5, 0.5] }

[[nodes]]
id = "n_face_camera"
name = "FaceCamera"
parent = "n_mast"

[nodes.camera2d]
pixels_per_unit = 80.0
hidpi = false
view = "../../Bubble/Face"

[[nodes]]
id = "n_bubble"
name = "Bubble"
parent = "n_root"

[nodes.widget]
kind = "stack"
anchor = "center_bottom"
x = 0
y = 0
width = 40
height = 40
on_top = true

[nodes.widget_pin]
node = "../Mast"
camera = "../Camera"

[[nodes]]
id = "n_face"
name = "Face"
parent = "n_bubble"

[nodes.widget]
kind = "view"
anchor = "fill"
corner_radius = 20

[[nodes]]
id = "n_held"
name = "Held"
parent = "n_root"

[nodes.widget]
kind = "panel"
anchor = "center_bottom"
x = 0
y = 0
width = 40
height = 30
constrain = true

[nodes.widget_pin]
node = "../Mast"
camera = "../Camera"
"#;

const SIDE: u32 = 320;

/// What a run of `SCENE` saw: the two bubbles' rects at frame 6, the mast
/// moved to `moved` at frame 7, their rects at frame 12, and the window at
/// frame 6.
struct Seen {
    before: [Option<[f32; 4]>; 2],
    after: [Option<[f32; 4]>; 2],
    picture: image::RgbaImage,
}

fn run(moved: [f64; 2]) -> Seen {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("scenes")).unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"pin\"\nmain_scene = \"scenes/main.toml\"\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("scenes/main.toml"), SCENE).unwrap();
    let mut config = AppConfig::dev(dir.path().to_string_lossy().as_ref());
    config.watch = false;
    let mut app = standard_app(config).unwrap();
    app.load_project().unwrap();
    let rects = Rc::new(RefCell::new(Vec::new()));
    let path = dir.path().join("pin.png");
    {
        let (rects, path) = (rects.clone(), path.clone());
        let frame = Rc::new(RefCell::new(0u64));
        app.add_system(Stage::Last, move |eng, _| {
            *frame.borrow_mut() += 1;
            let now = *frame.borrow();
            let find = |name: &str| scene::find_node(&eng.world(), eng.root(), name).unwrap();
            if now == 6 || now == 12 {
                for name in ["Root/Bubble", "Root/Held"] {
                    let rect = balaur_ui::widget_rect(find(name));
                    let rect = rect.map(|r| [r.min.x, r.min.y, r.width(), r.height()]);
                    rects.borrow_mut().push(rect);
                }
            }
            if now == 6 {
                balaur_render::request_screenshot(eng, path.clone());
            }
            if now == 7 {
                let to =
                    toml::Value::Array([moved[0], moved[1], 0.0].map(toml::Value::Float).to_vec());
                components::set_property(eng, find("Root/Mast"), "transform", "position", &to)
                    .unwrap();
            }
            if now == 12 {
                eng.request_quit();
            }
        });
    }
    balaur_render::kiss3d_backend::run_offscreen(app, "pin", SIDE, SIDE).unwrap();
    let rects = rects.take();
    Seen {
        before: [rects[0], rects[1]],
        after: [rects[2], rects[3]],
        picture: image::open(&path).unwrap().to_rgba8(),
    }
}

fn at(rect: Option<[f32; 4]>, min: [f32; 2], size: [f32; 2]) -> bool {
    rect.is_some_and(|[x, y, width, height]| {
        (x - min[0]).abs() < 0.5
            && (y - min[1]).abs() < 0.5
            && (width - size[0]).abs() < 0.5
            && (height - size[1]).abs() < 0.5
    })
}

#[test]
fn a_pinned_widget_stands_where_its_camera_draws_its_node() {
    if !gpu_present() {
        return;
    }
    // Moved to (-1, 0): drawn at (80, 50).
    let seen = run([-1.0, 0.0]);
    assert!(
        at(seen.before[0], [120.0, 30.0], [40.0, 40.0]),
        "{:?}",
        seen.before[0]
    );
    assert!(
        at(seen.after[0], [60.0, 10.0], [40.0, 40.0]),
        "{:?}",
        seen.after[0]
    );
}

#[test]
fn a_constrained_pin_stays_inside_its_view() {
    if !gpu_present() {
        return;
    }
    // Moved to (4.5, -1): drawn at (190, 70), the box held off the right
    // edge; the bubble that is not constrained runs past it.
    let seen = run([4.5, -1.0]);
    assert!(
        at(seen.before[1], [120.0, 40.0], [40.0, 30.0]),
        "{:?}",
        seen.before[1]
    );
    assert!(
        at(seen.after[1], [160.0, 40.0], [40.0, 30.0]),
        "{:?}",
        seen.after[1]
    );
    assert!(
        at(seen.after[0], [170.0, 30.0], [40.0, 40.0]),
        "{:?}",
        seen.after[0]
    );
}

#[test]
fn a_close_up_in_a_round_view_follows_its_node_into_the_bubble() {
    if !gpu_present() {
        return;
    }
    let seen = run([-1.0, 0.0]);
    let red = |x: u32, y: u32| {
        let p = seen.picture.get_pixel(x, y).0;
        p[0] > 150 && p[1] < 90 && p[2] < 90
    };
    // The bubble is at (120, 30) by 40: its close-up, 80 pixels a unit on
    // the mast's half-unit square, fills its middle and leaves its corners.
    assert!(red(140, 50), "no close-up in the bubble's middle");
    assert!(!red(122, 68), "the close-up's corner is not cut round");
}

#[test]
fn the_pin_example_holds_its_bubble_over_the_sailing_masthead() {
    if !gpu_present() {
        return;
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/pin");
    let mut config = AppConfig::dev(root.to_string_lossy().as_ref());
    config.watch = false;
    let mut app = standard_app(config).unwrap();
    app.load_project().unwrap();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let shot = std::env::var_os("PIN_SHOT").map(std::path::PathBuf::from);
    {
        let seen = seen.clone();
        let frame = Rc::new(RefCell::new(0u64));
        app.add_system(Stage::Last, move |eng, _| {
            *frame.borrow_mut() += 1;
            let now = *frame.borrow();
            if now == 10 {
                let find = |name: &str| scene::find_node(&eng.world(), eng.root(), name).unwrap();
                let rect = |name: &str| balaur_ui::widget_rect(find(name));
                seen.borrow_mut().extend([
                    rect("Root/Sea"),
                    rect("Root/Bubble"),
                    rect("Root/Tail"),
                ]);
                if let Some(path) = &shot {
                    balaur_render::request_screenshot(eng, path.clone());
                }
            }
            if now == 12 {
                eng.request_quit();
            }
        });
    }
    balaur_render::kiss3d_backend::run_offscreen(app, "pin", 640, 360).unwrap();
    let seen = seen.take();
    let [Some(sea), Some(bubble), Some(tail)] = seen[..] else {
        panic!("not every part drew: {seen:?}");
    };
    assert!(
        sea.contains_rect(bubble),
        "the bubble left the sea: {bubble:?}"
    );
    assert!(
        bubble.max.y <= tail.center().y,
        "the tail is not under the bubble: {bubble:?}, {tail:?}"
    );
}
