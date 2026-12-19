//! The simulation digest: one number per tick, so divergence is findable.
//!
//! Determinism is a claim until two runs are compared, and comparing whole
//! worlds is impractical. [`entries`] hashes the simulation in labelled
//! slices, [`digest`] folds them to 64 bits, and [`first_divergence`] names
//! the slice two runs disagree on. That is what turns "the replay desynced"
//! into "tick 4213, `n_ball_7/body2d`".

use std::fmt;

use balaur_script::{NodeId, Value};
use hecs::Entity;

use crate::components::{ComponentRegistry, StableId};
use crate::engine::Engine;
use crate::scene::{Appearance, Name, Parent, Tags, Transform};
use crate::vocabulary::words;

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// FNV-1a over the canonical byte form of simulation state.
///
/// Integer-only, so the fold is identical on every platform. Floats enter as
/// `to_bits`: a digest that compared them numerically would call two runs
/// equal when they had already drifted by an ulp.
#[derive(Clone, Copy)]
pub struct Hasher(u64);

impl Default for Hasher {
    fn default() -> Self {
        Self::new()
    }
}

impl Hasher {
    pub const fn new() -> Self {
        Self(FNV_OFFSET)
    }

    pub fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(FNV_PRIME);
        }
    }

    pub fn write_u64(&mut self, v: u64) {
        self.write(&v.to_le_bytes());
    }

    pub fn write_f32(&mut self, v: f32) {
        self.write(&v.to_bits().to_le_bytes());
    }

    pub fn write_f64(&mut self, v: f64) {
        self.write(&v.to_bits().to_le_bytes());
    }

    /// Terminated, so `("ab", "c")` and `("a", "bc")` do not collide.
    pub fn write_str(&mut self, s: &str) {
        self.write(s.as_bytes());
        self.write(&[0]);
    }

    pub const fn finish(self) -> Digest {
        Digest(self.0)
    }
}

/// A hash of simulation state: one tick's, or one slice of one tick's.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Digest(pub u64);

impl fmt::Display for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:016x}", self.0)
    }
}

impl fmt::Debug for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self}")
    }
}

/// One labelled slice of simulation state.
///
/// The label is a node's stable id where it has one, so it survives the
/// rename and reparent that would move a path — the whole reason a
/// divergence report can name the same node on two machines.
pub struct Entry {
    pub label: String,
    pub digest: Digest,
}

/// Extra state a plugin folds in, in registration order.
pub type DigestFn = Box<dyn Fn(&Engine, &mut Vec<Entry>)>;

/// One plugin's extra state, and who compares it.
pub struct DigestSource {
    pub name: String,
    pub hash: DigestFn,
    /// Whether two machines playing one match hold the same: false for state
    /// each keeps on its own frames, which only two runs of one recording
    /// agree on.
    pub peers: bool,
}

/// What plugins contribute beyond components.
///
/// A component's `get` reports what a scene author set, not everything a
/// step computes: `body` reports its kind and nothing about velocity, so
/// physics contributes that here.
#[derive(Default)]
pub struct DigestRegistry(pub Vec<DigestSource>);

/// The entities a digest covers, or `None` when it covers every node.
///
/// The node walk below reads `debug_scope` itself; this is for the sources a
/// plugin registers, which walk their own state and would otherwise report
/// nodes the run does not contain. Inside an editor that means the editor's
/// own interface, whose docks animate on their own schedule.
#[must_use]
pub fn scope_of(eng: &Engine) -> Option<std::collections::HashSet<Entity>> {
    let scope = eng.debug_scope();
    let world = eng.world();
    let (nodes, skipped) = covered(&world, scope.unwrap_or_else(|| eng.root()));
    if scope.is_none() && !skipped {
        return None;
    }
    Some(nodes.into_iter().collect())
}

/// The tag that keeps a node, and everything under it, out of the digest: a
/// camera or a HUD that differs from machine to machine on purpose.
pub const TAG_LOCAL: &str = "local";

