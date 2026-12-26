//! The engine-level modules — engine, scene, log, rng, fs, toml, json —
//! called directly. Every language reaches these through the same
//! declarations.

use balaur_core::engine_api::{ApiPart, EngineOp, kernel_api};
use balaur_core::{App, AppConfig, Engine};
use balaur_script::Value;

/// Every call the kernel's tables declare.
fn ops() -> Vec<&'static EngineOp> {
    kernel_api()
        .into_iter()
        .filter_map(|part| match part {
            ApiPart::Ops(ops) => Some(ops.iter()),
            ApiPart::Module(..) => None,
        })
        .flatten()
        .collect()
}

fn app_in(root: &std::path::Path) -> App {
    App::new(AppConfig {
        script_args: vec!["first".into(), "second".into()],
        ..AppConfig::bare(root.to_path_buf())
    })
    .unwrap()
}

fn call(eng: &Engine, module: &str, name: &str, args: &[Value]) -> anyhow::Result<Value> {
    let decl = ops()
        .into_iter()
        .find(|d| d.module == module && d.name == name)
        .unwrap_or_else(|| panic!("`{module}.{name}` is not declared"));
    decl.run(eng, args)
}

#[test]
fn script_args_reach_scripts_as_a_list() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    assert_eq!(
        call(&app.engine, "engine", "args", &[]).unwrap(),
        Value::List(vec![
            Value::Str("first".into()),
            Value::Str("second".into())
        ])
    );
}

#[test]
fn the_scene_root_is_a_node_and_can_be_added_under() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    let Value::Node(root) = call(&app.engine, "scene", "root", &[]).unwrap() else {
        panic!("root should be a node");
    };
    let add_child = balaur_core::node_api::NODE_OPS
        .iter()
        .find(|d| d.name == "add_child")
        .expect("`add_child` is a node op")
        .call;
    let made = add_child(&app.engine, &[Value::Node(root), Value::Str("Made".into())]).unwrap();
    assert!(matches!(made, Value::Node(_)));
    let get_node = balaur_core::node_api::NODE_OPS
        .iter()
        .find(|d| d.name == "get_node")
        .expect("`get_node` is a node op")
        .call;
    assert_eq!(
        get_node(&app.engine, &[Value::Node(root), Value::Str("Made".into())]).unwrap(),
        made
    );
}

#[test]
fn an_unknown_path_is_nil_rather_than_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    let root = call(&app.engine, "scene", "root", &[]).unwrap();
    let get_node = balaur_core::node_api::NODE_OPS
        .iter()
        .find(|d| d.name == "get_node")
        .expect("`get_node` is a node op")
        .call;
    assert_eq!(
        get_node(&app.engine, &[root, Value::Str("Nope/Nowhere".into())]).unwrap(),
        Value::Nil
    );
}

#[test]
fn the_rng_is_reproducible_from_a_seed() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    let draw = |n: usize| {
        call(&app.engine, "random", "seed", &[Value::Int(7)]).unwrap();
        (0..n)
            .map(|_| call(&app.engine, "random", "float", &[]).unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(draw(5), draw(5));
}

#[test]
fn rng_int_stays_inside_its_range() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    call(&app.engine, "random", "seed", &[Value::Int(1)]).unwrap();
    for _ in 0..200 {
        let Value::Int(v) = call(
            &app.engine,
            "random",
            "int",
            &[Value::Int(1), Value::Int(6)],
        )
        .unwrap() else {
            panic!("int should return an integer");
        };
        assert!((1..=6).contains(&v), "{v} is outside 1..=6");
    }
}

