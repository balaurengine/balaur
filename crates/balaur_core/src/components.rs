//! The named-component registry: how plugins make their data editable.
//!
//! A plugin registers a component under a name with a *schema* (property
//! names, types, defaults — declared as TOML) plus apply/get/remove hooks.
//! An engine component writes neither: `#[derive(Component)]` on its struct
//! makes both from the fields ([`derived`]).
//! Registration buys three things at once:
//!
//! 1. a scene-file key (`body = { kind = "dynamic" }`) applied at
//!    instantiation, in registration order;
//! 2. a runtime script API on every node (`node:set_component`,
//!    `get_component`, `has_component`, `remove_component`,
//!    `node:component_names()`), plus `scene.component_types()` /
//!    `scene.component_schema(name)` for enumeration;
//! 3. editor support for free: the balaur editor builds its "Add component"
//!    list and its property inspectors from the schemas, so third-party
//!    plugin components are addable and editable without editor changes.
//!
//! Property specs (`schema` is a TOML table of `name = { ... }`):
//!   type = "float" | "int" | "bool" | "string" | "enum" | "vec2" | "vec3" | "vec4"
//!          | "color" | "asset" | "flags" | "node" | "list" | "map" | "record"
//!          | "variant"
//!   default = ...          (required, and of the declared type)
//!   options = [...]        (enum and flags only, and required there)
//!   asset = "clip_type"    (asset only, and required there)
//!   of = { ... }           (list and map only, and required there: the spec
//!                           of what it holds)
//!   fields = { name = { ... } }
//!                          (record only, and required there: one spec a
//!                           field)
//!   variants = { name = { type = "record", fields = { ... } } }
//!                          (variant only, and required there: one record
//!                           spec a variant. A value names its variant in
//!                           `kind` and holds that record's fields beside it,
//!                           `{ kind = "box", size = [1.0, 1.0, 1.0] }`, so a
//!                           row only ever shows the fields its kind reads)
//!   key = "string" | "int" (map only, optional; "string" by default)
//!   class = "Wave"         (record only, optional: the script struct whose
//!                           shape it is, handed to a script as that class)
//!   min/max/step/decimals  (float and int, optional)
//!   readonly               (bool, optional)
//!   description = "..."    (optional, one line, for the reference and the
//!                           inspector row's tooltip)
//!   unit = "degrees"       (optional; what an editor draws the property in,
//!                           and the unit `min`, `max` and `step` are written
//!                           in. Nothing stores it: the file and a script both
//!                           read what the property declares)
//!   group = "damping"      (optional; the fold an editor files the property
//!                           under. A property with no group is one the
//!                           inspector always shows, so grouping one is the
//!                           decision to put it away by default)
//!
//! The order a schema writes its properties in is the order they are shown
//! in ([`Schema::order`]): the ungrouped ones first, then each group where
//! the schema first names it, its properties in the order written.
//!
//! `type` declares a property's datatype; `kind` is a property *name*, the one
//! reserved for a tagged union's discriminant (`shape.kind = "sphere"`), so a
//! discriminant reads `kind = { type = "enum", options = [...] }`.
//! `ComponentDef::parse_schema` enforces all of that and panics on a schema
//! that departs from it.
//!
//! A `color` property may be written either as `[r, g, b]` / `[r, g, b, a]`
//! floats or as a `#rrggbb` / `#rrggbbaa` string; the string form is expanded
//! to the array form before any `apply` hook sees it, so hooks read one shape.
//!
//! An `asset` property obeys the asset layer's one rule — *a string is a
//! reference, a table is a definition* (`crate::assets`). [`properties`]
//! applies it to every asset-typed property before any `apply` hook runs, so
//! a hook always receives a reference string and reaches the object with one
//! `assets::load_typed` call, and every asset type registered from now on
//! inherits the rule without writing a line for it.
//!
//! A `flags` property is a *set* drawn from its `options`, written as an array
//! of those strings (`lock_rotation = ["x", "z"]`). It is the answer to a
//! property that is neither one choice from a list (`enum`) nor a fixed-length
//! vector: an empty array is a legal, and usually the default, value.
//!
//! A `node` property holds a scene-relative path to another node
//! (`body = "../Cart"`), resolved with [`crate::scene::find_node`] by the hook
//! that reads it — a joint's other end, a camera's target. The empty string
//! means "no node", so a component carrying one is still addable before its
//! partner exists.
//!
//! A `list`, a `map` and a `record` hold other properties: `of` is the spec a
//! `list`'s entries and a `map`'s values take, `fields` is one spec per
//! `record` field, and a `map`'s `key` says whether its keys are text or
//! whole numbers. A nested spec may leave its `default` out, and
//! [`complete_property`] writes the type's zero in at registration, so every
//! reader finds one at every depth. A `color` or an `asset` inside one is
//! expanded and resolved like any other. A `record` may name the script
//! `class` whose shape it is; the file still holds a table, and the script
//! host is what hands a script its own type back.
//!
//! Two ways in: [`add`] describes a component whole, starting from the schema
//! defaults, which is what a scene file means; [`patch`] writes over what the
//! component currently reports, which is what anything driving one property
//! over time means.

use std::rc::Rc;

use anyhow::{Context, Result, anyhow, bail};
use hecs::Entity;
use smol_str::SmolStr;

use crate::engine::Engine;

mod accepts;
mod attached;
pub mod derived;
mod freeing;
mod property;
mod schema;
pub mod ticks;
mod values;
mod written;

use values::{defaults_of, expand_colors, fill_records, overlay};
pub use values::{merge_defaults, properties, rgba};

