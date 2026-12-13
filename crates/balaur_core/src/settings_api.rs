//! `settings.*`: read, write and define settings by path.
//!
//! Two audiences. The editor lists everything, renders each setting from its
//! spec and writes the two files back. A game reads a setting it cares about,
//! changes one at run time, or defines its own: which is the same call the
//! engine's own plugins make, so a game's setting is not a lesser kind.

use anyhow::{Result, bail};
use balaur_script::{Effect, Module, Value};

use crate::engine::Engine;
use crate::node_api::{from_toml, from_toml_owned, to_toml};
use crate::settings::{self, Scope, SettingDef};
use crate::vocabulary::keys;
use crate::vocabulary::words;

const ALL: &str = "all";
const BASE: &str = "base";
const DEFINE: &str = "define";
const GET: &str = "get";
const KNOWN_TAGS: &str = "known_tags";
const MERGE: &str = "merge";
const SAVE: &str = "save";
const SET: &str = "set";

fn scope_of(name: &str) -> Scope {
    if name == words::EDITOR {
        Scope::Editor
    } else {
        Scope::Project
    }
}

const fn scope_name(scope: Scope) -> &'static str {
    match scope {
        Scope::Project => words::dependencies::PROJECT,
        Scope::Editor => words::EDITOR,
    }
}

pub fn install_settings_api(m: &mut Module<Engine>) {
    m.module_doc(
        "Every setting the engine, its plugins and the game declare, by path: `physics/solver_iterations` is `[physics] solver_iterations` in `project.toml`. `define` adds your own; `[override.<platform>]` tables answer per platform.",
    );
    m.records(&[(
        "Setting",
        "{ path: string, category: string, label: string, scope: string, applies_now: bool, spec: map }",
        "A defined setting: where it lives, how a settings screen files and labels it, which file it is written to and its spec.",
    )]);
    m.describe(&[
        (ALL, &[], "() -> [Setting]", "Every defined setting as `{ path, scope, spec }`, in definition order."),
        (GET, &[], "(path: string) -> any", "One setting's value here: the narrowest `[override.<tag>]` this platform answers to, else what was set, else what its definition defaults to, else nil."),
        (BASE, &[], "(path: string) -> any", "What the file says, ignoring every override: what a settings screen edits."),
        (KNOWN_TAGS, &[], "() -> [string]", "Every tag a project may write an override for: the engine's, then the project's own from `[export] tags`."),
        (keys::OVERRIDES, &[], "(path: string) -> [string]", "The tags this project holds an override for at `path`, in tag order."),
        (words::functions::CLEAR, &[], "(path: string) -> ()", "Forget one value, so the next write drops the key: how an override is removed."),
        (SET, &[], "(path: string, value: any) -> ()", "Change one setting, in memory. Whether it takes effect now or on the next run is the setting's own business; `all` reports it as `applies`."),
        (DEFINE, &[], "(path: string, spec: table)", "Declare a setting of your own: `type`, `default`, and optionally `min`, `max`, `options`, `help`, `order` and `applies`. A path starting `editor/` is kept on this machine; anything else ships with the game."),
        (MERGE, &[], "(values: map) -> ()", "Fold a table of values, as a settings file holds them, onto what is already loaded."),
        (words::functions::LOAD, &[], "(path: string) -> bool", "Fold a settings file onto what is already loaded, read as `fs::read` reads it. False where there is no file; one that does not parse is an error."),
        (SAVE, &[], "(scope: string, path: string)", "Write one scope's settings into a file, `project` or `editor`, keeping its comments and everything no setting describes; a file not there yet is made."),
    ]);
    m.function(ALL, |eng: &Engine, (): ()| {
        let registry = settings::all(eng);
        let registry = registry.borrow();
        let out: Vec<Value> = registry
            .0
            .iter()
            .map(|def| {
                Value::Map(vec![
                    // copy: the script gets its own text.
                    (keys::PATH.into(), Value::Str(def.path.clone())),
                    ("category".into(), Value::Str(def.category().to_string())),
                    ("label".into(), Value::Str(def.label().to_string())),
                    ("scope".into(), Value::Str(scope_name(def.scope).into())),
                    ("applies_now".into(), Value::Bool(def.applies_now())),
                    ("spec".into(), from_toml(&def.spec).unwrap_or(Value::Nil)),
                ])
            })
            .collect();
        Ok(Value::List(out))
    })
    .effect(Effect::Reads);
    m.function(GET, |eng: &Engine, path: &str| {
        Ok(settings::get(eng, path).map_or(Value::Nil, from_toml_owned))
    })
    .effect(Effect::Reads);
    install_override_api(m);
    m.function(SET, |eng: &Engine, (path, value): (String, Value)| {
        settings::set(eng, &path, to_toml(&value)?);
        notice_change(eng, path, value);
        Ok(Value::Nil)
    })
    .effect(Effect::External);
    m.function(DEFINE, |eng: &Engine, (path, spec): (String, Value)| {
        // A path's own first segment decides the scope, so a game cannot
        // define something under `editor/` and have it ship by accident.
        let scope = scope_of(path.split('/').next().unwrap_or(""));
        settings::define(
            eng,
            SettingDef {
                path,
                scope,
                spec: to_toml(&spec)?,
            },
        );
        Ok(Value::Nil)
    })
    .effect(Effect::External);
    m.function(MERGE, |eng: &Engine, values: Value| {
        let toml::Value::Table(table) = to_toml(&values)? else {
            bail!("merge takes a table of settings");
        };
        settings::merge_table(eng, table);
        Ok(Value::Nil)
    })
    .effect(Effect::External);
    m.function(words::functions::LOAD, |eng: &Engine, path: String| {
        let Value::Str(text) = crate::file_api::fs_read(eng, &[Value::Str(path)])? else {
            return Ok(Value::Bool(false));
        };
        settings::load(eng, &text)?;
        Ok(Value::Bool(true))
    })
    .effect(Effect::External);
    m.function(SAVE, |eng: &Engine, (scope, path): (&str, String)| {
        save(eng, scope, path)
    })
    .effect(Effect::External);
}

