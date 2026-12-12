//! The component registry: how a plugin adds vocabulary that scene files and
//! scripts both speak.

use balaur_core::components::derived::Component;
use balaur_core::components::{self, ComponentDef, ComponentRegistry};
use balaur_core::{App, AppConfig, Engine};

fn app_with_marker() -> App {
    let mut app = App::new(AppConfig::bare(".")).unwrap();
    app.register_component(
        "marker",
        ComponentDef::by_hand(
            ComponentDef::parse_schema(
                "marker",
                r#"label = { type = "string", default = "none" }
size = { type = "float", default = 1.0 }"#,
            ),
            Box::new(|eng: &Engine, entity, params| {
                eng.world_mut()
                    .insert_one(entity, Marker(params.clone()))
                    .map_err(|_| anyhow::anyhow!("dead node"))?;
                Ok(())
            }),
            Box::new(|eng: &Engine, entity| {
                let _ = eng.world_mut().remove_one::<Marker>(entity);
                Ok(())
            }),
            Box::new(|eng: &Engine, entity| {
                eng.world().get::<&Marker>(entity).ok().map(|m| m.0.clone())
            }),
        ),
    );
    app
}

struct Marker(toml::Value);

fn spawn(app: &App) -> hecs::Entity {
    let root = app.engine.root();
    balaur_core::scene::spawn_node(&mut app.engine.world_mut(), "N", root)
}

/// What the node carries beside the `transform` every spawned node is given,
/// which is what a test about some other component is asking about.
fn present_beside_the_transform(app: &App, e: hecs::Entity) -> Vec<String> {
    components::present_on(&app.engine, e)
        .into_iter()
        .filter(|name| name != balaur_core::transform::COMPONENT)
        .collect()
}

#[test]
fn a_registered_component_is_listed_and_has_a_schema() {
    let app = app_with_marker();
    assert!(components::names(&app.engine).contains(&"marker".to_string()));
    let registry = app.engine.resource::<ComponentRegistry>();
    assert!(registry.borrow().def("marker").is_some());
    assert!(registry.borrow().def("nope").is_none());
}

#[test]
fn add_then_get_returns_what_was_set() {
    let app = app_with_marker();
    let e = spawn(&app);
    let params = toml::toml! { label = "hello" };
    components::add(&app.engine, e, "marker", Some(&params.into())).unwrap();

    let got = components::get(&app.engine, e, "marker").expect("component reads back");
    assert_eq!(
        got.get("label").and_then(toml::Value::as_str),
        Some("hello")
    );
}

#[test]
fn defaults_fill_in_what_was_not_given() {
    let app = app_with_marker();
    let e = spawn(&app);
    let params = toml::toml! { label = "x" };
    components::add(&app.engine, e, "marker", Some(&params.into())).unwrap();

    let got = components::get(&app.engine, e, "marker").unwrap();
    assert!(
        (got.get("size")
            .and_then(toml::Value::as_float)
            .unwrap_or_default()
            - 1.0)
            .abs()
            < 1e-9,
        "the schema default did not fill in"
    );
}

#[test]
fn adding_twice_updates_rather_than_duplicating() {
    let app = app_with_marker();
    let e = spawn(&app);
    for label in ["first", "second"] {
        let params = toml::toml! { label = label };
        components::add(&app.engine, e, "marker", Some(&params.into())).unwrap();
    }
    let got = components::get(&app.engine, e, "marker").unwrap();
    assert_eq!(
        got.get("label").and_then(toml::Value::as_str),
        Some("second")
    );
    assert_eq!(
        present_beside_the_transform(&app, e),
        vec!["marker".to_string()]
    );
}

#[test]
fn remove_takes_it_off_the_node() {
    let app = app_with_marker();
    let e = spawn(&app);
    components::add(&app.engine, e, "marker", None).unwrap();
    assert!(!present_beside_the_transform(&app, e).is_empty());

    components::remove(&app.engine, e, "marker").unwrap();
    assert!(components::get(&app.engine, e, "marker").is_none());
    assert!(present_beside_the_transform(&app, e).is_empty());
}

