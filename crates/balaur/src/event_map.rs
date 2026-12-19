//! A project's events as a map, read from its scene files and scripts with
//! nothing running: who sends each name, who hears it, which event's handler
//! sends which, and what in that is wrong.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use balaur_core::attachments::{self, Leads, SceneFacts};
use balaur_core::bindings::ANYONE;
use balaur_core::events;
use balaur_script_bs::{BsHost, NamedCall, Names, Pos};

use super::Finding;

mod machines;
mod typed_calls;

/// How a place sends or hears an event.
pub mod how {
    /// A script's `event` item: its node may send the name.
    pub const DECLARED: &str = "event";
    /// An `emit` call.
    pub const EMIT: &str = "emit";
    /// A binding row: one that hears, or one whose action is `emit`.
    pub const ROW: &str = "row";
    /// The engine says it; a script's `on_<name>` hears it on its own node.
    pub const ENGINE: &str = "engine";
    pub const HOOK: &str = "hook";
    pub const LISTEN: &str = "listen";
    pub const AWAIT: &str = "await";
}

/// The codes the map's findings carry, which `expect-lint` names.
pub mod rule {
    /// Each rule's constant, and `ALL` holding every one: a rule cannot be
    /// declared without being one an `expect-lint` may name.
    macro_rules! rules {
        ($($name:ident = $code:literal,)*) => {
            $(pub const $name: &str = $code;)*
            pub(in crate::event_map) const ALL: &[&str] = &[$($name),*];
        };
    }

    rules! {
        UNHEARD = "event-unheard",
        UNSENT = "event-unsent",
        TWICE = "event-heard-twice",
        CALLS_NOTHING = "row-calls-nothing",
        FROM_NOWHERE = "row-from-nowhere",
        LISTEN_AS_ROW = "listen-as-row",
        UNTYPED_CALL = "untyped-call",
        CYCLE = "event-cycle",
        CONDITION_UNSET = "machine-condition-unset",
        CHECK_MISSING = "machine-check-missing",
        STATE_UNREACHED = "machine-state-unreached",
    }

    /// An `expect-lint` naming a rule neither the map nor a script lint has,
    /// or one of the map's with no reason.
    pub const EXPECTS_NOTHING: &str = balaur_script_bs::STALE_EXPECTATION;
}

/// Where a finding is silenced: the line above it, `// expect-lint <rule> why`.
const EXPECT: &str = balaur_script_bs::EXPECT_LINT;
const LISTEN: &str = "listen";
const NEXT: &str = "next";
const INIT: &str = "init";
/// The node itself, as a path.
const SELF: &str = ".";
/// Where a library's files sit, whose own events are its users' to hear.
const LIBRARIES: [&str; 2] = ["deps/", "addons/"];
/// The longest cycle the map looks for, and how many it lists.
const CYCLE_LENGTH: usize = 8;
const CYCLES: usize = 64;
/// How many helpers deep a parameter is followed into an `emit`.
const FORWARD_DEPTH: usize = 8;

/// One place that sends or hears an event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub file: String,
    pub line: usize,
    pub column: usize,
    /// One of [`how`].
    pub how: &'static str,
    /// Whose event a hearer hears: a path from its node, `.` the node itself,
    /// `*` every sender, empty when code works it out.
    pub from: String,
    /// The method a hearer runs, or the function an `emit` is written in.
    pub handler: String,
}

/// One event's senders and hearers, and the events its handlers send.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Event {
    pub senders: Vec<Place>,
    pub hearers: Vec<Place>,
    pub leads_to: BTreeSet<String>,
}

/// The whole map.
#[derive(Clone, Debug, Default)]
pub struct EventMap {
    pub events: BTreeMap<String, Event>,
    /// Each cycle once, from its first name in order: `[a, b]` is `a` sending
    /// `b` and `b` sending `a`.
    pub cycles: Vec<Vec<String>>,
    pub findings: Vec<Finding>,
}

impl EventMap {
    fn event(&mut self, name: &str) -> &mut Event {
        self.events.entry(name.to_string()).or_default()
    }