#[test]
fn fs_is_rooted_at_the_project() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"t\"\nmain_scene = \"m.toml\"\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("m.toml"), "").unwrap();
    let mut app = app_in(dir.path());
    app.load_project().unwrap();

    call(
        &app.engine,
        "fs",
        "write",
        &[Value::Str("note.txt".into()), Value::Str("hi".into())],
    )
    .unwrap();
    assert_eq!(
        call(&app.engine, "fs", "read", &[Value::Str("note.txt".into())]).unwrap(),
        Value::Str("hi".into())
    );
    assert_eq!(
        call(
            &app.engine,
            "fs",
            "exists",
            &[Value::Str("note.txt".into())]
        )
        .unwrap(),
        Value::Bool(true)
    );
    assert!(
        dir.path().join("note.txt").exists(),
        "written outside the project root"
    );
}

#[test]
fn reading_a_missing_file_is_nil_rather_than_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    assert_eq!(
        call(&app.engine, "fs", "read", &[Value::Str("absent".into())]).unwrap(),
        Value::Nil
    );
}

#[test]
fn fs_list_is_sorted_and_hides_dotfiles() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["b.txt", "a.txt", ".hidden"] {
        std::fs::write(dir.path().join(name), "").unwrap();
    }
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    let app = app_in(dir.path());
    let Value::List(items) = call(&app.engine, "fs", "list", &[Value::Str(".".into())]).unwrap()
    else {
        panic!("list should return a list");
    };
    let names: Vec<String> = items
        .iter()
        .filter_map(|v| match v {
            Value::Map(pairs) => pairs
                .iter()
                .find(|(k, _)| k == "name")
                .map(|(_, v)| match v {
                    Value::Str(s) => s.clone(),
                    _ => String::new(),
                }),
            _ => None,
        })
        .collect();
    assert_eq!(names, vec!["a.txt", "b.txt", "sub"]);
}

#[test]
fn toml_round_trips_through_neutral_values() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    let parsed = call(
        &app.engine,
        "toml",
        "parse",
        &[Value::Str("name = \"x\"\nvalues = [1, 2, 3]\n".into())],
    )
    .unwrap();
    let encoded = call(&app.engine, "toml", "encode", std::slice::from_ref(&parsed)).unwrap();
    let Value::Str(text) = &encoded else {
        panic!("encode should return a string");
    };
    let again = call(&app.engine, "toml", "parse", &[Value::Str(text.clone())]).unwrap();
    assert_eq!(parsed, again, "a round trip changed the document");
}

#[test]
fn json_round_trips_through_neutral_values() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    let parsed = call(
        &app.engine,
        "json",
        "parse",
        &[Value::Str(
            "{\"name\": \"x\", \"values\": [1, 2.5], \"nested\": {\"flag\": true}}".into(),
        )],
    )
    .unwrap();
    let encoded = call(&app.engine, "json", "encode", std::slice::from_ref(&parsed)).unwrap();
    let Value::Str(text) = &encoded else {
        panic!("encode should return a string");
    };
    let again = call(&app.engine, "json", "parse", &[Value::Str(text.clone())]).unwrap();
    assert_eq!(parsed, again, "a round trip changed the document");
}

// Read straight into values, a document comes out as it did through a
// `serde_json::Value`: an object's keys sorted, the last of a repeated key.
#[test]
fn json_reads_an_objects_keys_sorted_and_the_last_of_a_repeated_one() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    let parsed = call(
        &app.engine,
        "json",
        "parse",
        &[Value::Str(
            "{\"b\": [{\"z\": 1, \"a\": null}], \"a\": \"first\", \"a\": \"last\"}".into(),
        )],
    )
    .unwrap();
    assert_eq!(
        parsed,
        Value::Map(vec![
            ("a".into(), Value::Str("last".into())),
            (
                "b".into(),
                Value::List(vec![Value::Map(vec![
                    ("a".into(), Value::Nil),
                    ("z".into(), Value::Int(1)),
                ])]),
            ),
        ])
    );
}

#[test]
fn json_reads_a_whole_number_past_an_int_as_a_float_and_a_bad_document_as_nil() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    let parse =
        |text: &str| call(&app.engine, "json", "parse", &[Value::Str(text.into())]).unwrap();
    assert_eq!(
        parse("18446744073709551615"),
        Value::Num(18_446_744_073_709_551_615.0)
    );
    assert_eq!(parse("-3"), Value::Int(-3));
    assert_eq!(parse("{\"open\": "), Value::Nil);
}

