//! The `plain-node-path` rule over a project's scene files: a binding row's
//! `target` or `from`, a component's `node` property, or a script field's
//! node path, that reaches a node a scene file writes by its plain name or
//! by `..`. A `rig` property, the base a model's tracks or bones hang from,
//! is the model's own and left alone, as its bones are.

use std::collections::BTreeMap;
use std::path::Path;

use balaur_core::attachments::{self, SceneFacts};
use balaur_script_bs::{
    BsHost, PLAIN_NODE_PATH, node_path_steps, plain_node_path_message, plain_step,
};

use super::Finding;

const NODES: &str = "nodes";
const BINDINGS: &str = "bindings";
const ROWS: &str = "rows";
const TARGET: &str = "target";
const FROM: &str = "from";
const SCRIPT: &str = "script";
const SOURCE: &str = "source";
const PROPS: &str = "props";
const TYPE: &str = "type";
const NODE_TYPE: &str = "node";
const RIG: &str = "rig";
const UNIQUE_MARK: char = '%';
const UP: &str = "..";
const ROOTED: char = '/';

/// Each plain step in a node path a scene file writes, a warning on the line
/// that spells the path.
pub(crate) fn scene_findings(
    engine: &balaur_core::Engine,
    host: &BsHost,
    project_root: &Path,
) -> Vec<Finding> {
    let facts = attachments::scene_facts(project_root);
    let scenes: BTreeMap<&str, &SceneFacts> =
        facts.iter().map(|one| (one.file.as_str(), one)).collect();
    let node_props = node_properties(engine);
    let mut fields = BTreeMap::new();
    let mut found = Vec::new();
    for scene in &facts {
        let Some(text) = crate::text_of(&project_root.join(&scene.file)) else {
            continue;
        };
        let Ok(document) = text.parse::<toml_edit::Document<String>>() else {
            continue;
        };
        let Some(nodes) = document
            .as_table()
            .get(NODES)
            .and_then(toml_edit::Item::as_array_of_tables)
        else {
            continue;
        };
        for (at, node) in nodes.iter().enumerate() {
            let mut paths = Vec::new();
            rows(node, &mut paths);
            components(node, &node_props, &mut paths);
            let mut node_fields = |source: &str| {
                fields
                    .entry(source.to_string())
                    .or_insert_with(|| script_node_fields(host, project_root, source))
                    .clone()
            };
            script_props(node, &mut node_fields, &mut paths);
            paths.sort_by_key(|(_, offset)| *offset);
            for (path, offset) in paths {
                let Some(step) = plain_scene_step(&scenes, &scene.file, at, &path) else {
                    continue;
                };
                let (line, column) = place(&text, offset);
                found.push(Finding {
                    code: Some(PLAIN_NODE_PATH),
                    ..Finding::warning(
                        &scene.file,
                        line,
                        column,
                        plain_node_path_message(&path, step),
                    )
                });
            }
        }
    }
    found
}

/// Each registered component's properties of `type = "node"`, but a rig's.
fn node_properties(engine: &balaur_core::Engine) -> BTreeMap<String, Vec<String>> {
    balaur_core::components::schemas(engine)
        .into_iter()
        .filter_map(|(name, schema)| {
            let props: Vec<String> = schema
                .ordered()
                .filter(|(_, spec)| {
                    spec.get(TYPE).and_then(toml::Value::as_str) == Some(NODE_TYPE)
                        && spec.get(RIG).and_then(toml::Value::as_bool) != Some(true)
                })
                .map(|(prop, _)| prop.to_string())
                .collect();
            (!props.is_empty()).then_some((name, props))
        })
        .collect()
}

/// The `pub` fields of the script at `source` a scene sets as node paths.
fn script_node_fields(host: &BsHost, project_root: &Path, source: &str) -> Vec<String> {
    crate::text_of(&project_root.join(source))
        .and_then(|text| host.names(source, &text))
        .map(|names| names.node_fields)
        .unwrap_or_default()
}

/// A binding row's `target` and `from`, each with where its value starts.
fn rows(node: &toml_edit::Table, paths: &mut Vec<(String, usize)>) {
    let Some(rows) = node
        .get(BINDINGS)
        .and_then(toml_edit::Item::as_table_like)
        .and_then(|bindings| bindings.get(ROWS))
    else {
        return;
    };
    let tables: Vec<&dyn toml_edit::TableLike> = match rows {
        toml_edit::Item::ArrayOfTables(rows) => rows
            .iter()
            .map(|row| row as &dyn toml_edit::TableLike)
            .collect(),
        toml_edit::Item::Value(toml_edit::Value::Array(rows)) => rows
            .iter()
            .filter_map(|row| row.as_inline_table())
            .map(|row| row as &dyn toml_edit::TableLike)
            .collect(),
        _ => Vec::new(),
    };
    for row in tables {
        for key in [TARGET, FROM] {
            if let Some(item) = row.get(key) {
                spelled(item, paths);
            }
        }
    }
}

