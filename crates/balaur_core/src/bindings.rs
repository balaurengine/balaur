//! `[[nodes.bindings.rows]]`: an event, a condition, an action and a target.
//!
//! Every action here is a call a script could make, and "convert to script"
//! in the editor writes exactly that call. This is not a second runtime: it is
//! a table the same dispatcher reads instead of a script file, so a scene can
//! be interactive before anybody opens an editor for code.

use anyhow::{Result, anyhow, bail};
use balaur_script::Value;

use crate::App;
use crate::components::derived::{Component, Property, Record, Written};
use crate::hecs::Entity;
use crate::variables::{Variables, as_num};
use crate::vocabulary::keys;
use crate::vocabulary::words;
use crate::{Engine, hooks};

/// What a binding does when its event fires and its condition holds.
///
/// One arm per action, each a call a script could make. A word nothing here
/// knows is refused at load, so a typo is an error at the scene rather than
/// silence at run time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// `node.states.set_state(value)` on the target.
    SetState,
    /// `scene.set_variable(target, value)`.
    SetVariable,
    /// Add `value` to a number variable; `target` names it.
    AddVariable,
    /// `target.animation.play(value)`.
    Play,
    /// `sound.play` on the target.
    PlaySound,
    /// `scene.instantiate(value)` under the target.
    Instantiate,
    /// `node.free()` on the target.
    Free,
    /// `scene.switch(value)`.
    Switch,
    /// `engine.open_url(value)`.
    OpenUrl,
    /// `events.emit(value)`.
    Emit,
    /// Call the method `value` on the target with the event's values, then
    /// the bound node; with no target, on the nearest node at or above the
    /// bound one whose script has the method.
    Call,
    /// Show or hide the target; `value` is read as a bool.
    Visible,
}

/// The words a scene spells each action with, in the order the Events view
/// offers them.
pub const ACTIONS: &[(&str, Action)] = &[
    ("set_state", Action::SetState),
    ("set_variable", Action::SetVariable),
    ("add_variable", Action::AddVariable),
    ("play", Action::Play),
    ("play_sound", Action::PlaySound),
    ("instantiate", Action::Instantiate),
    ("free", Action::Free),
    ("switch", Action::Switch),
    ("open_url", Action::OpenUrl),
    ("emit", Action::Emit),
    ("call", Action::Call),
    ("visible", Action::Visible),
];

impl Action {
    fn of(word: &str) -> Option<Self> {
        ACTIONS
            .iter()
            .find(|(known, _)| *known == word)
            .map(|(_, action)| *action)
    }

    /// The word this action is written as.
    #[must_use]
    pub fn word(self) -> &'static str {
        ACTIONS
            .iter()
            .find(|(_, known)| *known == self)
            .map_or("call", |(word, _)| *word)
    }
}

/// One row.
#[derive(Clone, Debug)]
pub struct Binding {
    /// The bindable event name, with no `on_` prefix.
    pub event: String,
    /// A comparison over the scene's variables, or empty for "always".
    pub when: Option<Condition>,
    /// The condition as written, so the editor shows what the author typed.
    pub when_source: String,
    pub action: Action,
    /// A node path relative to the bound node (`%Name` its scene's unique
    /// node), or a variable name for the
    /// variable actions. Empty means the bound node itself, and for `call`
    /// the nearest at or above it whose script has the method.
    pub target: String,
    pub value: Value,
    /// Whose event the row hears: empty for the bound node's own, a path
    /// from it for another node's, [`ANYONE`] for every sender's and none's.
    pub from: String,
}

/// The component's name, and a row's keys.
pub const BINDINGS: &str = "bindings";
pub const EVENT: &str = "event";
pub const ACTION: &str = "action";

/// What a row's `from` hears every sender with, an event from no node too.
pub const ANYONE: &str = "*";

impl Binding {
    /// The event's name as a script hears it, `emitted:` off.
    #[must_use]
    pub fn heard_name(&self) -> &str {
        self.event
            .strip_prefix(hooks::EMITTED)
            .unwrap_or(&self.event)
    }

