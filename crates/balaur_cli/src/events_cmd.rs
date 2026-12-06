//! `balaur events`: who sends each of a project's events and who hears it,
//! read from its files with nothing running.

use std::path::Path;

use anyhow::Result;
use balaur::event_map::{EventMap, Place};
use serde_json::json;

pub(crate) fn print(path: &Path, as_json: bool) -> Result<()> {
    let map = map(path)?;
    if as_json {
        println!("{}", serde_json::to_string_pretty(&to_json(&map))?);
    } else {
        print!("{}", map.to_text());
        for one in &map.findings {
            println!(
                "{}:{}:{}: {}: {}",
                one.file,
                one.line,
                one.column,
                one.code.unwrap_or(one.severity),
                one.message
            );
        }
    }
    Ok(())
}

/// The project's map, read with this binary's own modules as `balaur check`
/// reads it: the events they announce are announced.
pub(crate) fn map(path: &Path) -> Result<EventMap> {
    balaur::event_map::of(
        path,
        &mut crate::own_modules(path, crate::editor_project(None)),
    )
}

fn place(p: &Place) -> serde_json::Value {
    json!({ "file": p.file, "line": p.line, "column": p.column, "how": p.how,
            "from": p.from, "handler": p.handler })
}

/// `{ events: { name: { senders, hearers, leads_to } }, cycles, findings }`.
fn to_json(map: &EventMap) -> serde_json::Value {
    let events: serde_json::Map<String, serde_json::Value> = map
        .events
        .iter()
        .map(|(name, event)| {
            (
                // copy: a JSON object owns its keys.
                name.clone(),
                json!({
                    "senders": event.senders.iter().map(place).collect::<Vec<_>>(),
                    "hearers": event.hearers.iter().map(place).collect::<Vec<_>>(),
                    "leads_to": event.leads_to,
                }),
            )
        })
        .collect();
    let findings: Vec<serde_json::Value> = map
        .findings
        .iter()
        .map(|f| {
            json!({ "file": f.file, "line": f.line, "column": f.column,
                    "code": f.code, "message": f.message })
        })
        .collect();
    json!({ "events": events, "cycles": map.cycles, "findings": findings })
}