#[test]
fn json_reads_back_every_float_it_wrote() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    let written = Value::List((1..997).map(|i| Value::Num(f64::from(i) / 997.0)).collect());
    let text = call(
        &app.engine,
        "json",
        "encode",
        std::slice::from_ref(&written),
    )
    .unwrap();
    let read = call(&app.engine, "json", "parse", &[text]).unwrap();
    assert_eq!(read, written);
}

#[test]
fn json_keeps_integers_and_floats_apart() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    let parsed = call(
        &app.engine,
        "json",
        "parse",
        &[Value::Str("[1, 1.5]".into())],
    )
    .unwrap();
    assert_eq!(
        parsed,
        Value::List(vec![Value::Int(1), Value::Num(1.5)]),
        "1 should stay an integer and 1.5 a float"
    );
}

#[test]
fn json_null_and_nil_are_the_same_value() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    assert_eq!(
        call(&app.engine, "json", "parse", &[Value::Str("null".into())]).unwrap(),
        Value::Nil
    );
    assert_eq!(
        call(&app.engine, "json", "encode", &[Value::Nil]).unwrap(),
        Value::Str("null".into())
    );
}

#[test]
fn a_node_is_not_json_data() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    assert!(call(&app.engine, "json", "encode", &[Value::Node(1)]).is_err());
}

#[test]
fn malformed_text_parses_to_nil_rather_than_failing_the_call() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    let bad = [Value::Str("{".into())];
    assert_eq!(
        call(&app.engine, "json", "parse", &bad).unwrap(),
        Value::Nil
    );
    assert_eq!(
        call(&app.engine, "toml", "parse", &bad).unwrap(),
        Value::Nil
    );
}

#[test]
fn vectors_encode_as_json_number_arrays() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    assert_eq!(
        call(&app.engine, "json", "encode", &[Value::Vec2([1.0, 2.0])]).unwrap(),
        Value::Str("[1.0,2.0]".into())
    );
}

#[test]
fn declarations_are_uniquely_named_within_a_module() {
    let mut seen = std::collections::BTreeSet::new();
    for decl in ops() {
        assert!(
            seen.insert((decl.module, decl.name)),
            "`{}.{}` is declared twice",
            decl.module,
            decl.name
        );
    }
}

#[test]
fn a_script_can_write_to_the_log_it_reads_back() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    let _log = crate::observability::hold_the_log();

    for level in ["info", "warn", "error"] {
        call(
            &app.engine,
            "log",
            level,
            &[Value::text(format!("hello from {level}"))],
        )
        .unwrap();
    }

    let recent = balaur_core::logbuf::heard();
    for level in ["info", "warn", "error"] {
        let entry = recent
            .iter()
            .find(|e| e.message.contains(&format!("hello from {level}")))
            .unwrap_or_else(|| panic!("log.{level} did not reach the buffer"));
        assert_eq!(entry.level, level);
    }
}

// The verbs the editor's asset browser needs beside read and write.
#[test]
fn a_file_can_be_made_moved_and_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    let eng = &app.engine;
    let s = |t: &str| Value::Str(t.into());

    call(eng, "fs", "create_directory", &[s("sprites/enemies")]).unwrap();
    assert!(dir.path().join("sprites/enemies").is_dir());

    call(
        eng,
        "fs",
        "write",
        &[s("sprites/enemies/pig.toml"), s("a = 1\n")],
    )
    .unwrap();
    call(
        eng,
        "fs",
        "rename",
        &[s("sprites/enemies/pig.toml"), s("sprites/boar.toml")],
    )
    .unwrap();
    assert!(!dir.path().join("sprites/enemies/pig.toml").exists());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("sprites/boar.toml")).unwrap(),
        "a = 1\n"
    );

    // Deleting says whether there was anything there, so deleting twice is
    // not an error a tool has to guard against.
    assert_eq!(
        call(eng, "fs", "remove", &[s("sprites/boar.toml")]).unwrap(),
        Value::Bool(true)
    );
    assert_eq!(
        call(eng, "fs", "remove", &[s("sprites/boar.toml")]).unwrap(),
        Value::Bool(false)
    );

    call(
        eng,
        "fs",
        "write",
        &[s("sprites/enemies/a.toml"), s("x = 1\n")],
    )
    .unwrap();
    assert_eq!(
        call(eng, "fs", "remove", &[s("sprites/enemies")]).unwrap(),
        Value::Bool(true)
    );
    assert!(!dir.path().join("sprites/enemies").exists());
}

