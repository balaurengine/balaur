//! The animation state machines a project's scenes run, read with nothing
//! running: an `auto` transition waiting on a condition no script turns on, a
//! `check` the check node's script lacks, and a state nothing reaches.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use balaur_animation::machine::{self, AdvanceMode, GROUP_SEPARATOR, Machine};
use balaur_animation::vocabulary::{keys as k, words as w};
use balaur_core::attachments::Leads;

use super::{Finding, Read, fits, rule, warning};

/// The component that runs a machine, and the keys of it read here.
const COMPONENT: &str = "state_machine";
const MACHINE: &str = "machine";
const CHECK_NODE: &str = "check_node";
const NODES: &str = "nodes";
/// The call that heads for a state through `enabled` transitions.
const TRAVEL: &str = "travel";

/// One scene node running a machine, and where its `machine` is written.
struct Run {
    scene: usize,
    node: usize,
    line: usize,
    column: usize,
    check_node: String,
}

/// A transition's `check`, and where it is written.
struct Check {
    method: String,
    from: String,
    to: String,
}

/// Each finding on the machines the project's scenes run.
pub(super) fn findings(read: &Read, project_root: &Path, found: &mut Vec<Finding>) {
    let mut runs: BTreeMap<String, Vec<Run>> = BTreeMap::new();
    for (s, scene) in read.scenes.iter().enumerate() {
        let Some(text) = text_of(project_root, &scene.file) else {
            continue;
        };
        for (machine, run) in scene_runs(s, &text) {
            runs.entry(machine).or_default().push(run);
        }
    }
    let travels = read
        .names
        .values()
        .any(|names| names.called.iter().any(|called| called == TRAVEL));
    for (file, runs) in &runs {
        let Some(text) = text_of(project_root, file) else {
            continue;
        };
        let Ok(table) = text.parse::<toml::Table>() else {
            continue;
        };
        let Ok(parsed) = machine::parse(&toml::Value::Table(table)) else {
            continue;
        };
        let Ok(doc) = text.parse::<toml_edit::Document<String>>() else {
            continue;
        };
        let mut levels = Vec::new();
        level(doc.as_table(), "", &mut levels);
        let mut checks = Vec::new();
        for (prefix, table) in &levels {
            transitions(read, file, &text, (prefix, *table), &mut checks, found);
        }
        for run in runs {
            asked(read, run, &checks, found);
        }
        unreached(read, file, &text, (&parsed, &levels), travels, found);
    }
}

fn text_of(project_root: &Path, file: &str) -> Option<String> {
    let bytes = balaur_core::files::default_backend()
        .read(&project_root.join(file))
        .ok()?;
    String::from_utf8(bytes).ok()
}

/// Each node of scene `s` running a machine, by the machine's file.
fn scene_runs(s: usize, text: &str) -> Vec<(String, Run)> {
    let mut out = Vec::new();
    let Ok(doc) = text.parse::<toml_edit::Document<String>>() else {
        return out;
    };
    let Some(nodes) = doc
        .as_table()
        .get(NODES)
        .and_then(toml_edit::Item::as_array_of_tables)
    else {
        return out;
    };
    for (n, node) in nodes.iter().enumerate() {
        let Some(runs) = node.get(COMPONENT).and_then(toml_edit::Item::as_table_like) else {
            continue;
        };
        let Some(machine) = runs.get(MACHINE) else {
            continue;
        };
        let Some(file) = machine.as_str() else {
            continue;
        };
        let (line, column) = place(text, machine.span());
        let check_node = runs
            .get(CHECK_NODE)
            .and_then(toml_edit::Item::as_str)
            .unwrap_or_default();
        out.push((
            file.to_string(),
            Run {
                scene: s,
                node: n,
                line,
                column,
                check_node: check_node.to_string(),
            },
        ));
    }
    out
}

/// The line and column, from 1, where `span` starts in `text`.
fn place(text: &str, span: Option<std::ops::Range<usize>>) -> (usize, usize) {
    let start = span.map_or(0, |span| span.start).min(text.len());
    let before = &text[..start];
    let line_start = before.rfind('\n').map_or(0, |found| found + 1);
    (
        before.matches('\n').count() + 1,
        before[line_start..].chars().count() + 1,
    )
}

/// Each level of a machine, the root first, with the prefix its states take.
fn level<'a>(
    table: &'a dyn toml_edit::TableLike,
    prefix: &str,
    out: &mut Vec<(String, &'a dyn toml_edit::TableLike)>,
) {
    out.push((prefix.to_string(), table));
    let Some(states) = table
        .get(k::STATES)
        .and_then(toml_edit::Item::as_table_like)
    else {
        return;
    };
    for (name, state) in states.iter() {
        if let Some(inner) = state.as_table_like() {
            level(inner, &format!("{prefix}{name}{GROUP_SEPARATOR}"), out);
        }
    }
}

/// Whether a script spells `text`, whole or built around values by a string
/// that opens or closes with text: `"{a}_{b}"` would be every name with `_`.
fn spoken(read: &Read, text: &str) -> bool {
    read.strings.contains(text)
        || read.patterns.iter().any(|pieces| {
            let anchored = pieces.first().is_some_and(|first| !first.is_empty())
                || pieces.last().is_some_and(|last| !last.is_empty());
            anchored && fits(pieces, text)
        })
}

