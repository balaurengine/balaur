//! Rendering as a Balaur plugin.
//!
//! The plugin itself is backend-agnostic: it owns the `Renderable3d` component,
//! the `render` script module, and its scene-file component keys. Backends
//! consume `Renderable3d` + `GlobalTransform`. The kiss3d/wgpu backend (feature
//! `kiss3d`) owns the OS event loop; headless runs just never draw, which
//! keeps the simulation byte-for-byte identical with and without a window.
// clippy misreads `thread_local!`'s `const` form on Android's emulated TLS.
#![cfg_attr(target_os = "android", allow(clippy::missing_const_for_thread_local))]

use anyhow::{Result, anyhow};
use balaur_core::hecs::Entity;
use balaur_core::system_param::{Res, ResMut};
use balaur_core::{Engine, Stage};
pub use balaur_geometry::primitive::{Flat, Solid};

#[cfg(feature = "aseprite")]
pub mod aseprite;
mod batch_2d;
mod batch_3d;
mod boolean;
mod camera;
mod config;
pub mod debug_draw;
mod debug_view;
mod draw_2d;
pub mod drop_shadow;
pub mod film;
mod framing;
mod instancing;
mod lens;
pub mod light;
pub mod light3d;
mod lit_2d;
pub mod material;
mod material_check;
mod material_compile;
mod material_surface;
pub mod mesh;
mod mirror;
/// The URL the app was launched with, taken once.
///
/// It lives in the window layer because UIKit hands it to the application
/// delegate before the engine boots, and nothing else is awake that early.
/// `None` on every other platform, and on the second ask.
#[cfg(all(feature = "window", target_os = "ios"))]
pub fn take_launch_url() -> Option<String> {
    kiss3d::window::take_launch_url()
}

/// The URL the app was launched with. Only iOS delivers one this way.
#[cfg(not(all(feature = "window", target_os = "ios")))]
pub fn take_launch_url() -> Option<String> {
    None
}

#[cfg(feature = "window")]
mod morph;
mod multimesh;
mod multimesh_api;
mod notifier;
pub mod overlay;
#[cfg(feature = "window")]
mod pacing;
mod particles;
mod particles_3d;
pub mod pick;
mod polygon;
mod post;
#[cfg(feature = "compile")]
pub mod preview;
mod triangles;
/// A build with no shader linker previews nothing.
#[cfg(not(feature = "compile"))]
mod preview {
    #[cfg(feature = "window")]
    pub(crate) fn requested(_: &balaur_core::Engine, _: &str, source: String) -> String {
        source
    }
}
#[cfg(feature = "window")]
mod picture_texture;
pub mod prelinked;
#[cfg(feature = "window")]
mod probe;
pub mod reflection;
pub mod retained;
mod screen_points;
mod script_api;
#[cfg(test)]
mod shader_checks;
pub mod shaders;
mod shape;
mod sheet;
mod sprite;
pub mod stats;
#[cfg(feature = "window")]
mod sync_2d;
mod text_component;
mod texture;
#[cfg(feature = "window")]
mod tile_quad;
mod tilemap;
#[cfg(feature = "window")]
mod tilemap_mesh;
pub mod tony_lut;
mod vocabulary;
pub mod world_text;
pub use boolean::{Boolean2d, Boolean3d, FillRule2d, Operation2d, Operation3d};
pub use camera::{Camera2d, Camera3d};
pub use debug_view::{ChannelView, PreviewRequest, ProbeReading, ProbeRequest};
pub use drop_shadow::DropShadow2d;
pub use framing::{drawn_box, frame_scene};
pub use lens::{Lens3d, Projection};
pub use light::{Light2d, LightKind2d, LitLight2d, Occluder2d, Outline2d};
pub use mirror::look_again;
pub use multimesh::{
    Instance, MAX_INSTANCES, MULTIMESH_2D, MULTIMESH_3D, MULTIMESH_ASSET_TYPE, MeshSource,
    MultiMesh, MultiMesh2d, MultiMesh3d, MultiMeshAsset, Placed, buffer_of, buffer_stride,
    instances_from_buffer,
};
pub use pick::under_pointer as pick_under_pointer;
pub use post::{
    DepthOfField, Effects, Finish, FocusBlur, Gi, LoupeCorner, Occlusion, Post, PostPass,
    Reflections,
};

/// The window the renderer last drew into, in logical points. Zero with no
/// window, which is what keeps a headless run from reporting a resize.
#[must_use]
pub fn viewport_size(eng: &Engine) -> (u32, u32) {
    let vp = eng.resource::<ViewportSnapshot3d>();
    let vp = vp.borrow();
    (vp.width, vp.height)
}
pub use light3d::{
    AutoExposure, BlurQuality, Environment, FogKind, Light3d, LightKind3d, LitEnvironment,
    LitLight3d, Tonemap, Transmission,
};
pub use mesh::MorphWeights;
pub use notifier::ScreenNotifier2d;
pub use particles::{Particles, Particles2d};
pub use particles_3d::Particles3d;
pub use polygon::{Polygon, PolygonMesh};
pub use reflection::{LitProbe, ProbeUpdate, ReflectionProbe};
pub use shape::{FlatShape, Line2d, LineCap, LineJoin, Primitive2d, Primitive3d, SolidShape};
pub use sheet::{SPRITE_SHEET_ASSET_TYPE, SheetFrame, SheetSlice, SheetTag, SpriteSheet};
pub use sprite::Sprite;
pub use text_component::{FontStyle, LineBreak, Text2d, Text3d, TruncateAt};
pub use tilemap::{
    Cells, CellsFile, InlineCells, TILESET_ASSET_TYPE, TileLayout, TileSet, Tilemap,
};

