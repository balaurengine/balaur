//! Game UI as scene nodes: the `widget` component, its theme, and the pass
//! that measures, lays out and draws every widget subtree.

pub(crate) mod anchor;
pub(crate) mod arena;
pub(crate) mod arrange;
pub(crate) mod beside;
pub(crate) mod beside_box;
pub(crate) mod beside_controls;
#[cfg(test)]
mod beside_tests;
pub(crate) mod button;
pub(crate) mod class_words;
pub(crate) mod code;
pub(crate) mod direction;
pub(crate) mod drag;
pub(crate) mod ease;
pub(crate) mod field;
pub(crate) mod focus;
pub(crate) mod frame;
pub(crate) mod gradient;
pub(crate) mod graph;
pub(crate) mod grid;
pub(crate) mod icons;
pub(crate) mod input;
pub(crate) mod kinds;
pub(crate) mod layer;
pub(crate) mod marks;
pub(crate) mod measure;
pub(crate) mod natural;
pub(crate) mod node;
pub(crate) mod numbers;
pub(crate) mod option_rows;
pub(crate) mod paint;
pub(crate) mod picture;
pub(crate) mod popups;
pub(crate) mod properties;
pub(crate) mod rows;
#[cfg(test)]
mod rows_tests;
pub(crate) mod scene_rows;
pub(crate) mod schema;
pub(crate) mod screens;
pub(crate) mod scroll;
pub(crate) mod sheet;
pub(crate) mod shortcuts;
pub(crate) mod sizing;
pub(crate) mod slide;
pub(crate) mod table;
pub(crate) mod taffy;
pub(crate) mod text;
pub(crate) mod text_look;
pub(crate) mod theme;
mod theme_files;
pub(crate) mod toggles;
pub(crate) mod typing;
pub(crate) mod view;
pub(crate) mod window;
pub(crate) mod write;
