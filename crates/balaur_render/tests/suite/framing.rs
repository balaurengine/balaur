//! Framing: the current 3D camera aimed at the box everything draws, from
//! where its node sits under a parent that moved it.

use balaur::{AppConfig, standard_app};
use balaur_core::App;
use balaur_core::scene::{GlobalTransform, find_node};
use glamx::Vec3;

/// A two-unit wedge ten units right of the origin, and a camera under a
/// parent five units up that looks nowhere near it.
const SCENE: &str = r##"[[assets]]
id = "wedge"
type = "mesh"
positions = [[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [-1.0, 1.0, 0.0]]
indices = [[0, 1, 2]]

[[nodes]]
id = "n_root"
name = "Root"

[[nodes]]
id = "n_wedge"
name = "Wedge"
parent = "n_root"

[nodes.transform]
position = [10.0, 0.0, 0.0]

[nodes.mesh]
source = "#wedge"

[[nodes]]
id = "n_rig"
name = "Rig"
parent = "n_root"

[nodes.transform]
position = [0.0, 5.0, 0.0]

[[nodes]]
id = "n_camera"
name = "Camera"
parent = "n_rig"

[nodes.transform]

[nodes.camera3d]
"##;

fn boot(scene: &str) -> App {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"f\"\nmain_scene = \"main.toml\"\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("main.toml"), scene).unwrap();
    let mut config = AppConfig::dev(dir.path().to_string_lossy().as_ref());
    config.watch = false;
    let mut app = standard_app(config).unwrap();
    app.load_project().unwrap();
    app.tick(1.0 / 60.0);
    app
}

#[test]
fn framing_aims_the_current_camera_at_everything_drawn() {
    let mut app = boot(SCENE);
    let (low, high) = balaur_render::drawn_box(&app.engine).expect("the wedge draws");
    // A flat mesh's box keeps a sliver of depth, so a slab test can meet it.
    assert!(
        (low - Vec3::new(9.0, -1.0, 0.0)).length() < 1e-3,
        "the box starts at {low}"
    );
    assert!(
        (high - Vec3::new(11.0, 1.0, 0.0)).length() < 1e-3,
        "and ends at {high}"
    );
    assert!(
        balaur_render::frame_scene(&app.engine),
        "a scene with a camera and a mesh frames"
    );
    app.tick(1.0 / 60.0);
    let world = app.engine.world();
    let camera = find_node(&world, app.engine.root(), "Root/Rig/Camera").expect("the camera");
    let at = *world.get::<&GlobalTransform>(camera).unwrap();
    let centre = Vec3::new(10.0, 0.0, 0.0);
    let ahead = at.rotation * Vec3::NEG_Z;
    let toward = (centre - at.position).normalize();
    assert!(
        ahead.dot(toward) > 0.9999,
        "the camera at {} looks along {ahead}, not at the wedge",
        at.position
    );
    let distance = (centre - at.position).length();
    assert!(
        distance > 2.0 && distance < 10.0,
        "and stands {distance} away, room for the wedge and no more"
    );
    assert!(at.position.y > centre.y, "from above");
}

#[test]
fn framing_moves_nothing_where_no_camera_is_current() {
    let app = boot(&SCENE.replace("[nodes.camera3d]\n", "[nodes.camera3d]\ncurrent = false\n"));
    assert!(
        !balaur_render::frame_scene(&app.engine),
        "no current camera, nothing to aim"
    );
}