    /// The map as text: each event, who sends it, who hears it, what its
    /// handlers send; then the cycles.
    #[must_use]
    pub fn to_text(&self) -> String {
        use std::fmt::Write as _;
        let mut out = String::new();
        let at = |p: &Place| {
            let from = if p.from.is_empty() || p.how == how::DECLARED || p.how == how::EMIT {
                String::new()
            } else {
                format!(" from {}", p.from)
            };
            let handler = if p.handler.is_empty() {
                String::new()
            } else {
                format!(" -> {}", p.handler)
            };
            format!("{} {}:{}{from}{handler}", p.how, p.file, p.line)
        };
        for (name, event) in &self.events {
            let _ = writeln!(out, "{name}");
            for sender in &event.senders {
                let _ = writeln!(out, "  sent   {}", at(sender));
            }
            for hearer in &event.hearers {
                let _ = writeln!(out, "  heard  {}", at(hearer));
            }
            if !event.leads_to.is_empty() {
                let sends: Vec<&str> = event.leads_to.iter().map(String::as_str).collect();
                let _ = writeln!(out, "  sends  {}", sends.join(", "));
            }
        }
        for cycle in &self.cycles {
            let mut round = cycle.clone();
            round.push(cycle[0].clone());
            let _ = writeln!(out, "cycle  {}", round.join(" -> "));
        }
        out
    }
}

/// Whether `call` sends its first argument as an event: `events::emit` or a
/// node's `.emit`, where the file has no `events` module or `emit` of its own.
fn sends(callee: &str, method: bool, names: &Names) -> bool {
    if method {
        callee == events::SENDING && !names.declared_methods.iter().any(|m| m == events::SENDING)
    } else {
        engines(names) && callee == format!("{}::{}", events::MODULE, events::SENDING)
    }
}

/// What `callee`, written in `rel`, is known by across the project: the file's
/// own function by the file's name, another's as written.
fn key_of(rel: &str, callee: &str) -> String {
    if callee.contains("::") {
        let mut parts: Vec<&str> = callee.rsplitn(3, "::").take(2).collect();
        parts.reverse();
        return parts.join("::");
    }
    let stem = rel.rsplit('/').next().unwrap_or(rel);
    let stem = stem.split('.').next().unwrap_or(stem);
    format!("{stem}::{callee}")
}

/// Per `file::function`, the parameter it sends as an event's name, and the
/// text around it.
type Forwards = BTreeMap<String, Vec<(usize, (String, String))>>;