#[cfg(feature = "window")]
mod app_icon;
#[cfg(feature = "window")]
mod appearance;
#[cfg(all(feature = "window", not(target_family = "wasm")))]
mod awake;
#[cfg(feature = "window")]
mod bars;
#[cfg(feature = "window")]
mod bind_layout;
#[cfg(feature = "window")]
mod builtin_material;
#[cfg(feature = "window")]
mod debug_lines;
#[cfg(feature = "window")]
mod device;
mod display;
mod image_api;
#[cfg(feature = "window")]
mod launch_ground;
#[cfg(all(feature = "window", not(target_family = "wasm")))]
mod live_resize;
#[cfg(feature = "window")]
mod motion;
mod status_bar;
#[cfg(feature = "window")]
mod titlebar;
mod window_place;
#[cfg(all(feature = "window", target_os = "android"))]
pub use appearance::{android_activity, keep_android_app};
#[cfg(feature = "window")]
mod access;
#[cfg(feature = "window")]
mod boot_cost;
#[cfg(feature = "window")]
mod frame_group;
#[cfg(all(feature = "window", target_family = "wasm"))]
mod hidden_tab;
#[cfg(feature = "window")]
mod kept_pipelines;
#[cfg(feature = "window")]
pub mod kiss3d_backend;
#[cfg(feature = "window")]
mod kiss3d_camera;
#[cfg(feature = "window")]
mod kiss3d_input;
#[cfg(feature = "window")]
mod laid_over;
#[cfg(feature = "window")]
mod light_map;
#[cfg(feature = "window")]
mod lods;
#[cfg(feature = "window")]
mod material_cache;
#[cfg(feature = "window")]
mod pipeline;
#[cfg(feature = "window")]
mod post_material;
#[cfg(feature = "window")]
mod shader_clock;
#[cfg(feature = "window")]
mod shader_material;
#[cfg(feature = "window")]
mod shader_material_3d;
#[cfg(feature = "window")]
mod shadow_pass;
#[cfg(feature = "window")]
mod skinned_2d;
#[cfg(feature = "window")]
mod skinned_3d;
#[cfg(feature = "window")]
mod view;
#[cfg(feature = "window")]
pub use view::view_point;

/// Ask a rendering backend to save one frame as a PNG once `after_frame`
/// frames have been rendered (debugging, CI golden images, editor
/// thumbnails). Insert as an engine resource; the backend removes it after
/// taking the shot.
///
/// Usually inserted by `render.screenshot(path)`; public so a Rust embedding
/// can insert one directly. Served by the windowed backend and by the
/// offscreen one — a screenshot needs a GPU, not a window. It is *not* served
/// by a headless run, which builds no renderer at all; see
/// `unserved_screenshot_system`, which is why asking for one there says so
/// instead of exiting cleanly with no file.
pub struct ScreenshotRequest {
    pub path: std::path::PathBuf,
    pub after_frame: u64,
    /// An auxiliary output of the 3D scene instead of the frame; `None` is
    /// the picture a player sees.
    pub aov: Option<Aov>,
}

/// What `render.snap_aov` renders the 3D scene as: kiss3d's `AovKind`, drawn
/// for a picture rather than read as numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aov {
    /// Distance from the camera, nearest brightest.
    Depth,
    /// World-space normals, each axis from -1..1 into 0..255.
    Normals,
    /// The same in the camera's frame.
    CameraNormals,
    /// One colour per object id.
    Segmentation,
}

/// What a screenshot announces to anyone listening once its file is written,
/// with the path.
pub const SCREENSHOT_SAVED_EVENT: &str = "screenshot_saved";
/// What it announces when no file came of it, `{ path, error }`.
pub const SCREENSHOT_FAILED_EVENT: &str = "screenshot_failed";

/// What the renderer says from no node, for `events::declare`: each one's
/// payload, and when it is said.
#[rustfmt::skip]
const SAID: &[balaur_core::events::Said] = &[
    (retained::CAMERA_MOVED, "nil", "The camera a frame was drawn with moved, or the window it was drawn into did."),
    (SCREENSHOT_SAVED_EVENT, "the path", "A screenshot's file was written."),
    (SCREENSHOT_FAILED_EVENT, "`{ path, error }`", "A screenshot came to no file."),
];

/// Tell every listener a screenshot could not be written.
pub(crate) fn screenshot_failed(eng: &Engine, path: &std::path::Path, error: String) {
    let payload = balaur_script::Value::Map(vec![
        (
            vocabulary::keys::PATH.into(),
            balaur_script::Value::text(path.display().to_string()),
        ),
        (
            vocabulary::keys::ERROR.into(),
            balaur_script::Value::Str(error),
        ),
    ]);
    balaur_core::events::emit(eng, SCREENSHOT_FAILED_EVENT, payload);
}

/// What `render.screenshot` does for a script, for a caller holding a path.
pub fn request_screenshot(eng: &balaur_core::Engine, path: std::path::PathBuf) {
    eng.insert_resource(ScreenshotRequest {
        path,
        after_frame: 0,
        aov: None,
    });
}

/// Answer a screenshot nobody can take, at the end of the frame it was asked
/// in: a backend claims the frame before the first one runs, so a request
/// still here with none is one no file will come of.
fn unserved_screenshot_system(eng: &Engine, _dt: f32) {
    if eng.try_resource::<WindowedBackend>().is_some() {
        return;
    }
    let Some(request) = eng.try_resource::<ScreenshotRequest>() else {
        return;
    };
    let path = request.borrow().path.clone();
    eng.remove_resource::<ScreenshotRequest>();
    tracing::error!(
        "no screenshot written to {}: this run has no renderer. Use --offscreen \
         (or a windowed build) — a screenshot needs a GPU, not a window.",
        path.display()
    );
    screenshot_failed(eng, &path, "this run has no renderer".to_string());
}