    /// Whether the row hears `sender`, seen from `bound`, the node it is on.
    pub(crate) fn hears(&self, eng: &Engine, bound: Entity, sender: Option<Entity>) -> bool {
        if self.from == ANYONE {
            return true;
        }
        sender.is_some_and(|sender| {
            crate::scene::find_node(&eng.world(), bound, &self.from) == Some(sender)
        })
    }
}

/// The `bindings` component: every row on one node.
pub struct Bindings {
    pub rows: Vec<Binding>,
}

/// A comparison of a variable with a constant, or two of them joined.
///
/// Deliberately small: a condition is data in a scene file, so it is read by
/// the editor, shown in a row and diffed. Anything a comparison cannot say is
/// a script, and "convert to script" is one click away.
#[derive(Clone, Debug, PartialEq)]
pub enum Condition {
    Compare {
        variable: String,
        op: Compare,
        value: Value,
    },
    All(Vec<Condition>),
    Any(Vec<Condition>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compare {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

/// The operators, longest first: `>=` has to be tried before `>`.
const OPERATORS: &[(&str, Compare)] = &[
    (">=", Compare::Ge),
    ("<=", Compare::Le),
    ("==", Compare::Eq),
    ("!=", Compare::Ne),
    (">", Compare::Gt),
    ("<", Compare::Lt),
];

/// Read a condition. `""` is `None`, which is always true.
///
/// # Errors
/// If a clause has no operator, or names nothing on the left.
pub fn parse_condition(text: &str) -> Result<Option<Condition>> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    parse_any(text).map(Some)
}

fn parse_any(text: &str) -> Result<Condition> {
    let parts: Vec<&str> = text.split("||").collect();
    if parts.len() > 1 {
        return Ok(Condition::Any(
            parts
                .iter()
                .map(|part| parse_all(part))
                .collect::<Result<Vec<_>>>()?,
        ));
    }
    parse_all(text)
}

fn parse_all(text: &str) -> Result<Condition> {
    let parts: Vec<&str> = text.split("&&").collect();
    if parts.len() > 1 {
        return Ok(Condition::All(
            parts
                .iter()
                .map(|part| parse_compare(part))
                .collect::<Result<Vec<_>>>()?,
        ));
    }
    parse_compare(text)
}

fn parse_compare(text: &str) -> Result<Condition> {
    let text = text.trim();
    for (token, op) in OPERATORS {
        let Some(at) = text.find(token) else {
            continue;
        };
        let variable = text[..at].trim().to_string();
        let rest = text[at + token.len()..].trim();
        if variable.is_empty() {
            bail!("`{text}`: a condition compares a variable with a value");
        }
        return Ok(Condition::Compare {
            variable,
            op: *op,
            value: literal(rest),
        });
    }
    // A bare name is "this variable is true", which is what a bool wants.
    Ok(Condition::Compare {
        variable: text.to_string(),
        op: Compare::Eq,
        value: Value::Bool(true),
    })
}

/// A written value: a number, `true`/`false`, or text with the quotes off.
fn literal(text: &str) -> Value {
    let text = text.trim();
    match text {
        words::TRUE => return Value::Bool(true),
        words::FALSE => return Value::Bool(false),
        _ => {}
    }
    if let Ok(number) = text.parse::<f64>() {
        return Value::Num(number);
    }
    Value::Str(text.trim_matches(['"', '\'']).to_string())
}

impl Condition {
    /// Whether this holds against the scene's variables. A clause naming a
    /// variable nothing declared is false rather than an error: the scene was
    /// already told at load.
    #[must_use]
    pub fn holds(&self, variables: &Variables) -> bool {
        match self {
            Self::All(all) => all.iter().all(|c| c.holds(variables)),
            Self::Any(any) => any.iter().any(|c| c.holds(variables)),
            Self::Compare {
                variable,
                op,
                value,
            } => {
                let Some(held) = variables.get(variable) else {
                    return false;
                };
                compare(held, *op, value)
            }
        }
    }

    /// Every variable this reads, so the editor can list what a row depends on.
    #[must_use]
    pub fn variables(&self) -> Vec<String> {
        match self {
            Self::All(list) | Self::Any(list) => {
                list.iter().flat_map(Condition::variables).collect()
            }
            Self::Compare { variable, .. } => vec![variable.clone()],
        }
    }
}

fn compare(held: &Value, op: Compare, against: &Value) -> bool {
    // Text compares as text and everything else as a number, so `name ==
    // "ana"` and `score >= 3` both say what they look like.
    if let (Value::Str(a), Value::Str(b)) = (held, against) {
        return match op {
            Compare::Eq => a == b,
            Compare::Ne => a != b,
            Compare::Lt => a < b,
            Compare::Le => a <= b,
            Compare::Gt => a > b,
            Compare::Ge => a >= b,
        };
    }
    let a = as_num(held);
    let b = as_num(against);
    match op {
        Compare::Eq => (a - b).abs() < f64::EPSILON,
        Compare::Ne => (a - b).abs() >= f64::EPSILON,
        Compare::Lt => a < b,
        Compare::Le => a <= b,
        Compare::Gt => a > b,
        Compare::Ge => a >= b,
    }
}

fn value_of(row: &toml::Value) -> Value {
    match row {
        toml::Value::Boolean(b) => Value::Bool(*b),
        toml::Value::String(s) => Value::Str(s.clone()),
        other => crate::components::as_f64(other).map_or(Value::Nil, Value::Num),
    }
}

/// Read one `[[nodes.bindings.rows]]` row.
///
/// # Errors
/// If the row names no event, or an action nothing knows.
pub fn parse_binding(row: &toml::Value) -> Result<Binding> {
    let text = |key: &str| {
        row.get(key)
            .and_then(toml::Value::as_str)
            .unwrap_or_default()
    };
    binding_of(
        [
            text(EVENT),
            text("when"),
            text(ACTION),
            text(words::TARGET),
            text(keys::FROM),
        ],
        row.get(keys::VALUE),
    )
}

/// A row from its `event`, `when`, `action`, `target` and `from`, and its
/// `value`.
fn binding_of(
    [event, when_source, word, target, from]: [&str; 5],
    value: Option<&toml::Value>,
) -> Result<Binding> {
    let event = event.to_string();
    if event.is_empty() {
        bail!("a binding names the event it answers: `event = \"pointer_click\"`");
    }
    if !from.is_empty() && !event.starts_with(hooks::EMITTED) {
        bail!(
            "a row with `from` hears what another node emits: `event = \"{}<name>\"`, not `{event}`",
            hooks::EMITTED
        );
    }
    if !hooks::is_bindable(&event) {
        bail!(
            "no event `{event}`; the events are {}, and `{}<name>` for a name the node emits",
            hooks::BINDABLE.join(", "),
            hooks::EMITTED
        );
    }
    let action = Action::of(word).ok_or_else(|| {
        anyhow!(
            "no action `{word}`; the actions are {}",
            ACTIONS
                .iter()
                .map(|(w, _)| *w)
                .collect::<Vec<_>>()
                .join(", ")
        )
    })?;
    Ok(Binding {
        event,
        when: parse_condition(when_source)?,
        when_source: when_source.to_string(),
        action,
        target: target.to_string(),
        // The record fills a row that names no value with an empty string,
        // and a row that names none acts on nothing.
        value: match value {
            Some(toml::Value::String(s)) if s.is_empty() => Value::Nil,
            Some(held) => value_of(held),
            None => Value::Nil,
        },
        from: from.to_string(),
    })
}

// Written `[[nodes.bindings.rows]]` in a scene: a table with one property,
// like every other component. The rows as parsed, conditions read, are the
// `Bindings` beside it.
/// Reactions the node runs from a table: each row is an `event`, a `when` over the scene's `[variables]`, an `action`, a `target` node and a `value`. A row with `from` hears another node's event: a path from this node, or `"*"` for every sender.
#[derive(Clone, Debug, PartialEq, Component)]
#[component(
    name = "bindings",
    on_remove = binding_rows_removed,
    tags = ["interaction"],
    after_write = after_write,
)]
pub struct BindingRows {
    /// The binding rows, each `{ event, when, action, target, value, from }`
    pub rows: Vec<BindingRow>,
}