#[test]
fn an_unregistered_name_is_an_error_that_says_so() {
    let app = app_with_marker();
    let e = spawn(&app);
    let err = components::add(&app.engine, e, "nonesuch", None).unwrap_err();
    assert!(err.to_string().contains("nonesuch"), "unhelpful: {err}");
    assert!(components::remove(&app.engine, e, "nonesuch").is_err());
}

#[test]
fn a_node_starts_with_only_the_transform_it_was_spawned_with() {
    let app = app_with_marker();
    let e = spawn(&app);
    assert_eq!(
        components::present_on(&app.engine, e),
        vec![balaur_core::transform::COMPONENT.to_string()]
    );
    assert!(present_beside_the_transform(&app, e).is_empty());
    assert!(components::get(&app.engine, e, "marker").is_none());
}

#[test]
fn a_colour_property_accepts_hex_as_well_as_floats() {
    let schema = ComponentDef::parse_schema(
        "swatch",
        r##"rgba = { type = "color", default = [0.8, 0.8, 0.8, 1.0] }
label = { type = "string", default = "#notacolour" }"##,
    );
    let channels = |value: &toml::Value| -> Vec<f64> {
        value
            .get("rgba")
            .and_then(toml::Value::as_array)
            .expect("rgba is an array after merging")
            .iter()
            .filter_map(toml::Value::as_float)
            .collect()
    };

    let given = toml::toml! { rgba = "#ff0000" };
    assert_eq!(
        channels(&components::merge_defaults(&schema, Some(&given.into())).unwrap()),
        vec![1.0, 0.0, 0.0, 1.0]
    );

    let with_alpha = toml::toml! { rgba = "#00ff0080" };
    let merged = components::merge_defaults(&schema, Some(&with_alpha.into())).unwrap();
    let rgba = channels(&merged);
    assert_eq!(rgba[0..3], [0.0, 1.0, 0.0]);
    assert!((rgba[3] - 128.0 / 255.0).abs() < 1e-9, "alpha: {rgba:?}");

    // Floats pass through untouched, and a string-typed property is not
    // touched even when it looks like a colour.
    let floats = toml::toml! { rgba = [0.25, 0.5, 0.75, 0.5] };
    assert_eq!(
        channels(&components::merge_defaults(&schema, Some(&floats.into())).unwrap()),
        vec![0.25, 0.5, 0.75, 0.5]
    );
    let defaults = components::merge_defaults(&schema, None).unwrap();
    assert_eq!(
        defaults.get("label").and_then(toml::Value::as_str),
        Some("#notacolour")
    );
}

#[test]
fn an_unparseable_colour_is_left_alone() {
    let schema = ComponentDef::parse_schema(
        "swatch",
        r#"rgba = { type = "color", default = [1.0, 1.0, 1.0, 1.0] }"#,
    );
    let given = toml::toml! { rgba = "not a colour" };
    let merged = components::merge_defaults(&schema, Some(&given.into())).unwrap();
    assert_eq!(
        merged.get("rgba").and_then(toml::Value::as_str),
        Some("not a colour")
    );
}

#[test]
fn merge_defaults_prefers_what_was_given() {
    let schema = ComponentDef::parse_schema(
        "pair",
        r#"a = { type = "float", default = 1.0 }
b = { type = "string", default = "d" }"#,
    );
    let given = toml::toml! { a = 9.0 };
    let merged = components::merge_defaults(&schema, Some(&given.into())).unwrap();
    assert!((merged.get("a").and_then(toml::Value::as_float).unwrap() - 9.0).abs() < 1e-9);
    assert_eq!(merged.get("b").and_then(toml::Value::as_str), Some("d"));

    let all_defaults = components::merge_defaults(&schema, None).unwrap();
    assert!(
        (all_defaults
            .get("a")
            .and_then(toml::Value::as_float)
            .unwrap()
            - 1.0)
            .abs()
            < 1e-9
    );
}

