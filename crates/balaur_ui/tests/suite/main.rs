//! Every integration test this crate has, in one binary.
//!
//! A file under `tests/` is a crate of its own and links the engine again;
//! one binary per crate links it once, and nextest still gives each test
//! its own process.

mod form_control;
mod support;

mod access;
mod constants;
mod fonts;
mod glyph_mesh;
mod glyphs;
mod pacing;
mod pass;
mod pictures;
mod shortcuts;
mod splash;
mod widget_anchor;
mod widget_baseline;
mod widget_beside;
mod widget_cells;
mod widget_code;
mod widget_controls;
mod widget_direction;
mod widget_events;
mod widget_faces;
mod widget_fed;
mod widget_fit;
mod widget_focus;
mod widget_graph;
mod widget_kinds;
mod widget_layer;
mod widget_layout;
mod widget_menus;
mod widget_options;
mod widget_pin;
mod widget_pointer;
mod widget_popups;
mod widget_reader;
mod widget_replay;
mod widget_roles;
mod widget_routing;
mod widget_rows;
mod widget_safe_padding;
mod widget_scale;
mod widget_scrolling;
mod widget_sizes;
mod widget_stack_measure;
mod widget_text;
mod widget_transform;
mod widget_tree;
mod widget_typing;
mod widget_viewports;
mod widget_window;