use crate::vocabulary::keys;
use crate::vocabulary::words;
pub use accepts::{AcceptsFn, refuse_unknown_keys, unknown_key};
use attached::mark;
pub use attached::{Attached, MAX_COMPONENTS, TRANSFORM_BIT, attached_of};
pub use derived::{Lifecycle, LifecycleFn};
pub use freeing::freeing;
pub use property::{
    PropertyPlace, answers_alone, given_placed, place_of, property, property_at, property_placed,
    set_property, set_property_at, set_property_placed,
};
use schema::hex_rgba;
pub use schema::{
    KIND, PROPERTY_TYPES, UNITS, active_variant, complete_property, inner_specs, validate_property,
    validate_value, zero_of,
};
pub(crate) use written::{same, written_at};
pub use written::{written, written_of};

/// Read a numeric TOML value as f64, integers included: schemas say
/// "float" but scene authors naturally write `14`, which TOML parses as an
/// integer (`Value::as_float` alone would reject it).
pub const fn as_f64(value: &toml::Value) -> Option<f64> {
    match value {
        toml::Value::Float(f) => Some(*f),
        toml::Value::Integer(i) => Some(*i as f64),
        _ => None,
    }
}

/// A property table with everything the schema marks `readonly` dropped.
///
/// A readonly property is the host writing back what it computed — a widget's
/// `clicked` comes from the event pump — so no recording carries it and
/// nothing that has to reproduce a tick may read it.
#[must_use]
pub fn authored(schema: &toml::Value, value: &toml::Value) -> toml::Value {
    let (Some(specs), Some(table)) = (schema.as_table(), value.as_table()) else {
        return value.clone();
    };
    let kept: toml::map::Map<String, toml::Value> = table
        .iter()
        .filter(|(prop, _)| !is_readonly(specs.get(prop.as_str())))
        .map(|(prop, v)| (prop.clone(), v.clone())) // copy: a new table.
        .collect();
    toml::Value::Table(kept)
}

fn is_readonly(spec: Option<&toml::Value>) -> bool {
    spec.and_then(|s| s.get("readonly"))
        .and_then(toml::Value::as_bool)
        == Some(true)
}

/// The readers an `apply` uses on the table it was handed.
///
/// Every declared property carries a `default` — [`validate_property`] refuses
/// one without — and [`add`] and [`patch`] merge those in before `apply` runs,
/// so the key is always there and holds its declared type. These take no
/// fallback of their own on purpose: a second default written beside the
/// reader is a copy of the schema's that nothing would notice going stale.
pub fn prop_f32(params: &toml::Value, key: &str) -> f32 {
    prop_f64(params, key) as f32
}

/// [`prop_f32`] at full width, for a property compared against `f64` data.
pub fn prop_f64(params: &toml::Value, key: &str) -> f64 {
    params.get(key).and_then(as_f64).unwrap_or_default()
}

/// The two numbers a `vec2`-typed property holds.
pub fn prop_vec2(params: &toml::Value, key: &str) -> [f32; 2] {
    let [x, y, _] = prop_vec3(params, key);
    [x, y]
}

/// The three numbers a `vec3`-typed property holds.
pub fn prop_vec3(params: &toml::Value, key: &str) -> [f32; 3] {
    let axis = |i: usize| {
        params
            .get(key)
            .and_then(toml::Value::as_array)
            .and_then(|a| a.get(i))
            .and_then(as_f64)
            .map(|v| v as f32)
            .unwrap_or_default()
    };
    [axis(0), axis(1), axis(2)]
}

/// The whole number an `int`-typed property holds.
pub fn prop_i64(params: &toml::Value, key: &str) -> i64 {
    params
        .get(key)
        .and_then(toml::Value::as_integer)
        .unwrap_or_default()
}

/// Whether a `bool`-typed property is set.
pub fn prop_bool(params: &toml::Value, key: &str) -> bool {
    params
        .get(key)
        .and_then(toml::Value::as_bool)
        .unwrap_or_default()
}

/// The text a `string`, `enum`, `asset` or `node` property holds.
pub fn prop_str<'a>(params: &'a toml::Value, key: &str) -> &'a str {
    params
        .get(key)
        .and_then(toml::Value::as_str)
        .unwrap_or_default()
}

/// The names a `flags`-typed property holds, in the order they were written.
///
/// Anything that is not a string is dropped rather than refused: a schema
/// validated its `default`, and a scene may carry a name a newer version of
/// the component added.
pub fn as_flags(value: Option<&toml::Value>) -> Vec<&str> {
    value
        .and_then(toml::Value::as_array)
        .map(|a| a.iter().filter_map(toml::Value::as_str).collect())
        .unwrap_or_default()
}

/// The node a `node`-typed property names, resolved relative to the node that
/// carries the component (Godot's NodePath rules, via [`crate::scene::find_node`]).
///
/// `None` for the empty default and for a path that resolves to nothing — a
/// component with an unset or dangling partner is inert, not an error, because
/// the partner may be spawned a tick later.
pub fn as_node(eng: &Engine, from: Entity, value: Option<&toml::Value>) -> Option<Entity> {
    let path = value.and_then(toml::Value::as_str)?;
    if path.trim().is_empty() {
        return None;
    }
    // The editor's node picker writes the `/` form: it is the one spelling
    // that does not change when the node carrying it moves.
    crate::scene::find_node(&eng.world(), from, path)
}