/// One row as a scene writes it.
#[derive(Clone, Debug, PartialEq, Record)]
pub struct BindingRow {
    // The fields carry no doc comment: a row's spec names none, and a doc
    // comment is a description.
    pub event: String,
    pub when: String,
    #[property(default = "call")]
    pub action: String,
    pub target: String,
    pub value: RowValue,
    pub from: String,
}

/// What an action writes or passes: a flag, a number or text, as a row
/// spells it. The schema calls it text, which is what a row is typed in as.
#[derive(Clone, Debug, PartialEq)]
pub struct RowValue(pub toml::Value);

impl Default for RowValue {
    fn default() -> Self {
        Self(toml::Value::String(String::new()))
    }
}

impl Property for RowValue {
    fn describe(spec: &mut toml::map::Map<String, toml::Value>) {
        spec.entry(keys::TYPE)
            .or_insert_with(|| toml::Value::String(words::datatypes::STRING.into()));
    }

    fn to_value(&self) -> toml::Value {
        self.0.clone()
    }

    fn from_value(value: &toml::Value) -> Result<Self> {
        match value {
            toml::Value::Boolean(_)
            | toml::Value::Integer(_)
            | toml::Value::Float(_)
            | toml::Value::String(_) => Ok(Self(value.clone())),
            other => Err(anyhow!(
                "is {}, where a flag, a number or text was expected",
                other.type_str()
            )),
        }
    }
}

