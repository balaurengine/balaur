//! Node paths spelled by a plain name or `..`: the [`PLAIN_NODE_PATH`] rule.

use super::facts::{State, Term};
use super::{Check, ScriptLint};
use crate::ast::{Expr, ExprKind};

/// A node path spelled by a plain name or `..`, which a rearranged scene
/// breaks without a word.
pub const PLAIN_NODE_PATH: &str = "plain-node-path";
const UNIQUE_MARK: char = '%';
const UP: &str = "..";
const HERE: &str = ".";
const ROOTED: char = '/';

/// A node path's steps, `.` left out.
pub fn node_path_steps(path: &str) -> impl Iterator<Item = &str> {
    path.split('/')
        .filter(|step| !step.is_empty() && *step != HERE)
}

/// The first step of a node path that is not `%Name`: a plain name, or `..`.
#[must_use]
pub fn plain_step(path: &str) -> Option<&str> {
    node_path_steps(path).find(|step| !step.starts_with(UNIQUE_MARK))
}

/// What [`PLAIN_NODE_PATH`] says of `path`, whose `step` is a plain name or `..`.
#[must_use]
pub fn plain_node_path_message(path: &str, step: &str) -> String {
    if step == UP {
        format!(
            "`{path}` climbs to a parent with `..`; mark the node it wants `unique = true` in its scene and reach it as `%Name`"
        )
    } else {
        format!(
            "`{path}` reaches {step} by its plain name; mark the node `unique = true` in its scene and reach it as `%{step}`"
        )
    }
}

impl Check<'_> {
    /// A spelled node path that steps by `..`, or by a plain name to a node a
    /// binding scene writes, or that reads a `%Name` from `self.node` a scene
    /// binding this script does not mark unique. A plain step no scene is
    /// known to write names a node made at run time, which no scene can mark.
    pub(super) fn node_path(&mut self, state: &State, base: &Expr, path: &Expr) {
        let Some(Term::Str(text)) = Term::resolved_text(path, self.sites) else {
            return;
        };
        // A path joined by `+` is placed at its first part, not at the operator.
        let mut first = path;
        while let ExprKind::Bin(_, left, _) = &first.kind {
            first = left;
        }
        if let Some(step) = plain_step(&text) {
            if step == UP || self.written(state, base, &text, step) {
                let message = plain_node_path_message(&text, step);
                self.finding(first.pos, PLAIN_NODE_PATH, None, message);
            }
            return;
        }
        if text.starts_with(ROOTED)
            || self.quiet > 0
            || !self.enabled(PLAIN_NODE_PATH)
            || self.scene_path(state, base).as_deref() != Some("")
        {
            return;
        }
        let Some(name) = node_path_steps(&text)
            .next()
            .and_then(|step| step.strip_prefix(UNIQUE_MARK))
        else {
            return;
        };
        let lacking = self.scenes.and_then(|scenes| {
            scenes.iter().find(|scene| {
                scene
                    .uniques
                    .as_ref()
                    .is_some_and(|names| !names.contains(name))
            })
        });
        if let Some(scene) = lacking {
            self.found.push(ScriptLint {
                pos: first.pos,
                code: PLAIN_NODE_PATH,
                definite: false,
                error: true,
                message: format!("`%{name}` names no unique node of {}", scene.scene).into(),
            });
        }
    }

    /// Whether a scene binding this script writes the node `path`, read from
    /// `base`, reaches at its first plain `step`.
    fn written(&self, state: &State, base: &Expr, path: &str, step: &str) -> bool {
        let (Some(scenes), Some(from)) = (self.scenes, self.scene_path(state, base)) else {
            return false;
        };
        let mut reached = from;
        for one in node_path_steps(path) {
            if !reached.is_empty() {
                reached.push('/');
            }
            reached.push_str(one);
            if one == step {
                break;
            }
        }
        scenes.iter().any(|scene| scene.paths.contains(&reached))
    }
}