/// Every node under `top` but a subtree tagged [`TAG_LOCAL`]: what a digest
/// hashes and a snapshot keeps. A local node is this machine's alone.
#[must_use]
pub fn shared_nodes(world: &hecs::World, top: Entity) -> Vec<Entity> {
    covered(world, top).0
}

/// `top` and every node under it but a subtree tagged [`TAG_LOCAL`], in
/// `crate::scene::collect_subtree`'s order; and whether anything was left out.
fn covered(world: &hecs::World, top: Entity) -> (Vec<Entity>, bool) {
    let mut out = Vec::new();
    let mut skipped = false;
    let mut stack = vec![top];
    while let Some(node) = stack.pop() {
        let local = world
            .get::<&Tags>(node)
            .is_ok_and(|tags| tags.0.iter().any(|tag| tag == TAG_LOCAL));
        if local {
            skipped = true;
            continue;
        }
        out.push(node);
        if let Ok(children) = world.get::<&crate::scene::Children>(node) {
            stack.extend(children.0.iter().copied());
        }
    }
    (out, skipped)
}

/// Hash the simulation in labelled slices, in scene-tree order.
///
/// Tree order rather than sorted-by-id: two runs that agree have the same
/// tree, and a reparent is itself simulation state worth catching.
pub fn entries(eng: &Engine) -> Vec<Entry> {
    collect(eng, |_| true)
}

/// [`entries`], with the sources `wanted` answers true for.
fn collect(eng: &Engine, wanted: impl Fn(&DigestSource) -> bool) -> Vec<Entry> {
    let mut out = Vec::new();
    let nodes: Vec<(Entity, String, Option<Transform>, Option<Appearance>)> = {
        let world = eng.world();
        // The debug scope when there is one: inside an editor the game is a
        // subtree, and the editor's own nodes are not the run being checked.
        let scope = eng.debug_scope();
        let row = |e: Entity, label: String| {
            let transform = world.get::<&Transform>(e).ok().map(|t| *t);
            let appearance = world.get::<&Appearance>(e).ok().map(|a| *a);
            (e, label, transform, appearance)
        };
        covered(&world, scope.unwrap_or_else(|| eng.root()))
            .0
            .into_iter()
            // Not the container itself: an editor makes a fresh one for every
            // run, and its generated id would differ between two runs of the
            // same game.
            .filter(|e| Some(*e) != scope)
            .map(|e| row(e, node_label(&world, e)))
            .collect()
    };

    for (entity, label, transform, appearance) in &nodes {
        if let Some(a) = appearance {
            let mut h = Hasher::new();
            h.write_u64(u64::from(a.visible));
            for channel in a.tint.to_array() {
                h.write(&channel.to_le_bytes());
            }
            // Hashed only where set, so a tree with none digests as before.
            if a.overlay != glamx::Vec4::ZERO {
                for channel in a.overlay.to_array() {
                    h.write(&channel.to_le_bytes());
                }
            }
            h.write(&a.z_index.to_le_bytes());
            h.write_u64(u64::from(a.z_as_relative));
            // The reference, not the id: ids follow load order.
            h.write_str(&a.material.reference());
            out.push(Entry {
                label: format!("{label}/appearance"),
                digest: h.finish(),
            });
        }
        if let Some(t) = transform {
            let mut h = Hasher::new();
            for v in t.trs() {
                h.write_f32(v);
            }
            h.write_f32(t.skew);
            out.push(Entry {
                label: format!("{label}/transform"),
                digest: h.finish(),
            });
        }
        if let Ok(tags) = eng.world().get::<&Tags>(*entity) {
            let mut h = Hasher::new();
            for tag in &tags.0 {
                h.write_str(tag);
            }
            out.push(Entry {
                label: format!("{label}/tags"),
                digest: h.finish(),
            });
        }
        push_components(eng, *entity, label, &mut out);
    }

    if let Some(sources) = eng.try_resource::<DigestRegistry>() {
        let sources = sources.borrow();
        for source in sources.0.iter().filter(|source| wanted(source)) {
            let start = out.len();
            (source.hash)(eng, &mut out);
            for entry in &mut out[start..] {
                entry.label = format!("{}/{}", source.name, entry.label);
            }
        }
    }

    if let Some(rng) = eng.try_resource::<crate::rng::RngState>() {
        let mut h = Hasher::new();
        h.write_u64(rng.borrow().0.state());
        out.push(Entry {
            label: String::from("rng"),
            digest: h.finish(),
        });
    }
    out
}