/// Insert-or-update a component from a full property table.
pub type ApplyFn = Box<dyn Fn(&Engine, Entity, &toml::Value) -> Result<()>>;
/// Remove a component from an entity.
pub type RemoveFn = Box<dyn Fn(&Engine, Entity) -> Result<()>>;
/// Read a component's property table, or `None` when the entity lacks it.
pub type GetFn = Box<dyn Fn(&Engine, Entity) -> Option<toml::Value>>;
/// What a component says is off about it on this node, beyond whether its
/// last write was accepted (see [`crate::warnings`]).
pub type WarningsFn = Option<Box<dyn Fn(&Engine, Entity) -> Vec<crate::warnings::Warning>>>;
/// Read one property by its index in the schema, without the rest.
pub type ReadFn = Box<dyn Fn(&Engine, Entity, usize) -> Option<toml::Value>>;
/// Hand one property by its index in the schema to the call, with nothing
/// built. `false` is a node without the component, or a type with no such form.
pub type ReadGivenFn =
    Box<dyn Fn(&Engine, Entity, usize, &mut dyn FnMut(derived::Given<'_>)) -> bool>;
/// Write one property by its index in the schema. `false` is a node without
/// the component, which a whole [`patch`] then adds.
pub type WriteFn = Box<dyn Fn(&Engine, Entity, usize, derived::Given<'_>) -> Result<bool>>;
/// Write several properties by their indices, as one write: the component's
/// hook runs once, and a refusal puts back every one.
pub type WriteEachFn = Box<dyn Fn(&Engine, Entity, &[(usize, &toml::Value)]) -> Result<bool>>;

pub struct ComponentDef {
    /// TOML table of property specs (see module docs), in the order it
    /// writes them. Shared, because a patch reads it every time a property
    /// is written and a copy per write is the whole table.
    pub schema: Rc<Schema>,
    /// What the component gives a node, in one or two sentences, for the
    /// generated reference. `scripts/api_lints.py` fails an empty one.
    pub doc: &'static str,
    /// Facets this component belongs to, for browsing: `2d`, `3d`, `physics`,
    /// `render`, `audio`, `ui`. Several apply at once on purpose -- a
    /// `collider2d` is both `2d` and `physics`, and a single category path
    /// would bury one of those.
    pub tags: &'static [&'static str],
    /// Components this one brings: each the node lacks is put on at its
    /// defaults, through the registry, before this one's first write, so a
    /// scene file, a script and Rust all get it. One it brings brings its own.
    /// Taking this one off leaves them.
    pub requires: &'static [&'static str],
    /// Components this one needs *something* from, any one of which will do.
    ///
    /// Not a requirement: a script may add the missing piece on a later tick,
    /// and nothing here blocks or reorders anything -- the editor warns, the
    /// runtime does not care.
    ///
    /// No built-in component declares one today, and that is a finding rather
    /// than an oversight: every candidate turned out to be either already an
    /// error (`color` refuses a node with nothing to tint) or perfectly valid
    /// (a `collider2d` with no `body2d` is standalone static geometry). It is
    /// here for plugins, and for the case where an error would be too strict.
    pub expects: &'static [&'static str],
    /// The events the component announces from its node, as `(name,
    /// payload)`: what an `emitted:<name>` row, a subscriber and the node's
    /// own `on_<name>` hear. Read by the Events view and the reference.
    pub events: &'static [(&'static str, &'static str)],
    /// Insert-or-update the component from a full property table.
    pub apply: ApplyFn,
    /// Take the component off. A derived one's takes the struct; what it
    /// leaves beside it goes in its `on_remove` ([`Lifecycle`]), and a hand
    /// one is left for a removal that can fail or must follow the struct
    /// going.
    pub remove: RemoveFn,
    /// Current property table, or None when the entity lacks the component.
    ///
    /// Every property the component holds, because [`patch`] rebuilds from this
    /// and defaults whatever it omits. Values the component derives are the
    /// exception, and must be left out for the same reason.
    pub get: GetFn,
    /// One property by its index, for a component that can answer it alone:
    /// every derived one ([`derived`]). `None` reads the whole table.
    pub read: Option<ReadFn>,
    /// One property read by its index with nothing built, where its type can.
    pub read_given: Option<ReadGivenFn>,
    /// One property written by its index, the twin of `read`. `None` writes
    /// through a whole [`patch`].
    pub write: Option<WriteFn>,
    /// Several properties written by their indices, what a [`patch`] of more
    /// than one does. `None` writes through a whole [`patch`].
    pub write_each: Option<WriteEachFn>,
    /// What is off about the component on a node, for the editor to show.
    pub warnings: WarningsFn,
    /// What it runs as it goes on, is written and comes off.
    pub lifecycle: Lifecycle,
    /// The Rust type a derived component is, so a write a system makes through
    /// a tracked query finds its place here; none for one written by hand.
    pub type_id: Option<std::any::TypeId>,
    /// A derived component's tick column, which a tracked query writes.
    pub ticks: Option<ticks::TickColumn>,
    /// What a derived component takes inline on a node, which every archetype
    /// move copies whole ([`derived::INLINE_LIMIT`]); none for one by hand.
    pub inline_bytes: Option<usize>,
}

impl ComponentDef {
    /// A component whose struct is not derived: its schema and the three
    /// hooks that hold, take off and read back its values, and nothing
    /// declared beside them. `doc`, `tags`, `expects`, `events` and
    /// `warnings` are the caller's, written over this with `..`; it reads
    /// and writes a property through its whole table.
    #[must_use]
    pub fn by_hand(schema: Rc<Schema>, apply: ApplyFn, remove: RemoveFn, get: GetFn) -> Self {
        Self {
            schema,
            doc: "",
            tags: &[],
            requires: &[],
            expects: &[],
            events: &[],
            apply,
            remove,
            get,
            read: None,
            read_given: None,
            write: None,
            write_each: None,
            warnings: None,
            lifecycle: Lifecycle::NONE,
            type_id: None,
            ticks: None,
            inline_bytes: None,
        }
    }
}