/// The rows parsed again: an event nothing emits, an action nothing knows or
/// a condition that does not read refuses the write.
fn after_write(eng: &Engine, entity: Entity, _written: Written) -> Result<()> {
    // Read from the rows as they are held, not from them written out as a
    // table again: the same fields, without a copy of each.
    let rows = {
        let world = eng.world();
        let Ok(asked) = world.get::<&BindingRows>(entity) else {
            return Ok(());
        };
        asked
            .rows
            .iter()
            .map(|row| {
                binding_of(
                    [&row.event, &row.when, &row.action, &row.target, &row.from],
                    Some(&row.value.0),
                )
            })
            .collect::<Result<Vec<_>>>()?
    };
    crate::events::hearers_may_have_changed(eng, entity);
    crate::events::rows_hear(eng, entity, &rows);
    eng.world_mut()
        .insert_one(entity, Bindings { rows })
        .map_err(|_| anyhow!("node is dead"))
}

/// What a removed `BindingRows` leaves behind, taken with it.
fn binding_rows_removed(eng: &Engine, entity: Entity) {
    // A node being freed is despawned whole right after.
    if !crate::components::freeing(entity) {
        let mut world = eng.world_mut();
        let _ = world.remove_one::<BindingRows>(entity);
        let _ = world.remove_one::<Bindings>(entity);
    }
    crate::events::rows_hear(eng, entity, &[]);
    crate::events::hearers_may_have_changed(eng, entity);
}

/// The `bindings` component: the rows as written, and [`Bindings`] parsed.
pub fn register_bindings_component(app: &mut App) {
    app.add_component::<BindingRows>();
}

/// Run every binding on `entity` that answers its own `event`.
///
/// Bindings run before the node's own script hook, so a script that also
/// declares the hook sees the world the bindings left.
/// True when a row ran.
pub fn fire(eng: &Engine, entity: Entity, event: &str, args: &[Value]) -> bool {
    fire_rows(eng, entity, event, args, Some(entity), |row| {
        row.from.is_empty()
    })
}