// A tool polls this instead of re-reading a file to see whether it changed.
#[test]
fn a_files_modification_time_is_readable_and_absent_for_one_that_is_not_there() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    let eng = &app.engine;
    let s = |t: &str| Value::Str(t.into());

    assert_eq!(
        call(eng, "fs", "modified_time", &[s("nothing.toml")]).unwrap(),
        Value::Nil
    );
    call(eng, "fs", "write", &[s("thing.toml"), s("a = 1\n")]).unwrap();
    let Value::Num(at) = call(eng, "fs", "modified_time", &[s("thing.toml")]).unwrap() else {
        panic!("a written file has a modification time");
    };
    assert!(at > 1_700_000_000.0, "seconds since the epoch, got {at}");
}

// A cache counts what it keeps without reading every file.
#[test]
fn a_files_size_is_readable_and_absent_for_a_directory_or_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    let eng = &app.engine;
    let s = |t: &str| Value::Str(t.into());

    assert_eq!(
        call(eng, "fs", "size", &[s("nothing.toml")]).unwrap(),
        Value::Nil
    );
    call(eng, "fs", "write", &[s("kept/thing.toml"), s("a = 1\n")]).unwrap();
    assert_eq!(
        call(eng, "fs", "size", &[s("kept/thing.toml")]).unwrap(),
        Value::Int(6)
    );
    assert_eq!(call(eng, "fs", "size", &[s("kept")]).unwrap(), Value::Nil);
}

#[test]
fn a_script_can_ask_which_plugins_loaded() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_in(dir.path());
    app.record_plugin(balaur_core::PluginInfo::new("weather", "1"));

    assert_eq!(
        call(&app.engine, "engine", "plugins", &[]).unwrap(),
        Value::List(vec![Value::Str("weather".into())])
    );
}

#[test]
fn a_script_can_ask_a_plugins_version() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_in(dir.path());
    app.record_plugin(balaur_core::PluginInfo::new("weather", "2.1"));

    let version = |name: &str| {
        call(
            &app.engine,
            "engine",
            "plugin_version",
            &[Value::Str(name.into())],
        )
    };
    assert_eq!(version("weather").unwrap(), Value::Str("2.1".into()));
    assert_eq!(version("elsewhere").unwrap(), Value::Nil);
}

// A project the editor opened is content, and a pack's bytecode is content:
// what they name is checked, not trusted.
#[test]
fn fs_refuses_a_path_that_climbs_out_of_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("game");
    std::fs::create_dir(&project).unwrap();
    let app = app_in(&project);

    let err = call(
        &app.engine,
        "fs",
        "write",
        &[Value::Str("../stolen.txt".into()), Value::Str("hi".into())],
    )
    .expect_err("`..` walked out of the project");
    assert!(
        err.to_string().contains("stolen.txt"),
        "the error has to name the path, got {err}"
    );
    assert!(!dir.path().join("stolen.txt").exists());
}

#[test]
fn fs_refuses_an_absolute_path_outside_every_root() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("game");
    std::fs::create_dir(&project).unwrap();
    let outside = dir.path().join("elsewhere.txt");
    let app = app_in(&project);

    assert!(
        call(
            &app.engine,
            "fs",
            "write",
            &[
                Value::Str(outside.to_string_lossy().into_owned()),
                Value::Str("hi".into()),
            ],
        )
        .is_err()
    );
    assert!(!outside.exists());
}

