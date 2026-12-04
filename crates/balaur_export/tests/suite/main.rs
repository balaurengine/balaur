//! Every integration test this crate has, in one binary.
//!
//! A file under `tests/` is a crate of its own and links the engine again;
//! one binary per crate links it once, and nextest still gives each test
//! its own process.

mod android;
mod apple;
mod icons;
mod mac;
mod pack_size;
mod runtime;
mod settings;
mod steam;