/// Inserted by a windowed backend at startup to claim the debug-line
/// buffers: it drains them itself as it draws, so [`RenderPlugin`]'s
/// headless fallback drain stands down while this is present.
pub use config::*;
pub use status_bar::StatusBar;

use crate::vocabulary::keys;
use crate::vocabulary::words;
/// The debug-line buffers, in `balaur_core` because physics and the editor fill
/// them too and a producer must not depend on the renderer. Published API.
pub use balaur_core::debug_lines::{DebugLine2d, DebugLine3d};
pub use balaur_core::debug_lines::{DebugLineBuffer2d, DebugLineBuffer3d};
pub use draw_2d::{Draw2d, DrawBuffer2d, Drawn2d};

pub struct WindowedBackend;

/// What a node draws in 3D: a primitive with its dimensions, or geometry
/// somebody authored.
///
/// The primitive is `balaur_core`'s, and so is the mesher behind it: the
/// triangles a backend uploads are the ones a collider is fitted to and a
/// ray is tested against, rather than a lookalike the renderer built.
#[derive(Clone, Copy, PartialEq)]
pub enum Shape3d {
    Solid(Solid),
    /// Authored geometry. The vertices live in `Renderable3d::mesh`, the way a
    /// sprite's texture lives beside its quad — the enum stays `Copy`.
    Mesh,
    /// Geometry the engine worked out rather than an author wrote: a
    /// boolean's result. It lives in `Renderable3d::built`, the way a filled
    /// polygon's does in 2D.
    Built,
}

impl Shape3d {
    /// The primitive this draws, or `None` for authored geometry.
    #[must_use]
    pub const fn solid(self) -> Option<Solid> {
        match self {
            Self::Solid(solid) => Some(solid),
            Self::Mesh | Self::Built => None,
        }
    }
}

/// A local axis-aligned box. A mesh is not centred on its origin, so the
/// centre is part of it.
#[derive(Clone, Copy)]
pub struct Bounds3d {
    pub centre: glamx::Vec3,
    pub half: glamx::Vec3,
}

pub struct Renderable3d {
    pub shape: Shape3d,
    /// The mesh's own box, measured when the asset resolves. Every other
    /// shape carries its size in `shape`, so this is `None` for those.
    pub bounds: Option<Bounds3d>,
    pub color: [f32; 4],
    /// The `mesh` asset this draws, present exactly when `shape` is a mesh.
    pub mesh: Option<String>,
    /// Geometry computed for this node, present exactly when `shape` is
    /// built. Shared rather than copied: a backend keeps a handle to it
    /// between rebuilds.
    pub built: Option<std::sync::Arc<balaur_geometry::mesh::MeshData>>,
    /// Node path to the rig a skinned mesh deforms with, relative to the
    /// node; empty means the node itself. Ignored by a mesh with no skin.
    pub skeleton: String,
    /// Image a mesh is textured with; empty draws the colour alone.
    pub texture: String,
    /// The `material` asset this draws with; empty means the built-in one.
    pub material: String,
    /// Whether this node casts a shadow from the lights that cast.
    pub shadows: bool,
    /// Which light layers reach this node. A light lights it when their masks
    /// share a bit; `u32::MAX` is every layer.
    pub layers: u32,
    /// Which cameras draw this node, by the same rule against a `camera3d`'s.
    pub render_layers: u32,
    /// The segmentation id and whether shadows land on it.
    pub overlay: overlay::Overlay3d,
    /// Bumped when `shape` changes so backends know to rebuild their node.
    pub version: u64,
}

/// What a node draws in 2D: a primitive, a textured quad, a chain of points
/// or a filled polygon.
#[derive(Clone, Copy, PartialEq)]
pub enum Shape2d {
    Flat(Flat),
    /// A textured quad. Its half-extents are resolved when the sprite is set,
    /// so they are simulation state a script can read back, the same as a rect.
    Sprite {
        hx: f32,
        hy: f32,
    },
    /// A chain of points drawn thick: open it is a line, closed it is a
    /// polygon outline. The points live in `Renderable2d::polyline`, the way a
    /// sprite's texture lives beside its quad — the enum stays `Copy`.
    Polyline(balaur_geometry::stroke::Stroke),
    /// A filled, textured polygon, deformed by a rig when its mesh carries
    /// skin weights. The geometry lives in `Renderable2d::polygon`.
    Polygon,
}

impl Shape2d {
    /// The primitive this draws, or `None` for a sprite, a chain or a
    /// polygon, each of which carries its geometry beside the shape.
    #[must_use]
    pub const fn flat(self) -> Option<Flat> {
        match self {
            Self::Flat(flat) => Some(flat),
            _ => None,
        }
    }
}

/// Pixels of texture per world unit when a sprite is sized from its image.
///
/// The 2D camera's zoom is logical pixels per world unit, so this is the other
/// half of that conversion: at the default, a 100px image is one unit across.
pub const DEFAULT_PIXELS_PER_UNIT: f32 = 100.0;

/// A stroke's width in pixels when a draw verb is given none.
pub(crate) const DEFAULT_LINE_WIDTH: f32 = 1.0;

