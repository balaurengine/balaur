//! A node's `overlay` lays its colour over the opaque pixels its subtree
//! draws, `a` of the way, and leaves its transparent ones and every other
//! node alone. On a real GPU; a machine with none skips.

use balaur::{AppConfig, standard_app};
use balaur_core::Stage;

use crate::film::gpu_present;

/// A creature gilded at 60 % over a sprite and a polygon, and a sprite
/// beside it with no overlay. Its picture is opaque on the left, clear on
/// the right.
const SCENE: &str = r#"
[[nodes]]
id = "n_view"
name = "View"

[nodes.camera2d]
pixels_per_unit = 100.0
hidpi = false

[[nodes]]
id = "n_creature"
name = "Creature"
parent = "n_view"
overlay = [1.0, 0.784, 0.235, 0.6]

[[nodes]]
id = "n_crab"
name = "Crab"
parent = "n_creature"

[nodes.transform]
position = [-0.8, 0.0, 0.0]

[nodes.sprite]
texture = "art/crab.png"

[[nodes]]
id = "n_claw"
name = "Claw"
parent = "n_creature"

[nodes.transform]
position = [0.8, 0.0, 0.0]

[nodes.polygon]
texture = "art/crab.png"

[nodes.polygon.mesh]
positions = [[-0.4, -0.4], [0.4, -0.4], [0.4, 0.4], [-0.4, 0.4]]
uvs = [[0.0, 1.0], [0.5, 1.0], [0.5, 0.0], [0.0, 0.0]]

[[nodes]]
id = "n_plain"
name = "Plain"
parent = "n_view"

[nodes.transform]
position = [0.0, 1.0, 0.0]

[nodes.sprite]
texture = "art/crab.png"
"#;

const SIDE: u32 = 320;
const RED: [u8; 3] = [220, 30, 30];
const GOLD: [f32; 4] = [1.0, 0.784, 0.235, 0.6];

fn shot() -> image::RgbaImage {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("scenes")).unwrap();
    std::fs::create_dir_all(dir.path().join("art")).unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"overlay\"\nmain_scene = \"scenes/main.toml\"\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("scenes/main.toml"), SCENE).unwrap();
    let [r, g, b] = RED;
    image::RgbaImage::from_fn(100, 100, |x, _| {
        image::Rgba(if x < 50 { [r, g, b, 255] } else { [0, 0, 0, 0] })
    })
    .save(dir.path().join("art/crab.png"))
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
            if frame == 3 {
                balaur_render::request_screenshot(eng, path.clone());
            }
            if frame == 5 {
                eng.request_quit();
            }
        });
    }
    balaur_render::kiss3d_backend::run_offscreen(app, "overlay", SIDE, SIDE).unwrap();
    image::open(&path).unwrap().to_rgba8()
}

/// The byte a channel lands on with the gold mixed in, in the linear light
/// the film blends in, as a second sprite of that gold drawn over at 60 % would.
fn gilded(channel: u8, gold: f32) -> u8 {
    let linear = balaur_render::film::linear;
    let mixed = linear(f32::from(channel) / 255.0) * (1.0 - GOLD[3]) + linear(gold) * GOLD[3];
    let encoded = if mixed <= 0.003_130_8 {
        mixed * 12.92
    } else {
        1.055 * balaur_core::libm::powf(mixed, 1.0 / 2.4) - 0.055
    };
    (encoded * 255.0).round() as u8
}

/// Two steps either way, and six at the dark end, where the film's resolve
/// lands a channel of 30 a few steps up whatever draws it.
#[track_caller]
fn assert_near(picture: &image::RgbaImage, (x, y): (u32, u32), wanted: [u8; 3], what: &str) {
    let got = picture.get_pixel(x, y).0;
    let near = (0..3).all(|c| got[c].abs_diff(wanted[c]) <= if wanted[c] < 64 { 6 } else { 2 });
    assert!(near, "{what}: wanted {wanted:?}, the picture holds {got:?}");
}

#[test]
fn an_overlay_gilds_the_opaque_pixels_of_a_sprite_and_a_polygon_alone() {
    if !gpu_present() {
        return;
    }
    let picture = shot();
    let gold = [
        gilded(RED[0], GOLD[0]),
        gilded(RED[1], GOLD[1]),
        gilded(RED[2], GOLD[2]),
    ];
    let middle = SIDE / 2;
    // The crab's picture spans 30 to 130 across; its opaque half ends at 80.
    assert_near(&picture, (55, middle), gold, "the crab's opaque half");
    let corner = picture.get_pixel(4, 4).0;
    let clear = [corner[0], corner[1], corner[2]];
    assert_near(&picture, (105, middle), clear, "the crab's clear half");
    // The claw spans 200 to 280 and samples the picture's opaque half.
    assert_near(&picture, (240, middle), gold, "the claw polygon");
    // The plain sprite stands above the middle, under no overlay.
    assert_near(
        &picture,
        (middle - 25, middle - 100),
        RED,
        "a sprite with no overlay",
    );
}
