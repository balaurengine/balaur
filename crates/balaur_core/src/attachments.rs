//! Which scripts a project's scenes attach, and what the nodes attaching them
//! carry.
//!
//! The checker's view of a project: a script a scene names is a compile root,
//! and the components beside it are what a handle call on `this.node` can
//! resolve against. One walk answers both, so the two cannot disagree.

use std::collections::{BTreeMap, BTreeSet};

use crate::project::SceneNode;

mod scene_rows;
use crate::vocabulary::keys;
use crate::vocabulary::words;
pub use scene_rows::{
    Leads, NodeFacts, RowFacts, SceneFacts, read as read_scene_facts, scene_facts,
};

/// Every script a project's scenes attach, with the components the nodes
/// attaching it carry.
///
/// One walk rather than two: the checker wants the components beside a
/// script and the tools that only want the paths read the keys. A scene that
/// will not parse is skipped — it is the scene loader's error to report, not
/// the checker's — and so is a directory carrying a `project.toml` of its
/// own, which is another project rather than a part of this one.
///
/// A node's components are the keys its table holds that no scene field
/// claims, which is exactly what the loader dispatches to component handlers;
/// whether a name is registered is the caller's question, not this walk's.
/// The set is the union over every node attaching that script, so a call is
/// answered by any node that could receive it. `None` is a node this walk
/// could not read: unknown rather than none, so nothing concludes the node
/// carries nothing.
#[must_use]
pub fn scene_attachments(
    project_root: &std::path::Path,
) -> BTreeMap<String, Option<BTreeSet<String>>> {
    let mut out: BTreeMap<String, Option<BTreeSet<String>>> = BTreeMap::new();
    for (_, document) in scenes(project_root) {
        let Some(nodes) = document.get(keys::NODES).and_then(toml::Value::as_array) else {
            continue;
        };
        for node in nodes {
            let Some((script, carried)) = attachment(node) else {
                continue;
            };
            let entry = out.entry(script).or_insert_with(|| Some(BTreeSet::new()));
            match (entry.as_mut(), carried) {
                (Some(known), Some(more)) => known.extend(more),
                _ => *entry = None,
            }
        }
    }
    out
}

/// The nodes under one that attaches a script, in one scene file: each by its
/// path of names from that node, `Body/Title`, and by the `%Name` paths that
/// reach it, with prefab instances built in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoundSubtree {
    pub scene: String,
    pub paths: BTreeSet<String>,
    /// The names `%Name` finds from the node: its file's unique nodes.
    /// `None` for a node that instances a prefab, whose own names it reads.
    pub uniques: Option<BTreeSet<String>>,
}

/// For each script the project's scenes attach, the nodes under each node
/// that attaches it. A script some node attaches where this walk cannot read
/// the tree, a parent it cannot place or a prefab it cannot open, maps to
/// `None`: unknown, so nothing concludes a path is missing.
#[must_use]
pub fn bound_subtrees(
    project_root: &std::path::Path,
) -> BTreeMap<String, Option<Vec<BoundSubtree>>> {
    let mut prefabs = BTreeMap::new();
    let mut out: BTreeMap<String, Option<Vec<BoundSubtree>>> = BTreeMap::new();
    for (path, document) in scenes(project_root) {
        let scene = path
            .strip_prefix(project_root)
            .map(|inside| inside.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        let Some(tree) = Tree::read(&document) else {
            continue;
        };
        for (at, node) in tree.nodes.iter().enumerate() {
            let Some((script, _)) = attachment(node) else {
                continue;
            };
            let own_names = node.get(keys::INSTANCE).is_none();
            let under = tree
                .under(at, project_root, &mut prefabs, 0)
                .map(|mut paths| {
                    if own_names {
                        paths.extend(tree.unique_paths(project_root, &mut prefabs));
                    }
                    paths
                });
            let entry = out.entry(script).or_insert_with(|| Some(vec![]));
            match (entry.as_mut(), under) {
                (Some(bound), Some(paths)) => bound.push(BoundSubtree {
                    scene: scene.clone(),
                    paths,
                    uniques: own_names.then(|| tree.uniques()),
                }),
                _ => *entry = None,
            }
        }
    }
    out
}

/// A prefab inside a prefab this deep is taken for a loop.
const PREFAB_DEPTH: usize = 16;

/// One scene file's nodes, each with its parent's index and, for a node placed
/// inside an instance, the path from that instance to its parent.
pub(crate) struct Tree<'a> {
    nodes: &'a [toml::Value],
    parents: Vec<Option<usize>>,
    inside: Vec<String>,
}