// What a plugin author gets back for a schema that departs from the
// vocabulary: a panic at registration naming the component, the property and
// the key at fault, rather than an inspector row that silently never appears.
#[test]
fn a_bad_schema_is_rejected_at_registration() {
    // (schema, what is wrong with it, words the message owes the author)
    let cases = [
        ("label = 3", "the spec is not a table", "not a table"),
        (
            r#"label = { default = "x" }"#,
            "no datatype",
            "no `type` key",
        ),
        (
            r#"label = { type = "str", default = "x" }"#,
            "an abbreviated datatype",
            "is not one of",
        ),
        (
            r#"label = { type = "string" }"#,
            "no default",
            "no `default`",
        ),
        (
            r#"label = { type = "float", default = "x" }"#,
            "a default of the wrong type",
            "wants a number",
        ),
        (
            r#"label = { type = "string", default = "x", options = ["x"] }"#,
            "options on a non-enum",
            "belongs to `type = \"enum\"`",
        ),
        (
            r#"label = { type = "enum", default = "x" }"#,
            "an enum with no options",
            "needs an `options` list",
        ),
        (
            r#"label = { type = "enum", default = "z", options = ["x", "y"] }"#,
            "a default the dropdown cannot show",
            "is not in `options`",
        ),
        (
            r#"label = { type = "vec2", default = [1.0, 2.0, 3.0] }"#,
            "a vec2 of three numbers",
            "has 3 entries",
        ),
        (
            r#"label = { type = "color", default = "reddish" }"#,
            "a colour that is not a colour",
            "not #rrggbb",
        ),
        (
            r#"label = { type = "list", default = [] }"#,
            "a list that does not say what it holds",
            "needs an `of` key",
        ),
        (
            r#"label = { type = "string", default = "x", of = { type = "int" } }"#,
            "`of` on a type that holds nothing",
            "belongs to a `list` or a `map`",
        ),
        (
            r#"label = { type = "list", of = { type = "int" }, default = [1, "two"] }"#,
            "a list entry of another type",
            "entry 1",
        ),
        (
            r#"label = { type = "map", key = "int", of = { type = "string" }, default = { x = "1" } }"#,
            "a map key that is not the number it promised",
            "not a whole number",
        ),
        (
            r#"label = { type = "record", fields = { hp = { type = "int" } }, default = { mp = 1 } }"#,
            "a record default naming no field",
            "not a declared field",
        ),
    ];

    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let messages: Vec<(&str, &str, String)> = cases
        .iter()
        .map(|(schema, what, expected)| {
            let caught = std::panic::catch_unwind(|| ComponentDef::parse_schema("thing", schema));
            let payload = caught.err().unwrap_or_else(|| panic!("accepted {what}"));
            (*what, *expected, panic_message(&*payload))
        })
        .collect();
    std::panic::set_hook(hook);

    for (what, expected, message) in messages {
        assert!(
            message.contains(expected),
            "{what}: message does not say {expected:?}: {message}"
        );
        assert!(
            message.contains("thing") && message.contains("label"),
            "{what}: message names neither the component nor the property: {message}"
        );
    }
}

/// The text out of a `catch_unwind` payload, whichever way it was raised.
fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_string()))
        .unwrap_or_else(|| "panicked with no message".to_string())
}

#[test]
fn freeing_a_node_runs_its_remove_hook_and_forgets_it() {
    let app = app_with_marker();
    let e = spawn(&app);
    components::add(&app.engine, e, "marker", None).unwrap();
    let registry = app.engine.resource::<ComponentRegistry>();
    let index = registry.borrow().index_of("marker").unwrap();
    assert!(components::attached_of(&app.engine, e).has(index));

    components::remove_present(&app.engine, e);
    assert!(components::get(&app.engine, e, "marker").is_none());
    assert_eq!(
        components::attached_of(&app.engine, e),
        components::Attached::default()
    );
}

// The bundle's own `Transform` is on the node without the registry having
// put it there, so a free owes no hook for it and a presence test still
// answers yes.
#[test]
fn the_bundles_transform_is_present_without_being_hooked() {
    let app = app_with_marker();
    let e = spawn(&app);
    let bits = components::attached_of(&app.engine, e);
    assert_eq!(bits.present, components::TRANSFORM_BIT);
    assert_eq!(bits.hooked, 0);
    assert!(components::has(&app.engine, e, "transform"));
    assert!(
        components::present_on(&app.engine, e)
            .iter()
            .any(|name| name == "transform")
    );
}

