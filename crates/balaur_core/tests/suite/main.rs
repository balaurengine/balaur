//! Every integration test this crate has, in one binary.
//!
//! A file under `tests/` is a crate of its own and links the engine again;
//! thirty-five of those cost more than the isolation they bought, and nextest
//! gives each test its own process anyway.

mod asset_ids;
mod assets;
mod change_ticks;
mod classes;
mod commands;
mod components;
mod data_files;
mod declared_events;
mod dependencies;
mod derive;
mod digest;
mod engine;
mod engine_api;
mod expectations;
mod fixed_update;
mod frame_time;
mod frozen;
mod ignore_patterns;
mod interpolation;
mod kept_changes;
mod kernel_manifest;
mod lifecycle;
mod messages;
mod node_api;
mod observability;
mod observers;
mod packs;
mod patch;
mod pause;
mod plugins;
mod prefabs;
mod relationships;
mod replay;
mod required;
mod rest;
mod rng;
mod robustness;
mod rollback;
mod scene;
mod scene_ids;
mod scene_sync;
mod scene_toml;
mod schedules;
mod settings;
mod snapshot;
mod standalone;
mod strings;
mod task;
mod timer;
mod timings;
mod typed_systems;
mod unique_names;
mod variant;
