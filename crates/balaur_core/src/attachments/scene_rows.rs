//! Each scene file's nodes as an event map reads them: the script a node
//! carries, its binding rows with the line each is written on, and where a
//! path written in one leads inside the file.

use super::{Tree, attachment, keys};

/// One binding row, as written, and where.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RowFacts {
    pub event: String,
    pub action: String,
    pub target: String,
    pub value: String,
    pub from: String,
    pub line: usize,
    pub column: usize,
}

/// One node of a scene file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NodeFacts {
    pub name: String,
    /// The script it carries, from the project's root.
    pub script: Option<String>,
    /// Its parent's place in the file; `None` for the file's root, or a node
    /// placed inside an instance.
    pub parent: Option<usize>,
    /// The prefab it instances, whose nodes this file does not list.
    pub instance: Option<String>,
    /// Placed inside another node's instance, so a path through it is unknown.
    pub inside: bool,
    /// Found from anywhere in the file as `%name`.
    pub unique: bool,
    pub rows: Vec<RowFacts>,
}

/// One scene file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SceneFacts {
    /// From the project's root.
    pub file: String,
    pub nodes: Vec<NodeFacts>,
}

/// Where a path written in a scene leads, read from that file alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leads {
    /// To this node of the file.
    Node(usize),
    /// Out of the file, into an instance, or from the tree's root: what is
    /// there depends on where the scene is built.
    Unknown,
    /// Nowhere: the file holds every node the path passes and none is named so.
    Missing,
}

/// "This node": the path `from` and `target` read as their own node.
const SELF: &str = ".";
const UP: &str = "..";
const UNIQUE_MARK: char = '%';
const ROOTED: char = '/';

impl SceneFacts {
    /// Where `path`, written on node `at`, leads. Empty is the node itself.
    #[must_use]
    pub fn leads(&self, at: usize, path: &str) -> Leads {
        if path.starts_with(ROOTED) {
            return Leads::Unknown;
        }
        let mut place = at;
        for step in path.split('/').filter(|s| !s.is_empty() && *s != SELF) {
            if step == UP {
                match self.nodes[place].parent {
                    Some(parent) => place = parent,
                    None => return Leads::Unknown,
                }
                continue;
            }
            if step.len() == UNIQUE_MARK.len_utf8() && step.starts_with(UNIQUE_MARK) {
                match self.root_of(place) {
                    Some(root) => {
                        place = root;
                        continue;
                    }
                    None => return Leads::Unknown,
                }
            }
            if let Some(name) = step.strip_prefix(UNIQUE_MARK) {
                match self.nodes.iter().position(|n| n.unique && n.name == name) {
                    Some(found) => {
                        place = found;
                        continue;
                    }
                    None => return Leads::Unknown,
                }
            }
            let child = (0..self.nodes.len())
                .find(|&c| self.nodes[c].parent == Some(place) && self.nodes[c].name == step);
            match child {
                Some(child) => place = child,
                None if self.nodes[place].instance.is_some()
                    || self.nodes.iter().any(|n| n.inside) =>
                {
                    return Leads::Unknown;
                }
                None => return Leads::Missing,
            }
        }
        Leads::Node(place)
    }

    /// The file's root as a bare `%` on `at` names it; `None` for the root
    /// itself and a node inside an instance, whose holder is another file's.
    fn root_of(&self, at: usize) -> Option<usize> {
        let mut place = self.nodes[at].parent?;
        while let Some(parent) = self.nodes[place].parent {
            place = parent;
        }
        (!self.nodes[place].inside).then_some(place)
    }
}

/// Every scene file of the project, read as [`SceneFacts`]. A file that does
/// not parse is left out: it is the loader's error to report.
#[must_use]
pub fn scene_facts(project_root: &std::path::Path) -> Vec<SceneFacts> {
    let fs = crate::files::default_backend();
    let mut out = Vec::new();
    for file in super::scene_files(project_root) {
        let Some(text) = fs
            .read(&project_root.join(&file))
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
        else {
            continue;
        };
        if let Some(facts) = read(&file, &text) {
            out.push(facts);
        }
    }
    out
}