/// Whether the system is in dark mode, asked of the platform rather than of
/// the frame's facts: the shell publishes it before a project loads, so a
/// script's `init` can theme itself. A build with no window backend has
/// nothing to ask and says false.
#[cfg(feature = "window")]
#[must_use]
pub fn dark_mode() -> bool {
    appearance::is_dark()
}

#[cfg(not(feature = "window"))]
#[must_use]
pub const fn dark_mode() -> bool {
    false
}

/// Whether the system asks for reduced motion, asked of the platform before
/// a project loads, as [`dark_mode`] is. `None` where this crate cannot ask:
/// Android's setting is the platform crate's to read.
#[cfg(feature = "window")]
#[must_use]
pub fn prefers_reduced_motion() -> Option<bool> {
    motion::reduced()
}

#[cfg(not(feature = "window"))]
#[must_use]
pub const fn prefers_reduced_motion() -> Option<bool> {
    None
}

/// A grid of equally sized frames packed into one texture.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SpriteSheet2d {
    pub columns: u32,
    pub rows: u32,
}

/// What a `Shape2d::Sprite` draws.
#[derive(Clone, PartialEq)]
pub struct SpriteTexture {
    /// Project-relative (or absolute) path to the image.
    pub path: String,
    /// Set when the texture holds a grid of frames rather than one image.
    pub sheet: Option<SpriteSheet2d>,
    /// Which frame of `sheet` to draw. Ignored without a sheet.
    pub frame: u32,
    /// Mirror the image horizontally / vertically. Like `frame`, a UV-only
    /// change: backends re-apply it without rebuilding their node.
    pub flip_x: bool,
    pub flip_y: bool,
    /// One rectangle of the image, in texture pixels as `[x, y, w, h]`: an
    /// atlas cell. `None` draws the whole image, or the sheet's frame.
    pub region: Option<[u32; 4]>,
    /// Whether the quad is centred on its node. Off, its top-left corner is,
    /// which is where a sprite cut to sit on a point wants its origin.
    pub centered: bool,
    /// The sprite's `offset` and `centered` in the node's own units, y up,
    /// worked out where the pixels per unit are known: how far the quad's
    /// centre sits from the node before the node's rotation and scale.
    pub shift: [f32; 2],
    /// The margins the quad is cut by, in texture pixels: the authored ones,
    /// or a sheet slice's centre. `None` draws one plain quad.
    pub nine: Option<[f32; 4]>,
}

impl SpriteTexture {
    /// The quad centre's distance from its node, in node units, for a quad
    /// of these half extents.
    #[must_use]
    pub fn centre(&self, hx: f32, hy: f32) -> [f32; 2] {
        let [x, y] = self.shift;
        if self.centered {
            [x, y]
        } else {
            [x + hx, y - hy]
        }
    }
}

/// How a polyline is dressed beyond its colour.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LineStyle {
    /// The colour at the chain's end, blended from `color` along it.
    pub gradient: Option<[f32; 4]>,
    /// How many colours that blend steps through along the chain.
    pub gradient_steps: u32,
    /// The points the chain runs through when the line names them itself;
    /// empty reads them from the asset `polyline` names.
    pub points: std::sync::Arc<[[f32; 2]]>,
}

/// 2D renderable, mirrored into the backend's 2D scene. The node's regular
/// `Transform` drives it: x/y translate, the z rotation spins it, x/y scale.
pub struct Renderable2d {
    pub shape: Shape2d,
    pub color: [f32; 4],
    /// Present exactly when `shape` is a sprite.
    pub sprite: Option<SpriteTexture>,
    /// The `mesh` asset a polyline draws, present exactly when `shape` is one.
    pub polyline: Option<String>,
    /// A polyline's gradient and texture, present exactly when `shape` is one.
    pub line: Option<LineStyle>,
    /// What a polygon draws, present exactly when `shape` is one.
    pub polygon: Option<std::sync::Arc<PolygonMesh>>,
    /// The image a `shape2d` draws, any kind: along a polyline `u` runs in
    /// world units. A sprite's and a polygon's own sit beside their geometry.
    pub texture: String,
    /// The `material` asset this draws with; empty means the built-in one.
    pub material: String,
    /// The scale a sprite's size was derived at.
    pub pixels_per_unit: f32,
    /// Drawn at its size in the camera's pixels, whatever the zoom
    /// ([`crate::ScreenZoom2d`]), scaled about the node.
    pub on_screen: bool,
    /// How far it is drawn from its node, in its own units before the node's
    /// turn and scale, y up; the screen's pixels when `on_screen`.
    pub offset: [f32; 2],
    pub version: u64,
}

impl Renderable2d {
    /// A renderable of `shape` for a node that had none: white, unsized, no
    /// material. Each setter fills in the one field it owns over the top.
    fn fresh(shape: Shape2d) -> Self {
        Self {
            shape,
            color: [1.0, 1.0, 1.0, 1.0],
            sprite: None,
            polyline: None,
            line: None,
            polygon: None,
            texture: String::new(),
            material: String::new(),
            pixels_per_unit: DEFAULT_PIXELS_PER_UNIT,
            on_screen: false,
            offset: [0.0, 0.0],
            version: 0,
        }
    }

    /// Where it is drawn from its node in the world: its `offset` held by
    /// `held`, through the node's turn and scale.
    pub(crate) fn offset_in_world(
        &self,
        global: &balaur_core::GlobalTransform,
        held: f32,
    ) -> glamx::Vec2 {
        let [x, y] = self.offset;
        if x == 0.0 && y == 0.0 {
            return glamx::Vec2::ZERO;
        }
        (global.affine_2d() * glamx::Vec3::new(x * held, y * held, 0.0)).truncate()
    }
}

