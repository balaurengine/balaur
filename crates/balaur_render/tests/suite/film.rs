//! A colour a scene or a script writes is the pixel a run's picture holds,
//! drawn on a real GPU. A machine with none skips, as kiss3d's GPU tests do.

use balaur::{AppConfig, standard_app};
use balaur_core::Stage;
use balaur_render::{ClearColorConfig, ScreenshotRequest};
use kiss3d::wgpu;

/// The wall fills the view from just right of the centre; left of it is the
/// background, so one frame holds both colours.
const SCENE: &str = r##"
[[nodes]]
id = "n_wall"
name = "Wall"
script = { source = "scripts/back.bs" }

[nodes.transform]
position = [5.1, 0.0, 0.0]

[nodes.shape2d]
color = "#3c4753"
shape = { kind = "rectangle", size = [10.0, 10.0] }
"##;

const WALL: [u8; 3] = [0x3c, 0x47, 0x53];
const BACKGROUND: [f32; 3] = [0.2, 0.4, 0.6];
const SIDE: u32 = 64;

/// Whether a hardware adapter answers; a software rasterizer counts as none.
/// Off CI a missing one skips the test. CI leaves these tests out where it has
/// no GPU, so a runner that loses its GPU fails instead of drawing nothing.
pub(crate) fn gpu_present() -> bool {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::all(),
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let asked = instance.request_adapter(&wgpu::RequestAdapterOptions::default());
    let present = pollster::block_on(asked)
        .is_ok_and(|adapter| adapter.get_info().device_type != wgpu::DeviceType::Cpu);
    assert!(
        present || std::env::var_os("CI").is_none(),
        "no hardware GPU adapter on a CI runner that runs the GPU tests"
    );
    if !present {
        eprintln!("skipped: no GPU adapter");
    }
    present
}

/// The first frame drawn with the script's background, as the PNG a run writes.
fn shot() -> image::RgbaImage {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "project.toml",
        "[application]\nname = \"film\"\nmain_scene = \"scenes/main.toml\"\n",
    );
    write("scenes/main.toml", SCENE);
    let [r, g, b] = BACKGROUND;
    write(
        "scripts/back.bs",
        &format!(
            "pub class Back {{ node: Node }}\n\
             impl Back {{ pub fn init() {{ render::set_background(color({r:?}, {g:?}, {b:?}, 1.0)); }} }}\n"
        ),
    );
    let mut config = AppConfig::dev(dir.path().to_string_lossy().as_ref());
    config.watch = false;
    let mut app = standard_app(config).unwrap();
    app.load_project().unwrap();
    let picture = dir.path().join("shot.png");
    let path = picture.clone();
    let mut asked = false;
    app.add_system(Stage::Last, move |eng, _| {
        if asked {
            // The backend drops the request once the frame is written, and a
            // quit asked any sooner would end the run before that frame drew.
            if eng.try_resource::<ScreenshotRequest>().is_none() {
                eng.request_quit();
            }
            return;
        }
        let Some(clear) = eng.try_resource::<ClearColorConfig>() else {
            return;
        };
        let clear = clear.borrow();
        if !clear.changed && crate::same(clear.color, BACKGROUND) {
            balaur_render::request_screenshot(eng, path.clone());
            asked = true;
        }
    });
    balaur_render::kiss3d_backend::run_offscreen(app, "film", SIDE, SIDE).unwrap();
    image::open(&picture).unwrap().to_rgba8()
}

/// One rounding step either way: the film is half floats and the resolve a
/// power, so the last bit is the GPU's.
#[track_caller]
fn assert_pixel(picture: &image::RgbaImage, x: u32, wanted: [u8; 3], what: &str) {
    let got = picture.get_pixel(x, SIDE / 2).0;
    let near = (0..3).all(|c| got[c].abs_diff(wanted[c]) <= 1);
    assert!(near, "{what}: wanted {wanted:?}, the picture holds {got:?}");
}

