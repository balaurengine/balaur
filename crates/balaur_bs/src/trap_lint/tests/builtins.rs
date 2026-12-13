//! The methods a list, a string or an `any` has of its own, and the facts
//! they leave standing.

use super::*;
use std::sync::Arc;

// A list's, a string's or an `any`'s own method changes script memory at most:
// the node checked before it is still known live after it.
#[test]
fn builtin_methods_keep_a_checked_node() {
    let source = r#"pub fn keeps(node: Node, words: [int], value: any, text: str) -> int {
    if !node.is_valid() { return 0; }
    words.push(3);
    words.sort();
    words.extend([1, 2]);
    value.push(1);
    let kind = value.kind();
    let sorted = value.sorted();
    let parts = text.split(",");
    node.set_visible(true);
    words.len() + kind.len() + sorted.len() + parts.len()
}
"#;
    let mut options = Options::default();
    for (name, args, ret) in [
        ("is_valid", vec![Ty::Node], Ty::Bool),
        ("set_visible", vec![Ty::Node, Ty::Bool], Ty::Void),
    ] {
        Arc::make_mut(&mut options.host)
            .functions
            .push(host(format!("node.{name}"), args, ret));
    }
    let found = all(source, &options)
        .into_iter()
        .map(|one| (one.pos.line, one.code, one.definite))
        .collect::<Vec<_>>();
    assert_eq!(found, []);
}
