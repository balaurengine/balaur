//! Who hears a node, and the deliveries a listener for [`DELIVERED`] is told
//! of: what a binding row hears, and the record kept while something listens.

use super::{
    Cause, DELIVERED, Engine, Entity, EventState, Listener, Queued, SmolStr, Value, count, how,
    row_event,
};

/// The keys of a [`hearers`] entry and a [`DELIVERED`] one.
pub(super) mod keys {
    pub(super) const EVENT: &str = "event";
    pub(super) const BY: &str = "by";
    pub(super) const HOW: &str = "how";
    pub(super) const FROM: &str = "from";
    pub(super) const TO: &str = "to";
    pub(super) const PUMP: &str = "pump";
    pub(super) const CAUSE: &str = "cause";
    pub(super) const CAUSE_FROM: &str = "cause_from";
    pub(super) const ANYONE: &str = "anyone";
}

/// One hearer handed one event.
pub(super) struct Delivery {
    event: SmolStr,
    from: Option<Entity>,
    to: Option<Entity>,
    how: &'static str,
    pump: u64,
    cause: Option<(SmolStr, Option<Entity>)>,
}

/// Each hearer of what `entity` sends, as `{ event, by, how, anyone }` maps:
/// its own hooks and rows, the rows and listeners naming it or every sender
/// (`anyone`), and the awaits (`by` nil). For a tool drawing who hears what.
#[must_use]
pub fn hearers(eng: &Engine, entity: Entity) -> Vec<Value> {
    let mut out = Vec::new();
    let node = |e: Entity| Value::Node(crate::node_id_of(e).0);
    let mut add = |event: &str, by: Option<Entity>, how: &'static str, anyone: bool| {
        out.push(Value::Map(vec![
            (keys::EVENT.into(), Value::Str(event.into())),
            (keys::BY.into(), by.map_or(Value::Nil, node)),
            (keys::HOW.into(), Value::Str(how.into())),
            (keys::ANYONE.into(), Value::Bool(anyone)),
        ]));
    };
    if let Some(host) = eng.script_host() {
        let id = crate::node_id_of(entity);
        let mut sent = crate::scene_api::sent_by(eng, entity);
        sent.extend(
            crate::hooks::BINDABLE
                .iter()
                .map(|name| (*name).to_string()),
        );
        sent.sort();
        sent.dedup();
        for name in sent {
            if host.has_method(id, &crate::hooks::hook_of(&name)) {
                add(&name, Some(entity), how::HOOK, false);
            }
        }
    }
    let holders: Vec<Entity> = {
        let world = eng.world();
        if let Ok(rows) = world.get::<&crate::bindings::Bindings>(entity) {
            for row in rows.rows.iter().filter(|row| row.from.is_empty()) {
                add(row.heard_name(), Some(entity), how::ROW, false);
            }
        }
        eng.try_resource::<EventState>()
            .map(|state| state.borrow().rows.values().flatten().copied().collect())
            .unwrap_or_default()
    };
    let mut seen = Vec::new();
    for holder in holders {
        if seen.contains(&holder) {
            continue;
        }
        seen.push(holder);
        let world = eng.world();
        let Ok(rows) = world.get::<&crate::bindings::Bindings>(holder) else {
            continue;
        };
        for row in rows.rows.iter().filter(|row| !row.from.is_empty()) {
            let anyone = row.from == crate::bindings::ANYONE;
            if anyone || crate::scene::find_node(&world, holder, &row.from) == Some(entity) {
                add(row.heard_name(), Some(holder), how::ROW, anyone);
            }
        }
    }
    let Some(state) = eng.try_resource::<EventState>() else {
        return out;
    };
    let state = state.borrow();
    let mut listened: Vec<(&SmolStr, &Option<Entity>, &Vec<Listener>)> = state
        .listeners
        .iter()
        .filter(|((_, from), _)| from.is_none() || *from == Some(entity))
        .map(|((name, from), held)| (name, from, held))
        .collect();
    listened.sort_by_key(|(name, from, _)| (name.as_str(), from.is_none()));
    for (name, from, held) in listened {
        for listener in held {
            add(name, Some(listener.entity), how::LISTEN, from.is_none());
        }
    }
    for (name, from, _) in &state.waiters {
        if from.is_none() || *from == Some(entity) {
            add(name, None, how::AWAIT, from.is_none());
        }
    }
    out
}

