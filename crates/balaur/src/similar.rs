//! What a project writes twice: functions, scene subtrees and animation
//! clips a second copy of which drifts from the first, a fix landing in one
//! and not the other. Each family of copies is one warning, at its first.
//!
//! A match is worth a piece of its own past a size: a function of
//! `MIN_TOKENS` tokens, about four lines, and a subtree of `MIN_NODES` nodes.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

use balaur_script_bs::similar::{Function, Token, functions};

use super::Finding;

pub(crate) mod rule {
    pub(crate) const SCRIPT_SAME: &str = "script-same";
    pub(crate) const SCRIPT_NEAR: &str = "script-near";
    pub(crate) const SCENE_SUBTREE: &str = "scene-subtree";
    pub(crate) const SCENE_NEAR: &str = "scene-near";
    pub(crate) const CLIP_SAME: &str = "clip-same";
}

const MIN_TOKENS: usize = 50;
const NEAR_TOKENS: usize = 80;
const NEAR: f64 = 0.85;
const MIN_NODES: usize = 3;
const SCENE_NEAR: f64 = 0.8;
const SCENE_NEAR_NODES: usize = 8;
const SHINGLE: usize = 5;
/// A token run in more functions than this (`) ;`, `self . x`) says nothing
/// of which two are alike, and finds no candidates.
const COMMON_RUN: usize = 200;

/// What tells one copy of a node from another, not what it is built of.
const OWN: [&str; 13] = [
    ID,
    "name",
    PARENT,
    "text",
    "text_key",
    "tooltip",
    "tooltip_key",
    "icon",
    "image",
    "placeholder",
    "placeholder_key",
    "value",
    "source",
];
const ID: &str = "id";
const PARENT: &str = "parent";
const NODES: &str = "nodes";
const TYPE: &str = "type";
const ANIMATION_LIBRARY: &str = "animation_library";
const CLIPS: &str = "clips";
const TRACKS: &str = "tracks";

/// Every copy among `scripts` and `data`, each a project-relative path and
/// its text: a data file is a scene when it holds `nodes`, and an animation
/// library when its `type` says so.
pub(crate) fn findings(scripts: &[(String, String)], data: &[(String, String)]) -> Vec<Finding> {
    let mut found = script_findings(scripts);
    let documents: Vec<(&str, &str, toml::Table)> = data
        .iter()
        .filter(|(_, text)| text.contains(NODES) || text.contains(ANIMATION_LIBRARY))
        .filter_map(|(rel, text)| Some((rel.as_str(), text.as_str(), text.parse().ok()?)))
        .collect();
    found.extend(scene_findings(&documents));
    found.extend(clip_findings(&documents));
    found
}

struct Found<'a> {
    file: &'a str,
    function: Function,
}

impl Found<'_> {
    fn place(&self) -> (&str, u32) {
        (self.file, self.function.pos.line)
    }

    fn named(&self) -> String {
        let (file, line) = self.place();
        format!("{file}:{line} `{}`", self.function.name)
    }
}

