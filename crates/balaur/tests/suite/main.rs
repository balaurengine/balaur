//! Every integration test this crate has, in one binary.
//!
//! A file under `tests/` is a crate of its own and links the engine again;
//! one binary per crate links it once, and nextest still gives each test
//! its own process.

mod app_events;
mod back;
mod bs;
mod bs_host;
mod bs_packs;
mod bs_types;
mod bs_units;
mod bs_waits;
mod chapter;
mod class_props;
mod components;
mod dap;
mod debug_holds;
mod dependencies;
mod digest_cover;
mod editor_theme;
mod event_map;
mod event_names;
mod extensions;
mod facade;
mod fixed_update;
mod gamend;
mod gamepad;
mod heard_rows;
mod input_verbs;
mod interactivity;
mod kept_answers;
mod kernel_verbs;
mod library_rigs;
mod local_nodes;
mod machine_map;
mod node_props;
mod pack_tail;
mod played_paths;
mod presets;
mod replay;
mod rest;
mod rotations;
mod save_addon;
mod scene_repeat;
mod scene_switch;
mod screenshot_events;
mod script_check;
mod script_exports;
mod script_library;
mod script_pause;
mod script_reload;
mod script_tooling;
mod similar;
mod tool_modules;
mod touch_replay;
mod tree_events;
mod world_position;