fn save(eng: &Engine, scope: &str, path: String) -> Result<Value> {
    let scope = match scope {
        words::EDITOR => Scope::Editor,
        words::dependencies::PROJECT => Scope::Project,
        other => bail!("a settings scope is `project` or `editor`, not `{other}`"),
    };
    let file = crate::file_api::writable(eng, &[Value::Str(path)], 0)?;
    let fs = crate::files::backend(eng);
    let existing = fs
        .read(&file)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_default();
    fs.write(&file, settings::to_toml(eng, scope, &existing)?.as_bytes())?;
    Ok(Value::Nil)
}

/// Tell every script that a setting changed, as `on_setting_changed`.
fn notice_change(eng: &Engine, path: String, value: Value) {
    let change = Value::Map(vec![
        (keys::PATH.into(), Value::text(path)),
        (keys::VALUE.into(), value),
    ]);
    crate::facts::notice(eng, crate::hooks::ON_SETTING_CHANGED, change);
}

/// The calls the settings screen needs for a key with more than one answer:
/// the file's own value, the tags an override may name, and the overrides a
/// key carries.
fn install_override_api(m: &mut Module<Engine>) {
    m.function(BASE, |eng: &Engine, path: &str| {
        Ok(settings::base(eng, path).map_or(Value::Nil, from_toml_owned))
    })
    .effect(Effect::Reads);
    m.function(KNOWN_TAGS, |eng: &Engine, (): ()| {
        Ok(Value::List(
            settings::known_tags(eng)
                .into_iter()
                .map(Value::text)
                .collect(),
        ))
    })
    .effect(Effect::Reads);
    m.function(keys::OVERRIDES, |eng: &Engine, path: &str| {
        Ok(Value::List(
            settings::overrides(eng, path)
                .into_iter()
                .map(Value::text)
                .collect(),
        ))
    })
    .effect(Effect::Reads);
    m.function(words::functions::CLEAR, |eng: &Engine, path: &str| {
        settings::clear(eng, path);
        Ok(Value::Nil)
    })
    .effect(Effect::External);
}