/// Each function that sends the event one of its parameters names, as
/// `emit(name)` or through another such function: its parameter's place and
/// the text around it. A helper's caller then names the event.
fn forwarders(names: &BTreeMap<String, Names>) -> Forwards {
    let mut out: Forwards = BTreeMap::new();
    for (rel, file) in names {
        for pass in &file.passes {
            if pass.index == 0 && sends(&pass.callee, pass.method, file) {
                out.entry(key_of(rel, &pass.within))
                    .or_default()
                    .push((pass.param, pass.around.clone()));
            }
        }
    }
    for _ in 0..FORWARD_DEPTH {
        let mut more = Vec::new();
        for (rel, file) in names {
            for pass in &file.passes {
                let Some(known) = out.get(&key_of(rel, &pass.callee)) else {
                    continue;
                };
                for (_, (before, after)) in known.iter().filter(|(at, _)| *at == pass.index) {
                    let around = (
                        format!("{before}{}", pass.around.0),
                        format!("{}{after}", pass.around.1),
                    );
                    more.push((key_of(rel, &pass.within), (pass.param, around)));
                }
            }
        }
        let mut grew = false;
        for (key, entry) in more {
            let held = out.entry(key).or_default();
            if !held.contains(&entry) {
                held.push(entry);
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    out
}

/// Each event a file sends by name: `(name, where, the function it is in)`.
fn sent(rel: &str, names: &Names, forwards: &Forwards) -> Vec<(String, Pos, String)> {
    let mut out = Vec::new();
    for call in &names.calls {
        if sends(&call.callee, call.method, names)
            && let Some((name, pos)) = spelled(call, 0)
        {
            out.push((name.to_string(), pos, call.within.clone()));
        }
        if let Some(known) = forwards.get(&key_of(rel, &call.callee)) {
            for (index, (before, after)) in known {
                if let Some((name, _)) = spelled(call, *index) {
                    out.push((
                        format!("{before}{name}{after}"),
                        call.pos,
                        call.within.clone(),
                    ));
                }
            }
        }
    }
    out
}

/// Whether `events::` in the file is the engine's.
fn engines(names: &Names) -> bool {
    !names.uses.iter().any(|module| module == events::MODULE)
}

fn spelled(call: &NamedCall, index: usize) -> Option<(&str, Pos)> {
    call.args
        .iter()
        .find(|(at, ..)| *at == index)
        .map(|(_, text, pos)| (text.as_str(), *pos))
}

fn node_arg(call: &NamedCall, index: usize) -> Option<&str> {
    call.nodes
        .iter()
        .find(|(at, _)| *at == index)
        .map(|(_, path)| path.as_str())
}

/// Whether a library's file, an addon's or a dependency's: its own events
/// are for its users to hear, and its own code its own to share.
pub(crate) fn library(file: &str) -> bool {
    LIBRARIES.iter().any(|prefix| file.starts_with(prefix))
}

/// Whether the line above `line` of `source` says `expect-lint rule`.
fn expected(source: Option<&String>, line: usize, rule: &str) -> bool {
    let Some(source) = source else {
        return false;
    };
    line >= 2
        && source
            .lines()
            .nth(line - 2)
            .is_some_and(|above| above.trim_start().starts_with(&format!("{EXPECT}{rule}")))
}

/// Everything a file's functions reach from `start`, `start` among them.
fn reached(names: &Names, start: &str) -> BTreeSet<String> {
    let mut seen = BTreeSet::from([start.to_string()]);
    let mut todo = vec![start.to_string()];
    while let Some(at) = todo.pop() {
        for (_, callee) in names.reaches.iter().filter(|(caller, _)| *caller == at) {
            if seen.insert(callee.clone()) {
                todo.push(callee.clone());
            }
        }
    }
    seen
}

/// The project's scripts read, and its scenes.
struct Read {
    sources: BTreeMap<String, String>,
    names: BTreeMap<String, Names>,
    scenes: Vec<SceneFacts>,
    /// Each script by the scene nodes that carry it, as (scene, node).
    carried: BTreeMap<String, Vec<(usize, usize)>>,
    engine: events::Names,
    /// Every method a script declares, by name: a handler anything may reach.
    methods: BTreeSet<String>,
    /// Every string a script spells, and builds around values.
    strings: BTreeSet<String>,
    /// What each script sends, by name: see [`sent`].
    sends: BTreeMap<String, Vec<(String, Pos, String)>>,
    patterns: Vec<Vec<String>>,
}

impl Read {
    fn new(engine: &balaur_core::Engine, host: &BsHost, project_root: &Path) -> Self {
        use balaur_script::ScriptCompiler as _;
        let sources =
            super::event_names::project_files(engine, project_root, host.extensions(), false);
        let mut names = BTreeMap::new();
        let mut methods = BTreeSet::new();
        let mut strings = BTreeSet::new();
        let mut patterns = Vec::new();
        for (rel, source) in &sources {
            if let Some(read) = host.names(rel, source) {
                // copy: one set across files, while each file keeps its own names.
                methods.extend(read.methods.iter().map(|(m, _)| m.clone()));
                methods.extend(read.declared_methods.iter().cloned());
                strings.extend(read.strings.iter().cloned());
                patterns.extend(read.patterns.iter().cloned());
                names.insert(rel.clone(), read);
            }
        }
        let forwards = forwarders(&names);
        let sends = names
            .iter()
            // copy: a second map, keyed by the same files.
            .map(|(rel, file)| (rel.clone(), sent(rel, file, &forwards)))
            .collect();
        let scenes = attachments::scene_facts(project_root);
        let mut carried: BTreeMap<String, Vec<(usize, usize)>> = BTreeMap::new();
        for (s, scene) in scenes.iter().enumerate() {
            for (n, node) in scene.nodes.iter().enumerate() {
                if let Some(script) = &node.script {
                    carried.entry(script.clone()).or_default().push((s, n));
                }
            }
        }
        Self {
            sources,
            names,
            scenes,
            carried,
            engine: events::names(engine),
            methods,
            strings,
            sends,
            patterns,
        }
    }

    /// The script of the node `target` leads to from `node`, or of `node`
    /// itself: the node's own, or the root's of the scene it places.
    fn script_at(&self, scene: usize, node: usize, target: &str) -> Option<&String> {
        let facts = &self.scenes[scene];
        let Leads::Node(at) = facts.leads(node, target) else {
            return None;
        };
        let reached = &facts.nodes[at];
        reached.script.as_ref().or_else(|| {
            let placed = reached.instance.as_ref()?;
            let inner = self.scenes.iter().find(|scene| scene.file == *placed)?;
            let root = inner
                .nodes
                .iter()
                .find(|n| n.parent.is_none() && !n.inside)?;
            root.script.as_ref()
        })
    }

    /// Whether `text` could be a string some script builds around values.
    fn built(&self, text: &str) -> bool {
        self.patterns.iter().any(|pieces| fits(pieces, text))
    }
}

/// Whether `text` could be the string `pieces` builds around its values.
fn fits(pieces: &[String], text: &str) -> bool {
    let [first, between @ .., last] = pieces else {
        return false;
    };
    if first.is_empty() && last.is_empty() && between.iter().all(String::is_empty) {
        return false;
    }
    if !text.starts_with(first.as_str()) || text.len() < first.len() + last.len() {
        return false;
    }
    let mut rest = &text[first.len()..];
    for piece in between {
        match rest.find(piece.as_str()) {
            Some(at) => rest = &rest[at + piece.len()..],
            None => return false,
        }
    }
    rest.ends_with(last.as_str())
}

fn place(file: &str, pos: Pos, how: &'static str) -> Place {
    Place {
        file: file.to_string(),
        line: pos.line as usize,
        column: pos.col as usize,
        how,
        from: String::new(),
        handler: String::new(),
    }
}

/// The project's events as a map: who sends and hears each, which handler
/// sends which, the cycles, and what is wrong in it. No script runs; `extra`
/// are the modules the project runs with, which declare events of their own.
///
/// # Errors
/// If the project will not boot.
pub fn of(
    project_root: &std::path::Path,
    extra: crate::ExtraPlugins<'_>,
) -> anyhow::Result<EventMap> {
    crate::with_host(project_root, extra, |engine, host| {
        Ok(build(engine, host, project_root, None))
    })
}

/// The project's map, with what is wrong in it, the names nothing announces
/// among it. Findings on scripts are kept for those `checked` names; every
/// scene's are kept.
pub(crate) fn build(
    engine: &balaur_core::Engine,
    host: &BsHost,
    project_root: &Path,
    checked: Option<&BTreeSet<String>>,
) -> EventMap {
    let read = Read::new(engine, host, project_root);
    let mut map = EventMap::default();
    senders(&read, &mut map);
    hearers(&read, &mut map);
    links(&read, &mut map);
    map.cycles = cycles(&map);
    let mut found = findings(&read, &map);
    machines::findings(&read, project_root, &mut found);
    found.extend(super::event_names::findings(
        engine,
        host,
        project_root,
        checked,
    ));
    found.retain(|f| {
        let scene = std::path::Path::new(&f.file)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"));
        scene || checked.is_none_or(|checked| checked.contains(&f.file))
    });
    found.sort_by(|a, b| (&a.file, a.line, a.column).cmp(&(&b.file, b.line, b.column)));
    found.dedup();
    map.findings = found;
    map
}

fn senders(read: &Read, map: &mut EventMap) {
    for (rel, names) in &read.names {
        for event in &names.events {
            map.event(&event.name)
                .senders
                .push(place(rel, event.pos, how::DECLARED));
        }
        for (name, pos, within) in &read.sends[rel] {
            let mut at = place(rel, *pos, how::EMIT);
            at.handler.clone_from(within);
            map.event(name).senders.push(at);
        }
    }
    for scene in &read.scenes {
        for node in &scene.nodes {
            for row in node
                .rows
                .iter()
                .filter(|row| row.action == balaur_core::bindings::Action::Emit.word())
            {
                map.event(&row.value).senders.push(Place {
                    file: scene.file.clone(),
                    line: row.line,
                    column: row.column,
                    how: how::ROW,
                    from: String::new(),
                    handler: node.name.clone(),
                });
            }
        }
    }
}

/// The name a row hears: `emitted:` off, or a core hook's as it is.
fn row_heard(event: &str) -> &str {
    event
        .strip_prefix(balaur_core::hooks::EMITTED)
        .unwrap_or(event)
}

fn hearers(read: &Read, map: &mut EventMap) {
    for (rel, names) in &read.names {
        for call in &names.calls {
            if call.method || !engines(names) {
                continue;
            }
            let Some(function) = call
                .callee
                .strip_prefix(events::MODULE)
                .and_then(|rest| rest.strip_prefix("::"))
            else {
                continue;
            };
            let (index, how) = match function {
                LISTEN => (1, how::LISTEN),
                NEXT => (0, how::AWAIT),
                _ => continue,
            };
            let Some((name, pos)) = spelled(call, index) else {
                continue;
            };
            let sender = index + 1;
            let mut at = place(rel, pos, how);
            at.from = if call.arity <= sender {
                ANYONE.to_string()
            } else {
                node_arg(call, sender).unwrap_or_default().to_string()
            };
            at.handler = if how == how::LISTEN {
                format!("{}{name}", events::HANDLER_PREFIX)
            } else {
                call.within.clone()
            };
            map.event(name).hearers.push(at);
        }
        for (method, pos) in &names.methods {
            if let Some(name) = method.strip_prefix(events::HANDLER_PREFIX)
                && read.engine.announces(name)
            {
                let mut at = place(rel, *pos, how::HOOK);
                at.from = SELF.to_string();
                at.handler.clone_from(method);
                map.event(name).hearers.push(at);
                if map.events[name]
                    .senders
                    .iter()
                    .all(|s| s.how != how::ENGINE)
                {
                    map.event(name)
                        .senders
                        .push(place("", Pos::default(), how::ENGINE));
                }
            }
        }
    }
    for scene in &read.scenes {
        for node in &scene.nodes {
            for row in &node.rows {
                let name = row_heard(&row.event);
                if name.is_empty() {
                    continue;
                }
                let handler = match row.action.as_str() {
                    action if action == balaur_core::bindings::Action::Call.word() => {
                        if row.value.is_empty() && !row.from.is_empty() {
                            format!("{}{name}", events::HANDLER_PREFIX)
                        } else {
                            row.value.clone()
                        }
                    }
                    action => format!("{action} {}", row.value),
                };
                map.event(name).hearers.push(Place {
                    file: scene.file.clone(),
                    line: row.line,
                    column: row.column,
                    how: how::ROW,
                    from: if row.from.is_empty() {
                        SELF.to_string()
                    } else {
                        row.from.clone()
                    },
                    handler,
                });
            }
        }
    }
}

/// What a handler of each event sends: through the file's own functions it
/// calls, and a row whose action is `emit`.
fn links(read: &Read, map: &mut EventMap) {
    let mut found: Vec<(String, String)> = Vec::new();
    let sent_by = |rel: &str, handler: &str| -> Vec<String> {
        let reach = reached(&read.names[rel], handler);
        read.sends[rel]
            .iter()
            .filter(|(.., within)| reach.contains(within))
            // copy: the names leave with the map, past the read.
            .map(|(name, ..)| name.clone())
            .collect()
    };
    for (rel, names) in &read.names {
        for call in &names.calls {
            let listened = !call.method
                && engines(names)
                && call.callee == format!("{}::{LISTEN}", events::MODULE);
            if let Some((name, _)) = spelled(call, 1).filter(|_| listened) {
                let handler = format!("{}{name}", events::HANDLER_PREFIX);
                for sent in sent_by(rel, &handler) {
                    found.push((name.to_string(), sent));
                }
            }
        }
        for (method, _) in &names.methods {
            if let Some(name) = method.strip_prefix(events::HANDLER_PREFIX)
                && read.engine.announces(name)
            {
                for sent in sent_by(rel, method) {
                    found.push((name.to_string(), sent));
                }
            }
        }
    }
    for (s, scene) in read.scenes.iter().enumerate() {
        for (n, node) in scene.nodes.iter().enumerate() {
            for row in &node.rows {
                let name = row_heard(&row.event);
                if row.action == balaur_core::bindings::Action::Emit.word() {
                    found.push((name.to_string(), row.value.clone()));
                    continue;
                }
                if row.action != balaur_core::bindings::Action::Call.word() {
                    continue;
                }
                let handler = if row.value.is_empty() {
                    format!("{}{name}", events::HANDLER_PREFIX)
                } else {
                    row.value.clone()
                };
                let script = read.script_at(s, n, &row.target);
                if let Some(script) = script.filter(|script| read.names.contains_key(*script)) {
                    for sent in sent_by(script, &handler) {
                        found.push((name.to_string(), sent));
                    }
                }
            }
        }
    }
    for (from, to) in found {
        map.event(&from).leads_to.insert(to.clone());
        map.event(&to);
    }
}

/// Each cycle of `leads_to` once, up to [`CYCLE_LENGTH`] long, the first
/// [`CYCLES`] in name order.
fn cycles(map: &EventMap) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> = Vec::new();
    let names: Vec<&String> = map.events.keys().collect();
    for start in &names {
        let mut path = vec![(*start).clone()];
        walk(map, start, &mut path, &mut out);
        if out.len() >= CYCLES {
            break;
        }
    }
    out.truncate(CYCLES);
    out
}

// A cycle is found from its least name only, so each is listed once.
fn walk(map: &EventMap, start: &str, path: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
    let Some(last) = path.last().cloned() else {
        return;
    };
    let Some(event) = map.events.get(&last) else {
        return;
    };
    for next in &event.leads_to {
        if next == start {
            out.push(path.clone());
        } else if next.as_str() > start && path.len() < CYCLE_LENGTH && !path.contains(next) {
            path.push(next.clone());
            walk(map, start, path, out);
            path.pop();
        }
        if out.len() >= CYCLES {
            return;
        }
    }
}

fn warning(file: &str, line: usize, column: usize, code: &'static str, message: String) -> Finding {
    Finding {
        code: Some(code),
        ..Finding::warning(file, line, column, message)
    }
}

fn findings(read: &Read, map: &EventMap) -> Vec<Finding> {
    let mut found = Vec::new();
    declared(read, map, &mut found);
    rows(read, &mut found);
    listens(read, &mut found);
    typed_calls::findings(read, &mut found);
    for cycle in &map.cycles {
        cycle_finding(map, cycle, &mut found);
    }
    found.retain(|f| {
        f.code
            .is_none_or(|code| !expected(read.sources.get(&f.file), f.line, code))
    });
    unknown_expectations(read, &mut found);
    found
}

/// An `expect-lint` whose rule is neither the map's nor a script lint's, or
/// one of the map's with no reason; a script lint's is the trap lint's to judge.
fn unknown_expectations(read: &Read, found: &mut Vec<Finding>) {
    for rel in read.names.keys().filter(|rel| !library(rel)) {
        let lines = read.sources.get(rel).into_iter().flat_map(|s| s.lines());
        for (at, text) in lines.enumerate() {
            let Some(rest) = text.trim_start().strip_prefix(EXPECT) else {
                continue;
            };
            let (named, reason) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            let problem = if rule::ALL.contains(&named) {
                reason
                    .trim()
                    .is_empty()
                    .then(|| format!("expected a reason after `{named}`"))
            } else if balaur_script_bs::SCRIPT_LINT_RULES.contains(&named) {
                None
            } else {
                Some(format!("no lint rule is named `{named}`"))
            };
            if let Some(problem) = problem {
                found.push(warning(rel, at + 1, 1, rule::EXPECTS_NOTHING, problem));
            }
        }
    }
}

/// An `event` nothing hears, and one nothing sends.
fn declared(read: &Read, map: &EventMap, found: &mut Vec<Finding>) {
    for (rel, names) in &read.names {
        if library(rel) {
            continue;
        }
        for event in &names.events {
            let entry = &map.events[&event.name];
            let handler = format!("{}{}", events::HANDLER_PREFIX, event.name);
            let heard = !entry.hearers.is_empty()
                || read.methods.contains(&handler)
                || read.strings.contains(&handler)
                || read.built(&handler);
            if !heard {
                found.push(warning(
                    rel,
                    event.pos.line as usize,
                    event.pos.col as usize,
                    rule::UNHEARD,
                    format!(
                        "nothing hears `{}`: no row, listen, await or `{handler}` method names it",
                        event.name
                    ),
                ));
            }
            let sent = entry
                .senders
                .iter()
                .any(|s| s.how == how::EMIT || s.how == how::ROW)
                || read.built(&event.name)
                || computes_emits(names);
            if !sent {
                found.push(warning(
                    rel,
                    event.pos.line as usize,
                    event.pos.col as usize,
                    rule::UNSENT,
                    format!(
                        "`{}` is declared and never sent: no `emit` or row names it",
                        event.name
                    ),
                ));
            }
        }
    }
}

/// Whether the file sends an event whose name it works out at run time, other
/// than one a parameter hands it, which [`forwarders`] follows.
fn computes_emits(names: &Names) -> bool {
    let forwarded = names
        .passes
        .iter()
        .filter(|p| p.index == 0 && sends(&p.callee, p.method, names))
        .count();
    let unspelled = names.unspelled.iter().any(|f| f == events::SENDING);
    unspelled && forwarded == 0
}

/// A row heard twice, a `call` with no method to reach, a `from` naming no node.
fn rows(read: &Read, found: &mut Vec<Finding>) {
    for (s, scene) in read.scenes.iter().enumerate() {
        for (n, node) in scene.nodes.iter().enumerate() {
            let at = |row: &attachments::RowFacts, code, message| {
                warning(&scene.file, row.line, row.column, code, message)
            };
            for (index, row) in node.rows.iter().enumerate() {
                if node.rows[..index].iter().any(|earlier| {
                    (
                        &earlier.event,
                        &earlier.from,
                        &earlier.action,
                        &earlier.target,
                        &earlier.value,
                    ) == (&row.event, &row.from, &row.action, &row.target, &row.value)
                }) {
                    found.push(at(
                        row,
                        rule::TWICE,
                        format!(
                            "this row is written twice on `{}`, so it runs twice",
                            node.name
                        ),
                    ));
                }
                let name = row_heard(&row.event);
                if !row.from.is_empty()
                    && row.from != ANYONE
                    && scene.leads(n, &row.from) == Leads::Missing
                {
                    found.push(at(
                        row,
                        rule::FROM_NOWHERE,
                        format!(
                            "`from = \"{}\"` names no node of this scene, so the row hears nobody",
                            row.from
                        ),
                    ));
                }
                if row.action != balaur_core::bindings::Action::Call.word() {
                    continue;
                }
                let own = row.from.is_empty();
                let method = if row.value.is_empty() && !own {
                    format!("{}{name}", events::HANDLER_PREFIX)
                } else {
                    row.value.clone()
                };
                // A core hook the engine already calls on the node's script.
                let hook = format!("{}{name}", events::HANDLER_PREFIX);
                if own
                    && method == hook
                    && read.engine.announces(name)
                    && node
                        .script
                        .as_ref()
                        .and_then(|script| read.names.get(script))
                        .is_some_and(|names| names.methods.iter().any(|(m, _)| *m == hook))
                {
                    found.push(at(
                        row,
                        rule::TWICE,
                        format!("the engine already calls `{hook}` on this node's script, so this row runs it twice"),
                    ));
                }
                if method.is_empty() || row.target == balaur_core::bindings::ABOVE {
                    continue;
                }
                let Leads::Node(at_node) = scene.leads(n, &row.target) else {
                    continue;
                };
                let called = &scene.nodes[at_node];
                let Some(script) = &called.script else {
                    // An instance's script is its prefab's to name, and a
                    // target's may be set as the game runs.
                    if row.target.is_empty() && called.instance.is_none() {
                        found.push(at(
                            row,
                            rule::CALLS_NOTHING,
                            format!(
                                "`{}` runs no script, so this row calls nothing",
                                called.name
                            ),
                        ));
                    } else if let Some(meant) = above_with(read, scene, at_node, &method) {
                        found.push(at(
                            row,
                            rule::CALLS_NOTHING,
                            format!(
                                "`{}` runs no script, so this row calls nothing; `{method}` is on `{meant}`, above it",
                                called.name
                            ),
                        ));
                    }
                    continue;
                };
                if let Some(names) = read.names.get(script)
                    && !names.methods.iter().any(|(m, _)| *m == method)
                    && !names.declared_methods.contains(&method)
                {
                    found.push(at(
                        row,
                        rule::CALLS_NOTHING,
                        format!("`{script}` has no method `{method}`, which this row calls"),
                    ));
                }
            }
            twice_by_listen(read, s, n, found);
        }
    }
}

/// The nearest node above `node` whose script has `method`: the one a target
/// a step short of it meant.
fn above_with<'a>(
    read: &Read,
    scene: &'a attachments::SceneFacts,
    node: usize,
    method: &str,
) -> Option<&'a str> {
    std::iter::successors(scene.nodes[node].parent, |&up| scene.nodes[up].parent)
        .map(|up| &scene.nodes[up])
        .find(|up| {
            up.script
                .as_ref()
                .and_then(|script| read.names.get(script))
                .is_some_and(|names| names.methods.iter().any(|(m, _)| m == method))
        })
        .map(|up| up.name.as_str())
}

