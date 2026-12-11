//! One finding of the trap lints.

use crate::ast::Pos;

/// A rule broken at a place in a script.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptLint {
    pub pos: Pos,
    pub code: &'static str,
    /// The operation fails on every path that reaches this site.
    pub definite: bool,
    /// Wrong whatever runs: an error, not a warning.
    pub error: bool,
    pub message: std::borrow::Cow<'static, str>,
}

impl ScriptLint {
    /// What to show beside the rule ID in an editor or at a prompt.
    #[must_use]
    pub fn detail(&self) -> String {
        if self.definite {
            format!("will fail here: {}", self.message)
        } else {
            self.message.to_string()
        }
    }
}