/// The `auto` transitions of one level waiting on a condition no script
/// spells, and each `check` its transitions ask.
fn transitions(
    read: &Read,
    file: &str,
    text: &str,
    (prefix, table): (&str, &dyn toml_edit::TableLike),
    checks: &mut Vec<Check>,
    found: &mut Vec<Finding>,
) {
    let items: Vec<&dyn toml_edit::TableLike> = match table.get(k::TRANSITIONS) {
        Some(toml_edit::Item::ArrayOfTables(items)) => items
            .iter()
            .map(|item| item as &dyn toml_edit::TableLike)
            .collect(),
        Some(toml_edit::Item::Value(toml_edit::Value::Array(items))) => items
            .iter()
            .filter_map(|item| item.as_inline_table())
            .map(|item| item as &dyn toml_edit::TableLike)
            .collect(),
        _ => Vec::new(),
    };
    for item in items {
        let word = |key: &str| {
            item.get(key)
                .and_then(toml_edit::Item::as_str)
                .unwrap_or_default()
        };
        let (from, to) = (
            format!("{prefix}{}", word(k::FROM)),
            format!("{prefix}{}", word(k::TO)),
        );
        let condition = word(k::CONDITION);
        if word(k::ADVANCE_MODE) == w::AUTO && !condition.is_empty() && !spoken(read, condition) {
            let (line, column) =
                place(text, item.get(k::CONDITION).and_then(toml_edit::Item::span));
            found.push(warning(
                file,
                line,
                column,
                rule::CONDITION_UNSET,
                format!(
                    "`{from}` → `{to}` waits on `{condition}`, which no script turns on with `set_condition`, so it never fires"
                ),
            ));
        }
        let check = word(k::CHECK);
        if !check.is_empty() {
            checks.push(Check {
                method: check.to_string(),
                from,
                to,
            });
        }
    }
}

/// Each `check` the script on `run`'s check node lacks.
fn asked(read: &Read, run: &Run, checks: &[Check], found: &mut Vec<Finding>) {
    if checks.is_empty() {
        return;
    }
    let scene = &read.scenes[run.scene];
    let mut say = |message: String| {
        found.push(warning(
            &scene.file,
            run.line,
            run.column,
            rule::CHECK_MISSING,
            message,
        ));
    };
    let at = match scene.leads(run.node, &run.check_node) {
        Leads::Node(at) => at,
        Leads::Missing => {
            say(format!(
                "`{CHECK_NODE} = \"{}\"` names no node of this scene, so no transition with a `check` fires",
                run.check_node
            ));
            return;
        }
        Leads::Unknown => return,
    };
    let node = &scene.nodes[at];
    let Some(script) = &node.script else {
        say(format!(
            "`{}` answers the machine's `check` methods but carries no script, so `{}` → `{}` never fires",
            node.name, checks[0].from, checks[0].to
        ));
        return;
    };
    let Some(names) = read.names.get(script) else {
        return;
    };
    let mut said = BTreeSet::new();
    for check in checks {
        if names
            .methods
            .iter()
            .any(|(method, _)| *method == check.method)
            || !said.insert(check.method.as_str())
        {
            continue;
        }
        say(format!(
            "`{script}` has no method `{}`, which `{}` → `{}` asks, so it never fires",
            check.method, check.from, check.to
        ));
    }
}

/// Each state no `auto` transition leads to from `start`, nor any `travel`
/// once a script travels, and that no script names for a travel or a jump.
fn unreached(
    read: &Read,
    file: &str,
    text: &str,
    (parsed, levels): (&Machine, &[(String, &dyn toml_edit::TableLike)]),
    travels: bool,
    found: &mut Vec<Finding>,
) {
    if parsed.start.is_empty() {
        return;
    }
    let named = |full: &str| {
        let last = full.rsplit(GROUP_SEPARATOR).next().unwrap_or(full);
        spoken(read, full) || spoken(read, last)
    };
    let mut reached = BTreeSet::from([parsed.start.clone()]);
    for name in parsed.states.keys().chain(parsed.groups.keys()) {
        if named(name)
            && let Some(entry) = parsed.entry_of(name)
        {
            reached.insert(entry);
        }
    }
    // copy: the set grows while the queue drains.
    let mut todo: Vec<String> = reached.iter().cloned().collect();
    while let Some(at) = todo.pop() {
        for t in parsed.transitions.iter().filter(|t| t.from == at) {
            let moves = match t.advance_mode {
                AdvanceMode::Auto => t.condition.is_empty() || spoken(read, &t.condition),
                AdvanceMode::Enabled => travels,
                AdvanceMode::Disabled => false,
            };
            if moves && reached.insert(t.to.clone()) {
                todo.push(t.to.clone());
            }
        }
    }
    let mut lost: Vec<&String> = parsed
        .states
        .keys()
        .filter(|state| *state != w::END && !reached.contains(*state))
        .collect();
    lost.sort();
    for state in lost {
        let (line, column) = state_place(text, levels, state);
        found.push(warning(
            file,
            line,
            column,
            rule::STATE_UNREACHED,
            format!(
                "state `{state}` is never entered: no `auto` transition leads to it from `start`, and no script names it to travel or jump to"
            ),
        ));
    }
}

/// Where `state`, a full name, is written among its level's `states`.
fn state_place(
    text: &str,
    levels: &[(String, &dyn toml_edit::TableLike)],
    state: &str,
) -> (usize, usize) {
    let (prefix, name) = state
        .rsplit_once(GROUP_SEPARATOR)
        .map_or(("", state), |(group, name)| (group, name));
    let prefix = if prefix.is_empty() {
        String::new()
    } else {
        format!("{prefix}{GROUP_SEPARATOR}")
    };
    let span = levels
        .iter()
        .find(|(at, _)| *at == prefix)
        .and_then(|(_, table)| table.get(k::STATES))
        .and_then(toml_edit::Item::as_table_like)
        .and_then(|states| states.get_key_value(name))
        .and_then(|(key, _)| key.span());
    place(text, span)
}
