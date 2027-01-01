//! An offscreen run on a display that draws more than a pixel a design pixel:
//! the framebuffer keeps its pixels, the screen the game is told of is the one
//! they are a picture of, and a finger fed at a pixel presses what is drawn
//! there. On a real GPU; a machine with none skips.

use std::cell::RefCell;
use std::rc::Rc;

use balaur::{AppConfig, standard_app};
use balaur_core::{App, Stage, scene};
use balaur_script::Value;

use crate::film::gpu_present;

const VIEW: &str = r#"
[[nodes]]
id = "n_view"
name = "View"

[nodes.camera2d]
pixels_per_unit = 20.0
"#;

/// A button at the window's top left, and a node whose script feeds a finger.
const BUTTON: &str = r#"
[[nodes]]
id = "n_root"
name = "Root"

[[nodes]]
id = "n_finger"
name = "Finger"
parent = "n_root"
script = { source = "scripts/finger.bs" }

[[nodes]]
id = "n_go"
name = "Go"
parent = "n_root"

[nodes.widget]
kind = "button"
text = "Go"
anchor = "top_left"
x = 0
y = 0
width = 60
height = 60
"#;

const FINGER: &str = "pub class Finger { node: Node }
impl Finger {
    pub fn touch(x: float, y: float, phase: str) {
        input::set_touch(0, vec2(x, y), phase);
    }
}
";

/// A project whose only scene is `main`, loaded.
fn project(main: &str) -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("scenes")).unwrap();
    std::fs::create_dir_all(dir.path().join("scripts")).unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"scale\"\nmain_scene = \"scenes/main.toml\"\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("scenes/main.toml"), main).unwrap();
    std::fs::write(dir.path().join("scripts/finger.bs"), FINGER).unwrap();
    let mut config = AppConfig::dev(dir.path().to_string_lossy().as_ref());
    config.watch = false;
    let mut app = standard_app(config).unwrap();
    app.load_project().unwrap();
    (dir, app)
}

/// What a run of `width` by `height` pixels at `scale` says of its screen once
/// it has drawn: the window in points, the pixels a design pixel is drawn at,
/// and the screen in pixels.
fn screen_at(width: u32, height: u32, scale: f32) -> ((u32, u32), f32, [f32; 2]) {
    let (_dir, mut app) = project(VIEW);
    let seen = Rc::new(RefCell::new((0u32, ((0, 0), 0.0, [0.0; 2]))));
    {
        let seen = seen.clone();
        app.add_system(Stage::Update, move |eng, _| {
            let mut seen = seen.borrow_mut();
            seen.0 += 1;
            // The first frames publish what the window says.
            if seen.0 > 3 {
                let facts = balaur_core::facts::device(eng);
                seen.1 = (
                    balaur_render::viewport_size(eng),
                    facts.ui_scale,
                    facts.screen_size,
                );
                eng.request_quit();
            }
        });
    }
    balaur_render::kiss3d_backend::run_offscreen_at(app, "scale", width, height, scale).unwrap();
    let seen = seen.borrow();
    seen.1
}

/// The frame a fed finger goes down on, once the button has drawn; it lifts
/// two frames later.
const DOWN: u32 = 6;
/// The frame a run with no click heard ends on.
const LAST: u32 = 24;

/// Whether the button is clicked by a finger put down and lifted at the
/// pixel its middle is drawn at, on a display of `scale` pixels a point.
fn clicked_at(scale: f32) -> bool {
    let (_dir, mut app) = project(BUTTON);
    let clicked = Rc::new(RefCell::new((0u32, false)));
    {
        let clicked = clicked.clone();
        app.add_system(Stage::Update, move |eng, _| {
            let mut clicked = clicked.borrow_mut();
            clicked.0 += 1;
            let find = |name: &str| scene::find_node(&eng.world(), eng.root(), name).unwrap();
            let go = find("Root/Go");
            let phase = match clicked.0 {
                DOWN => Some("start"),
                frame if frame == DOWN + 2 => Some("end"),
                _ => None,
            };
            if let Some(phase) = phase {
                let middle = balaur_ui::widget_rect(go)
                    .expect("the button drew")
                    .center();
                let args = [
                    Value::Num(f64::from(middle.x * scale)),
                    Value::Num(f64::from(middle.y * scale)),
                    Value::Str(phase.into()),
                ];
                let finger = balaur::node_id_of(find("Root/Finger"));
                let fed = eng.script_host().unwrap().call_on(finger, "touch", &args);
                assert!(fed.is_some(), "the script fed no finger");
            }
            let heard =
                balaur_core::events::delivered_from(eng, go, balaur_core::hooks::POINTER_CLICK);
            clicked.1 |= !heard.is_empty();
            if clicked.1 || clicked.0 >= LAST {
                eng.request_quit();
            }
        });
    }
    let side = (120.0 * scale) as u32;
    balaur_render::kiss3d_backend::run_offscreen_at(app, "press", side, side, scale).unwrap();
    let clicked = clicked.borrow();
    clicked.1
}

#[test]
fn a_display_of_three_pixels_a_point_is_a_screen_a_third_the_size() {
    if !gpu_present() {
        return;
    }
    let (window, per_point, screen) = screen_at(330, 717, 3.0);
    assert_eq!(window, (110, 239));
    assert!((per_point - 3.0).abs() < 1e-4, "{per_point}");
    assert!(crate::same(screen, [330.0, 717.0]), "{screen:?}");
}

#[test]
fn a_plain_display_is_a_screen_of_its_pixels() {
    if !gpu_present() {
        return;
    }
    let (window, per_point, screen) = screen_at(64, 48, 1.0);
    assert_eq!(window, (64, 48));
    assert!((per_point - 1.0).abs() < 1e-4, "{per_point}");
    assert!(crate::same(screen, [64.0, 48.0]), "{screen:?}");
}

// The button is 60 points a side in a window of 120: at three pixels a point
// its middle is drawn at pixel 90, which is past it were a pixel a point.
#[test]
fn a_finger_fed_at_a_pixel_presses_what_is_drawn_there() {
    if !gpu_present() {
        return;
    }
    assert!(clicked_at(3.0), "no click at three pixels a point");
    assert!(clicked_at(1.0), "no click at a pixel a point");
}