/// Whether [`DELIVERED`] is being kept: something listened at the last pump.
pub(super) fn recording(eng: &Engine) -> bool {
    eng.try_resource::<EventState>()
        .is_some_and(|state| state.borrow().recording)
}

/// Note that `to` was handed `event` from `from`, `how`, while recording;
/// `cause` is the event whose handler sent it.
pub(super) fn record(
    eng: &Engine,
    (event, from): (&str, Option<Entity>),
    to: Option<Entity>,
    how: &'static str,
    cause: Option<&Cause>,
) {
    let Some(state) = eng.try_resource::<EventState>() else {
        return;
    };
    let mut state = state.borrow_mut();
    if !state.recording || event == DELIVERED {
        return;
    }
    // copy: a SmolStr, kept in the record past the delivery.
    let cause = cause.map(|c| (c.name.clone(), c.from));
    let pump = state.pumps;
    state.deliveries.push(Delivery {
        event: event.into(),
        from,
        to,
        how,
        pump,
        cause,
    });
}

/// `entity`'s rows are now `rows`: keep the ones hearing another node's event
/// where the pump finds them.
pub fn rows_hear(eng: &Engine, entity: Entity, rows: &[crate::bindings::Binding]) {
    let Some(state) = eng.try_resource::<EventState>() else {
        return;
    };
    let mut state = state.borrow_mut();
    let mut touched: Vec<SmolStr> = Vec::new();
    state.rows.retain(|name, holders| {
        if holders.contains(&entity) {
            holders.retain(|held| *held != entity);
            touched.push(name.clone());
        }
        !holders.is_empty()
    });
    for row in rows.iter().filter(|row| !row.from.is_empty()) {
        let name = SmolStr::new(row.heard_name());
        let holders = state.rows.entry(name.clone()).or_default();
        if !holders.contains(&entity) {
            holders.push(entity);
        }
        touched.push(name);
    }
    for name in touched {
        state.listening(&name, None);
    }
}

/// Who the rows of `holders` hear `name` from: every sender, or these nodes.
pub(super) fn row_senders(
    eng: &Engine,
    holders: Option<&Vec<Entity>>,
    name: &str,
) -> (bool, Vec<Entity>) {
    let mut anyone = false;
    let mut senders = Vec::new();
    let Some(holders) = holders else {
        return (anyone, senders);
    };
    let event = row_event(name);
    let world = eng.world();
    for holder in holders {
        let Ok(rows) = world.get::<&crate::bindings::Bindings>(*holder) else {
            continue;
        };
        for row in rows
            .rows
            .iter()
            .filter(|row| row.event == event && !row.from.is_empty())
        {
            if row.from == crate::bindings::ANYONE {
                anyone = true;
            } else if let Some(sender) = crate::scene::find_node(&world, *holder, &row.from) {
                senders.push(sender);
            }
        }
    }
    (anyone, senders)
}

/// [`row_senders`] for `name`, read from the state.
pub(super) fn rows_hearing(eng: &Engine, name: &str) -> (bool, Vec<Entity>) {
    let Some(state) = eng.try_resource::<EventState>() else {
        return (false, Vec::new());
    };
    // copy: the rows are read while hearing them may change them.
    let holders = state.borrow().rows.get(name).cloned();
    row_senders(eng, holders.as_ref(), name)
}

