//! Every integration test this crate has, in one binary.
//!
//! A file under `tests/` is a crate of its own and links the engine again;
//! one binary per crate links it once, and nextest still gives each test
//! its own process.

/// The log buffer is one per process, so every test that reads it takes this
/// lock: a mutex per module cannot exclude the other modules.
pub(crate) static LOG: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Two colours or vectors equal to within rounding.
pub(crate) fn same<const N: usize>(a: [f32; N], b: [f32; N]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6)
}

mod api;
mod aseprite;
mod boolean;
mod camera;
#[cfg(feature = "window")]
mod camera_frame;
#[cfg(feature = "window")]
mod display_scale;
#[cfg(feature = "window")]
mod drop_shadow;
#[cfg(feature = "window")]
mod film;
mod framing;
mod gpu_filter;
mod light;
mod material;
mod mesh;
#[cfg(feature = "window")]
mod mirror;
mod morph_weights;
mod multimesh;
#[cfg(feature = "window")]
mod multimesh_pixels;
#[cfg(feature = "window")]
mod no_present;
mod notifier;
#[cfg(feature = "window")]
mod order_rebuild;
#[cfg(feature = "window")]
mod overlay;
mod particles;
mod picking;
#[cfg(feature = "window")]
mod pinned_widget;
mod polygon;
#[cfg(feature = "window")]
mod preload_textures;
mod reflection;
mod rest;
mod script_api;
mod sheet;
mod sprite;
#[cfg(feature = "window")]
mod sprite_pixels;
mod surfaces;
mod text;
mod tilemap;
#[cfg(feature = "window")]
mod view_widget;
