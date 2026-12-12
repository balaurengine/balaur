//! A component's property specs, as a registered component holds them.

use rustc_hash::FxHashMap;

/// A component's property specs, and the order its schema writes them in.
///
/// That order is the one an inspector shows: the rows with no `group` first,
/// then each group, its rows together. A TOML table sorts its keys, so the
/// order is kept beside the table rather than in it.
#[derive(Debug)]
pub struct Schema {
    specs: toml::Value,
    order: Box<[String]>,
    /// Each property's place in `order`, found by name: a write asks for it
    /// for every key it writes.
    places: FxHashMap<String, usize>,
}

impl Schema {
    pub(super) fn new(specs: toml::map::Map<String, toml::Value>, order: Vec<String>) -> Self {
        let places = order
            .iter()
            .enumerate()
            // copy: the map keeps the names beside the order.
            .map(|(place, name)| (name.clone(), place))
            .collect();
        Self {
            specs: toml::Value::Table(specs),
            order: order.into_boxed_slice(),
            places,
        }
    }

    /// Every property name, in the order the schema writes them.
    #[must_use]
    pub fn order(&self) -> &[String] {
        &self.order
    }

    /// Where property `name` sits in that order, which is its field's place
    /// in a derived component: the index its read and write take.
    #[must_use]
    pub fn position(&self, name: &str) -> Option<usize> {
        self.places.get(name).copied()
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
