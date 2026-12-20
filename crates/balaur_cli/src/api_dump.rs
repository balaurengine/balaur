//! `balaur api`: what scripts can reach, as JSON for the docs and the
//! language server.

use anyhow::Result;
use balaur::AppConfig;

#[cfg(any(feature = "bs", feature = "bs-jit", feature = "bs-web"))]
const BS: &str = "bs";

/// Print what scripts can reach.
pub(crate) fn dump_api() -> Result<()> {
    println!("{}", serde_json::to_string_pretty(&api_value()?)?);
    Ok(())
}

/// Every setting declared, so the docs list them all in one place.
fn settings_reference(eng: &balaur::Engine) -> Result<serde_json::Value> {
    let registry = balaur::settings::all(eng);
    let settings: Vec<serde_json::Value> = registry
        .borrow()
        .0
        .iter()
        .map(|def| {
            let scope = match def.scope {
                balaur::settings::Scope::Project => "project",
                balaur::settings::Scope::Editor => "editor",
            };
            Ok(serde_json::json!({
                "path": def.path,
                "scope": scope,
                "host": def.host(),
                "spec": serde_json::to_value(&def.spec)?,
            }))
        })
        .collect::<Result<_>>()?;
    Ok(serde_json::Value::Array(settings))
}

/// What each component announces from its node, as `(name, payload)`.
fn component_events(
    engine: &balaur::Engine,
) -> std::collections::BTreeMap<String, Vec<balaur::events::Announced>> {
    engine
        .try_resource::<balaur::components::ComponentRegistry>()
        .map(|registry| {
            registry
                .borrow()
                .iter()
                .filter(|(_, def)| !def.events.is_empty())
                // copy: the registry borrow ends before serializing.
                .map(|(name, def)| (name.to_string(), def.events.to_vec()))
                .collect()
        })
        .unwrap_or_default()
}

/// Boot a standard app in a scratch project and ask it what scripts can reach.
///
/// The engine is asked, not the source: constants like `input::KEY_SPACE` are
/// derived at registration, so parsing Rust would miss them.
pub(crate) fn api_value() -> Result<serde_json::Value> {
    let dir = std::env::temp_dir().join("balaur-api-probe");
    std::fs::create_dir_all(dir.join("scenes"))?;
    balaur_core::whole::write_cached(
        dir.join("project.toml"),
        "[application]\nname = \"api\"\nmain_scene = \"scenes/main.toml\"\n",
    )?;
    balaur_core::whole::write_cached(
        dir.join("scenes/main.toml"),
        "[[nodes]]\nid = \"n\"\nname = \"Root\"\n",
    )?;

    let mut app = balaur::standard_app(AppConfig::dev(dir.to_string_lossy().as_ref()))?;
    super::without_sound_device(&app);
    // The editor's own modules are registered by this binary rather than by
    // the engine, so the probe loads them or the reference would list none.
    #[cfg(not(target_family = "wasm"))]
    balaur_plugin::load_all(
        &mut app,
        &mut crate::own_modules(&dir, crate::editor_project(None)),
    )?;
    app.load_project()?;
    let mut api = serde_json::json!({"modules": [], "types": [], "builtins": {}});
    #[cfg(any(feature = "bs", feature = "bs-jit", feature = "bs-web"))]
    if let Some(host) = balaur::script_bs::BsHost::of(&app.engine) {
        api["modules"] = balaur::file_api::to_json(&host.reference())?;
        api["types"] = value_types();
        api["builtins"] = builtins();
        api[BS] = bs_api(&host.api());
        api[BS]["unread"] = serde_json::to_value(host.unread_records())?;
    }
    // Component schemas ride along, so docs and tools read one probe, with
    // the order each writes its properties in, which is the inspector's.
    let schemas = balaur::components::schemas(&app.engine);
    let components: std::collections::BTreeMap<&str, serde_json::Value> = schemas
        .iter()
        .map(|(name, schema)| {
            let specs: &toml::Value = schema;
            Ok((name.as_str(), serde_json::to_value(specs)?))
        })
        .collect::<Result<_>>()?;
    api["components"] = serde_json::to_value(components)?;
    let component_order: std::collections::BTreeMap<&str, &[String]> = schemas
        .iter()
        .map(|(name, schema)| (name.as_str(), schema.order()))
        .collect();
    api["component_order"] = serde_json::to_value(component_order)?;
    // What each component is for, and the facets it belongs to, so the
    // reference can describe and group them.
    let component_docs: std::collections::BTreeMap<String, &'static str> = app
        .engine
        .try_resource::<balaur::components::ComponentRegistry>()
        .map(|registry| {
            registry
                .borrow()
                .iter()
                .map(|(name, def)| (name.to_string(), def.doc))
                .collect()
        })
        .unwrap_or_default();
    api["component_docs"] = serde_json::to_value(component_docs)?;
    let component_tags: std::collections::BTreeMap<String, Vec<&'static str>> = app
        .engine
        .try_resource::<balaur::components::ComponentRegistry>()
        .map(|registry| {
            registry
                .borrow()
                .iter()
                // copy: the registry borrow ends before serializing.
                .map(|(name, def)| (name.to_string(), def.tags.to_vec()))
                .collect()
        })
        .unwrap_or_default();
    api["component_tags"] = serde_json::to_value(component_tags)?;
    api["component_events"] = serde_json::to_value(component_events(&app.engine))?;
    // Every method the engine calls on a script by name.
    api["hooks"] = serde_json::to_value(balaur::hooks::REFERENCE)?;
    api["settings"] = settings_reference(&app.engine)?;
    api["node_events"] = serde_json::to_value(balaur::events::on_nodes(&app.engine))?;
    // What is said from no node, as `(name, payload, when)`.
    api["said_events"] = serde_json::to_value(balaur::events::said(&app.engine))?;
    let asset_types: std::collections::BTreeMap<String, serde_json::Value> = app
        .engine
        .try_resource::<balaur::assets::AssetTypeRegistry>()
        .map(|registry| {
            registry
                .borrow()
                .0
                .iter()
                .map(|(name, t)| {
                    let mut described = serde_json::json!({"directory": t.directory, "doc": t.doc});
                    // A record's rows, in the order an Inspector shows them.
                    if let Some(schema) = &t.schema {
                        let specs: &toml::Value = schema;
                        described["schema"] = serde_json::to_value(specs).unwrap_or_default();
                        described["order"] =
                            serde_json::to_value(schema.order()).unwrap_or_default();
                    }
                    // copy: the registry borrow ends before serializing.
                    (name.clone(), described)
                })
                .collect()
        })
        .unwrap_or_default();
    api["asset_types"] = serde_json::to_value(asset_types)?;
    Ok(api)
}