/// What `entity`'s size held on the screen is drawn at: one pixel a unit of
/// the camera that draws it, 1 before the camera's zoom is known.
pub(crate) fn on_screen_scale(
    eng: &Engine,
    world: &balaur_core::hecs::World,
    entity: Entity,
) -> f32 {
    let zoom = eng
        .try_resource::<crate::ScreenZoom2d>()
        .map_or(0.0, |zoom| zoom.borrow().of(world, entity));
    if zoom > 0.0 { 1.0 / zoom } else { 1.0 }
}

/// Hold `entity`'s 2D shape at its size on the screen, or let it scale with
/// the camera; a change draws it again.
pub(crate) fn set_on_screen_2d(eng: &Engine, entity: Entity, on: bool) {
    if let Ok(mut r) = eng.world().get::<&mut Renderable2d>(entity)
        && r.on_screen != on
    {
        r.on_screen = on;
        r.version += 1;
    }
}

/// Draw `entity`'s 2D shape `offset` from its node; a change draws it again.
pub(crate) fn set_offset_2d(eng: &Engine, entity: Entity, offset: [f32; 2]) {
    if let Ok(mut r) = eng.world().get::<&mut Renderable2d>(entity)
        && r.offset.map(f32::to_bits) != offset.map(f32::to_bits)
    {
        r.offset = offset;
        r.version += 1;
    }
}

/// Point `entity` at a polygon, rebuilding the backend's node only when the
/// geometry, texture or rig changed — a tint alone never does.
pub(crate) fn set_polygon(
    eng: &Engine,
    entity: Entity,
    polygon: std::sync::Arc<PolygonMesh>,
) -> Result<()> {
    if let Ok(mut r) = eng.world().get::<&mut Renderable2d>(entity) {
        let rebuild = r.shape != Shape2d::Polygon || r.polygon.as_deref() != Some(&*polygon);
        r.shape = Shape2d::Polygon;
        r.polygon = Some(polygon);
        if rebuild {
            r.version += 1;
        }
        return Ok(());
    }
    eng.insert_one(
        entity,
        Renderable2d {
            polygon: Some(polygon),
            ..Renderable2d::fresh(Shape2d::Polygon)
        },
    )
    .map_err(|_| anyhow!("node is dead"))
}

/// The box a mesh's vertices fill, or `None` when the asset will not load.
///
/// Measured here rather than in the picker: the definition is already being
/// resolved, and a click should not read a file.
fn mesh_bounds(eng: &Engine, source: &str) -> Option<Bounds3d> {
    if source.is_empty() {
        return None;
    }
    let definition =
        balaur_core::assets::load_typed::<balaur_geometry::mesh::MeshData>(eng, source).ok()?;
    let mut low = glamx::Vec3::splat(f32::INFINITY);
    let mut high = glamx::Vec3::splat(f32::NEG_INFINITY);
    for p in &definition.positions {
        let p = glamx::Vec3::new(p[0], p[1], p[2]);
        low = low.min(p);
        high = high.max(p);
    }
    if !low.is_finite() || !high.is_finite() {
        return None;
    }
    Some(Bounds3d {
        centre: (low + high) / 2.0,
        // A flat mesh has no thickness on one axis, and a slab test on zero
        // misses everything.
        half: ((high - low) / 2.0).max(glamx::Vec3::splat(1e-4)),
    })
}

/// Point `entity` at the mesh asset it draws, mirroring `set_polyline`.
pub(crate) fn set_mesh(
    eng: &Engine,
    entity: Entity,
    source: String,
    skeleton: String,
    texture: String,
) -> Result<()> {
    let bounds = mesh_bounds(eng, &source);
    if let Ok(mut r) = eng.world().get::<&mut Renderable3d>(entity) {
        let rebuild = r.shape != Shape3d::Mesh
            || r.mesh.as_deref() != Some(source.as_str())
            || r.skeleton != skeleton
            || r.texture != texture;
        r.shape = Shape3d::Mesh;
        r.bounds = bounds;
        r.mesh = Some(source);
        r.skeleton = skeleton;
        r.texture = texture;
        if rebuild {
            r.version += 1;
        }
        return Ok(());
    }
    eng.insert_one(
        entity,
        Renderable3d {
            shape: Shape3d::Mesh,
            bounds,
            color: [1.0, 1.0, 1.0, 1.0],
            mesh: Some(source),
            built: None,
            skeleton,
            texture,
            material: String::new(),
            shadows: true,
            layers: u32::MAX,
            render_layers: u32::MAX,
            overlay: overlay::Overlay3d::default(),
            version: 0,
        },
    )
    .map_err(|_| anyhow!("node is dead"))
}

/// What a 3D renderable component's `cast_shadow`, `light_layers`,
/// `render_layers`, `receive_shadows` and `segmentation_id` rows hold, as the
/// renderable carries them.
pub(crate) struct Lighting3d {
    pub(crate) shadows: bool,
    pub(crate) layers: u32,
    pub(crate) render_layers: u32,
    pub(crate) overlay: overlay::Overlay3d,
}

impl Lighting3d {
    /// The rows as a component holds them.
    pub(crate) fn of(
        cast_shadow: bool,
        light_layers: balaur_core::layers::LayerSet,
        render_layers: balaur_core::layers::LayerSet,
        receive_shadows: bool,
        segmentation_id: i64,
    ) -> Self {
        Self {
            shadows: cast_shadow,
            layers: light_layers.bits(true),
            render_layers: render_layers.bits(true),
            overlay: overlay::Overlay3d {
                segmentation_id: u32::try_from(segmentation_id.max(0)).unwrap_or(u32::MAX),
                receive_shadows,
            },
        }
    }
}