// A link is a way out of a directory, so the path is followed to where it
// really lands before it is checked.
#[cfg(unix)]
#[test]
fn fs_refuses_a_symlink_that_leaves_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("game");
    let outside = dir.path().join("outside");
    std::fs::create_dir(&project).unwrap();
    std::fs::create_dir(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, project.join("away")).unwrap();
    let app = app_in(&project);

    assert!(
        call(
            &app.engine,
            "fs",
            "write",
            &[
                Value::Str("away/stolen.txt".into()),
                Value::Str("hi".into()),
            ],
        )
        .is_err()
    );
    assert!(!outside.join("stolen.txt").exists());
}

// What `balaur edit <game>` needs: the editor's own root is the editor's
// directory and the game it edits is a second one, named by the host.
#[test]
fn fs_reaches_a_second_root_the_host_declared() {
    let dir = tempfile::tempdir().unwrap();
    let editor = dir.path().join("editor");
    let game = dir.path().join("game");
    std::fs::create_dir(&editor).unwrap();
    std::fs::create_dir(&game).unwrap();
    let app = app_in(&editor);
    let target = game.join("scenes/main.toml");

    let write = |eng: &Engine| {
        call(
            eng,
            "fs",
            "write",
            &[
                Value::Str(target.to_string_lossy().into_owned()),
                Value::Str("hi".into()),
            ],
        )
    };
    assert!(write(&app.engine).is_err(), "undeclared, so out of reach");

    balaur_core::file_api::add_root(&app.engine, &game);
    write(&app.engine).unwrap();
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        "hi",
        "a declared root is writable, subdirectories included"
    );
}

#[test]
fn sha256_matches_the_known_vector_for_a_string_and_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    let digest = call(
        &app.engine,
        "hash",
        "sha256_text",
        &[Value::Str("abc".into())],
    )
    .unwrap();
    assert_eq!(
        digest,
        Value::Str("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into())
    );
    std::fs::write(dir.path().join("pack.bin"), b"abc").unwrap();
    let from_file = call(
        &app.engine,
        "hash",
        "sha256_file",
        &[Value::Str("pack.bin".into())],
    )
    .unwrap();
    assert_eq!(from_file, digest);
}

#[test]
fn the_platform_and_device_id_are_stable_facts() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    let Value::Map(facts) = call(&app.engine, "engine", "target", &[]).unwrap() else {
        panic!("a map")
    };
    let keys: Vec<&str> = facts.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        keys,
        ["os", "web", "mobile", "touchscreen", "editor", "dev"]
    );
    let dev = facts
        .iter()
        .find(|(k, _)| k == "dev")
        .map(|(_, v)| v.clone());
    assert_eq!(
        dev,
        Some(Value::Bool(true)),
        "a run from the sources is a dev run"
    );
    let first = call(&app.engine, "engine", "device_id", &[]).unwrap();
    let again = call(&app.engine, "engine", "device_id", &[]).unwrap();
    assert_eq!(first, again, "one id per install");
    assert!(matches!(&first, Value::Str(s) if s.len() >= 8));
}

#[test]
fn the_wall_clock_is_read_at_the_top_of_a_tick() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = app_in(dir.path());
    assert_eq!(
        call(&app.engine, "time", "unix_time", &[]).unwrap(),
        Value::Num(0.0)
    );
    app.tick(1.0 / 60.0);
    let Value::Num(now) = call(&app.engine, "time", "unix_time", &[]).unwrap() else {
        panic!("a number")
    };
    assert!(now > 1.7e9, "seconds since 1970, got {now}");
}

