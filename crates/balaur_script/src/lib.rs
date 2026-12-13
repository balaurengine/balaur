//! The scripting seam: traits only, no backend.
//!
//! Subsystems declare their bindings against a [`Module`] and never name a
//! language. A backend (`balaur_script_bs`) implements
//! [`ScriptHost`] and consume those declarations, so a second language
//! costs one new crate rather than an edit to every subsystem.

mod bindings;
mod debug;
mod language;
mod tools;
mod value;
mod vocabulary;
mod walk;

pub use bindings::{
    Binding, BoundFn, Call, Declared, Effect, Entry, FnDoc, Module, RecordDoc, Registered, TypedFn,
    handle_method,
};
pub use debug::{Frame, Pause, PauseReason, StepMode};
pub use language::{ScriptCompiler, ScriptHost};
pub use tools::{Diagnostic, Item, LanguageTools, Location, Symbol, tool_answer};
pub use value::{Args, FromArg, FromArgs, IntoValue, Lend, NodeId, Value, Values, expect_arity};
pub use walk::{Walk, walk_value};