/// Put `lighting` on whatever 3D renderable the node just gained. A node
/// with none of the rows casts, and every light and camera finds it.
pub(crate) fn set_lighting(eng: &Engine, entity: Entity, lighting: &Lighting3d) {
    let world = eng.world();
    if let Ok(mut r) = world.get::<&mut Renderable3d>(entity) {
        r.shadows = lighting.shadows;
        r.layers = lighting.layers;
        r.render_layers = lighting.render_layers;
        r.overlay = lighting.overlay;
    }
}

/// [`set_lighting`] from a table, for the one 3D renderable still read from
/// one: `mesh`, which takes keys of its own beside its schema's.
pub(crate) fn lighting_from_params(eng: &Engine, entity: Entity, params: &toml::Value) {
    let shadows = params
        .get(crate::vocabulary::keys::CAST_SHADOW)
        .and_then(toml::Value::as_bool)
        .unwrap_or(true);
    let mask = |key: &str| balaur_core::layers::bits(params.get(key), true);
    set_lighting(
        eng,
        entity,
        &Lighting3d {
            shadows,
            layers: mask(crate::vocabulary::keys::LIGHT_LAYERS),
            render_layers: mask(crate::vocabulary::keys::RENDER_LAYERS),
            overlay: overlay::overlay_3d(params),
        },
    );
}

pub(crate) fn set_shape(eng: &Engine, entity: Entity, shape: Shape3d) -> Result<()> {
    if let Ok(mut r) = eng.world().get::<&mut Renderable3d>(entity) {
        // A shape carries its own tessellation now, so a rebuild re-runs the
        // mesher: only a shape that actually changed asks for one.
        if r.shape != shape {
            r.shape = shape;
            r.version += 1;
        }
        return Ok(());
    }
    eng.insert_one(
        entity,
        Renderable3d {
            shape,
            bounds: None,
            color: [0.8, 0.8, 0.8, 1.0],
            mesh: None,
            built: None,
            skeleton: String::new(),
            texture: String::new(),
            material: String::new(),
            shadows: true,
            layers: u32::MAX,
            render_layers: u32::MAX,
            overlay: overlay::Overlay3d::default(),
            version: 0,
        },
    )
    .map_err(|_| anyhow!("node is dead"))
}

/// Point a 3D renderable at the image it draws, rebuilding its node when that
/// changes.
pub(crate) fn set_texture_3d(eng: &Engine, entity: Entity, texture: &str) -> Result<()> {
    let world = eng.world();
    let mut r = world
        .get::<&mut Renderable3d>(entity)
        .map_err(|_| anyhow!("node has no 3D shape yet"))?;
    if r.texture != texture {
        r.texture = texture.to_string();
        r.version += 1;
    }
    Ok(())
}

/// The same for a 2D shape or polyline.
pub(crate) fn set_texture_2d(eng: &Engine, entity: Entity, texture: &str) -> Result<()> {
    let world = eng.world();
    let mut r = world
        .get::<&mut Renderable2d>(entity)
        .map_err(|_| anyhow!("node has no 2D shape yet"))?;
    if r.texture != texture {
        r.texture = texture.to_string();
        r.version += 1;
    }
    Ok(())
}

/// Point `entity` at the mesh asset its polyline draws, and set the shape.
pub(crate) fn set_polyline(
    eng: &Engine,
    entity: Entity,
    source: String,
    shape: Shape2d,
    style: LineStyle,
) -> Result<()> {
    if let Ok(mut r) = eng.world().get::<&mut Renderable2d>(entity) {
        let rebuild = r.shape != shape
            || r.polyline.as_deref() != Some(source.as_str())
            || r.line.as_ref() != Some(&style);
        r.shape = shape;
        r.polyline = Some(source);
        r.line = Some(style);
        if rebuild {
            r.version += 1;
        }
        return Ok(());
    }
    eng.insert_one(
        entity,
        Renderable2d {
            polyline: Some(source),
            line: Some(style),
            ..Renderable2d::fresh(shape)
        },
    )
    .map_err(|_| anyhow!("node is dead"))
}

pub(crate) fn set_shape2d(eng: &Engine, entity: Entity, shape: Shape2d) -> Result<()> {
    if let Ok(mut r) = eng.world().get::<&mut Renderable2d>(entity) {
        if r.shape != shape {
            r.shape = shape;
            r.version += 1;
        }
        return Ok(());
    }
    eng.insert_one(
        entity,
        Renderable2d {
            color: [0.8, 0.8, 0.8, 1.0],
            ..Renderable2d::fresh(shape)
        },
    )
    .map_err(|_| anyhow!("node is dead"))
}

/// Half-extents of one frame of `path`, read from the image header.
///
/// Not behind the windowed feature: the size lands in a component a script can
/// read, so a headless run has to compute the same number a windowed one does.
fn natural_half_extents(
    eng: &Engine,
    name: &str,
    sheet: Option<SpriteSheet2d>,
    region: Option<[u32; 4]>,
    ppu: f32,
) -> Result<(f32, f32)> {
    let ppu = if ppu > 0.0 {
        ppu
    } else {
        DEFAULT_PIXELS_PER_UNIT
    };
    // A region states its own size; the image is only read when nothing does.
    if let Some([_, _, w, h]) = region {
        return Ok((w as f32 / ppu / 2.0, h as f32 / ppu / 2.0));
    }
    let (w, h) = texture::size_of(eng, name)?;
    let (cols, rows) = sheet.map_or((1, 1), |s| (s.columns.max(1), s.rows.max(1)));
    Ok((
        (w as f32 / cols as f32) / ppu / 2.0,
        (h as f32 / rows as f32) / ppu / 2.0,
    ))
}