#[test]
fn a_tagged_node_is_found_and_an_untagged_one_is_not() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    let root = app.engine.root();
    let (door, wall) = {
        let mut world = app.engine.world_mut();
        (
            balaur_core::scene::spawn_node(&mut world, "Door", root),
            balaur_core::scene::spawn_node(&mut world, "Wall", root),
        )
    };
    let node = |e| Value::Node(balaur_core::node_id_of(e).0);
    let op = |name: &str| {
        balaur_core::node_api::NODE_OPS
            .iter()
            .find(|d| d.name == name)
            .unwrap()
            .call
    };
    op("add_tag")(&app.engine, &[node(door), Value::Str("door".into())]).unwrap();
    op("add_tag")(&app.engine, &[node(door), Value::Str("wood".into())]).unwrap();
    assert_eq!(
        op("tags")(&app.engine, &[node(door)]).unwrap(),
        Value::List(vec![Value::Str("door".into()), Value::Str("wood".into())])
    );
    assert_eq!(
        call(&app.engine, "scene", "tagged", &[Value::Str("door".into())]).unwrap(),
        Value::List(vec![node(door)])
    );
    assert_eq!(
        op("has_tag")(&app.engine, &[node(wall), Value::Str("door".into())]).unwrap(),
        Value::Bool(false)
    );
    op("remove_tag")(&app.engine, &[node(door), Value::Str("door".into())]).unwrap();
    assert_eq!(
        call(&app.engine, "scene", "tagged", &[Value::Str("door".into())]).unwrap(),
        Value::List(vec![])
    );
}

#[test]
fn the_device_facts_default_and_take_a_backends_report() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    assert_eq!(
        call(&app.engine, "engine", "focused", &[]).unwrap(),
        Value::Bool(true)
    );
    assert_eq!(
        call(&app.engine, "engine", "dark_mode", &[]).unwrap(),
        Value::Bool(false)
    );
    balaur_core::facts::update_device(&app.engine, |facts| {
        facts.focused = false;
        facts.dark_mode = true;
        facts.safe_area = [0.0, 44.0, 0.0, 34.0];
    });
    assert_eq!(
        call(&app.engine, "engine", "focused", &[]).unwrap(),
        Value::Bool(false)
    );
    assert_eq!(
        call(&app.engine, "engine", "dark_mode", &[]).unwrap(),
        Value::Bool(true)
    );
    assert!((balaur_core::facts::device(&app.engine).safe_area[1] - 44.0).abs() < f32::EPSILON);
}

// The reduce-motion setting is false where nothing says, the platform's
// report once one comes, and what a test held whatever the platform says
// until the hold is let go.
#[test]
fn reduced_motion_takes_the_platforms_report_unless_a_test_holds_it() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    let asked = || call(&app.engine, "engine", "prefers_reduced_motion", &[]).unwrap();
    assert_eq!(asked(), Value::Bool(false));
    balaur_core::facts::update_device(&app.engine, |facts| facts.reduced_motion = true);
    assert_eq!(asked(), Value::Bool(true));
    balaur_core::facts::hold_device(
        &app.engine,
        Some(std::rc::Rc::new(
            |facts: &mut balaur_core::facts::DeviceFacts| {
                facts.reduced_motion = false;
            },
        )),
    );
    assert_eq!(asked(), Value::Bool(false));
    balaur_core::facts::update_device(&app.engine, |facts| facts.reduced_motion = true);
    assert_eq!(
        asked(),
        Value::Bool(false),
        "the platform overrode the held answer"
    );
}

// A harness that failed says so to the shell: `quit(code)` is what the
// process exits with, and a bare `quit()` is a clean exit.
#[test]
fn quit_carries_the_code_the_process_exits_with() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    call(&app.engine, "engine", "quit", &[]).unwrap();
    assert!(app.engine.quit_requested());
    assert_eq!(app.engine.exit_code(), 0);
    call(&app.engine, "engine", "quit", &[Value::Int(1)]).unwrap();
    assert_eq!(app.engine.exit_code(), 1);
}