fn script_findings(scripts: &[(String, String)]) -> Vec<Finding> {
    let big: Vec<Found<'_>> = scripts
        .iter()
        .flat_map(|(rel, text)| {
            functions(text)
                .unwrap_or_default()
                .into_iter()
                .filter(|f| f.shape.len() >= MIN_TOKENS)
                .map(|function| Found {
                    file: rel,
                    function,
                })
        })
        .collect();
    let mut pairs = Vec::new();
    // A list is compared word for word only: its names are all it has.
    let mut first: HashMap<(&[Token], Option<u64>), usize> = HashMap::new();
    for (at, one) in big.iter().enumerate() {
        let f = &one.function;
        let key = (f.shape.as_slice(), f.list.then_some(f.words));
        if let Some(&was) = first.get(&key) {
            pairs.push((was, at));
        } else {
            first.insert(key, at);
        }
    }
    pairs.extend(near_pairs(&big));
    let mut families = joined(big.len(), &pairs);
    let size = |family: &[usize]| family.iter().map(|&at| big[at].function.shape.len()).max();
    for family in &mut families {
        family.sort_by(|&a, &b| big[a].place().cmp(&big[b].place()));
    }
    families.sort_by_cached_key(|family| {
        let weight = size(family).unwrap_or(0) * family.len();
        (std::cmp::Reverse(weight), big[family[0]].place())
    });
    families
        .iter()
        .map(|family| {
            let head = &big[family[0]];
            let tokens = size(family).unwrap_or(0);
            let named: Vec<String> = family.iter().map(|&at| big[at].named()).collect();
            let named = named.join(", ");
            let count = family.len();
            let same_as_head =
                |test: &dyn Fn(&Function) -> bool| family.iter().all(|&at| test(&big[at].function));
            let (code, message) = if same_as_head(&|f| f.shape == head.function.shape) {
                let how = if same_as_head(&|f| f.words == head.function.words) {
                    "word for word"
                } else {
                    "names and values aside"
                };
                let message =
                    format!("{count} functions of {tokens} tokens are the same, {how}: {named}");
                (rule::SCRIPT_SAME, message)
            } else {
                let message = format!(
                    "{count} functions of up to {tokens} tokens are nearly the same: {named}"
                );
                (rule::SCRIPT_NEAR, message)
            };
            let pos = head.function.pos;
            Finding {
                code: Some(code),
                ..Finding::warning(head.file, pos.line as usize, pos.col as usize, message)
            }
        })
        .collect()
}

/// Each pair of functions of `NEAR_TOKENS` or more, lists aside, whose token runs, counted,
/// are `NEAR` alike. Candidates are the functions sharing a rare run.
fn near_pairs(big: &[Found<'_>]) -> Vec<(usize, usize)> {
    let near: Vec<usize> = (0..big.len())
        .filter(|&at| big[at].function.shape.len() >= NEAR_TOKENS && !big[at].function.list)
        .collect();
    let counted: Vec<Vec<(u64, u32)>> = near
        .iter()
        .map(|&at| runs(&big[at].function.shape))
        .collect();
    let totals: Vec<u32> = counted
        .iter()
        .map(|held| held.iter().map(|(_, n)| n).sum())
        .collect();
    let mut holders: HashMap<u64, Vec<usize>> = HashMap::new();
    for (at, held) in counted.iter().enumerate() {
        for (run, _) in held {
            holders.entry(*run).or_default().push(at);
        }
    }
    let mut pairs = Vec::new();
    let mut seen = vec![usize::MAX; near.len()];
    for (a, held) in counted.iter().enumerate() {
        for (run, _) in held {
            let holding = &holders[run];
            if holding.len() > COMMON_RUN {
                continue;
            }
            for &b in holding.iter().filter(|&&b| b > a) {
                if seen[b] == a {
                    continue;
                }
                seen[b] = a;
                let (shape_a, shape_b) =
                    (&big[near[a]].function.shape, &big[near[b]].function.shape);
                // Shared runs are at most the shorter's: lengths further apart
                // than `NEAR` allows cannot be near.
                let (shorter, longer) = if shape_a.len() < shape_b.len() {
                    (shape_a.len(), shape_b.len())
                } else {
                    (shape_b.len(), shape_a.len())
                };
                if shape_a == shape_b || (shorter as f64) < NEAR * longer as f64 {
                    continue;
                }
                let both = shared(held, &counted[b]);
                let either = totals[a] + totals[b] - both;
                if f64::from(both) >= NEAR * f64::from(either) {
                    pairs.push((near[a], near[b]));
                }
            }
        }
    }
    pairs
}

/// Each run of `SHINGLE` tokens in `shape` and how many times it is there,
/// sorted by run.
fn runs(shape: &[Token]) -> Vec<(u64, u32)> {
    let mut counts: BTreeMap<u64, u32> = BTreeMap::new();
    for window in shape.windows(SHINGLE) {
        let run = window.iter().fold(0u64, |packed, &token| {
            packed << Token::BITS | u64::from(token)
        });
        *counts.entry(run).or_default() += 1;
    }
    counts.into_iter().collect()
}

/// The runs two sorted counts share, each counted the fewer times.
fn shared<T: Ord + Copy>(a: &[(T, u32)], b: &[(T, u32)]) -> u32 {
    let (mut i, mut j, mut both) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        match a[i].0.cmp(&b[j].0) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                both += a[i].1.min(b[j].1);
                i += 1;
                j += 1;
            }
        }
    }
    both
}