/// A component's property specs, and the order its schema writes them in.
///
/// That order is the one an inspector shows: the rows with no `group` first,
/// then each group, its rows together. A TOML table sorts its keys, so the
/// order is kept beside the table rather than in it.
#[derive(Debug)]
pub struct Schema {
    specs: toml::Value,
    order: Box<[String]>,
}

impl Schema {
    /// Every property name, in the order the schema writes them.
    #[must_use]
    pub fn order(&self) -> &[String] {
        &self.order
    }

    /// Where property `name` sits in that order, which is its field's place
    /// in a derived component: the index its read and write take.
    #[must_use]
    pub fn position(&self, name: &str) -> Option<usize> {
        self.order.iter().position(|held| held == name)
    }

    /// Every property's name and spec, in the order the schema writes them.
    pub fn ordered(&self) -> impl Iterator<Item = (&str, &toml::Value)> {
        self.order
            .iter()
            .filter_map(|name| Some((name.as_str(), self.specs.get(name)?)))
    }
}

impl std::ops::Deref for Schema {
    type Target = toml::Value;

    fn deref(&self) -> &toml::Value {
        &self.specs
    }
}

pub mod tag {
    pub const DIM_3D: &str = "3d";
    pub const DIM_2D: &str = "2d";
    pub const PHYSICS: &str = "physics";
    pub const RENDER: &str = "render";
    pub const UI: &str = "ui";
    pub const AUDIO: &str = "audio";
    pub const ANIMATION: &str = "animation";
}