// A script keeps the window open through one close, to ask first; the hold
// is answered once, and the next close goes through.
#[test]
fn hold_quit_keeps_the_app_open_through_one_close() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    assert!(
        !app.engine.take_quit_held(),
        "nothing held before a script asks"
    );
    call(&app.engine, "engine", "hold_quit", &[]).unwrap();
    assert!(app.engine.take_quit_held());
    assert!(!app.engine.take_quit_held(), "a hold is answered once");
    assert!(!app.engine.quit_requested(), "holding asks for no quit");
}

#[test]
fn a_run_from_a_pack_is_not_a_dev_run() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    app.engine
        .insert_resource(balaur_core::project::ProjectFiles::packed(
            dir.path().to_path_buf(),
            std::collections::BTreeMap::<String, Vec<u8>>::new(),
            balaur_core::project::AssetSource::Embedded,
        ));
    let Value::Map(facts) = call(&app.engine, "engine", "target", &[]).unwrap() else {
        panic!("a map")
    };
    let dev = facts
        .iter()
        .find(|(k, _)| k == "dev")
        .map(|(_, v)| v.clone());
    assert_eq!(dev, Some(Value::Bool(false)));
}

#[test]
fn regex_searches_replaces_and_splits() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    let call = |name: &str, args: &[Value]| call(&app.engine, "regex", name, args).unwrap();
    let text = |s: &str| Value::Str(s.to_string());
    assert_eq!(
        call("matches", &[text("^[a-z]+$"), text("ahoy")]),
        Value::Bool(true)
    );
    assert_eq!(
        call("search", &[text("^[a-z]+$"), text("Ahoy")]),
        Value::Nil
    );
    let Value::Map(found) = call("search", &[text(r"(\w+) \[(\w+)\]"), text("word x [pin]")])
    else {
        panic!("a match is a table");
    };
    let field = |k: &str| {
        found
            .iter()
            .find(|(key, _)| key == k)
            .map(|(_, v)| v.clone())
    };
    assert_eq!(field("text"), Some(text("x [pin]")));
    assert_eq!(field("start"), Some(Value::Int(5)));
    assert_eq!(
        field("groups"),
        Some(Value::List(vec![text("x"), text("pin")]))
    );
    assert_eq!(
        call(
            "replace",
            &[text("a"), text("banana"), text("o"), Value::Bool(true)]
        ),
        text("bonono")
    );
    assert_eq!(
        call("replace", &[text("a"), text("banana"), text("o")]),
        text("bonana")
    );
    assert_eq!(
        call("split", &[text(r"\s*,\s*"), text("a, b ,c")]),
        Value::List(vec![text("a"), text("b"), text("c")])
    );
    assert_eq!(call("escape", &[text("a.b")]), text(r"a\.b"));
    let Value::List(all) = call("search_all", &[text("n"), text("banana")]) else {
        panic!("every match is a list");
    };
    assert_eq!(all.len(), 2);
}

#[test]
fn an_unset_environment_variable_reads_as_nil() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    let read = |name: &str| {
        call(
            &app.engine,
            "engine",
            "environment",
            &[Value::Str(name.into())],
        )
        .unwrap()
    };
    assert_eq!(read("BALAUR_SURELY_UNSET_7F3A"), Value::Nil);
    assert!(
        matches!(read("PATH"), Value::Str(_)),
        "PATH is set wherever tests run"
    );
}

#[test]
fn the_editor_keeps_its_user_data_beside_the_games_not_among_them() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    let Some(data) = balaur_core::engine_api::platform_data_dir() else {
        return;
    };
    let editor = balaur_core::engine_api::user_data_dir_named(
        &app.engine,
        balaur_core::engine_api::EDITOR_NAME,
    );
    assert_eq!(editor, data.join("balaur-editor"));
    let game = balaur_core::engine_api::user_data_dir_named(&app.engine, "themes");
    assert_eq!(game, data.join("balaur").join("themes"));
    assert!(
        !game.starts_with(&editor),
        "a game named themes stays out of the editor's folder"
    );
}