/// The groups of `0..count` that `pairs` join, of two or more each.
fn joined(count: usize, pairs: &[(usize, usize)]) -> Vec<Vec<usize>> {
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    let mut parent: Vec<usize> = (0..count).collect();
    for &(a, b) in pairs {
        let (a, b) = (find(&mut parent, a), find(&mut parent, b));
        parent[a] = b;
    }
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for x in 0..count {
        groups.entry(find(&mut parent, x)).or_default().push(x);
    }
    groups.into_values().filter(|g| g.len() > 1).collect()
}

/// `value` spelled one way whatever the order of its keys, with the keys of
/// `own` left out at every depth when `own` holds any.
fn canonical(value: &toml::Value, own: &[&str], out: &mut String) {
    match value {
        toml::Value::Table(table) => {
            let mut keys: Vec<&String> = table
                .keys()
                .filter(|k| !own.contains(&k.as_str()))
                .collect();
            keys.sort();
            out.push('{');
            for key in keys {
                let _ = write!(out, "{key:?}:");
                canonical(&table[key], own, out);
                out.push(',');
            }
            out.push('}');
        }
        toml::Value::Array(items) => {
            out.push('[');
            for item in items {
                canonical(item, own, out);
                out.push(',');
            }
            out.push(']');
        }
        toml::Value::String(text) => {
            let _ = write!(out, "{text:?}");
        }
        other => out.push_str(&other.to_string()),
    }
}

fn look_of(node: &toml::Value) -> String {
    let mut out = String::new();
    canonical(node, &OWN, &mut out);
    out
}

/// One subtree's place: its scene, its node's id, its size.
struct Subtree<'a> {
    file: &'a str,
    text: &'a str,
    id: &'a str,
    size: usize,
}

/// Each scene's subtrees by their shape, a node's look and its children's
/// shapes in order, interned as small numbers.
#[derive(Default)]
struct Shapes<'a> {
    numbers: HashMap<(usize, Vec<usize>), usize>,
    looks: HashMap<String, usize>,
    places: BTreeMap<usize, Vec<Subtree<'a>>>,
    /// The shape of each node's parent, by scene and node.
    parents: HashMap<(&'a str, &'a str), usize>,
}

impl<'a> Shapes<'a> {
    fn look(&mut self, node: &toml::Value) -> usize {
        let next = self.looks.len();
        *self.looks.entry(look_of(node)).or_insert(next)
    }

    /// Adds the subtrees of one scene's `nodes`, and answers each node's look.
    fn add_scene(&mut self, file: &'a str, text: &'a str, nodes: &'a [toml::Value]) -> Vec<usize> {
        let ids: Vec<Option<&str>> = nodes
            .iter()
            .map(|n| n.get(ID).and_then(toml::Value::as_str))
            .collect();
        let known: BTreeSet<&str> = ids.iter().flatten().copied().collect();
        let parents: Vec<Option<&str>> = nodes
            .iter()
            .map(|n| {
                n.get(PARENT)
                    .and_then(toml::Value::as_str)
                    .filter(|p| known.contains(p))
            })
            .collect();
        let mut kids: HashMap<&str, Vec<usize>> = HashMap::new();
        for (at, up) in parents.iter().enumerate() {
            if let Some(up) = up {
                kids.entry(up).or_default().push(at);
            }
        }
        let scene = Scene {
            ids: &ids,
            kids: &kids,
            looks: nodes.iter().map(|n| self.look(n)).collect(),
        };
        let mut made = HashMap::new();
        for at in 0..nodes.len() {
            self.shape(&scene, at, &mut made, &mut HashSet::new());
        }
        for (at, id) in ids.iter().enumerate() {
            let Some(id) = *id else {
                continue;
            };
            let (shape, size) = made[id];
            if size >= MIN_NODES {
                let place = Subtree {
                    file,
                    text,
                    id,
                    size,
                };
                self.places.entry(shape).or_default().push(place);
            }
            if let Some(up) = parents[at] {
                self.parents.insert((file, id), made[up].0);
            }
        }
        scene.looks
    }