#[test]
fn an_authored_colour_is_the_pixel_a_shot_holds() {
    if !gpu_present() {
        return;
    }
    let picture = shot();
    assert_pixel(&picture, SIDE - 6, WALL, "a shape2d's `#3c4753`");
    let background = BACKGROUND.map(|channel| (channel * 255.0).round() as u8);
    assert_pixel(&picture, 6, background, "the background a script set");
}

/// A sprite of one grey texel's worth beside a sprite whose material paints a
/// hex `[params]` colour: each 64 pixels wide under a camera at 100 pixels to
/// the unit, so the left half of the frame is the texture and the right half
/// the param.
const SPRITES: &str = r##"
[[nodes]]
id = "n_root"
name = "Root"

[[nodes]]
id = "n_camera"
name = "Camera"
parent = "n_root"

[nodes.camera2d]
pixels_per_unit = 100.0
hidpi = false

[[nodes]]
id = "n_texel"
name = "Texel"
parent = "n_root"

[nodes.transform]
position = [-0.32, 0.0, 0.0]

[nodes.sprite]
texture = "art/grey.png"
pixels_per_unit = 100

[[nodes]]
id = "n_param"
name = "Param"
parent = "n_root"

[nodes.transform]
position = [0.32, 0.0, 0.0]

[nodes.sprite]
texture = "art/grey.png"
material = "materials/paint.toml"
pixels_per_unit = 100
"##;

/// A shader that draws nothing but its param.
const PAINT_SHADER: &str = r"
import package::sprite::{VertexInput, VertexOutput, vertex};

struct Params { paint: vec4<f32> }
@group(3) @binding(0) var<uniform> params: Params;

@vertex fn vs_main(in: VertexInput) -> VertexOutput {
    return vertex(in);
}

@fragment fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    return params.paint;
}
";

const TEXEL: u8 = 60;
const PAINT: [u8; 3] = [0x3c, 0x80, 0xc8];
const SPRITE_SIDE: u32 = 128;

/// The window at the sixth frame of `SPRITES`.
fn sprites_shot() -> image::RgbaImage {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, bytes: &[u8]| {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    };
    write(
        "project.toml",
        b"[application]\nname = \"film\"\nmain_scene = \"scenes/main.toml\"\n",
    );
    write("scenes/main.toml", SPRITES.as_bytes());
    let grey = image::RgbaImage::from_pixel(64, 64, image::Rgba([TEXEL, TEXEL, TEXEL, 255]));
    let mut png = Vec::new();
    grey.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    write("art/grey.png", &png);
    write("shaders/paint.wesl", PAINT_SHADER.as_bytes());
    let [r, g, b] = PAINT;
    write(
        "materials/paint.toml",
        format!(
            "type = \"material\"\nshader = \"shaders/paint.wesl\"\n\n[params]\npaint = \"#{r:02x}{g:02x}{b:02x}\"\n"
        )
        .as_bytes(),
    );
    let mut config = AppConfig::dev(dir.path().to_string_lossy().as_ref());
    config.watch = false;
    let mut app = standard_app(config).unwrap();
    app.load_project().unwrap();
    let path = dir.path().join("sprites.png");
    let shot = path.clone();
    let mut frame = 0u64;
    app.add_system(Stage::Last, move |eng, _| {
        frame += 1;
        if frame == 6 {
            balaur_render::request_screenshot(eng, shot.clone());
        }
        if frame == 8 {
            eng.request_quit();
        }
    });
    balaur_render::kiss3d_backend::run_offscreen(app, "film", SPRITE_SIDE, SPRITE_SIDE).unwrap();
    image::open(&path).unwrap().to_rgba8()
}

#[test]
fn a_texel_and_a_hex_param_come_back_as_the_bytes_they_hold() {
    if !gpu_present() {
        return;
    }
    let picture = sprites_shot();
    let middle = SPRITE_SIDE / 2;
    for (x, wanted, what) in [
        (middle / 2, [TEXEL; 3], "a texel of 60"),
        (middle + middle / 2, PAINT, "a `[params]` colour"),
    ] {
        let got = picture.get_pixel(x, middle).0;
        let near = (0..3).all(|c| got[c].abs_diff(wanted[c]) <= 1);
        assert!(near, "{what}: wanted {wanted:?}, the picture holds {got:?}");
    }
}
