//! `toml` and `json` reading and writing files as data.

use balaur_core::engine_api::{ApiPart, kernel_api};
use balaur_core::{App, AppConfig, Engine};
use balaur_script::Value;

fn call(eng: &Engine, module: &str, name: &str, args: &[Value]) -> anyhow::Result<Value> {
    let op = kernel_api()
        .into_iter()
        .filter_map(|part| match part {
            ApiPart::Ops(ops) => Some(ops.iter()),
            ApiPart::Module(..) => None,
        })
        .flatten()
        .find(|op| op.module == module && op.name == name)
        .unwrap_or_else(|| panic!("`{module}.{name}` is not declared"));
    (op.call)(eng, args)
}

fn s(text: &str) -> Value {
    Value::Str(text.into())
}

fn map(pairs: &[(&str, Value)]) -> Value {
    Value::Map(
        pairs
            .iter()
            .map(|(k, v)| ((*k).into(), v.clone()))
            .collect(),
    )
}

#[test]
fn a_toml_file_reads_as_its_table_and_as_nil_where_missing_or_broken() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("good.toml"), "hp = 3\n").unwrap();
    std::fs::write(dir.path().join("bad.toml"), "hp = \n").unwrap();
    let app = App::new(AppConfig::bare(dir.path())).unwrap();
    let eng = &app.engine;

    assert_eq!(
        call(eng, "toml", "read", &[s("good.toml")]).unwrap(),
        map(&[("hp", Value::Int(3))])
    );
    assert_eq!(
        call(eng, "toml", "read", &[s("bad.toml")]).unwrap(),
        Value::Nil
    );
    assert_eq!(
        call(eng, "toml", "read", &[s("none.toml")]).unwrap(),
        Value::Nil
    );
}

#[test]
fn a_value_written_as_toml_or_json_reads_back_the_same() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::new(AppConfig::bare(dir.path())).unwrap();
    let eng = &app.engine;
    let value = map(&[("name", s("café")), ("who", map(&[("hp", Value::Int(3))]))]);

    call(eng, "toml", "write", &[s("saves/a.toml"), value.clone()]).unwrap();
    call(eng, "json", "write", &[s("saves/a.json"), value.clone()]).unwrap();

    assert_eq!(
        call(eng, "toml", "read", &[s("saves/a.toml")]).unwrap(),
        value
    );
    assert_eq!(
        call(eng, "json", "read", &[s("saves/a.json")]).unwrap(),
        value
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("saves/a.json")).unwrap(),
        r#"{"name":"café","who":{"hp":3}}"#
    );
}

#[test]
fn a_value_json_cannot_hold_is_an_error_and_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::new(AppConfig::bare(dir.path())).unwrap();

    assert!(
        call(
            &app.engine,
            "json",
            "write",
            &[s("nan.json"), Value::Num(f64::NAN)]
        )
        .is_err()
    );
    assert!(!dir.path().join("nan.json").exists());
}

#[test]
fn patching_a_toml_file_keeps_its_comments_and_makes_one_not_there() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("settings.toml"),
        "# the player's\n[audio]\nvolume = 1 # loud\nmuted = false\n",
    )
    .unwrap();
    let app = App::new(AppConfig::bare(dir.path())).unwrap();
    let eng = &app.engine;
    let audio = map(&[(
        "audio",
        map(&[("volume", Value::Int(2)), ("muted", Value::Bool(false))]),
    )]);

    call(
        eng,
        "toml",
        "patch_file",
        &[s("settings.toml"), audio.clone()],
    )
    .unwrap();
    call(eng, "toml", "patch_file", &[s("fresh/new.toml"), audio]).unwrap();

    assert_eq!(
        std::fs::read_to_string(dir.path().join("settings.toml")).unwrap(),
        "# the player's\n[audio]\nvolume = 2 # loud\nmuted = false\n"
    );
    assert_eq!(
        call(eng, "toml", "read", &[s("fresh/new.toml")]).unwrap(),
        map(&[(
            "audio",
            map(&[("muted", Value::Bool(false)), ("volume", Value::Int(2))])
        )])
    );
}

#[test]
fn patching_a_toml_file_that_does_not_parse_is_an_error_and_leaves_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("bad.toml"), "hp = \n").unwrap();
    let app = App::new(AppConfig::bare(dir.path())).unwrap();

    let patch = map(&[("hp", Value::Int(1))]);
    assert!(call(&app.engine, "toml", "patch_file", &[s("bad.toml"), patch]).is_err());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("bad.toml")).unwrap(),
        "hp = \n"
    );
}