/// `None` for text that is not TOML.
#[must_use]
pub fn read(file: &str, text: &str) -> Option<SceneFacts> {
    let document = text.parse::<toml::Table>().ok()?;
    let tree = Tree::read(&document)?;
    let places = row_places(text);
    let nodes = tree
        .nodes
        .iter()
        .enumerate()
        .map(|(at, node)| {
            let text_of = |row: &toml::Value, key: &str| -> String {
                match row.get(key) {
                    Some(toml::Value::String(s)) => s.clone(),
                    Some(toml::Value::Boolean(b)) => b.to_string(),
                    Some(other) => other.to_string(),
                    None => String::new(),
                }
            };
            let rows = node
                .get(crate::vocabulary::keys::BINDINGS)
                .and_then(|b| b.get(keys::ROWS))
                .and_then(toml::Value::as_array)
                .map(|rows| {
                    rows.iter()
                        .enumerate()
                        .map(|(index, row)| {
                            let (line, column) = places
                                .iter()
                                .find(|(n, r, ..)| *n == at && *r == index)
                                .map_or((0, 0), |(_, _, line, column)| (*line, *column));
                            RowFacts {
                                event: text_of(row, crate::vocabulary::keys::EVENT),
                                action: match text_of(row, crate::vocabulary::keys::ACTION) {
                                    action if action.is_empty() => {
                                        crate::bindings::Action::Call.word().to_string()
                                    }
                                    action => action,
                                },
                                target: text_of(row, crate::vocabulary::words::TARGET),
                                value: text_of(row, keys::VALUE),
                                from: text_of(row, keys::FROM),
                                line,
                                column,
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();
            NodeFacts {
                name: tree.name(at).to_string(),
                script: attachment(node).map(|(script, _)| script),
                parent: tree.parents[at],
                instance: node
                    .get(keys::INSTANCE)
                    .and_then(toml::Value::as_str)
                    .map(str::to_string),
                inside: !tree.inside[at].is_empty(),
                unique: node
                    .get(keys::UNIQUE)
                    .and_then(toml::Value::as_bool)
                    .unwrap_or(false),
                rows,
            }
        })
        .collect();
    Some(SceneFacts {
        file: file.to_string(),
        nodes,
    })
}

/// For each row: its node's place, its own among the node's rows, and the
/// line and column, from 1, its `event` is written at.
fn row_places(text: &str) -> Vec<(usize, usize, usize, usize)> {
    let mut out = Vec::new();
    let Ok(doc) = text.parse::<toml_edit::Document<String>>() else {
        return out;
    };
    let Some(nodes) = doc
        .as_table()
        .get(keys::NODES)
        .and_then(toml_edit::Item::as_array_of_tables)
    else {
        return out;
    };
    for (at, node) in nodes.iter().enumerate() {
        let Some(bindings) = node.get(crate::vocabulary::keys::BINDINGS) else {
            continue;
        };
        let rows = bindings
            .as_table_like()
            .and_then(|table| table.get(keys::ROWS));
        let spans: Vec<Option<std::ops::Range<usize>>> = match rows {
            Some(toml_edit::Item::ArrayOfTables(rows)) => rows
                .iter()
                .map(|row| {
                    row.get(crate::vocabulary::keys::EVENT)
                        .and_then(toml_edit::Item::span)
                })
                .collect(),
            Some(toml_edit::Item::Value(toml_edit::Value::Array(rows))) => rows
                .iter()
                .map(|row| {
                    row.as_inline_table()
                        .and_then(|row| row.get(crate::vocabulary::keys::EVENT))
                        .and_then(toml_edit::Value::span)
                })
                .collect(),
            _ => Vec::new(),
        };
        for (index, span) in spans.into_iter().enumerate() {
            let start = span.map_or(0, |span| span.start);
            let before = &text[..start.min(text.len())];
            let line_start = before.rfind('\n').map_or(0, |found| found + 1);
            out.push((
                at,
                index,
                before.matches('\n').count() + 1,
                before[line_start..].chars().count() + 1,
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{Leads, read};

    const SCENE: &str = r#"
[[nodes]]
id = "root"
name = "Root"

[[nodes]]
id = "ear"
name = "Ear"
parent = "root"
script = { source = "ear.bs" }
bindings = { rows = [{ event = "emitted:rang", from = "../Bell" }, { event = "emitted:rang", from = "../Gone" }] }

[[nodes]]
id = "bell"
name = "Bell"
parent = "root"

[[nodes]]
id = "card"
name = "Card"
parent = "root"
instance = "card.toml"
"#;

    #[test]
    fn a_row_is_read_with_its_line_and_a_path_with_where_it_leads() {
        let facts = read("main.toml", SCENE).unwrap();
        let ear = &facts.nodes[1];
        assert_eq!(ear.script.as_deref(), Some("ear.bs"));
        assert_eq!(
            (ear.rows[0].from.as_str(), ear.rows[0].line),
            ("../Bell", 11)
        );
        assert_eq!(facts.leads(1, "../Bell"), Leads::Node(2));
        assert_eq!(facts.leads(1, "../Gone"), Leads::Missing);
        assert_eq!(facts.leads(1, "../Card/Title"), Leads::Unknown);
        assert_eq!(facts.leads(1, "../.."), Leads::Unknown);
        assert_eq!(facts.leads(1, "/Editor"), Leads::Unknown);
    }
}