#[test]
fn a_test_keeps_its_user_data_out_of_the_users_own() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_in(dir.path());
    let named = std::env::var_os(balaur_core::engine_api::DATA_DIR_VAR)
        .map(std::path::PathBuf::from)
        .expect("the workspace's cargo config names a data directory for tests");
    let game = balaur_core::engine_api::user_data_dir_named(&app.engine, "hello");
    assert_eq!(game, named.join("balaur").join("hello"));
}

#[test]
fn a_replay_answers_the_data_directory_and_environment_its_recording_read() {
    use balaur_core::replay::{self, Session};
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("s.blr");
    let text = |value: Value| match value {
        Value::Str(text) => text,
        other => panic!("{other:?} is not text"),
    };
    let read = |app: &App, name: &str| {
        text(
            call(
                &app.engine,
                "engine",
                "environment",
                &[Value::Str(name.into())],
            )
            .unwrap(),
        )
    };
    let data = |app: &App| text(call(&app.engine, "engine", "user_data_directory", &[]).unwrap());

    let mut recorded = app_in(dir.path());
    balaur_core::engine_api::set_data_home(&recorded.engine, Some(dir.path().join("first")));
    replay::start_recording(&recorded.engine, &file, ".", "", false).unwrap();
    let first = data(&recorded);
    let path = read(&recorded, "PATH");
    recorded.advance(1.0 / 60.0);
    let home = read(&recorded, "HOME");
    recorded.advance(1.0 / 60.0);
    replay::stop_recording(&recorded.engine, "stop").unwrap();

    let mut session = Session::read(&file).unwrap();
    let opened = &session.header.setup["outside"];
    assert_eq!(opened["data_home"], serde_json::json!(first));
    assert_eq!(opened["environment/PATH"], serde_json::json!(path));
    let later = session
        .frames
        .iter()
        .find_map(|f| f.sources["outside"].get("environment/HOME"));
    assert_eq!(
        later,
        Some(&serde_json::json!(home)),
        "read after the opening frame"
    );
    session.header.setup["outside"]["environment/PATH"] = serde_json::json!("/recorded/bin");

    let mut replayed = app_in(dir.path());
    balaur_core::engine_api::set_data_home(&replayed.engine, Some(dir.path().join("second")));
    replay::begin(&replayed.engine, session);
    assert_eq!(
        data(&replayed),
        first,
        "the recorded folder, not this run's"
    );
    assert_eq!(read(&replayed, "PATH"), "/recorded/bin");
    replay::play(&replayed.engine);
    while replay::is_running(&replayed.engine) {
        replayed.advance(1.0 / 60.0);
    }
    assert_eq!(read(&replayed, "HOME"), home);
}

#[test]
fn a_replay_answers_the_boot_and_device_its_recording_read() {
    use balaur_core::replay::{self, Session};
    use std::time::Duration;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("s.blr");
    let ask = |app: &App, name: &str| call(&app.engine, "engine", name, &[]).unwrap();

    balaur_core::timings::note_boot("load", Duration::from_millis(5));
    let mut recorded = app_in(dir.path());
    replay::start_recording(&recorded.engine, &file, ".", "", false).unwrap();
    let boot = ask(&recorded, "boot_phases");
    let device = ask(&recorded, "device");
    recorded.advance(1.0 / 60.0);
    replay::stop_recording(&recorded.engine, "stop").unwrap();

    let session = Session::read(&file).unwrap();
    assert!(session.header.setup["outside"].get("boot_phases").is_some());
    assert!(session.header.setup["outside"].get("device").is_some());

    // The replay's own boot took longer.
    balaur_core::timings::note_boot("load", Duration::from_secs(1));
    let replayed = app_in(dir.path());
    replay::begin(&replayed.engine, session);
    assert_eq!(
        ask(&replayed, "boot_phases"),
        boot,
        "the recorded boot, not this run's"
    );
    assert_eq!(ask(&replayed, "device"), device);
}
