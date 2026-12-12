//! `states`: a name for a look, and the transition between two of them.
//!
//! A state is a table of component properties, so going to one is a patch per
//! component and nothing more. What a designer calls "hover" is a `states`
//! entry rather than a tween a script writes; a script that wants the tween
//! still writes one, and the two coexist.

use std::sync::Arc;

use anyhow::{Result, anyhow, bail};
use balaur_script::Value;

use crate::App;
use crate::components::ComponentDef;
use crate::hecs::Entity;
use crate::vocabulary::words;
use crate::{Engine, hooks};

const CURRENT: &str = "current";
const STATES: &str = "states";

/// The `states` component: the named looks a node has, and which one it is in.
pub struct States {
    /// Every state, in the order written, each a table of
    /// `<component> = { <property> = value }`. Shared, so a change reads it
    /// past the world's borrow without copying it.
    pub named: Vec<(String, Arc<toml::Table>)>,
    /// The state the node is in. Empty means the pose the scene gave it.
    pub current: String,
}

impl States {
    fn table(&self, name: &str) -> Option<&Arc<toml::Table>> {
        self.named
            .iter()
            .find(|(known, _)| known == name)
            .map(|(_, table)| table)
    }

    /// Every state's name, in order, for a picker and for the digest.
    #[must_use]
    pub fn names(&self) -> Vec<&str> {
        self.named.iter().map(|(name, _)| name.as_str()).collect()
    }
}

/// Put a node in one of its states.
///
/// The state's table is patched over the components it names, so a state
/// saying only `shape3d = { color = ... }` leaves the shape's size alone.
/// A node already in that state is left alone, so a hook firing every tick
/// costs one comparison.
///
/// # Errors
/// If the node has no `states`, or names a state it does not declare.
pub fn go(eng: &Engine, entity: Entity, name: &str) -> Result<()> {
    let (table, was) = {
        let world = eng.world();
        let states = world
            .get::<&States>(entity)
            .map_err(|_| anyhow!("this node has no `states`"))?;
        if states.current == name {
            return Ok(());
        }
        let table = states
            .table(name)
            .ok_or_else(|| anyhow!("no state `{name}`; this node has {:?}", states.names()))?;
        (Arc::clone(table), states.current.clone())
    };
    for (component, body) in table.iter() {
        let toml::Value::Table(_) = body else {
            bail!("state `{name}`: `{component}` is a table of properties");
        };
        crate::components::patch(eng, entity, component, body)?;
    }
    {
        let world = eng.world();
        if let Ok(mut states) = world.get::<&mut States>(entity) {
            states.current = name.to_string();
        }
    }
    let node = crate::node_id_of(entity);
    let args = [
        Value::Str(was),
        Value::Str(name.to_string()),
        Value::Node(node.0),
    ];
    crate::bindings::fire(eng, entity, hooks::STATE_CHANGED, &args[..2]);
    if let Some(host) = eng.script_host()
        && host.has_method(node, hooks::ON_STATE_CHANGED)
    {
        host.call_on(node, hooks::ON_STATE_CHANGED, &args);
    }
    Ok(())
}

fn schema() -> String {
    ComponentDef::schema(&[(
        words::CURRENT,
        r#"{ type = "string", default = "", description = "The state this node is in; empty is the pose the scene gave it" }"#,
    )])
}

/// The `states` component. Every key that is not `current` is a state, so the
/// file reads as the thing it is.
pub fn register_states_component(app: &mut App) {
    app.register_component(
        STATES,
        ComponentDef {
            doc: "Named looks for the node. Every key beside `current` is a state holding per-component property tables; `node.states.set_state(\"hover\")` patches one over the node at once.",
            tags: &["interaction"],
            ..ComponentDef::by_hand(
                ComponentDef::parse_schema(STATES, &schema()),
                Box::new(|eng, entity, params| {
                let mut named = Vec::new();
                if let Some(table) = params.as_table() {
                    for (key, body) in table {
                        if key == words::CURRENT {
                            continue;
                        }
                        let toml::Value::Table(body) = body else {
                            bail!("state `{key}` is a table of components");
                        };
                        // copy: the component keeps its own past the scene.
                        named.push((key.clone(), Arc::new(body.clone())));
                    }
                }
                let current = params
                    .get(CURRENT)
                    .and_then(toml::Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let next = States {
                    named,
                    // Applied below rather than assumed: the component is set
                    // before the state's own properties are.
                    current: String::new(),
                };
                {
                    let mut world = eng.world_mut();
                    if let Ok(mut states) = world.get::<&mut States>(entity) {
                        *states = next;
                    } else {
                        world
                            .insert_one(entity, next)
                            .map_err(|_| anyhow!("node is dead"))?;
                    }
                }
                if current.is_empty() {
                    return Ok(());
                }
                go(eng, entity, &current)
            }),
                Box::new(|eng, entity| {
                let _ = eng.world_mut().remove_one::<States>(entity);
                Ok(())
            }),
                Box::new(|eng, entity| {
                let world = eng.world();
                let states = world.get::<&States>(entity).ok()?;
                let mut map = toml::map::Map::new();
                map.insert(
                    CURRENT.into(),
                    toml::Value::String(states.current.clone()),
                );
                for (name, body) in &states.named {
                    // copy: the reader owns what it writes back.
                    map.insert(name.clone(), toml::Value::Table(toml::Table::clone(body)));
                }
                Some(toml::Value::Table(map))
            }),
            )
        },
    );
    // Every key beside the declared one names a state; `apply` refuses one
    // that is not a table of components, with the better message.
    app.accept_keys(STATES, |_, _| true);
}