/// The value types every script holds, each with its fields.
#[cfg(any(feature = "bs", feature = "bs-jit", feature = "bs-web"))]
fn value_types() -> serde_json::Value {
    balaur::script_bs::value_types()
        .iter()
        .map(|(name, fields)| serde_json::json!({"name": name, "fields": fields}))
        .collect()
}

/// The functions every script calls without a module, with their signatures.
#[cfg(any(feature = "bs", feature = "bs-jit", feature = "bs-web"))]
fn builtins() -> serde_json::Value {
    balaur::script_bs::builtins()
        .iter()
        .map(|(name, signature)| ((*name).to_string(), serde_json::json!(signature)))
        .collect::<serde_json::Map<_, _>>()
        .into()
}

/// The engine as a `.bs` script compiles against it: each function's
/// signature and how many arguments a call must pass, each constant, and
/// each record's fields.
#[cfg(any(feature = "bs", feature = "bs-jit", feature = "bs-web"))]
fn bs_api(api: &balaur::script_bs::HostApi) -> serde_json::Value {
    use balaur::script_bs::Literal;
    let functions: serde_json::Map<String, serde_json::Value> = api
        .functions
        .iter()
        .map(|f| {
            let row = serde_json::json!({"signature": f.text(), "least": f.least()});
            // copy: a JSON object owns its keys.
            (f.key.clone(), row)
        })
        .collect();
    let constants: serde_json::Map<String, serde_json::Value> = api
        .constants
        .iter()
        .map(|(k, v)| {
            let v = match v {
                Literal::Int(x) => serde_json::json!(x),
                Literal::Float(x) => serde_json::json!(x),
                Literal::Bool(b) => serde_json::json!(b),
                Literal::Str(t) => serde_json::json!(t),
                Literal::Vec2(values) => serde_json::json!(values),
            };
            // copy: a JSON object owns its keys.
            (k.clone(), v)
        })
        .collect();
    let structs: serde_json::Map<String, serde_json::Value> = api
        .structs
        .iter()
        .map(|(k, fields)| {
            let fields: serde_json::Map<String, serde_json::Value> = fields
                .iter()
                // copy: a JSON object owns its keys.
                .map(|(n, t)| (n.clone(), serde_json::json!(t.to_string())))
                .collect();
            // copy: a JSON object owns its keys.
            (k.clone(), serde_json::Value::Object(fields))
        })
        .collect();
    serde_json::json!({"functions": functions, "constants": constants, "structs": structs})
}
