// The engine's node operations as a script types them, read from their
// signatures in `balaur_core::node_api::NODE_OPS`.

use crate::doc_types::{self, Cx};
use balaur_bs::{HostSignature, Ty};
use balaur_core::node_api::NODE_OPS;
use balaur_script::handle_method;
use std::collections::BTreeSet;

/// What a key names when it is a node operation: `node.get_node`, or
/// `node.transform.translate` for one its component drives.
pub(crate) const PREFIX: &str = "node.";
/// The operation that calls a node's script, which its `any` arguments pass
/// on to as they are.
pub(crate) const CALL: &str = "call";
/// The binding group the engine installs the operations into, docs and all.
pub(crate) const MODULE: &str = "node";

/// The operation a key calls: its last segment, or the operation a
/// component's handle calls by that name.
pub(crate) fn op_name(key: &str) -> Option<&str> {
    let rest = key.strip_prefix(PREFIX)?;
    match rest.split_once('.') {
        Some((comp, method)) => driven(comp, method).or(Some(method)),
        None => Some(rest),
    }
}

/// The operation `comp`'s handle calls `method`, when the engine has one.
pub(crate) fn driven(comp: &str, method: &str) -> Option<&'static str> {
    NODE_OPS
        .iter()
        .find(|op| op.acts_on.first() == Some(&comp) && handle_method(comp, op.name) == method)
        .map(|op| op.name)
}

/// An argument the engine takes as a table, or a payload, is an `any`, and may
/// be left out at the end, as a `T?` may.
pub(crate) fn signatures(records: &BTreeSet<String>) -> Vec<HostSignature> {
    let cx = Cx {
        module: MODULE,
        records,
    };
    NODE_OPS
        .iter()
        .map(|op| {
            let (params, ret) = doc_types::signature(op.signature, &cx).unwrap_or_else(|| {
                panic!(
                    "`{}` has an unreadable signature: {}",
                    op.name, op.signature
                )
            });
            HostSignature {
                key: match op.acts_on.first() {
                    Some(comp) => format!("{PREFIX}{comp}.{}", handle_method(comp, op.name)),
                    None => format!("{PREFIX}{}", op.name),
                },
                params: std::iter::once(Ty::Node).chain(params).collect(),
                ret,
                is_async: false,
                editor: false,
                effect: crate::api::effect(op.contract.effect),
                live_result: op.contract.live_result,
                live_receiver: op.contract.live_receiver,
                passes_any: op.name == CALL,
            }
        })
        .collect()
}