impl ComponentDef {
    /// Schema text from `(key, spec)` lines, so a key is spelled once, by a
    /// constant the reader uses too, and the spec stays the TOML table the
    /// inspector reads.
    pub fn schema(lines: &[(&str, &str)]) -> String {
        lines
            .iter()
            .map(|(key, spec)| format!("{key} = {spec}"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The words an enum or flags property offers, as its `options` list.
    pub fn options(words: &[&str]) -> String {
        words
            .iter()
            .map(|word| format!("\"{word}\""))
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Parse and validate a schema from TOML text.
    ///
    /// Panics naming the component, the property and the key at fault. Schemas
    /// are compile-time constants written by plugin authors, so a bad one is a
    /// bug in the plugin rather than bad user input, and failing at
    /// registration beats an inspector row that silently never appears.
    pub fn parse_schema(component: &str, text: &str) -> Rc<Schema> {
        let specs: toml::Value = toml::from_str(text)
            .unwrap_or_else(|e| panic!("component '{component}': schema is not valid TOML: {e}"));
        let toml::Value::Table(mut specs) = specs else {
            panic!("component '{component}': schema is not a table of property specs")
        };
        // The text parsed once already, so a second reader cannot fail.
        let written: toml_edit::DocumentMut = text
            .parse()
            .unwrap_or_else(|e| panic!("component '{component}': schema is not valid TOML: {e}"));
        let ordered = written
            .iter()
            .filter_map(|(key, _)| Some((key.to_owned(), specs.remove(key)?))) // copy: keys.
            .collect();
        Self::schema_from(component, ordered)
    }

    /// Validate and complete specs given in the order they are shown.
    ///
    /// Panics as [`Self::parse_schema`] does.
    pub fn schema_from(component: &str, ordered: Vec<(String, toml::Value)>) -> Rc<Schema> {
        let mut table = toml::map::Map::new();
        let mut order = Vec::with_capacity(ordered.len());
        for (prop, mut spec) in ordered {
            if let Err(why) = validate_property(&spec) {
                panic!("component '{component}', property '{prop}': {why}");
            }
            complete_property(&mut spec);
            order.push(prop.clone());
            assert!(
                table.insert(prop.clone(), spec).is_none(),
                "component '{component}': property '{prop}' is declared twice"
            );
        }
        Rc::new(Schema {
            specs: toml::Value::Table(table),
            order: order.into_boxed_slice(),
        })
    }
}

/// What a schema says once, so no write has to read it again.
///
/// Built at registration and held beside the definition. Everything here is a
/// question [`patch`] would otherwise ask the schema on every call: the
/// defaults it starts from, and which properties each pass over a finished
/// table has to visit. A component with no colour and no asset property --
/// which is most of them -- visits none.
pub struct Facts {
    /// Every declared property at its default, for a file that leaves out what
    /// it did not change.
    pub defaults: Rc<toml::map::Map<String, toml::Value>>,
    /// Which properties hold a colour, an asset or a record.
    pub passes: Rc<Passes>,
}

/// The properties each pass over a finished table visits, each one holding
/// that type somewhere in its spec, a composite's contents included.
#[derive(Default)]
pub struct Passes {
    /// `type = "color"`: a `#rrggbb` string is expanded before `apply` sees
    /// it.
    pub color: Box<[String]>,
    /// `type = "asset"`: an inline definition is cached and rewritten to the
    /// reference naming it.
    pub asset: Box<[String]>,
    /// `type = "record"`: a value naming only some of its fields has the rest
    /// filled in.
    pub record: Box<[String]>,
}

impl Facts {
    fn of(schema: &toml::Value) -> Self {
        Self {
            defaults: Rc::new(defaults_of(schema)),
            passes: Rc::new(Passes::of(schema)),
        }
    }
}

impl Passes {
    /// Whether a write of `key` is changed on its way to the component.
    fn rewrites(&self, schema: &Schema, key: &str) -> bool {
        let named = |props: &[String]| props.iter().any(|prop| prop == key);
        named(&self.color)
            || named(&self.asset)
            || named(&self.record)
            || schema.get(key).is_some_and(values::is_variant)
    }

    /// Each property of `schema` sorted into the passes it needs.
    #[must_use]
    pub fn of(schema: &toml::Value) -> Self {
        let mut lists: [Vec<String>; 3] = Default::default();
        if let Some(table) = schema.as_table() {
            for (prop, spec) in table {
                let mut found = [false; 3];
                scan_for_passes(spec, &mut found);
                for (list, found) in lists.iter_mut().zip(found) {
                    if found {
                        list.push(prop.clone());
                    }
                }
            }
        }
        let [color, asset, record] = lists.map(Vec::into_boxed_slice);
        Self {
            color,
            asset,
            record,
        }
    }
}

/// Whether a colour, an asset or a record sits anywhere in one property's
/// spec, a composite's contents included: `[color, asset, record]`.
fn scan_for_passes(spec: &toml::Value, found: &mut [bool; 3]) {
    match spec.get(keys::TYPE).and_then(toml::Value::as_str) {
        Some(words::datatypes::COLOR) => found[0] = true,
        Some(words::datatypes::ASSET) => found[1] = true,
        Some(words::datatypes::RECORD) => found[2] = true,
        _ => {}
    }
    for inner in inner_specs(spec) {
        scan_for_passes(inner, found);
    }
}

/// Every registered component, in registration order, addressable by name.
///
/// An [`crate::collections::DetHashMap`] rather than a `Vec`: a name resolves
/// in one lookup rather than a scan, and the map iterates in insertion order,
/// so registration order -- which is the scene key order, the editor's section
/// order, and a component's bit in [`Attached`] -- holds.
/// [`Facts`] sits parallel to it, indexed the same way.
#[derive(Default)]
pub struct ComponentRegistry {
    defs: crate::collections::DetHashMap<SmolStr, ComponentDef>,
    facts: Vec<Facts>,
    accepts: crate::collections::DetHashMap<SmolStr, AcceptsFn>,
}

impl ComponentRegistry {
    pub fn def(&self, name: &str) -> Option<&ComponentDef> {
        self.defs.get(name)
    }

    /// Where `name` sits in registration order, which is its bit in
    /// [`Attached`].
    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.defs.get_index_of(name)
    }

    /// The name and definition registered at `index`.
    #[must_use]
    pub fn at(&self, index: usize) -> Option<(&SmolStr, &ComponentDef)> {
        self.defs.get_index(index)
    }

    /// Where the derived component of Rust type `type_id` is registered.
    #[must_use]
    pub fn index_of_type(&self, type_id: std::any::TypeId) -> Option<usize> {
        self.defs
            .values()
            .position(|def| def.type_id == Some(type_id))
    }

    /// What the schema at `index` says, worked out once at registration.
    #[must_use]
    pub fn facts(&self, index: usize) -> Option<&Facts> {
        self.facts.get(index)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.defs.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.defs.is_empty()
    }

    /// Name and definition in registration order.
    pub fn iter(&self) -> impl Iterator<Item = (&SmolStr, &ComponentDef)> {
        self.defs.iter()
    }

    /// Take a definition under `name`.
    ///
    /// # Panics
    /// When `name` is already registered. Two definitions under one name is
    /// not a merge and not a replacement: every lookup would answer with the
    /// first, so the second's `apply` would never run and its inspector rows
    /// would never draw. A plugin colliding with a built-in has to be told.
    pub fn insert(&mut self, name: &str, def: ComponentDef) {
        let facts = Facts::of(&def.schema);
        let first = self.defs.is_empty();
        assert!(
            self.defs.insert(SmolStr::new(name), def).is_none(),
            "component '{name}' is registered twice; a name belongs to one definition"
        );
        assert!(
            !first || name == crate::transform::COMPONENT,
            "'{name}' registered before '{}', which owns TRANSFORM_BIT and is what \
             the node bundle marks",
            crate::transform::COMPONENT
        );
        self.facts.push(facts);
    }
}

impl<'a> IntoIterator for &'a ComponentRegistry {
    type Item = (&'a SmolStr, &'a ComponentDef);
    type IntoIter = indexmap::map::Iter<'a, SmolStr, ComponentDef>;

    fn into_iter(self) -> Self::IntoIter {
        self.defs.iter()
    }
}

/// A registered component's position in the registry, which is its key above.
/// Where `name` sits in registration order, which is the number every other
/// `_at` entry point takes.
///
/// A backend that dispatches on a component name resolves it once, when it
/// builds its handles, and passes the number afterwards: that is what keeps a
/// property read off the hash table and out of the allocator.
#[must_use]
pub fn index_of(eng: &Engine, name: &str) -> Option<usize> {
    let registry = eng.try_resource::<ComponentRegistry>()?;
    let at = registry.borrow().index_of(name);
    drop(registry);
    at
}

pub fn add(eng: &Engine, entity: Entity, name: &str, params: Option<&toml::Value>) -> Result<()> {
    let content = params.and_then(|params| crate::document_paths::written_on(eng, entity, params));
    let params = content.as_ref().or(params);
    refuse_unknown_keys(eng, name, params)?;
    // Resolving assets can read files and reach the asset cache, so the
    // schema is cloned and the registry borrow dropped first: a parser is free
    // to look things up.
    let Resolved {
        index,
        schema,
        derived,
        passes,
        ..
    } = resolve(eng, name)?;
    // Most of a scene's tables have nothing to fill or resolve: they go to the
    // component's read as written.
    if derived
        && let Some(written @ toml::Value::Table(table)) = params
        && table.keys().all(|key| !passes.rewrites(&schema, key))
    {
        return apply_at(eng, entity, index, name, written, None, false);
    }
    let full = if derived {
        values::properties_known(eng, &schema, &passes, params)?
    } else {
        values::properties(eng, &schema, params)?
    };
    apply_at(eng, entity, index, name, &full, None, false)
}

/// Write `params` over what the component currently holds, rather than over
/// the schema defaults.
///
/// [`add`] describes a component *whole*: it starts from the defaults, so
/// setting one property puts every other one back where the schema says. That
/// is right for a scene file and wrong for anything driving a single property
/// over time — animating `shape/radius` through [`add`] would reset
/// `half_extents` sixty times a second. `patch` starts from the component's
/// own `get` instead, so the properties it does not mention survive.
///
/// On a node that does not have the component yet there is nothing to read
/// back, so the schema defaults are its current value and `patch` adds it.
///
/// A component's live state is its own Rust struct; `get` is the only way back
/// to a table. So a `get` that leaves out a property it holds has that property
/// reset to the schema default by the next patch of any other one. Reporting a
/// derived value is the other half of that, and as wrong: it freezes what the
/// component would otherwise work out again. Report what the component holds
/// and nothing else.
pub fn patch(eng: &Engine, entity: Entity, name: &str, params: &toml::Value) -> Result<()> {
    let content = crate::document_paths::written_on(eng, entity, params);
    let params = content.as_ref().unwrap_or(params);
    refuse_unknown_keys(eng, name, Some(params))?;
    let Resolved {
        index,
        schema,
        derived,
        defaults,
        passes,
    } = resolve(eng, name)?;
    let attached = attached_of(eng, entity).has(index);
    if let Some(asked) = params.as_table()
        && attached
    {
        // A write of what it holds changes nothing: a script setting a value
        // every frame would otherwise rebuild it every frame.
        if property::holds_already(eng, entity, index, asked) {
            unchanged(eng, entity, name);
            return Ok(());
        }
        // Only what is written, read and written by place: reading the whole
        // table back to change one key was most of what a scene's override cost.
        if derived && asked.keys().all(|key| schema.position(key).is_some()) {
            // Nothing to fill, expand, resolve or merge into a variant: the
            // written table is what goes in, as `add` takes it.
            if asked.keys().all(|key| !passes.rewrites(&schema, key)) {
                return apply_at(eng, entity, index, name, params, Some(params), true);
            }
            let mut out = toml::map::Map::new();
            for (key, value) in asked {
                let merged = schema.get(key).and_then(|spec| {
                    let held = values::is_variant(spec)
                        .then(|| property::property_at(eng, entity, index, key))
                        .flatten();
                    values::over_variant(spec, held.as_ref(), value)
                });
                out.insert(key.clone(), merged.unwrap_or_else(|| value.clone()));
            }
            fill_records(&schema, &passes.record, &mut out);
            expand_colors(&schema, &passes.color, &mut out);
            values::resolve_assets(eng, &schema, &passes.asset, &mut out)?;
            return apply_at(
                eng,
                entity,
                index,
                name,
                &toml::Value::Table(out),
                Some(params),
                true,
            );
        }
    }
    let current = if attached {
        get_at(eng, entity, index)
    } else {
        None
    };
    // A hand-written one has no reader by place, so its table answers this.
    if let (Some(toml::Value::Table(held)), Some(asked)) = (&current, params.as_table())
        && asked
            .iter()
            .all(|(key, value)| held.get(key) == Some(value))
    {
        unchanged(eng, entity, name);
        return Ok(());
    }
    // The component's own table is the base, taken rather than copied.
    let mut out = match current {
        Some(toml::Value::Table(table)) => table,
        Some(other) => {
            let mut table = toml::map::Map::new();
            overlay(&schema, &mut table, Some(&other))?;
            table
        }
        None => toml::map::Map::new(),
    };
    // What a derived one leaves out reads back as its own default; a hand one
    // takes its whole table.
    if !derived {
        for (key, value) in defaults.iter() {
            if !out.contains_key(key) {
                out.insert(key.clone(), value.clone());
            }
        }
    }
    overlay(&schema, &mut out, Some(params))?;
    fill_records(&schema, &passes.record, &mut out);
    expand_colors(&schema, &passes.color, &mut out);
    values::resolve_assets(eng, &schema, &passes.asset, &mut out)?;
    let full = toml::Value::Table(out);
    apply_at(eng, entity, index, name, &full, Some(params), false)
}

/// What a [`patch`] that changed nothing still owes: the refusal it answers
/// cleared.
fn unchanged(eng: &Engine, entity: Entity, name: &str) {
    crate::warnings::accepted(eng, entity, name);
}

/// Whether a name is a registered component, as opposed to some other scene
/// key a plugin declared.
#[must_use]
pub fn is_registered(eng: &Engine, name: &str) -> bool {
    eng.try_resource::<ComponentRegistry>()
        .is_some_and(|registry| registry.borrow().def(name).is_some())
}

/// Everything a write needs from the registry, taken in one borrow.
struct Resolved {
    /// Where the component sits, which is its bit in [`Attached`].
    index: usize,
    schema: Rc<Schema>,
    /// Whether it reads a table of only some keys, the rest its own defaults.
    derived: bool,
    /// [`Facts::defaults`].
    defaults: Rc<toml::map::Map<String, toml::Value>>,
    /// [`Facts::passes`].
    passes: Rc<Passes>,
}

/// Resolve `name` once.
///
/// A write needs the name four times -- for the schema, for what was asked
/// before, to apply, and to record -- and one lookup keeps each from
/// re-entering the resource map and the registry.
fn resolve(eng: &Engine, name: &str) -> Result<Resolved> {
    let registry = eng
        .try_resource::<ComponentRegistry>()
        .ok_or_else(|| anyhow!("component registry missing"))?;
    let registry = registry.borrow();
    let (index, _, def) = registry
        .defs
        .get_full(name)
        .ok_or_else(|| anyhow!("unknown component '{name}'"))?;
    let schema = def.schema.clone();
    let facts = registry
        .facts(index)
        .ok_or_else(|| anyhow!("component '{name}' has no schema facts"))?;
    Ok(Resolved {
        index,
        schema,
        derived: def.type_id.is_some(),
        defaults: facts.defaults.clone(),
        passes: facts.passes.clone(),
    })
}

/// Apply a component's table with the definition already resolved, logged as
/// a change to the keys of `asked` or, with none, to all of it. `each` writes
/// the keys `full` holds over what the component holds, rather than `full`
/// over its defaults. `name` is carried for the error alone.
fn apply_at(
    eng: &Engine,
    entity: Entity,
    index: usize,
    name: &str,
    full: &toml::Value,
    asked: Option<&toml::Value>,
    each: bool,
) -> Result<()> {
    let registry = eng
        .try_resource::<ComponentRegistry>()
        .ok_or_else(|| anyhow!("component registry missing"))?;
    let had = attached_of(eng, entity).has(index);
    // What the component held before this write, for a kept change.
    let was = (had && crate::changes::keeps(eng, entity))
        .then(|| written_at(eng, entity, index))
        .flatten();
    let lifecycle = lifecycle_at(eng, index);
    if had {
        call(lifecycle.on_replace, eng, entity);
    } else {
        bring_required(eng, entity, index)?;
    }
    {
        let registry = registry.borrow();
        let (_, def) = registry
            .at(index)
            .ok_or_else(|| anyhow!("unknown component '{name}'"))?;
        let wrote = match (each, &def.write_each, full.as_table()) {
            (true, Some(write_each), Some(table)) => {
                let by_place: Vec<(usize, &toml::Value)> = table
                    .iter()
                    .filter_map(|(key, value)| Some((def.schema.position(key)?, value)))
                    .collect();
                write_each(eng, entity, &by_place).map(|_| ())
            }
            _ => (def.apply)(eng, entity, full),
        };
        if let Err(why) = wrote {
            let held = (def.get)(eng, entity);
            drop(registry);
            crate::warnings::refused(eng, entity, name, held.as_ref(), full, &why);
            // The values put back are written as much as any.
            if had {
                call(lifecycle.on_insert, eng, entity);
            }
            return Err(why.context(format!("applying component '{name}'")));
        }
    }
    crate::warnings::accepted(eng, entity, name);
    mark(eng, entity, index, true);
    if had {
        crate::changes::component(eng, entity, index, asked, was);
    } else {
        crate::changes::attached(eng, entity, index);
        call(lifecycle.on_add, eng, entity);
    }
    call(lifecycle.on_insert, eng, entity);
    Ok(())
}

/// Put on every component the one at `index` brings that the node lacks, at
/// its defaults.
fn bring_required(eng: &Engine, entity: Entity, index: usize) -> Result<()> {
    let requires = eng
        .try_resource::<ComponentRegistry>()
        .and_then(|registry| registry.borrow().at(index).map(|(_, def)| def.requires))
        .unwrap_or_default();
    for name in requires {
        if !has(eng, entity, name) {
            add(eng, entity, name, None)
                .with_context(|| format!("adding '{name}', which this component brings"))?;
        }
    }
    Ok(())
}

/// The tick column of the component at `index`, if it is derived.
fn ticks_at(eng: &Engine, index: usize) -> Option<ticks::TickColumn> {
    eng.try_resource::<ComponentRegistry>()
        .and_then(|registry| registry.borrow().at(index).and_then(|(_, def)| def.ticks))
}

/// The lifecycle calls of the component at `index`, none for an unknown one.
pub(crate) fn lifecycle_at(eng: &Engine, index: usize) -> Lifecycle {
    eng.try_resource::<ComponentRegistry>()
        .and_then(|registry| registry.borrow().at(index).map(|(_, def)| def.lifecycle))
        .unwrap_or_default()
}

/// Run one lifecycle call, if the component declares it.
pub(crate) fn call(at: Option<LifecycleFn>, eng: &Engine, entity: Entity) {
    if let Some(at) = at {
        at(eng, entity);
    }
}

/// [`get`] with the definition already resolved.
fn get_at(eng: &Engine, entity: Entity, index: usize) -> Option<toml::Value> {
    let registry = eng.try_resource::<ComponentRegistry>()?;
    let registry = registry.borrow();
    let (_, def) = registry.at(index)?;
    (def.get)(eng, entity)
}

pub fn remove(eng: &Engine, entity: Entity, name: &str) -> Result<()> {
    // What the component held, for a kept change: gone once the hook ran.
    let was = index_of(eng, name)
        .filter(|_| crate::changes::keeps(eng, entity))
        .and_then(|index| written_at(eng, entity, index));
    if let Some(index) = index_of(eng, name)
        && attached_of(eng, entity).has(index)
    {
        let lifecycle = lifecycle_at(eng, index);
        call(lifecycle.on_replace, eng, entity);
        call(lifecycle.on_remove, eng, entity);
    }
    let index = remove_hook(eng, entity, name)?;
    if let Some(column) = ticks_at(eng, index) {
        (column.detach)(eng, entity);
    }
    mark(eng, entity, index, false);
    crate::changes::removed(eng, entity, index, was);
    crate::warnings::accepted(eng, entity, name);
    Ok(())
}

/// Run a component's `remove` hook, answering where it is registered.
fn remove_hook(eng: &Engine, entity: Entity, name: &str) -> Result<usize> {
    let registry = eng
        .try_resource::<ComponentRegistry>()
        .ok_or_else(|| anyhow!("component registry missing"))?;
    let registry = registry.borrow();
    let index = registry
        .index_of(name)
        .ok_or_else(|| anyhow!("unknown component '{name}'"))?;
    let (_, def) = registry
        .at(index)
        .ok_or_else(|| anyhow!("unknown component '{name}'"))?;
    (def.remove)(eng, entity)?;
    Ok(index)
}

/// Run the `remove` hook of every component the node carries, in
/// registration order, which is what a node's destruction owes its plugins.
/// Nothing is logged as removed: the node going is the change.
///
/// Reads [`Attached`] rather than asking every definition, so a node that
/// was never given a component costs one lookup.
pub fn remove_present(eng: &Engine, entity: Entity) {
    crate::warnings::forget(eng, entity);
    let owed = attached_of(eng, entity);
    let bits = owed.hooked;
    #[cfg(debug_assertions)]
    let bits = bits | untracked(eng, entity, owed.present);
    // Cleared in place: removing the component moves the node to another
    // archetype, a copy of everything it holds just before it is despawned.
    if let Ok(mut held) = eng.world().get::<&mut Attached>(entity) {
        *held = Attached::default();
    }
    ticks::freed(eng, entity, owed.present);
    if bits == 0 {
        return;
    }
    let Some(registry) = eng.try_resource::<ComponentRegistry>() else {
        return;
    };
    let owed: Vec<(SmolStr, Lifecycle)> = registry
        .borrow()
        .iter()
        .enumerate()
        .filter(|(i, _)| bits & (1u128 << i) != 0)
        .map(|(_, (name, def))| (name.clone(), def.lifecycle)) // copy: before the hooks.
        .collect();
    // Every `on_despawn` first, so each hears the node whole, then each
    // component's way off.
    freeing::during(entity, || {
        for (_, lifecycle) in &owed {
            call(lifecycle.on_despawn, eng, entity);
        }
        for (name, lifecycle) in owed {
            call(lifecycle.on_replace, eng, entity);
            call(lifecycle.on_remove, eng, entity);
            if let Err(why) = remove_hook(eng, entity, &name) {
                tracing::error!(error = %why, component = %name, "removing a component from a freed node");
            }
        }
    });
}

/// A debug build's safety net for [`remove_present`]: the bits of components
/// a definition's `get` reports on the node and [`Attached`] does not, each
/// with a warning naming what attached it behind the registry's back.
#[cfg(debug_assertions)]
fn untracked(eng: &Engine, entity: Entity, bits: u128) -> u128 {
    let Some(registry) = eng.try_resource::<ComponentRegistry>() else {
        return 0;
    };
    let registry = registry.borrow();
    let mut extra = 0u128;
    for (i, (name, def)) in registry.iter().enumerate() {
        if bits & (1u128 << i) != 0 || (def.get)(eng, entity).is_none() {
            continue;
        }
        tracing::warn!(component = %name, "attached behind the component registry; a release build would not run its remove hook");
        extra |= 1u128 << i;
    }
    extra
}

/// Whether `entity` carries `name`, without building the component's table.
///
/// [`Attached`] is the whole answer: every path that gives a node a component
/// marks a bit, `add` through the registry and the node bundle's own
/// `Transform` alike. A definition is never asked, so this costs one
/// archetype lookup whatever the component holds.
#[must_use]
pub fn has(eng: &Engine, entity: Entity, name: &str) -> bool {
    let Some(index) = index_of(eng, name) else {
        return false;
    };
    attached_of(eng, entity).has(index)
}

/// [`patch`] with the definition already resolved.
///
/// # Errors
/// What [`patch`] errors on.
pub fn patch_at(eng: &Engine, entity: Entity, index: usize, params: &toml::Value) -> Result<()> {
    let name = eng
        .try_resource::<ComponentRegistry>()
        .and_then(|r| r.borrow().at(index).map(|(n, _)| n.clone())) // copy: before the patch.
        .ok_or_else(|| anyhow!("no component at {index}"))?;
    patch(eng, entity, &name, params)
}

pub fn get(eng: &Engine, entity: Entity, name: &str) -> Option<toml::Value> {
    let registry = eng.try_resource::<ComponentRegistry>()?;
    let registry = registry.borrow();
    registry.def(name).and_then(|def| (def.get)(eng, entity))
}

pub fn names(eng: &Engine) -> Vec<String> {
    eng.try_resource::<ComponentRegistry>()
        .map(|r| r.borrow().iter().map(|(n, _)| n.to_string()).collect())
        .unwrap_or_default()
}

/// Every registered component's name and schema, for tooling and docs.
pub fn schemas(eng: &Engine) -> Vec<(String, Rc<Schema>)> {
    eng.try_resource::<ComponentRegistry>()
        .map(|r| {
            r.borrow()
                .iter()
                .map(|(n, d)| (n.to_string(), Rc::clone(&d.schema)))
                .collect()
        })
        .unwrap_or_default()
}

/// What the components on a node announce, by event name, in the order the
/// registry holds the components.
pub fn events_on(eng: &Engine, entity: Entity) -> Vec<&'static str> {
    let Some(registry) = eng.try_resource::<ComponentRegistry>() else {
        return Vec::new();
    };
    let registry = registry.borrow();
    let bits = attached_of(eng, entity);
    registry
        .iter()
        .enumerate()
        .filter(|(i, _)| bits.has(*i))
        .flat_map(|(_, (_, def))| def.events.iter().map(|(name, _)| *name))
        .collect()
}

pub fn present_on(eng: &Engine, entity: Entity) -> Vec<String> {
    let Some(registry) = eng.try_resource::<ComponentRegistry>() else {
        return Vec::new();
    };
    let registry = registry.borrow();
    let bits = attached_of(eng, entity);
    registry
        .iter()
        .enumerate()
        .filter(|(i, _)| bits.has(*i))
        .map(|(_, (n, _))| n.to_string())
        .collect()
}

/// A node's stable identity from the scene file.
///
/// Present only on nodes that carry an `id`. It is what `parent` refers to and
/// what a future save path writes back, so it must survive rename, reparent
/// and reload.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StableId(pub String);