/// Say [`DELIVERED`] with what was handed over since it was last said, once
/// for each scope it is heard from, and keep the next pump's only if anything
/// still listens.
pub(super) fn say_delivered(eng: &Engine, state: &mut EventState) {
    state.pumps += 1;
    let mut scopes: Vec<Option<Entity>> = state
        .listeners
        .iter()
        .filter(|((name, _), heard)| name == DELIVERED && !heard.is_empty())
        .map(|((_, from), _)| *from)
        .collect();
    let (anyone, senders) = row_senders(eng, state.rows.get(DELIVERED), DELIVERED);
    scopes.extend(senders.into_iter().map(Some).chain(anyone.then_some(None)));
    scopes.dedup();
    let deliveries = std::mem::take(&mut state.deliveries);
    state.recording = !scopes.is_empty();
    if deliveries.is_empty() {
        return;
    }
    let world = eng.world();
    let node =
        |entity: Option<Entity>| entity.map_or(Value::Nil, |e| Value::Node(crate::node_id_of(e).0));
    for scope in scopes {
        let under = |sender: Option<Entity>| match (scope, sender) {
            (None, _) => true,
            (Some(_), None) => false,
            (Some(scope), Some(mut at)) => loop {
                if at == scope {
                    break true;
                }
                match world.get::<&crate::scene::Parent>(at) {
                    Ok(parent) => at = parent.0,
                    Err(_) => break false,
                }
            },
        };
        let list: Vec<Value> = deliveries
            .iter()
            .filter(|one| under(one.from))
            .map(|one| {
                let (cause, cause_from) = one
                    .cause
                    .as_ref()
                    .map_or((Value::Nil, Value::Nil), |(name, from)| {
                        (Value::Str(name.as_str().into()), node(*from))
                    });
                Value::Map(vec![
                    (keys::EVENT.into(), Value::Str(one.event.as_str().into())),
                    (keys::FROM.into(), node(one.from)),
                    (keys::TO.into(), node(one.to)),
                    (keys::HOW.into(), Value::Str(one.how.into())),
                    (keys::PUMP.into(), count(one.pump)),
                    (keys::CAUSE.into(), cause),
                    (keys::CAUSE_FROM.into(), cause_from),
                ])
            })
            .collect();
        if list.is_empty() {
            continue;
        }
        state.queued.push(Queued {
            name: DELIVERED.into(),
            from: scope,
            payload: Value::List(list),
            announced: false,
            scoped: scope.is_some(),
            cause: None,
        });
    }
}

/// Each emitter's own `emitted:<name>` rows first, the way a node's bindings
/// run before its script: they need no script to be heard. A core hook's
/// name keeps its one spelling, so it has no `emitted:` rows.
pub(super) fn own_rows(eng: &Engine, queued: &[Queued]) {
    for event in queued {
        if let Some(from) = event.from
            && !event.announced
            && !event.scoped
            && !crate::hooks::BINDABLE.contains(&event.name.as_str())
        {
            let row = format!("{}{}", crate::hooks::EMITTED, event.name);
            if crate::bindings::fire(eng, from, &row, std::slice::from_ref(&event.payload)) {
                record(
                    eng,
                    (&event.name, Some(from)),
                    Some(from),
                    how::ROW,
                    event.cause.as_ref(),
                );
            }
        }
    }
}

/// The rows on other nodes that hear `name` from `from`, run before its
/// listeners.
pub(super) fn rows_deliver(
    eng: &Engine,
    (name, from): (&SmolStr, Option<Entity>),
    scoped: bool,
    payload: &Value,
    cause: Option<&Cause>,
) {
    let holders = {
        let state = eng.resource::<EventState>();
        // copy: the rows are read while hearing them may change them.
        state.borrow().rows.get(name).cloned()
    };
    let Some(holders) = holders else {
        return;
    };
    let event = row_event(name);
    for holder in holders {
        if crate::bindings::fire_heard(
            eng,
            holder,
            &event,
            from,
            scoped,
            std::slice::from_ref(payload),
        ) {
            record(eng, (name, from), Some(holder), how::ROW, cause);
        }
    }
}