/// A row and a listen in the node's own script hearing the same sender.
fn twice_by_listen(read: &Read, s: usize, n: usize, found: &mut Vec<Finding>) {
    let scene = &read.scenes[s];
    let node = &scene.nodes[n];
    let Some(names) = node
        .script
        .as_ref()
        .and_then(|script| read.names.get(script))
    else {
        return;
    };
    for call in &names.calls {
        let Some(listen) = constant_listen(call, names) else {
            continue;
        };
        let same = |row: &attachments::RowFacts| {
            row_heard(&row.event) == listen.name
                && row.event.starts_with(balaur_core::hooks::EMITTED)
                && (row.from == listen.from
                    || (row.from == ANYONE && listen.from == ANYONE)
                    || (!row.from.is_empty()
                        && row.from != ANYONE
                        && listen.from != ANYONE
                        && scene.leads(n, &row.from) == scene.leads(n, &listen.from)
                        && matches!(scene.leads(n, &row.from), Leads::Node(_))))
        };
        if let Some(row) = node.rows.iter().find(|row| same(row)) {
            found.push(warning(
                &scene.file,
                row.line,
                row.column,
                rule::TWICE,
                format!(
                    "`{}` is heard twice on `{}`: by this row and by the listen at {}:{}",
                    listen.name,
                    node.name,
                    node.script.as_deref().unwrap_or_default(),
                    call.pos.line
                ),
            ));
        }
    }
}

