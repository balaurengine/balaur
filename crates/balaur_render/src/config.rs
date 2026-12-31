//! The resources a window and its cameras are configured through: what a
//! script asks for, and what a windowed backend applies on the next frame.

/// The application (dock/taskbar) icon, applied by windowed backends.
pub struct AppIconConfig {
    /// The image itself, not a path: a packed game's icon ships in the pack.
    pub bytes: Vec<u8>,
    /// What the script asked for, kept for the log line.
    pub name: String,
    /// The disc a macOS dock icon is composited on.
    pub plate: [u8; 4],
    /// Whether the picture is the plate's whole face, an app icon drawn edge
    /// to edge as an export's is, rather than a logo set in from the plate's edge.
    pub face: bool,
    pub changed: bool,
}

/// The plate a dock icon sits on unless a script names another.
pub const WHITE_PLATE: [u8; 4] = [255, 255, 255, 255];

/// The plate under `[application] icon_dark` while the system is dark: the
/// near-black of a Mac's own icons in dark mode.
pub const DARK_PLATE: [u8; 4] = [30, 30, 32, 255];

/// Fullscreen and cursor state scripts asked for, applied by windowed
/// backends when changed. Headless runs hold the values and touch nothing,
/// so a game that grabs the cursor still ticks identically in CI.
// Independent switches plus the dirty flag; the window's own mode is the one
// that is an enum, since its four states exclude each other.
#[allow(clippy::struct_excessive_bools)]
#[derive(Default)]
pub struct WindowConfig {
    pub mode: balaur_core::project::WindowMode,
    pub cursor_grabbed: bool,
    pub cursor_hidden: bool,
    /// Keep the display from dimming while the game runs.
    pub keep_awake: bool,
    /// What the page under a phone's status bar looks like, so its icons
    /// contrast with it.
    pub status_bar: crate::status_bar::StatusBar,
    pub status_bar_hidden: bool,
    /// The title a script asked for, until the window takes it.
    pub title: Option<String>,
    /// The frame cap a script asked for, until the loop takes it.
    pub max_fps: Option<u32>,
    /// The inner size in logical pixels a script asked for, until the window takes it.
    pub size: Option<(f64, f64)>,
    /// The desktop position in physical pixels a script asked for.
    pub position: Option<(i32, i32)>,
    /// The monitor a script asked the window onto, by its place in `window::monitors`.
    pub monitor: Option<usize>,
    pub changed: bool,
    /// The mode last put on the window; it opens windowed. Only a change of
    /// mode touches maximize and fullscreen, so a cursor grab does not undo a
    /// window the system maximized to fit its screen.
    pub applied_mode: balaur_core::project::WindowMode,
}

/// Screen-space effects the frame is resolved through, from the current
/// `camera`. Applied by windowed backends when changed; a headless run holds
/// the values and draws nothing, so a game that switches bloom on still ticks
/// identically in CI.
// Four independent switches plus the dirty flag, like `WindowConfig`: a state
// enum would invent coupling these do not have.
#[allow(clippy::struct_excessive_bools)]
pub struct PostConfig {
    /// Bright pixels bleed into their neighbours. The 2D light map feeds it:
    /// a light over intensity 1 is what blooms.
    pub bloom: bool,
    /// Screen-space ambient occlusion, 3D only.
    pub ssao: bool,
    /// Screen-space reflections, 3D only.
    pub ssr: bool,
    /// Depth of field, 3D only.
    pub dof: bool,
    /// Brightness a pixel blooms past, and how much of it is added back.
    pub bloom_threshold: f32,
    pub bloom_intensity: f32,
    /// The soft band around the threshold a pixel starts to bloom in.
    pub bloom_knee: f32,
    /// Levels in the bloom chain, each half the last; more spreads it wider.
    pub bloom_mips: u32,
    /// What the engine's own finishing passes are turned by, whichever of
    /// them the chain names.
    pub finish: crate::post::Finish,
    /// What the occlusion pass measures with, which a scene's own scale
    /// decides.
    pub occlusion: crate::post::Occlusion,
    pub reflections: crate::post::Reflections,
    pub depth_of_field: crate::post::DepthOfField,
    /// What the passes kiss3d draws on the chain are built with.
    pub effects: crate::post::Effects,
    /// `material` assets drawn over the whole frame before the tonemap, in the
    /// order the camera listed them: these work in linear light, so what they
    /// write is what blooms.
    pub film: Vec<String>,
    /// The same, after the tonemap, over the finished picture.
    pub screen: Vec<String>,
    pub changed: bool,
}

impl Default for PostConfig {
    fn default() -> Self {
        Self {
            bloom: false,
            ssao: false,
            ssr: false,
            dof: false,
            bloom_threshold: 1.0,
            bloom_intensity: 0.6,
            bloom_knee: 0.5,
            bloom_mips: 5,
            finish: crate::post::Finish::default(),
            occlusion: crate::post::Occlusion::default(),
            reflections: crate::post::Reflections::default(),
            depth_of_field: crate::post::DepthOfField::default(),
            effects: crate::post::Effects::default(),
            film: Vec::new(),
            screen: Vec::new(),
            changed: false,
        }
    }
}

/// Viewport clear color, applied by windowed backends when changed.
pub struct ClearColorConfig {
    pub color: [f32; 3],
    pub changed: bool,
}

