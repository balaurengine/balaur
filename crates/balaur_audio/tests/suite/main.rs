//! Every integration test this crate has, in one binary.
//!
//! A file under `tests/` is a crate of its own and links the engine again;
//! one binary per crate links it once, and nextest still gives each test
//! its own process.

mod api;
mod buses;
mod microphone;
mod output;
mod play_file;
mod positional;
mod replay;
mod rest;
mod sound_component;
mod sound_settings;
mod timeline;