/// A listen in `init` that names its event and a sender a path reaches.
struct ConstantListen<'a> {
    name: &'a str,
    /// A path from the node, or `*`.
    from: String,
}

fn constant_listen<'a>(call: &'a NamedCall, names: &Names) -> Option<ConstantListen<'a>> {
    if call.method
        || !engines(names)
        || call.callee != format!("{}::{LISTEN}", events::MODULE)
        || call.within != INIT
        || node_arg(call, 0) != Some(SELF)
    {
        return None;
    }
    let (name, _) = spelled(call, 1)?;
    let from = if call.arity <= 2 {
        ANYONE.to_string()
    } else {
        node_arg(call, 2)?.to_string()
    };
    Some(ConstantListen { name, from })
}

/// A listen a row could say: on a script one scene node carries. A library's
/// script is left alone, since the scene carrying it is its user's, and so is
/// a core hook, which a row hears from its own node alone.
fn listens(read: &Read, found: &mut Vec<Finding>) {
    for (rel, names) in &read.names {
        let carried = read.carried.get(rel).map_or(0, Vec::len);
        if carried != 1 || library(rel) {
            continue;
        }
        for call in &names.calls {
            let Some(listen) = constant_listen(call, names)
                .filter(|listen| !balaur_core::hooks::BINDABLE.contains(&listen.name))
            else {
                continue;
            };
            let row = format!(
                "{{ event = \"{}{}\", from = \"{}\" }}",
                balaur_core::hooks::EMITTED,
                listen.name,
                listen.from
            );
            found.push(warning(
                rel,
                call.pos.line as usize,
                call.pos.col as usize,
                rule::LISTEN_AS_ROW,
                format!("a row on the node says this before the game runs: `{row}`"),
            ));
        }
    }
}

/// A cycle, said at the first `emit` that closes it, unless that line is
/// expected to.
fn cycle_finding(map: &EventMap, cycle: &[String], found: &mut Vec<Finding>) {
    let first = &cycle[0];
    let closing = &cycle[cycle.len() - 1];
    let round: Vec<&str> = cycle
        .iter()
        .chain(std::iter::once(first))
        .map(String::as_str)
        .collect();
    let message = format!(
        "these events go round: {}, one link a frame until a handler stops it",
        round.join(" -> ")
    );
    // Said at an emit of the first name in a handler of the one before it.
    let place = map.events[first]
        .senders
        .iter()
        .find(|s| s.how == how::EMIT && s.handler.contains(closing.as_str()))
        .or_else(|| {
            map.events[first]
                .senders
                .iter()
                .find(|s| s.how == how::EMIT)
        })
        .or_else(|| map.events[first].senders.first());
    if let Some(place) = place {
        found.push(warning(
            &place.file,
            place.line,
            place.column,
            rule::CYCLE,
            message,
        ));
    }
}