#[test]
fn removing_a_component_clears_its_bit() {
    let app = app_with_marker();
    let e = spawn(&app);
    components::add(&app.engine, e, "marker", None).unwrap();
    components::remove(&app.engine, e, "marker").unwrap();
    let registry = app.engine.resource::<ComponentRegistry>();
    let index = registry.borrow().index_of("marker").unwrap();
    assert!(!components::attached_of(&app.engine, e).has(index));
}

// A debug build still finds a component attached behind the registry's
// back, so a plugin that forgot the registry hears about it in tests.
#[cfg(debug_assertions)]
#[test]
fn a_component_attached_behind_the_registry_is_still_removed_in_debug() {
    let app = app_with_marker();
    let e = spawn(&app);
    app.engine
        .world_mut()
        .insert_one(e, Marker(toml::Value::String("x".into())))
        .unwrap();
    components::remove_present(&app.engine, e);
    assert!(components::get(&app.engine, e, "marker").is_none());
}

#[test]
fn a_bare_array_names_the_one_property_it_could_have_meant() {
    let schema = ComponentDef::parse_schema(
        "bindings",
        r#"rows = { type = "list", of = { type = "string" }, default = [] }"#,
    );
    let given = toml::Value::Array(vec![]);
    let err = components::merge_defaults(&schema, Some(&given)).unwrap_err();
    assert!(err.to_string().contains("{ rows = [...] }"), "{err}");
}