/// Point a node at a texture, sizing the quad unless the caller said otherwise.
pub(crate) fn set_sprite(
    eng: &Engine,
    entity: Entity,
    texture: SpriteTexture,
    half_extents: Option<(f32, f32)>,
    ppu: f32,
) -> Result<()> {
    let (hx, hy) = if let Some(explicit) = half_extents {
        explicit
    } else if texture.path.is_empty() {
        // A sprite with no texture yet: the editor adds the component first
        // and picks the image after. It draws an untextured quad rather than
        // refusing to exist, at the same default size as a `rect`.
        (0.5, 0.5)
    } else {
        natural_half_extents(eng, &texture.path, texture.sheet, texture.region, ppu)?
    };
    let shape = Shape2d::Sprite {
        hx: hx.max(f32::EPSILON),
        hy: hy.max(f32::EPSILON),
    };
    if let Ok(mut r) = eng.world().get::<&mut Renderable2d>(entity) {
        // The frame alone changes UVs, which the backend re-applies every
        // sync; anything else means the backend's node has to be rebuilt.
        let rebuild = r.shape != shape
            || r.sprite
                .as_ref()
                .is_none_or(|s| s.path != texture.path || s.sheet != texture.sheet);
        r.shape = shape;
        r.sprite = Some(texture);
        r.pixels_per_unit = ppu;
        if rebuild {
            r.version += 1;
        }
        return Ok(());
    }
    eng.insert_one(
        entity,
        Renderable2d {
            sprite: Some(texture),
            pixels_per_unit: ppu,
            ..Renderable2d::fresh(shape)
        },
    )
    .map_err(|_| anyhow!("node is dead"))
}

/// The `color` property of a renderable component's params.
///
/// A property rather than a component of its own: a tint has no meaning
/// without something to tint, and as a separate component it would own no
/// storage and refuse to apply on a bare node.
pub(crate) fn color_from_params(params: &toml::Value) -> [f32; 4] {
    let c = |i: usize, default: f64| {
        params
            .get(keys::COLOR)
            .and_then(|v| v.as_array())
            .and_then(|a| a.get(i))
            .and_then(balaur_core::components::as_f64)
            .unwrap_or(default) as f32
    };
    [c(0, 0.8), c(1, 0.8), c(2, 0.8), c(3, 1.0)]
}

/// The `color` property, for a component's `get`.
pub(crate) fn color_to_toml(color: [f32; 4]) -> toml::Value {
    toml::Value::Array(
        color
            .iter()
            .map(|c| toml::Value::Float(f64::from(*c)))
            .collect(),
    )
}

/// Tint whichever renderable(s) the node carries (3D, 2D and/or particles).
pub(crate) fn set_color(eng: &Engine, entity: Entity, color: [f32; 4]) -> Result<()> {
    let world = eng.world();
    let mut any = false;
    if let Ok(mut r) = world.get::<&mut Renderable3d>(entity) {
        r.color = color;
        any = true;
    }
    if let Ok(mut r) = world.get::<&mut Renderable2d>(entity) {
        r.color = color;
        any = true;
    }
    if let Ok(mut p) = world.get::<&mut Particles>(entity) {
        p.color = color;
        any = true;
    }
    if !any {
        return Err(anyhow!("node has no shape yet"));
    }
    Ok(())
}

#[derive(Default)]
pub struct RenderPlugin;

fn insert_render_resources(reg: &mut balaur_plugin::Registry<'_>) {
    reg.insert_resource(CameraConfig3d::default());
    reg.insert_resource(ClearColorConfig {
        color: [0.09, 0.098, 0.11],
        changed: true,
    });
    reg.insert_resource(WindowConfig::default());
    reg.insert_resource(window_place::Monitors {
        stale: true,
        ..window_place::Monitors::default()
    });
    reg.insert_resource(DebugLineBuffer3d::default());
    reg.insert_resource(DebugLineBuffer2d::default());
    reg.insert_resource(DrawBuffer2d::default());
    reg.insert_resource(world_text::TextDrawBuffer::default());
    reg.insert_resource(retained::RetainedDraws::default());
    reg.insert_resource(CameraConfig2d::default());
    reg.insert_resource(camera::CurrentCameras::default());
    reg.insert_resource(camera::HeldCameras::default());
    reg.insert_resource(PostConfig::default());
    reg.insert_resource(post::EffectsRead::default());
    reg.insert_resource(ViewportSnapshot2d::default());
    reg.insert_resource(ScreenZoom2d::default());
    reg.insert_resource(ViewportSnapshot3d::default());
    reg.insert_resource(stats::Stats::default());
    reg.insert_resource(stats::Measured::default());
}

