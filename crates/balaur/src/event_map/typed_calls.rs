//! A method called by name on a node whose script the caller can hold as its
//! class: the `untyped-call` rule.

use balaur_core::attachments::Leads;

use super::{Finding, Read, library, rule, spelled, warning};

/// The node method that calls a script's method by name.
const CALL: &str = "call";
/// The caller's own node, as a path.
const OWN: &str = ".";

/// Each `node.call("name", ..)` whose node runs one known script. The
/// caller's own node, an `async` method and a library's file are left alone.
pub(super) fn findings(read: &Read, found: &mut Vec<Finding>) {
    for (rel, names) in read.names.iter().filter(|(rel, _)| !library(rel)) {
        for call in names.calls.iter().filter(|c| c.method && c.callee == CALL) {
            let Some((method, _)) = spelled(call, 0) else {
                continue;
            };
            if call.on.as_deref() == Some(OWN) {
                continue;
            }
            let found_at = call.on.as_deref().and_then(|path| at_path(read, rel, path));
            let Some(owner) = found_at.or_else(|| only_owner(read, method)) else {
                continue;
            };
            let typed = read.names.get(owner).is_some_and(|theirs| {
                theirs.methods.iter().any(|(m, _)| m == method)
                    && !theirs.async_methods.iter().any(|m| m == method)
            });
            if typed {
                found.push(warning(
                    rel,
                    call.pos.line as usize,
                    call.pos.col as usize,
                    rule::UNTYPED_CALL,
                    format!(
                        "the node runs `{owner}`, which declares `{method}`: read `node.script` as that class and call the method on it"
                    ),
                ));
            }
        }
    }
}

/// The script every scene carrying `rel` has at `path` from the caller's node.
fn at_path<'a>(read: &'a Read, rel: &str, path: &str) -> Option<&'a String> {
    let mut carried = read.carried.get(rel)?.iter();
    let &(scene, node) = carried.next()?;
    let first = runs(read, scene, node, path)?;
    carried
        .all(|&(scene, node)| runs(read, scene, node, path) == Some(first))
        .then_some(first)
}

/// The script of the node `path` leads to: its own, or its instance's root's.
fn runs<'a>(read: &'a Read, scene: usize, node: usize, path: &str) -> Option<&'a String> {
    let facts = &read.scenes[scene];
    let Leads::Node(at) = facts.leads(node, path) else {
        return None;
    };
    let reached = &facts.nodes[at];
    reached.script.as_ref().or_else(|| {
        let instanced = reached.instance.as_ref()?;
        let inner = read.scenes.iter().find(|scene| scene.file == *instanced)?;
        let root = inner
            .nodes
            .iter()
            .find(|n| n.parent.is_none() && !n.inside)?;
        root.script.as_ref()
    })
}

/// The one script whose class declares `method`.
fn only_owner<'a>(read: &'a Read, method: &str) -> Option<&'a String> {
    let mut owners = read
        .names
        .iter()
        .filter(|(_, names)| names.methods.iter().any(|(m, _)| m == method));
    let (owner, _) = owners.next()?;
    owners.next().is_none().then_some(owner)
}