/// Every script's variables, one entry each, in the order scripts run: a
/// source for runs alone. Each machine of a match calls `update` on its own
/// frames, so an animation clock, or which player this is, differs between
/// two machines that agree.
pub(crate) fn push_scripts(eng: &Engine, out: &mut Vec<Entry>) {
    let Some(host) = eng.script_host() else {
        return;
    };
    let covered = scope_of(eng);
    let saved = host.save_state(&|node| {
        covered
            .as_ref()
            .is_none_or(|all| crate::entity_of(node).is_ok_and(|e| all.contains(&e)))
    });
    let world = eng.world();
    let scope = eng.debug_scope();
    for (node, state) in &saved {
        let (Ok(entity), Value::Map(fields)) = (crate::entity_of(*node), state) else {
            continue;
        };
        let label = node_label(&world, entity);
        for (name, value) in fields {
            let mut h = Hasher::new();
            hash_script_value(&mut h, &world, scope, value);
            out.push(Entry {
                label: format!("{label}/{name}"),
                digest: h.finish(),
            });
        }
    }
}

/// The whole tick, folded to one number: what two runs of one recording, or
/// of one `--fixed-tick` trace, compare.
pub fn digest(eng: &Engine) -> Digest {
    fold(&entries(eng))
}

/// The tick as two machines playing one match compare it: [`digest`] without
/// the sources each keeps on its own frames, the scripts' variables above all.
pub fn peer_digest(eng: &Engine) -> Digest {
    fold(&collect(eng, |source| source.peers))
}

/// Order-sensitive fold, so a reordered tree is a divergence too.
pub fn fold(entries: &[Entry]) -> Digest {
    let mut h = Hasher::new();
    for entry in entries {
        h.write_str(&entry.label);
        h.write_u64(entry.digest.0);
    }
    h.finish()
}

/// The first slice two runs disagree on, described for a human.
///
/// A slice present on one side only is reported as such: an entity that
/// exists on one peer and not the other is the most common desync there is.
pub fn first_divergence(a: &[Entry], b: &[Entry]) -> Option<String> {
    for (left, right) in a.iter().zip(b) {
        if left.label != right.label {
            return Some(format!(
                "{} vs {}: the trees differ in shape",
                left.label, right.label
            ));
        }
        if left.digest != right.digest {
            return Some(format!(
                "{}: {} vs {}",
                left.label, left.digest, right.digest
            ));
        }
    }
    match a.len().cmp(&b.len()) {
        std::cmp::Ordering::Greater => Some(format!("{}: missing on the right", a[b.len()].label)),
        std::cmp::Ordering::Less => Some(format!("{}: missing on the left", b[a.len()].label)),
        std::cmp::Ordering::Equal => None,
    }
}

fn push_components(eng: &Engine, entity: Entity, label: &str, out: &mut Vec<Entry>) {
    let Some(registry) = eng.try_resource::<ComponentRegistry>() else {
        return;
    };
    let registry = registry.borrow();
    // Only what the node carries. Asking all forty-eight definitions meant
    // building a whole property table for each one that answered, per node,
    // per tick, to hash what a node with three components actually has.
    let bits = crate::components::attached_of(eng, entity);
    for (index, (name, def)) in registry.iter().enumerate() {
        if !bits.has(index) {
            continue;
        }
        let Some(value) = (def.get)(eng, entity) else {
            continue;
        };
        // Readonly properties are host output — a widget's `clicked` comes
        // from the event pump — and no recording carries them.
        let mut h = Hasher::new();
        hash_value(&mut h, &crate::components::authored(&def.schema, &value));
        out.push(Entry {
            label: format!("{label}/{name}"),
            digest: h.finish(),
        });
    }
}

/// A node with no stable id can still be named the same way twice: by where
/// it sits. Bounded because a hand-edited parent chain can name itself.
const MAX_LABEL_DEPTH: usize = 64;