    /// The shape of node `at` and its size, each node's kept in `made`.
    fn shape(
        &mut self,
        scene: &Scene<'a, '_>,
        at: usize,
        made: &mut HashMap<&'a str, (usize, usize)>,
        open: &mut HashSet<&'a str>,
    ) -> (usize, usize) {
        let id = scene.ids[at];
        if let Some(done) = id.and_then(|id| made.get(id)) {
            return *done;
        }
        let mut inner = Vec::new();
        let mut size = 1;
        if let Some(id) = id
            && open.insert(id)
        {
            for &kid in scene.kids.get(id).into_iter().flatten() {
                let (shape, kid_size) = self.shape(scene, kid, made, open);
                inner.push(shape);
                size += kid_size;
            }
            open.remove(id);
        }
        let next = self.numbers.len();
        let shape = *self.numbers.entry((scene.looks[at], inner)).or_insert(next);
        if let Some(id) = id {
            made.insert(id, (shape, size));
        }
        (shape, size)
    }
}

/// One scene's nodes, by their place in its `nodes`.
struct Scene<'a, 'b> {
    ids: &'b [Option<&'a str>],
    kids: &'b HashMap<&'a str, Vec<usize>>,
    looks: Vec<usize>,
}

fn scene_findings(documents: &[(&str, &str, toml::Table)]) -> Vec<Finding> {
    let mut shapes = Shapes::default();
    let mut per_scene: Vec<(&str, Vec<(usize, u32)>)> = Vec::new();
    for (file, text, document) in documents {
        let Some(nodes) = document.get(NODES).and_then(toml::Value::as_array) else {
            continue;
        };
        if nodes.is_empty() {
            continue;
        }
        let mut counts: BTreeMap<usize, u32> = BTreeMap::new();
        for look in shapes.add_scene(file, text, nodes) {
            *counts.entry(look).or_default() += 1;
        }
        per_scene.push((file, counts.into_iter().collect()));
    }
    let mut found = subtree_findings(&shapes);
    found.extend(near_scenes(&per_scene));
    found
}

fn subtree_findings(shapes: &Shapes<'_>) -> Vec<Finding> {
    let mut repeated: Vec<(&usize, &Vec<Subtree<'_>>)> = shapes
        .places
        .iter()
        .filter(|(_, places)| places.len() > 1)
        .collect();
    repeated.sort_by_key(|(_, places)| {
        (
            std::cmp::Reverse(places[0].size * places.len()),
            places[0].file,
        )
    });
    let mut found = Vec::new();
    for (_, places) in &repeated {
        // Said once, at the biggest subtree repeated in the same places.
        let ups: HashSet<Option<&usize>> = places
            .iter()
            .map(|p| shapes.parents.get(&(p.file, p.id)))
            .collect();
        // order: read only where the set holds one.
        if let [Some(up)] = ups.into_iter().collect::<Vec<_>>()[..]
            && shapes
                .places
                .get(up)
                .is_some_and(|above| above.len() == places.len())
        {
            continue;
        }
        let head = &places[0];
        let named: Vec<String> = places
            .iter()
            .map(|p| format!("{}#{}", p.file, p.id))
            .collect();
        let message = format!(
            "{} copies of the same {} nodes: {}",
            places.len(),
            head.size,
            named.join(", ")
        );
        found.push(Finding {
            code: Some(rule::SCENE_SUBTREE),
            ..Finding::warning(head.file, line_of_id(head.text, head.id), 1, message)
        });
    }
    found
}

/// The line that writes `id = "<id>"`, from 1; 0 when none does.
fn line_of_id(text: &str, id: &str) -> usize {
    let written = format!("{ID} = \"{id}\"");
    text.lines()
        .position(|line| {
            line.match_indices(&written).any(|(at, _)| {
                !line[..at]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_alphanumeric() || c == '_')
            })
        })
        .map_or(0, |at| at + 1)
}