#[test]
fn a_bare_value_on_a_component_is_an_error() {
    let schema = ComponentDef::parse_schema(
        "body",
        r#"kind = { type = "enum", default = "dynamic", options = ["dynamic", "static"] }"#,
    );
    let given = toml::Value::String("static".into());
    let err = components::merge_defaults(&schema, Some(&given)).unwrap_err();
    assert!(err.to_string().contains(r#"{ kind = "static" }"#), "{err}");
}

// A derived component answers one property by its index, and the answer is
// the whole table's.
#[test]
fn a_derived_component_answers_one_property_alone() {
    let app = app_with_marker();
    let e = spawn(&app);
    components::add(&app.engine, e, "transform", None).unwrap();
    let index = components::index_of(&app.engine, "transform").unwrap();
    assert!(
        components::answers_alone(&app.engine, e, index, "position"),
        "the transform built its whole table to answer one property"
    );
    assert_eq!(
        components::property(&app.engine, e, "transform", "position"),
        components::get(&app.engine, e, "transform").and_then(|t| t.get("position").cloned()),
        "the read by index and the whole table answer the same"
    );
    components::set_property(
        &app.engine,
        e,
        "transform",
        "rotation_euler",
        &toml::Value::Array(vec![0.0.into(), 0.0.into(), 1.0.into()]),
    )
    .unwrap();
    let euler = components::property(&app.engine, e, "transform", "rotation_euler").unwrap();
    let yaw = euler.as_array().unwrap()[2].as_float().unwrap();
    assert!((yaw - 1.0).abs() < 1e-5, "{euler}");
}

// A nested spec may leave its `default` out, and registration writes the
// type's zero in: the inspector needs one to add an entry with.
#[test]
fn a_nested_spec_gets_the_default_it_left_out() {
    let schema = ComponentDef::parse_schema(
        "waves",
        r#"counts = { type = "list", of = { type = "int" }, default = [] }
           crew = { type = "record", fields = { name = { type = "string" }, hp = { type = "int", default = 3 } }, default = {} }"#,
    );
    assert_eq!(schema["counts"]["of"]["default"].as_integer(), Some(0));
    assert_eq!(
        schema["crew"]["fields"]["name"]["default"].as_str(),
        Some("")
    );
    assert_eq!(
        schema["crew"]["fields"]["hp"]["default"].as_integer(),
        Some(3)
    );
}

// A colour is expanded wherever the spec puts it, so a hex string inside a
// list reaches `apply` as the floats every hook reads.
#[test]
fn a_colour_inside_a_list_is_expanded_like_any_other() {
    let schema = ComponentDef::parse_schema(
        "palette",
        r#"swatches = { type = "list", of = { type = "color" }, default = [] }"#,
    );
    let given: toml::Value = toml::from_str(r##"swatches = ["#ff0000"]"##).unwrap();
    let merged = components::merge_defaults(&schema, Some(&given)).unwrap();
    let first = &merged["swatches"][0];
    assert_eq!(first[0].as_float(), Some(1.0), "{merged}");
    assert_eq!(first[1].as_float(), Some(0.0), "{merged}");
}

// A scene naming one of a record's fields still hands `apply` both, and a
// record inside a list is filled the same way.
#[test]
fn a_record_field_the_scene_left_out_is_filled_in() {
    let schema = ComponentDef::parse_schema(
        "spawner",
        r#"wave = { type = "record", fields = { hp = { type = "int", default = 3 }, name = { type = "string", default = "grunt" } }, default = {} }
           waves = { type = "list", of = { type = "record", fields = { hp = { type = "int", default = 1 } } }, default = [] }"#,
    );
    let given: toml::Value = toml::from_str("wave = { hp = 9 }\nwaves = [{ }]").unwrap();
    let merged = components::merge_defaults(&schema, Some(&given)).unwrap();
    assert_eq!(merged["wave"]["hp"].as_integer(), Some(9), "{merged}");
    assert_eq!(merged["wave"]["name"].as_str(), Some("grunt"), "{merged}");
    assert_eq!(merged["waves"][0]["hp"].as_integer(), Some(1), "{merged}");
}

/// A component that refuses a negative `size`, and warns about a large one.
fn app_with_picky() -> App {
    let mut app = App::new(AppConfig::bare(".")).unwrap();
    app.register_component(
        "picky",
        ComponentDef {
            warnings: Some(Box::new(|eng: &Engine, entity| {
                let size = eng
                    .world()
                    .get::<&Marker>(entity)
                    .ok()
                    .and_then(|m| m.0.get("size").and_then(toml::Value::as_float))
                    .unwrap_or(0.0);
                if size > 10.0 {
                    vec![balaur_core::warnings::Warning::on(
                        "size",
                        "that is a big one",
                    )]
                } else {
                    Vec::new()
                }
            })),
            ..ComponentDef::by_hand(
                ComponentDef::parse_schema(
                    "picky",
                    r#"label = { type = "string", default = "none" }
size = { type = "float", default = 1.0 }"#,
                ),
                Box::new(|eng: &Engine, entity, params| {
                    if params
                        .get("size")
                        .and_then(toml::Value::as_float)
                        .unwrap_or(0.0)
                        < 0.0
                    {
                        anyhow::bail!("a size below zero has nothing to draw");
                    }
                    eng.world_mut()
                        .insert_one(entity, Marker(params.clone()))
                        .map_err(|_| anyhow::anyhow!("dead node"))?;
                    Ok(())
                }),
                Box::new(|eng: &Engine, entity| {
                    let _ = eng.world_mut().remove_one::<Marker>(entity);
                    Ok(())
                }),
                Box::new(|eng: &Engine, entity| {
                    eng.world().get::<&Marker>(entity).ok().map(|m| m.0.clone())
                }),
            )
        },
    );
    app
}

fn picky(size: f64) -> toml::Value {
    toml::from_str(&format!("label = \"a\"\nsize = {size:?}")).unwrap()
}

#[test]
fn a_refused_write_is_a_warning_on_the_property_it_changed() {
    let app = app_with_picky();
    let e = spawn(&app);
    components::add(&app.engine, e, "picky", Some(&picky(2.0))).unwrap();
    assert!(components::add(&app.engine, e, "picky", Some(&picky(-1.0))).is_err());
    let found = balaur_core::warnings::warnings(&app.engine, e);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].component, "picky");
    assert_eq!(found[0].warning.property.as_deref(), Some("size"));
    assert!(found[0].warning.message.contains("below zero"), "{found:?}");
}

#[test]
fn a_write_that_lands_clears_the_refusal() {
    let app = app_with_picky();
    let e = spawn(&app);
    let _ = components::add(&app.engine, e, "picky", Some(&picky(-1.0)));
    assert_eq!(balaur_core::warnings::warnings(&app.engine, e).len(), 1);
    components::add(&app.engine, e, "picky", Some(&picky(3.0))).unwrap();
    assert!(balaur_core::warnings::warnings(&app.engine, e).is_empty());
}

#[test]
fn freeing_a_node_forgets_its_refusals() {
    let app = app_with_picky();
    let e = spawn(&app);
    let _ = components::add(&app.engine, e, "picky", Some(&picky(-1.0)));
    components::remove_present(&app.engine, e);
    assert!(balaur_core::warnings::warnings(&app.engine, e).is_empty());
}

#[test]
fn a_component_reports_its_own_warnings() {
    let app = app_with_picky();
    let e = spawn(&app);
    components::add(&app.engine, e, "picky", Some(&picky(20.0))).unwrap();
    let found = balaur_core::warnings::warnings(&app.engine, e);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        found[0].warning,
        balaur_core::warnings::Warning::on("size", "that is a big one")
    );
}