/// Each `node` property the node's components set.
fn components(
    node: &toml_edit::Table,
    node_props: &BTreeMap<String, Vec<String>>,
    paths: &mut Vec<(String, usize)>,
) {
    for (component, item) in node {
        let (Some(props), Some(table)) = (node_props.get(component), item.as_table_like()) else {
            continue;
        };
        for prop in props {
            if let Some(item) = table.get(prop) {
                spelled(item, paths);
            }
        }
    }
}

/// The paths a scene writes into its script's exported node fields, which
/// the script reads as nodes when it starts.
fn script_props(
    node: &toml_edit::Table,
    node_fields: &mut impl FnMut(&str) -> Vec<String>,
    paths: &mut Vec<(String, usize)>,
) {
    let Some(script) = node.get(SCRIPT).and_then(toml_edit::Item::as_table_like) else {
        return;
    };
    let (Some(source), Some(props)) = (
        script.get(SOURCE).and_then(toml_edit::Item::as_str),
        script.get(PROPS).and_then(toml_edit::Item::as_table_like),
    ) else {
        return;
    };
    for field in node_fields(source) {
        if let Some(item) = props.get(&field) {
            spelled(item, paths);
        }
    }
}

/// The text an item spells, or each a list of them does, with where it starts.
fn spelled(item: &toml_edit::Item, paths: &mut Vec<(String, usize)>) {
    let Some(value) = item.as_value() else {
        return;
    };
    let mut todo = vec![value];
    while let Some(value) = todo.pop() {
        match value {
            toml_edit::Value::String(text) => {
                let path = text.value();
                let skipped = path.is_empty() || path == balaur_core::bindings::ANYONE;
                if let (false, Some(span)) = (skipped, value.span()) {
                    paths.push((path.clone(), span.start));
                }
            }
            toml_edit::Value::Array(items) => todo.extend(items.iter()),
            _ => {}
        }
    }
}

/// The line and column, from 1, of byte `offset` in `text`.
fn place(text: &str, offset: usize) -> (usize, usize) {
    let before = &text[..offset.min(text.len())];
    let line_start = before.rfind('\n').map_or(0, |found| found + 1);
    (
        before.matches('\n').count() + 1,
        before[line_start..].chars().count() + 1,
    )
}

/// The first step of `path`, written on node `at` of `file`, that reaches a
/// node a scene file writes by its plain name or by `..`. A step past what
/// the files list, a model's bones, is not one the scene could mark unique.
fn plain_scene_step<'p>(
    scenes: &BTreeMap<&str, &SceneFacts>,
    file: &str,
    at: usize,
    path: &'p str,
) -> Option<&'p str> {
    if path.starts_with(ROOTED) {
        return plain_step(path);
    }
    let mut here = (*scenes.get(file)?, at);
    for step in node_path_steps(path) {
        if step == UP {
            return Some(step);
        }
        let (scene, place) = here;
        // A node that instances a prefab is that file's root: its names and
        // its children are the prefab's.
        let prefab = match &scene.nodes[place].instance {
            Some(prefab) => {
                let prefab = *scenes.get(prefab.as_str())?;
                Some((
                    prefab,
                    prefab.nodes.iter().position(|n| n.parent.is_none())?,
                ))
            }
            None => None,
        };
        if let Some(name) = step.strip_prefix(UNIQUE_MARK) {
            let scope = prefab.map_or(scene, |(prefab, _)| prefab);
            let found = scope
                .nodes
                .iter()
                .position(|n| n.unique && n.name == name)?;
            here = (scope, found);
            continue;
        }
        let written = child(scene, place, step).is_some()
            || prefab.is_some_and(|(prefab, root)| child(prefab, root, step).is_some());
        return written.then_some(step);
    }
    None
}

fn child(scene: &SceneFacts, parent: usize, name: &str) -> Option<usize> {
    (0..scene.nodes.len())
        .find(|&at| scene.nodes[at].parent == Some(parent) && scene.nodes[at].name == name)
}