/// Run every binding on `entity` that hears `event` from `sender`: its rows
/// naming a `from`. Each is handed `args`, then the sender, nil for none.
/// A `scoped` event was said for its sender's own hearers, so `"*"` misses it.
pub fn fire_heard(
    eng: &Engine,
    entity: Entity,
    event: &str,
    sender: Option<Entity>,
    scoped: bool,
    args: &[Value],
) -> bool {
    fire_rows(eng, entity, event, args, sender, |row| {
        !row.from.is_empty() && (!scoped || row.from != ANYONE) && row.hears(eng, entity, sender)
    })
}

fn fire_rows(
    eng: &Engine,
    entity: Entity,
    event: &str,
    args: &[Value],
    source: Option<Entity>,
    answers: impl Fn(&Binding) -> bool,
) -> bool {
    let rows = {
        let world = eng.world();
        let Ok(held) = world.get::<&Bindings>(entity) else {
            return false;
        };
        held.rows
            .iter()
            .filter(|row| row.event == event)
            .cloned()
            .collect::<Vec<_>>()
    };
    let mut ran = false;
    for row in rows.into_iter().filter(|row| answers(row)) {
        if let Some(when) = &row.when {
            let variables = eng.resource::<Variables>();
            let holds = when.holds(&variables.borrow());
            if !holds {
                continue;
            }
        }
        ran = true;
        if let Err(why) = run(eng, entity, &row, args, source) {
            tracing::warn!("binding `{}` on this node: {why:#}", row.event);
        }
    }
    ran
}

/// The node a row acts on: its `target` as a path from the bound node, or the
/// bound node when the row names none.
fn target_of(eng: &Engine, entity: Entity, row: &Binding) -> Result<Entity> {
    if row.target.is_empty() {
        return Ok(entity);
    }
    let world = eng.world();
    crate::scene::find_node(&world, entity, &row.target)
        .ok_or_else(|| anyhow!("`{}` names no node from here", row.target))
}

/// The node a row naming no target calls `method` on: the bound node where
/// its script has it, else the nearest node above it whose script does, as
/// a scene's buttons reach the script of the screen that holds them. Where
/// none has it, the bound node, with a warning: a row that reaches nothing
/// is a slip.
fn answerer(
    eng: &Engine,
    host: &dyn balaur_script::ScriptHost<Engine>,
    entity: Entity,
    method: &str,
) -> Entity {
    let mut at = Some(entity);
    while let Some(node) = at {
        if host.has_method(crate::node_id_of(node), method) {
            return node;
        }
        at = eng
            .world()
            .get::<&crate::scene::Parent>(node)
            .ok()
            .map(|p| p.0);
    }
    let path = crate::scene::node_path(&eng.world(), entity);
    tracing::warn!("the binding at `{path}` calls `{method}`, which no script at or above it has");
    entity
}

/// An event's values as a handler is handed them: `args`, then `source`, the
/// node the event was said on.
#[must_use]
pub fn with_source(args: &[Value], source: Entity) -> Vec<Value> {
    let mut out = Vec::with_capacity(args.len() + 1);
    out.extend_from_slice(args);
    out.push(Value::Node(crate::node_id_of(source).0));
    out
}