impl<'a> Tree<'a> {
    pub(crate) fn read(document: &'a toml::Table) -> Option<Self> {
        let nodes = document.get(keys::NODES)?.as_array()?;
        let text = |node: &toml::Value, key: &str| {
            node.get(key)
                .and_then(toml::Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        let ids: Vec<String> = nodes.iter().map(|node| text(node, keys::ID)).collect();
        let names: Vec<String> = nodes.iter().map(|node| text(node, keys::NAME)).collect();
        let mut parents: Vec<Option<Option<usize>>> = vec![None; nodes.len()];
        let mut inside = vec![String::new(); nodes.len()];
        // A parent is an id, else a path of names from the scene's root.
        for (at, node) in nodes.iter().enumerate() {
            let parent = text(node, keys::PARENT);
            if parent.is_empty() {
                parents[at] = Some(None);
            } else if let Some(found) = ids.iter().position(|id| !id.is_empty() && *id == parent) {
                parents[at] = Some(Some(found));
            }
        }
        for _ in 0..nodes.len() {
            for (at, node) in nodes.iter().enumerate() {
                if parents[at].is_some() {
                    continue;
                }
                let parent = text(node, keys::PARENT);
                let names_in: Vec<&str> = parent.split('/').collect();
                let mut place = None;
                let mut found = true;
                for (step, name) in names_in.iter().enumerate() {
                    // `%Name` is the file's unique node so named, wherever it stands.
                    let child = match name.strip_prefix('%') {
                        Some(bare) => (0..nodes.len()).find(|&other| {
                            names[other] == bare
                                && parents[other].is_some()
                                && nodes[other]
                                    .get(keys::UNIQUE)
                                    .and_then(toml::Value::as_bool)
                                    .unwrap_or(false)
                        }),
                        None => (0..nodes.len())
                            .find(|&other| names[other] == *name && parents[other] == Some(place)),
                    };
                    if let Some(child) = child {
                        place = Some(child);
                        continue;
                    }
                    // The rest of the path runs inside the prefab this node instances.
                    match place {
                        Some(host) if nodes[host].get(keys::INSTANCE).is_some() => {
                            inside[at] = names_in[step..].join("/");
                        }
                        _ => found = false,
                    }
                    break;
                }
                if found {
                    parents[at] = Some(place);
                }
            }
        }
        Some(Self {
            nodes,
            parents: parents.into_iter().collect::<Option<Vec<_>>>()?,
            inside,
        })
    }

    pub(crate) fn name(&self, at: usize) -> &str {
        self.nodes[at]
            .get(keys::NAME)
            .and_then(toml::Value::as_str)
            .unwrap_or_default()
    }

    /// The names of the file's nodes marked `unique = true`.
    fn uniques(&self) -> BTreeSet<String> {
        (0..self.nodes.len())
            .filter(|&at| self.unique(at))
            .map(|at| self.name(at).to_string())
            .collect()
    }

    fn unique(&self, at: usize) -> bool {
        self.nodes[at]
            .get(keys::UNIQUE)
            .and_then(toml::Value::as_bool)
            .unwrap_or(false)
    }

    /// Every unique node of the file as `%Name` finds it from any of the
    /// file's nodes, and what stands under it where that can be read.
    fn unique_paths(
        &self,
        project_root: &std::path::Path,
        prefabs: &mut BTreeMap<String, Option<BTreeSet<String>>>,
    ) -> BTreeSet<String> {
        let mut paths = BTreeSet::new();
        for at in (0..self.nodes.len()).filter(|&at| self.unique(at)) {
            let name = format!("%{}", self.name(at));
            for inside in self.under(at, project_root, prefabs, 0).unwrap_or_default() {
                paths.insert(joined(&name, &inside));
            }
            paths.insert(name);
        }
        paths
    }

    /// The paths of the nodes under `at`, from it, each as every spelling
    /// reaches it: by names, and from a unique node on as `%Name`
    /// (`%Title`, `%Card/Body`), into a prefab by its own (`%Card/%Inner`).
    /// `at` reads this file's unique names unless it instances a prefab.
    fn under(
        &self,
        at: usize,
        project_root: &std::path::Path,
        prefabs: &mut BTreeMap<String, Option<BTreeSet<String>>>,
        depth: usize,
    ) -> Option<BTreeSet<String>> {
        let own_names = self.nodes[at].get(keys::INSTANCE).is_none();
        let mut paths = BTreeSet::new();
        let mut todo = vec![(at, vec![String::new()])];
        while let Some((node, spellings)) = todo.pop() {
            if let Some(prefab) = self.nodes[node]
                .get(keys::INSTANCE)
                .and_then(toml::Value::as_str)
            {
                for inside in prefab_paths(prefab, project_root, prefabs, depth)? {
                    for path in &spellings {
                        paths.insert(joined(path, &inside));
                    }
                }
            }
            for child in (0..self.nodes.len()).filter(|&child| self.parents[child] == Some(node)) {
                let mut child_spellings: Vec<String> = spellings
                    .iter()
                    .map(|path| joined(&joined(path, &self.inside[child]), self.name(child)))
                    .collect();
                if own_names && self.unique(child) {
                    child_spellings.push(format!("%{}", self.name(child)));
                }
                paths.extend(child_spellings.iter().cloned());
                todo.push((child, child_spellings));
            }
        }
        Some(paths)
    }
}

fn joined(path: &str, name: &str) -> String {
    if path.is_empty() || name.is_empty() {
        format!("{path}{name}")
    } else {
        format!("{path}/{name}")
    }
}

/// The nodes a prefab puts under the node that instances it: its one root's.
fn prefab_paths(
    prefab: &str,
    project_root: &std::path::Path,
    prefabs: &mut BTreeMap<String, Option<BTreeSet<String>>>,
    depth: usize,
) -> Option<BTreeSet<String>> {
    if let Some(known) = prefabs.get(prefab) {
        return known.clone();
    }
    let paths = read_prefab(prefab, project_root, prefabs, depth);
    prefabs.insert(prefab.to_string(), paths.clone());
    paths
}

fn read_prefab(
    prefab: &str,
    project_root: &std::path::Path,
    prefabs: &mut BTreeMap<String, Option<BTreeSet<String>>>,
    depth: usize,
) -> Option<BTreeSet<String>> {
    if depth > PREFAB_DEPTH {
        return None;
    }
    let bytes = crate::files::default_backend()
        .read(&project_root.join(prefab))
        .ok()?;
    let document = String::from_utf8(bytes).ok()?.parse::<toml::Table>().ok()?;
    let tree = Tree::read(&document)?;
    let mut roots = (0..tree.nodes.len()).filter(|&at| tree.parents[at].is_none());
    let (Some(root), None) = (roots.next(), roots.next()) else {
        return None;
    };
    tree.under(root, project_root, prefabs, depth + 1)
}

/// Every scene file of a project, as its path from the root with `/` between
/// its folders, sorted: the files [`scene_attachments`] reads.
#[must_use]
pub fn scene_files(project_root: &std::path::Path) -> Vec<String> {
    let mut out: Vec<String> = scenes(project_root)
        .into_iter()
        .filter_map(|(path, _)| {
            let inside = path.strip_prefix(project_root).ok()?;
            let folders: Vec<_> = inside
                .components()
                .map(|part| part.as_os_str().to_string_lossy())
                .collect();
            Some(folders.join("/"))
        })
        .collect();
    out.sort();
    out
}

/// Each `.toml` under a project that parses and holds a `nodes` array, which
/// is what makes a file a scene, with its document.
fn scenes(project_root: &std::path::Path) -> Vec<(std::path::PathBuf, toml::Table)> {
    let mut out = Vec::new();
    let fs = crate::files::default_backend();
    let mut folders = crate::files::Folders::new(&*fs, project_root);
    let mut dirs = vec![project_root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for (name, is_dir) in fs.list(&dir) {
            let path = dir.join(&name);
            if is_dir {
                // A directory holding a manifest is another project: its
                // scenes name scripts from its own root, checked from there.
                if !name.starts_with('.')
                    && folders.enters(&path)
                    && fs.read(&path.join("project.toml")).is_err()
                {
                    dirs.push(path);
                }
                continue;
            }
            if path.extension().and_then(|e| e.to_str()) != Some(words::modules::TOML) {
                continue;
            }
            let Ok(bytes) = fs.read(&path) else {
                continue;
            };
            let Ok(text) = String::from_utf8(bytes) else {
                continue;
            };
            let Ok(document) = text.parse::<toml::Table>() else {
                continue;
            };
            if document.get(keys::NODES).is_some_and(toml::Value::is_array) {
                out.push((path, document));
            }
        }
    }
    out
}

/// The script one scene node attaches, and the components beside it.
///
/// The node is read as the loader reads it, so the components are whatever
/// `SceneNode` did not claim as a field of its own and nothing here holds a
/// second list of those names. A node the loader would reject still reports
/// its script — it is a root the checker should compile — with its components
/// unknown.
fn attachment(node: &toml::Value) -> Option<(String, Option<Vec<String>>)> {
    if let Ok(parsed) = node.clone().try_into::<SceneNode>() {
        let source = parsed.script.as_ref()?.source();
        if source.is_empty() {
            return None;
        }
        return Some((source.to_string(), Some(parsed.extra.into_keys().collect())));
    }
    // `script` is a table whose `source` is the path.
    let script = match node.get(keys::SCRIPT) {
        Some(toml::Value::Table(table)) => table.get(keys::SOURCE)?.as_str()?.to_string(),
        _ => return None,
    };
    (!script.is_empty()).then_some((script, None))
}

#[cfg(test)]
mod tests {
    use super::{BoundSubtree, bound_subtrees};

    #[test]
    fn a_bound_subtree_holds_the_children_and_what_prefabs_put_under_them() {
        let project = tempfile::tempdir().unwrap();
        let fs = crate::files::default_backend();
        let write = |path: &str, text: &str| {
            let path = project.path().join(path);
            fs.mkdir(path.parent().unwrap()).unwrap();
            fs.write(&path, text.as_bytes()).unwrap();
        };
        write(
            "prefabs/ship.toml",
            "[[nodes]]\nname = \"Ship\"\n\n[[nodes]]\nname = \"sail\"\nparent = \"Ship\"\nunique = true\n",
        );
        write(
            "panel.toml",
            r#"[[nodes]]
id = "root"
name = "Panel"
script = { source = "scripts/panel.bs" }

[[nodes]]
name = "hud"
parent = "root"
script = { source = "scripts/hud.bs" }

[[nodes]]
name = "label"
parent = "Panel/hud"
unique = true

[[nodes]]
name = "ship"
parent = "root"
unique = true
instance = "prefabs/ship.toml"

[[nodes]]
name = "flag"
parent = "Panel/ship/sail"

[[nodes]]
name = "mast"
parent = "Panel/%ship/sail"
"#,
        );
        write(
            "lost.toml",
            r#"[[nodes]]
name = "Lost"
script = { source = "scripts/lost.bs" }
instance = "prefabs/missing.toml"
"#,
        );
        let bound = bound_subtrees(project.path());
        // A unique node by `%Name`, and a prefab's by its own from its root.
        let paths = [
            "hud",
            "hud/label",
            "%label",
            "ship",
            "%ship",
            "ship/sail",
            "ship/%sail",
            "%ship/sail",
            "%ship/%sail",
            "ship/sail/flag",
            "%ship/sail/flag",
            "ship/sail/mast",
            "%ship/sail/mast",
        ];
        assert_eq!(
            bound["scripts/panel.bs"],
            Some(vec![BoundSubtree {
                scene: "panel.toml".into(),
                paths: paths.into_iter().map(String::from).collect(),
                uniques: Some(["label".to_string(), "ship".to_string()].into()),
            }])
        );
        // A node below the root reaches the file's unique nodes by name.
        let hud = [
            "label",
            "%label",
            "%ship",
            "%ship/sail",
            "%ship/%sail",
            "%ship/sail/flag",
            "%ship/sail/mast",
        ];
        assert_eq!(
            bound["scripts/hud.bs"]
                .as_ref()
                .map(|bound| &bound[0].paths),
            Some(&hud.into_iter().map(String::from).collect())
        );
        assert_eq!(bound["scripts/lost.bs"], None);
    }
}
