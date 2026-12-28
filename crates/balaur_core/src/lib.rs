//! Balaur engine core: the ECS world every plugin builds on.
//!
//! The core owns the ECS world (hecs), the Godot-like scene tree layered on
//! top of it, the frame scheduler, and the plugin API. Scripting lives
//! behind `balaur_script`; a backend crate supplies it.
//! Script hot reloading and script precompilation are core services: every
//! plugin and every game built on Balaur gets them for free.
// clippy misreads `thread_local!`'s `const` form on Android's emulated TLS.
#![cfg_attr(target_os = "android", allow(clippy::missing_const_for_thread_local))]

// A derive's code names `::balaur_core`, which this crate's own components
// reach through this.
extern crate self as balaur_core;

pub mod app;
pub mod asset_index;
pub mod assets;
pub mod attachments;
mod batteries_api;
pub mod bindings;
pub mod build_info;
mod calendar;
pub mod changes;
pub mod collections;
mod commands;
pub mod components;
pub mod debug_lines;
pub mod dependencies;
pub mod devices;
pub mod digest;
pub mod disk_cache;
pub mod document_paths;
pub mod engine;
pub mod engine_api;
mod engine_docs;
pub mod events;
pub mod facts;
pub mod file_api;
pub mod files;
pub mod frame_stats;
pub mod frame_time;
pub mod handler;
pub mod hardware;
pub mod hooks;
pub mod ids;
pub mod ignore;
pub mod import;
pub mod interpolate;
pub mod layers;
mod locale_formats;
pub mod logbuf;
pub mod math_api;
pub mod messages;
pub mod network;
pub mod node_api;
pub mod node_meta;
mod outside;
pub mod pack;
pub mod packs;
pub mod plugins;
pub mod preload;
pub mod process;
pub mod project;
mod project_files;
pub mod quat_api;
mod regex_api;
pub mod relationships;
pub mod replay;
pub mod replay_api;
pub mod resources;
pub mod rest;
pub mod rng;
pub mod rollback;
pub mod scene;
pub mod scene_api;
pub(crate) mod scene_async;
pub mod scene_repeat;
pub mod scene_switch;
pub mod scene_toml;
pub mod schedule;
pub mod settings;
pub mod settings_api;
pub mod snapshot;
pub mod standalone;
pub mod states;
pub mod strings;
pub mod system_param;
pub mod tags;
pub mod task;
pub mod time;
pub mod time_zone;
pub mod timer;
pub mod timers;
pub mod timings;
pub mod traffic;
pub mod transform;
pub mod variables;
pub mod viewpoint;
mod vocabulary;
pub mod wake;
pub mod warnings;
pub mod whole;

pub use app::{
    App, AppConfig, Builtins, DEFAULT_FIXED_DT, DEFAULT_TICK_HZ, MAX_SUBSTEPS, ScriptArgs,
    ScriptHostFactory, ScriptSetup, Stage, fixed_dt, max_substeps, set_tick_hz, tick_hz,
};
pub use assets::{AssetRef, AssetState, AssetTypeRegistry};
pub use collections::{DetHashMap, DetHashSet};
pub use components::{ComponentDef, ComponentRegistry, StableId};
pub use digest::{Digest, DigestRegistry};
pub use engine::Engine;
pub use handler::Handler;
pub use ids::IdAllocator;
pub use pack::{Pack, PackBytes, PackedFile};
pub use plugins::{PluginInfo, PluginRegistry};
pub use project::{PluginChoice, PluginConfigs};
pub use replay::{ReplayMode, ReplayRegistry};
pub use resources::Resources;
pub use rollback::Session;
pub use scene::{
    Appearance, Children, GlobalAppearance, GlobalTransform, Name, NodeScript, Parent, Transform,
};
pub use snapshot::{Checkpoint, CheckpointRing, SnapshotRegistry};

/// Inserted by a windowed backend on the first key, button or touch: the
/// moment a browser lets a page start audio, and the only fact about the
/// user a backend needs to share.
pub struct UserActivation;

pub use glamx;
pub use hecs;
/// The platform-identical float math DETERMINISM.md asks for, for a crate
/// that has no reason to depend on it for anything else.
pub use libm;

/// Re-hydrate a script's node handle.
///
/// `balaur_script` keeps nodes opaque so it depends on nothing; this is where
/// the bits become an entity again. A stale handle is an error, not a panic:
/// scripts hold handles across frees.
pub fn entity_of(node: balaur_script::NodeId) -> anyhow::Result<hecs::Entity> {
    hecs::Entity::from_bits(node.0).ok_or_else(|| anyhow::anyhow!("stale node handle"))
}

/// The script-facing handle for an entity, the inverse of [`entity_of`].
pub fn node_id_of(entity: hecs::Entity) -> balaur_script::NodeId {
    balaur_script::NodeId(entity.to_bits().get())
}