/// How a node is named in a divergence report: its stable id where it has
/// one, so the two peers agree on the name even after a reparent.
///
/// Without one the label is the node's path. Not its entity, which comes from
/// allocation: an editor tears its scene down and builds it again in the same
/// process, and an identical world has to hash identically across that.
pub fn node_label(world: &hecs::World, entity: Entity) -> String {
    if let Ok(id) = world.get::<&StableId>(entity) {
        return id.0.clone();
    }
    let mut parts = Vec::new();
    let mut at = Some(entity);
    while let Some(e) = at {
        if parts.len() >= MAX_LABEL_DEPTH {
            break;
        }
        parts.push(
            world
                .get::<&Name>(e)
                .map_or_else(|_| String::from(words::datatypes::NODE), |n| n.0.clone()),
        );
        at = world.get::<&Parent>(e).ok().map(|p| p.0);
    }
    parts.reverse();
    parts.join("/")
}

/// A script's value, every node in it by its label: a handle's bits come from
/// allocation.
fn hash_script_value(h: &mut Hasher, world: &hecs::World, scope: Option<Entity>, value: &Value) {
    let floats = |h: &mut Hasher, tag: &[u8], all: &[f32]| {
        h.write(tag);
        for v in all {
            h.write_f32(*v);
        }
    };
    match value {
        Value::Nil => h.write(b"0"),
        Value::Bool(b) => h.write(&[b'b', u8::from(*b)]),
        Value::Int(i) => {
            h.write(b"i");
            h.write(&i.to_le_bytes());
        }
        Value::Num(v) => {
            h.write(b"f");
            h.write_f64(*v);
        }
        Value::Str(s) => {
            h.write(b"s");
            h.write_u64(s.len() as u64);
            h.write(s.as_bytes());
        }
        Value::Bytes(bytes) => {
            h.write(b"y");
            h.write_u64(bytes.len() as u64);
            h.write(bytes);
        }
        Value::Vec2(v) => floats(h, b"2", v),
        Value::Vec3(v) => floats(h, b"3", v),
        Value::Color(v) => floats(h, b"c", v),
        Value::Transform2d(v) => floats(h, b"p", v),
        Value::Transform3d(v) => floats(h, b"q", v),
        Value::Node(bits) => {
            h.write(b"n");
            match crate::entity_of(NodeId(*bits)) {
                // Its id is made anew for every run an editor starts.
                Ok(entity) if Some(entity) == scope => h.write(b"^"),
                Ok(entity) if world.contains(entity) => h.write_str(&node_label(world, entity)),
                _ => h.write_str(""),
            }
        }
        Value::List(items) | Value::Many(items) => {
            h.write(b"l");
            h.write_u64(items.len() as u64);
            for item in items {
                hash_script_value(h, world, scope, item);
            }
        }
        Value::Map(pairs) => {
            h.write(b"m");
            h.write_u64(pairs.len() as u64);
            for (key, item) in pairs {
                h.write_str(key);
                hash_script_value(h, world, scope, item);
            }
        }
    }
}

fn hash_value(h: &mut Hasher, value: &toml::Value) {
    match value {
        toml::Value::String(s) => {
            h.write(b"s");
            h.write_str(s);
        }
        toml::Value::Integer(i) => {
            h.write(b"i");
            h.write_u64(*i as u64);
        }
        toml::Value::Float(f) => {
            h.write(b"f");
            h.write_f64(*f);
        }
        toml::Value::Boolean(b) => {
            h.write(b"b");
            h.write(&[u8::from(*b)]);
        }
        toml::Value::Datetime(d) => {
            h.write(b"d");
            h.write_str(&d.to_string());
        }
        toml::Value::Array(a) => {
            h.write(b"a");
            for v in a {
                hash_value(h, v);
            }
        }
        toml::Value::Table(t) => {
            h.write(b"t");
            let mut keys: Vec<&String> = t.keys().collect();
            keys.sort_unstable();
            for k in keys {
                h.write_str(k);
                hash_value(h, &t[k]);
            }
        }
    }
}