/// A scene's node looks, each with how many nodes have it, sorted.
type Looks = [(usize, u32)];

/// Each two scenes of `SCENE_NEAR_NODES` nodes or more whose nodes' looks,
/// counted, are `SCENE_NEAR` alike.
fn near_scenes(per_scene: &[(&str, Vec<(usize, u32)>)]) -> Vec<Finding> {
    let sized: Vec<(&str, &Looks, u32)> = per_scene
        .iter()
        .map(|(file, counts)| {
            (
                *file,
                counts.as_slice(),
                counts.iter().map(|(_, n)| n).sum(),
            )
        })
        .filter(|&(_, _, total)| total as usize >= SCENE_NEAR_NODES)
        .collect();
    let mut found = Vec::new();
    for (i, &(a, counts_a, total_a)) in sized.iter().enumerate() {
        for &(b, counts_b, total_b) in &sized[i + 1..] {
            if f64::from(total_a.min(total_b)) < SCENE_NEAR * f64::from(total_a.max(total_b)) {
                continue;
            }
            let both = shared(counts_a, counts_b);
            let either = total_a + total_b - both;
            if f64::from(both) >= SCENE_NEAR * f64::from(either) {
                let share = (f64::from(both) * 100.0 / f64::from(either)).round();
                let message = format!("{both} of {either} nodes are the same as {b}'s ({share}%)");
                found.push(Finding {
                    code: Some(rule::SCENE_NEAR),
                    ..Finding::warning(a, 0, 0, message)
                });
            }
        }
    }
    found
}

/// Each set of animation libraries holding the same clips, tracks and keys
/// alike: one finding for every clip they share.
fn clip_findings(documents: &[(&str, &str, toml::Table)]) -> Vec<Finding> {
    let mut clips: BTreeMap<String, Vec<(&str, &str)>> = BTreeMap::new();
    for (file, _, document) in documents {
        if document.get(TYPE).and_then(toml::Value::as_str) != Some(ANIMATION_LIBRARY) {
            continue;
        }
        let Some(table) = document.get(CLIPS).and_then(toml::Value::as_table) else {
            continue;
        };
        for (name, clip) in table {
            let tracked = clip
                .get(TRACKS)
                .and_then(toml::Value::as_array)
                .is_some_and(|tracks| !tracks.is_empty());
            if tracked {
                let mut key = String::new();
                canonical(clip, &[], &mut key);
                clips.entry(key).or_default().push((file, name));
            }
        }
    }
    let mut by_files: BTreeMap<Vec<&str>, Vec<&str>> = BTreeMap::new();
    for places in clips.values() {
        let mut files: Vec<&str> = places.iter().map(|(file, _)| *file).collect();
        files.sort_unstable();
        files.dedup();
        if files.len() > 1 {
            by_files.entry(files).or_default().push(places[0].1);
        }
    }
    by_files
        .into_iter()
        .map(|(files, mut names)| {
            names.sort_unstable();
            let message = format!(
                "{} clips ({}) are the same in {}",
                names.len(),
                names.join(", "),
                files.join(", ")
            );
            Finding {
                code: Some(rule::CLIP_SAME),
                ..Finding::warning(files[0], 0, 0, message)
            }
        })
        .collect()
}