// A key the schema does not declare is a typo that would apply as nothing,
// so every way in refuses it, naming the component and the key.
#[test]
fn an_undeclared_key_is_refused_by_add_patch_and_a_scene() {
    let app = app_with_marker();
    let e = spawn(&app);
    let typo: toml::Value = toml::from_str("lable = \"x\"").unwrap();
    let err = components::add(&app.engine, e, "marker", Some(&typo)).unwrap_err();
    assert!(
        format!("{err:#}").contains("`marker` has no property `lable`"),
        "{err:#}"
    );
    assert!(
        components::get(&app.engine, e, "marker").is_none(),
        "a refused add attached it"
    );
    components::add(&app.engine, e, "marker", None).unwrap();
    let err = components::patch(&app.engine, e, "marker", &typo).unwrap_err();
    assert!(
        format!("{err:#}").contains("has no property `lable`"),
        "{err:#}"
    );
    // A scene loads the rest of itself and logs the one it refused.
    let _log = crate::observability::hold_the_log();
    let scene = "[[nodes]]\nid = \"n_main\"\nname = \"Main\"\n[nodes.marker]\nlable = \"x\"\n";
    let root = app.engine.root();
    balaur_core::project::instantiate_scene(&app.engine, scene, root, false).unwrap();
    let main = balaur_core::scene::find_node(&app.engine.world(), root, "Main").unwrap();
    assert!(
        components::get(&app.engine, main, "marker").is_none(),
        "the scene applied a typo"
    );
    let logged = format!("{:?}", balaur_core::logbuf::heard());
    assert!(
        logged.contains("`marker` has no property `lable`"),
        "{logged}"
    );
}

// `meta` files any name and `states` takes a state by name: both say so to
// the registry, so their free keys are not typos.
#[test]
fn a_component_that_takes_free_keys_still_takes_them() {
    let app = App::new(AppConfig::bare(".")).unwrap();
    let e = spawn(&app);
    let meta: toml::Value = toml::from_str("fade_seconds = 0.3").unwrap();
    components::add(&app.engine, e, "meta", Some(&meta)).unwrap();
    let states: toml::Value =
        toml::from_str("current = \"\"\n[open]\nmeta = { open = true }").unwrap();
    components::add(&app.engine, e, "states", Some(&states)).unwrap();
    let held = components::get(&app.engine, e, "states").unwrap();
    assert!(
        held.get("open").is_some_and(toml::Value::is_table),
        "{held}"
    );
}

/// A kind a scene authors, and a colour a state writes over it.
#[derive(Debug, Component)]
#[component(name = "authored_look")]
struct AuthoredLook {
    #[property(default = "sphere")]
    kind: String,
    #[property(default = 0.0)]
    color: f32,
}

// `states` writes its `current` state while the scene builds the node: that
// patch must not put the schema defaults over what the scene authored.
#[test]
fn a_state_current_on_load_keeps_the_authored_values() {
    let mut app = App::new(AppConfig::bare(".")).unwrap();
    app.add_component::<AuthoredLook>();
    let scene = "[[nodes]]\nid = \"n\"\nname = \"N\"\n\
                 [nodes.authored_look]\nkind = \"box\"\ncolor = 1.0\n\
                 [nodes.states]\ncurrent = \"shut\"\n\
                 [nodes.states.shut]\nauthored_look = { color = 2.0 }\n";
    let root = app.engine.root();
    balaur_core::project::instantiate_scene(&app.engine, scene, root, false).unwrap();
    let node = balaur_core::scene::find_node(&app.engine.world(), root, "N").unwrap();
    let world = app.engine.world();
    let look = world.get::<&AuthoredLook>(node).unwrap();
    assert_eq!(look.kind, "box", "the authored kind was lost");
}