fn text_of(value: &Value) -> String {
    match value {
        Value::Str(s) => s.clone(),
        Value::Num(n) => format!("{n}"),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}

/// `source` is who said the event: the bound node for a row of its own, the
/// sender for one with `from`, `None` for an event said from no node.
fn run(
    eng: &Engine,
    entity: Entity,
    row: &Binding,
    args: &[Value],
    source: Option<Entity>,
) -> Result<()> {
    match row.action {
        Action::SetState => {
            crate::states::go(eng, target_of(eng, entity, row)?, &text_of(&row.value))
        }
        Action::SetVariable => {
            let variables = eng.resource::<Variables>();
            let mut variables = variables.borrow_mut();
            variables.set(&row.target, &row.value)
        }
        Action::AddVariable => {
            let variables = eng.resource::<Variables>();
            let mut variables = variables.borrow_mut();
            let held = variables.get(&row.target).map_or(0.0, as_num);
            let next = Value::Num(held + as_num(&row.value));
            variables.set(&row.target, &next)
        }
        Action::Free => {
            let target = target_of(eng, entity, row)?;
            crate::scene::announce_leaving(eng, &[target]);
            crate::scene::free_node(eng, target);
            Ok(())
        }
        Action::Visible => {
            let target = target_of(eng, entity, row)?;
            let on = match &row.value {
                Value::Bool(b) => *b,
                Value::Num(n) => *n != 0.0,
                _ => true,
            };
            crate::scene::set_visible(eng, target, on);
            Ok(())
        }
        Action::Call => {
            let named = text_of(&row.value);
            // A row hearing another node and naming no method calls the
            // event's handler, as a listener would.
            let method = if named.is_empty() && !row.from.is_empty() {
                hooks::hook_of(row.heard_name()).to_string()
            } else {
                named
            };
            let target = target_of(eng, entity, row)?;
            if let Some(host) = eng.script_host() {
                let mut args = args.to_vec();
                args.push(source.map_or(Value::Nil, |source| {
                    Value::Node(crate::node_id_of(source).0)
                }));
                let on = if row.target.is_empty() {
                    answerer(eng, host.as_ref(), entity, &method)
                } else {
                    target
                };
                host.call_on(crate::node_id_of(on), &method, &args);
            }
            Ok(())
        }
        // The rest reach verbs core does not own. Each plugin that owns one
        // registers its runner at load, so `bindings` never links against
        // animation, audio or the web.
        other => {
            let target = target_of(eng, entity, row)?;
            let runner = {
                let runners = eng.resource::<Runners>();
                let runners = runners.borrow();
                runners.get(other)
            };
            match runner {
                Some(run) => run(eng, target, &row.value),
                None => bail!("nothing in this build runs the `{}` action", other.word()),
            }
        }
    }
}

/// What one action does, for the actions core cannot run itself.
pub type Runner = std::rc::Rc<dyn Fn(&Engine, Entity, &Value) -> Result<()>>;

/// The runners registered for those actions, by action.
///
/// A registry rather than an event: a binding is a call, and a call that
/// silently did nothing because a plugin was off is worse than one that says
/// so. Missing a runner is an error naming the action.
#[derive(Default)]
pub struct Runners {
    registered: Vec<(Action, Runner)>,
}

impl Runners {
    /// Say what runs `action`, replacing whatever ran it before.
    pub fn set(&mut self, action: Action, run: Runner) {
        self.registered.retain(|(known, _)| *known != action);
        self.registered.push((action, run));
    }

    /// Whether something registered a runner for `action`.
    #[must_use]
    pub fn has(&self, action: Action) -> bool {
        self.registered.iter().any(|(known, _)| *known == action)
    }

    fn get(&self, action: Action) -> Option<Runner> {
        self.registered
            .iter()
            .find(|(known, _)| *known == action)
            .map(|(_, run)| run.clone())
    }
}

/// Register a runner for one action.
pub fn set_runner(eng: &Engine, action: Action, run: Runner) {
    let runners = eng.resource::<Runners>();
    runners.borrow_mut().set(action, run);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::variables::{VarType, Variables};

    fn variables(rows: &[(&str, VarType, Value)]) -> Variables {
        let mut variables = Variables::default();
        for (name, kind, value) in rows {
            variables.declare(name, *kind, value);
        }
        variables
    }

    #[test]
    fn a_comparison_reads_the_variable_it_names() {
        let held = variables(&[("score", VarType::Int, Value::Num(3.0))]);
        let condition = parse_condition("score >= 3").unwrap().unwrap();
        assert!(condition.holds(&held));
        assert!(!parse_condition("score > 3").unwrap().unwrap().holds(&held));
        assert!(parse_condition("score != 4").unwrap().unwrap().holds(&held));
    }

    #[test]
    fn a_bare_name_asks_whether_the_flag_is_set() {
        let held = variables(&[("open", VarType::Bool, Value::Bool(true))]);
        assert!(parse_condition("open").unwrap().unwrap().holds(&held));
    }

    #[test]
    fn clauses_join_with_and_and_or() {
        let held = variables(&[
            ("score", VarType::Int, Value::Num(5.0)),
            ("lives", VarType::Int, Value::Num(0.0)),
        ]);
        assert!(
            parse_condition("score >= 3 && lives == 0")
                .unwrap()
                .unwrap()
                .holds(&held)
        );
        assert!(
            !parse_condition("score >= 9 && lives == 0")
                .unwrap()
                .unwrap()
                .holds(&held)
        );
        assert!(
            parse_condition("score >= 9 || lives == 0")
                .unwrap()
                .unwrap()
                .holds(&held)
        );
    }

    // A condition over a name nothing declared is false, not an error: a
    // level without that variable simply never satisfies the row.
    #[test]
    fn an_undeclared_variable_never_satisfies_a_row() {
        let held = variables(&[]);
        assert!(!parse_condition("score >= 1").unwrap().unwrap().holds(&held));
    }

    #[test]
    fn text_compares_as_text() {
        let held = variables(&[("who", VarType::Text, Value::Str("ana".into()))]);
        assert!(
            parse_condition("who == \"ana\"")
                .unwrap()
                .unwrap()
                .holds(&held)
        );
        assert!(
            !parse_condition("who == \"bob\"")
                .unwrap()
                .unwrap()
                .holds(&held)
        );
    }

    #[test]
    fn a_row_names_an_event_and_an_action_this_build_knows() {
        let row: toml::Value = toml::from_str(
            r#"
event = "pointer_click"
when = "score >= 3"
action = "set_state"
target = "../Door"
value = "open"
"#,
        )
        .unwrap();
        let binding = parse_binding(&row).unwrap();
        assert_eq!(binding.event, "pointer_click");
        assert_eq!(binding.action, Action::SetState);
        assert_eq!(binding.target, "../Door");
        assert_eq!(binding.value, Value::Str("open".into()));
        assert!(binding.when.is_some());

        let bad: toml::Value =
            toml::from_str("event = \"pointer_click\"\naction = \"teleport\"").unwrap();
        let err = parse_binding(&bad).unwrap_err().to_string();
        assert!(err.contains("no action `teleport`"), "{err}");

        let unknown: toml::Value =
            toml::from_str("event = \"telepathy\"\naction = \"set_state\"").unwrap();
        let err = parse_binding(&unknown).unwrap_err().to_string();
        assert!(err.contains("no event `telepathy`"), "{err}");
    }

    #[test]
    fn a_row_hears_another_node_only_for_what_that_node_emits() {
        let heard: toml::Value =
            toml::from_str("event = \"emitted:rang\"\naction = \"call\"\nfrom = \"../Bell\"")
                .unwrap();
        let binding = parse_binding(&heard).unwrap();
        assert_eq!(
            (binding.from.as_str(), binding.heard_name()),
            ("../Bell", "rang")
        );
        let clicked: toml::Value =
            toml::from_str("event = \"pointer_click\"\nfrom = \"../Bell\"").unwrap();
        let err = parse_binding(&clicked).unwrap_err().to_string();
        assert!(err.contains("hears what another node emits"), "{err}");
    }

    // What the component writes back is what a scene file would say, so a
    // save through the editor is the file the author wrote.
    #[test]
    fn a_row_round_trips_through_the_component() {
        let row: toml::Value = toml::from_str(
            r#"
event = "pointer_enter"
action = "set_variable"
target = "score"
value = 3.0
"#,
        )
        .unwrap();
        let binding = parse_binding(&row).unwrap();
        let written = Property::to_value(&BindingRow::from_value(&row).unwrap());
        let again = parse_binding(&written).unwrap();
        assert_eq!(again.event, binding.event);
        assert_eq!(again.action, binding.action);
        assert_eq!(again.target, binding.target);
        assert_eq!(again.value, binding.value);
    }
}