/// Where the 2D camera looks (world center) and its zoom in logical pixels
/// per world unit. Backends apply it when changed; moving it is a script's.
pub struct CameraConfig2d {
    pub center: [f32; 2],
    pub zoom: f32,
    /// Light every 2D surface gets before any `light2d`, from the current 2D
    /// camera. Read every frame rather than applied on a change, so it is not
    /// what `changed` is about.
    pub ambient: [f32; 3],
    /// Whether `zoom` is multiplied by the display's scale factor, so it
    /// counts logical pixels; off it counts physical ones.
    pub hidpi: bool,
    pub changed: bool,
}

impl Default for CameraConfig2d {
    fn default() -> Self {
        Self {
            center: [0.0, 0.0],
            zoom: 60.0,
            ambient: [0.0, 0.0, 0.0],
            hidpi: true,
            // Asserted at boot, as [`CameraConfig3d`] is: a scene writing the
            // schema's own default of 60 raises no change and is never applied.
            changed: true,
        }
    }
}

/// The actual 2D camera state this frame, published by windowed backends
/// (zoom in logical pixels per world unit), plus the mouse in 2D world
/// coordinates for script-side picking. Read-only: write
/// [`CameraConfig2d`] instead.
///
/// With no windowed backend running nothing ever publishes into it and it
/// keeps its `Default`, which is all zeros — including `zoom`, where
/// [`CameraConfig2d::default`] says 60.0. So a headless `render.camera_2d()`
/// returns `(0, 0, 0)`, and callers that divide by the zoom must clamp it.
#[derive(Default)]
pub struct ViewportSnapshot2d {
    pub center: [f32; 2],
    pub zoom: f32,
    /// OS pixels per logical point (HiDPI factor).
    pub scale_factor: f32,
    /// The window this was drawn into, in logical points. Zero headless.
    pub width: u32,
    pub height: u32,
}

/// The actual camera pose this frame, published by windowed backends so
/// tools (editor gizmos, pickers) can do screen-space math in scripts.
/// Read-only: write [`CameraConfig3d`] instead.
///
/// With no windowed backend running it keeps its `Default` — an all-zero
/// pose, a zero `fov` and an all-zero `view_proj`, which is not invertible.
/// Headless screen-space math gets zeros, not the camera the scene would
/// have had. The scale is one: every caller divides by it.
pub struct ViewportSnapshot3d {
    pub eye: [f32; 3],
    pub target: [f32; 3],
    /// Vertical field of view, radians.
    pub fov: f32,
    /// OS pixels per logical point (HiDPI factor).
    pub scale_factor: f32,
    /// The camera's exact projection*view matrix, column-major.
    pub view_proj: [f32; 16],
    /// The window this was drawn into, in logical points. Zero headless.
    pub width: u32,
    pub height: u32,
}

impl Default for ViewportSnapshot3d {
    fn default() -> Self {
        Self {
            eye: [0.0; 3],
            target: [0.0; 3],
            fov: 0.0,
            scale_factor: 1.0,
            view_proj: [0.0; 16],
            width: 0,
            height: 0,
        }
    }
}

/// Where the camera looks from and at. A `camera3d` node drives it; windowed
/// backends apply it whenever it changes.
pub struct CameraConfig3d {
    pub eye: glamx::Vec3,
    /// The point `focus_distance` ahead of the eye.
    pub target: glamx::Vec3,
    /// The node's own +y, which is what rolls the view.
    pub up: glamx::Vec3,
    pub changed: bool,
    /// The current camera's lens and controls, or the defaults with none, so
    /// a game's lens does not outlive its play in the editor.
    pub lens: crate::lens::Lens3d,
    pub lens_changed: bool,
}

impl Default for CameraConfig3d {
    fn default() -> Self {
        Self {
            eye: glamx::Vec3::new(8.0, 5.0, 12.0),
            target: glamx::Vec3::new(0.0, 1.0, 0.0),
            up: glamx::Vec3::Y,
            changed: true,
            lens: crate::lens::Lens3d::default(),
            lens_changed: true,
        }
    }
}

/// How many of its own pixels each 2D camera gives a world unit this frame,
/// what a size held on the screen (`on_screen`, `width_on_screen`) is divided
/// by; 0 before a frame is drawn.
#[derive(Clone, Default, PartialEq)]
pub struct ScreenZoom2d {
    /// The whole scene's: a camera drawing all of it into a `view` that is
    /// drawn, in the view's design pixels, else the window's 2D camera, in
    /// logical pixels.
    pub scene: f32,
    /// A camera's that draws one `subtree` alone into its `view`, by that
    /// subtree's root, for the nodes in it.
    pub subtrees: std::collections::HashMap<balaur_core::hecs::Entity, f32>,
}

impl ScreenZoom2d {
    /// The zoom `entity` is drawn at: the nearest subtree's it is in, else
    /// the scene's.
    #[must_use]
    pub fn of(&self, world: &balaur_core::hecs::World, entity: balaur_core::hecs::Entity) -> f32 {
        if self.subtrees.is_empty() {
            return self.scene;
        }
        let mut at = entity;
        loop {
            if let Some(zoom) = self.subtrees.get(&at) {
                return *zoom;
            }
            match world.get::<&balaur_core::Parent>(at) {
                Ok(parent) => at = parent.0,
                Err(_) => return self.scene,
            }
        }
    }
}

/// What `entity`'s size held on the screen is drawn at: one pixel a unit of
/// the camera that draws it, 1 before the camera's zoom is known.
pub(crate) fn on_screen_scale(
    eng: &balaur_core::Engine,
    world: &balaur_core::hecs::World,
    entity: balaur_core::hecs::Entity,
) -> f32 {
    let zoom = eng
        .try_resource::<ScreenZoom2d>()
        .map_or(0.0, |zoom| zoom.borrow().of(world, entity));
    if zoom > 0.0 { 1.0 / zoom } else { 1.0 }
}