impl balaur_plugin::Plugin for RenderPlugin {
    fn name(&self) -> &'static str {
        words::general::RENDER
    }

    fn declare(&mut self, reg: &mut balaur_plugin::Registry<'_>) -> Result<()> {
        balaur_core::settings::define_group(
            reg.engine(),
            words::general::RENDER,
            balaur_core::settings::Scope::Project,
            &balaur_core::ComponentDef::parse_schema(
                "settings.render",
                &light3d::budget_settings(),
            ),
        );
        insert_render_resources(reg);
        balaur_core::events::declare(reg.engine(), SAID);
        image_api::install(&mut reg.script_module(image_api::IMAGE)?);
        let mut m = reg.script_module(words::general::RENDER)?;
        m.module_doc(
            "What a frame is made of: the shape, sprite, mesh or emitter a node draws, the 2D and 3D cameras, the backdrop, debug lines and screenshots. `window` holds the window itself.",
        );
        for (name, value) in vocabulary::CONSTANTS {
            m.constant(name, balaur_script::Value::Str((*value).to_string()));
        }
        script_api::install_camera_api(&mut m);
        script_api::install_camera_2d_api(&mut m);
        debug_view::install_debug_view_api(&mut m);
        script_api::install_backdrop_api(&mut m);
        retained::install_retained_api(&mut m);
        material::install_material_check(&mut m);
        material::install_material_params(&mut m);
        boolean::install_boolean_api(&mut m);
        multimesh_api::install_multimesh_records(&mut m);
        triangles::install_triangles_api(&mut m);
        light::install_occluder_api(&mut m);
        stats::install_stats_api(&mut m);
        script_api::install_sprite_api(&mut m);
        script_api::install_sprite_state_api(&mut m);
        script_api::install_texture_api(&mut m);
        draw_2d::install_draw_2d_api(&mut m);
        text_component::install_text_api(&mut m);
        tilemap::install_tilemap_api(&mut m);
        tilemap::install_tilemap_terrain_api(&mut m);
        notifier::install_notifier_api(&mut m);
        script_api::register_window_module(reg)?;
        for handle in &multimesh_api::HANDLES {
            let mut multimesh = reg.script_module(handle.component)?;
            multimesh.module_doc(handle.doc);
            multimesh_api::install_multimesh_api(&mut multimesh, handle);
            multimesh_api::install_multimesh_list_api(&mut multimesh, handle);
        }
        shape::register_shape_component(reg);
        shape::register_shape2d_component(reg);
        shape::register_line2d_component(reg);
        sprite::register_sprite_component(reg);
        polygon::register_polygon_component(reg);
        // Each 2D picture a preloaded scene names, decoded off the frame.
        #[cfg(feature = "window")]
        texture::warm_2d_textures(reg);
        camera::register_camera_components(reg);
        light::register_light2d_component(reg);
        light3d::register_light3d_component(reg);
        light3d::register_environment_component(reg);
        reflection::register_reflection_probe_component(reg);
        light::register_occluder2d_component(reg);
        drop_shadow::register_drop_shadow_component(reg);
        boolean::register_boolean3d_component(reg);
        boolean::register_boolean2d_component(reg);
        multimesh::register_multimesh(reg);
        mesh::register_mesh_component(reg);
        material::register_material_asset(reg);
        material::register_material_component(reg);
        sheet::register_sheet_asset(reg);
        tilemap::register_tileset_asset(reg);
        text_component::register_text2d_component(reg);
        text_component::register_text3d_component(reg);
        tilemap::register_tilemap_component(reg);
        particles::register_particles_component(reg);
        particles_3d::register_particles_3d_component(reg);
        notifier::register_notifier_component(reg);
        debug_draw::register_debug_draw_component(reg);
        post::register_camera_effects_asset(reg);
        reg.insert_resource(particles::Bursts::default());
        balaur_core::rest::add_probe(reg.engine(), particles::PARTICLES, particles::pending);
        reg.add_system(Stage::FixedUpdate, particles::burst_system);
        // SceneSync, and after the core propagation system registered at
        // `App::new`: the camera follows the node's settled global pose.
        reg.add_system(Stage::SceneSync, camera::drive_camera_system);
        // After the camera: the screen is where it settled this tick.
        reg.add_system(Stage::SceneSync, notifier::notify_screen_system);
        // Same stage, after the camera: an outline follows the collider or
        // shape the node has settled on this tick.
        reg.add_system(Stage::SceneSync, light::resolve_occluders_system);
        // Same stage: a boolean's operands have settled, so its result is
        // built from where they ended up this tick.
        reg.add_system(Stage::SceneSync, boolean::resolve_booleans_system);
        reg.add_system(Stage::First, retained::camera_moved_system);
        // Before the buffers are drained or cleared: a kept group is part of
        // the frame being drawn.
        reg.add_system(Stage::Render, retained::replay_system);
        reg.add_typed(Stage::Render, clear_debug_lines_system);
        reg.add_system(Stage::Last, unserved_screenshot_system);

        Ok(())
    }
}

/// The debug-line buffers' fallback owner. A windowed backend drains them
/// itself while it draws (`flush_debug_lines`, after `App::tick` returns),
/// and announces that by inserting [`WindowedBackend`]; this runs only when
/// nothing has, so the two can never both empty the same frame's lines.
///
/// Without it a headless run — `--headless`, CI, tests, the editor's
/// screenshot mode — grows both `Vec`s forever, one push per
/// `render.draw_line` per frame.
#[allow(
    clippy::needless_pass_by_value,
    reason = "a typed system takes its parameters by value, as the engine hands them"
)]
fn clear_debug_lines_system(
    window: Option<Res<'_, WindowedBackend>>,
    lines_3d: Option<ResMut<'_, DebugLineBuffer3d>>,
    lines_2d: Option<ResMut<'_, DebugLineBuffer2d>>,
    shapes: Option<ResMut<'_, DrawBuffer2d>>,
    text: Option<ResMut<'_, world_text::TextDrawBuffer>>,
) {
    if window.is_some() {
        return;
    }
    if let Some(mut lines) = lines_3d {
        lines.lines.clear();
    }
    if let Some(mut lines) = lines_2d {
        lines.lines.clear();
    }
    if let Some(mut shapes) = shapes {
        shapes.shapes.clear();
    }
    if let Some(mut text) = text {
        text.items.clear();
    }
}
