//! What `balaur check` says a project writes twice: functions, scene
//! subtrees and animation clips.

use std::fmt::Write as _;

const SIMILAR: [&str; 5] = [
    "script-same",
    "script-near",
    "scene-subtree",
    "scene-near",
    "clip-same",
];

const TOTAL: &str = "pub fn total(items: [int], scale: int) -> int {
    let sum = 0;
    for item in items {
        if item > 10 {
            sum += item * scale;
        } else {
            sum -= item / scale;
        }
    }
    if sum < 0 {
        return 0;
    }
    let half = sum / 2;
    let more = half + sum * 3 - 7;
    let last = more - half * 2 + sum;
    more + half + last
}
";

/// The copies `balaur check` finds in a project of `files`, each as its code
/// and `file:line: message`.
fn found(files: &[(&str, &str)]) -> Vec<(&'static str, String)> {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"fixture\"\n",
    )
    .unwrap();
    for (rel, text) in files {
        let path = dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    balaur::check_project(dir.path())
        .unwrap()
        .into_iter()
        .filter_map(|one| {
            let code = one.code.filter(|code| SIMILAR.contains(code))?;
            assert_eq!(one.severity, "warning");
            Some((code, format!("{}:{}: {}", one.file, one.line, one.message)))
        })
        .collect()
}

#[test]
fn a_function_written_twice_word_for_word_is_one_finding_at_the_first() {
    let other = format!("pub fn first() -> int {{\n    1\n}}\n\n{TOTAL}");
    let found = found(&[("a.bs", TOTAL), ("b.bs", &other)]);
    assert_eq!(
        found,
        [(
            "script-same",
            "a.bs:1: 2 functions of 89 tokens are the same, word for word: a.bs:1 `total`, b.bs:5 `total`".to_string()
        )]
    );
}

#[test]
fn a_copy_with_other_names_and_values_is_the_same_names_and_values_aside() {
    let renamed = TOTAL
        .replace("total", "sum_up")
        .replace("scale", "k")
        .replace("10", "99");
    let found = found(&[("a.bs", TOTAL), ("b.bs", &renamed)]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "script-same");
    assert!(
        found[0].1.contains("names and values aside"),
        "{}",
        found[0].1
    );
}

#[test]
fn a_copy_with_one_sign_changed_is_nearly_the_same() {
    let changed = TOTAL.replace("sum -= item / scale", "sum -= item * scale");
    let found = found(&[("a.bs", TOTAL), ("b.bs", &changed)]);
    assert_eq!(
        found,
        [(
            "script-near",
            "a.bs:1: 2 functions of up to 89 tokens are nearly the same: a.bs:1 `total`, b.bs:1 `total`".to_string()
        )]
    );
}

#[test]
fn a_small_copy_and_a_copy_changed_past_the_threshold_are_not_found() {
    let small = "pub fn add(a: int, b: int) -> int {\n    a + b\n}\n";
    let changed = TOTAL
        .replace(
            "let sum = 0;",
            "let sum = 0;\n    let count = [items.len(), 1];\n    log::info(\"{sum}\");",
        )
        .replace("return 0;", "return -1;\n        sum = sum * 2;")
        .replace("more + half + last", "[more, half, last].len()");
    assert_eq!(found(&[("a.bs", small), ("b.bs", small)]), []);
    assert_eq!(found(&[("a.bs", TOTAL), ("b.bs", &changed)]), []);
}

#[test]
fn a_library_s_own_copy_and_an_ignored_one_are_not_compared() {
    let ignoring = "[application]\nname = \"fixture\"\nignore = [\"tools/**\"]\n";
    assert_eq!(
        found(&[
            ("project.toml", ignoring),
            ("a.bs", TOTAL),
            ("addons/kit/b.bs", TOTAL),
            ("tools/c.bs", TOTAL),
        ]),
        []
    );
}

const LISTEN: &str = "pub fn listen_lists(node: Node) {
    events::listen(node, word_pools_store::CHANGED, stores::word_pools().source());
    events::listen(node, word_lists_store::CHANGED, stores::word_lists().source());
    events::listen(node, word_marks_store::CHANGED, stores::word_marks().source());
    events::listen(node, topics_store::CHANGED, stores::topics().source());
}
";

const HEAR: &str = "pub fn hear(bar: Node) {
    events::listen(bar, route_store::CHANGED, stores::route().source());
    events::listen(bar, shell_store::CHANGED, stores::shell().source());
    events::listen(bar, nav_store::CHANGED, stores::nav().source());
    events::listen(bar, first_run_store::CHANGED, stores::first_run().source());
}
";

#[test]
fn a_function_of_one_line_repeated_is_compared_only_word_for_word() {
    assert_eq!(found(&[("a.bs", LISTEN), ("b.bs", HEAR)]), []);
    let copied = found(&[("a.bs", LISTEN), ("b.bs", LISTEN)]);
    assert_eq!(copied.len(), 1, "{copied:?}");
    assert_eq!(copied[0].0, "script-same");
    assert!(copied[0].1.contains("word for word"), "{}", copied[0].1);
}

#[test]
fn a_repeated_line_beside_another_statement_is_compared_names_aside() {
    let done =
        |text: &str, node: &str| text.replace("\n}", &format!("\n    log::info({node});\n}}"));
    let found = found(&[
        ("a.bs", &done(LISTEN, "node")),
        ("b.bs", &done(HEAR, "bar")),
    ]);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "script-same");
    assert!(
        found[0].1.contains("names and values aside"),
        "{}",
        found[0].1
    );
}

const PANEL: &str = "
[[nodes]]
id = \"panel\"
parent = \"root\"
widget = { kind = \"column\", role = \"card\" }

[[nodes]]
id = \"title\"
parent = \"panel\"
widget = { kind = \"label\", role = \"title\", text = \"Hello\" }

[[nodes]]
id = \"go\"
parent = \"panel\"
widget = { kind = \"button\", role = \"primary\", text = \"Go\" }
";

#[test]
fn a_subtree_built_in_two_scenes_is_one_finding_at_its_biggest() {
    let one = format!("[[nodes]]\nid = \"root\"\nwidget = {{ kind = \"row\" }}\n{PANEL}");
    let two = format!(
        "[[nodes]]\nid = \"root\"\nwidget = {{ kind = \"stack\" }}\n{}",
        PANEL.replace("Hello", "Bye").replace("\"go\"", "\"leave\"")
    );
    assert_eq!(
        found(&[("scenes/one.toml", &one), ("scenes/two.toml", &two)]),
        [(
            "scene-subtree",
            "scenes/one.toml:6: 2 copies of the same 3 nodes: scenes/one.toml#panel, scenes/two.toml#panel".to_string()
        )]
    );
}

#[test]
fn two_scenes_of_mostly_the_same_nodes_are_near() {
    let rows = (0..8).fold(String::new(), |mut rows, at| {
        let role = at % 2;
        let _ = write!(
            rows,
            "\n[[nodes]]\nid = \"row{at}\"\nparent = \"root\"\nwidget = {{ kind = \"label\", role = \"r{role}\" }}\n"
        );
        rows
    });
    let one = format!("[[nodes]]\nid = \"root\"\nwidget = {{ kind = \"column\" }}\n{rows}");
    let two = one.replace("kind = \"column\"", "kind = \"row\"");
    assert_eq!(
        found(&[("scenes/a.toml", &one), ("scenes/b.toml", &two)]),
        [(
            "scene-near",
            "scenes/a.toml:0: 8 of 10 nodes are the same as scenes/b.toml's (80%)".to_string()
        )]
    );
}

#[test]
fn a_clip_in_two_libraries_is_named_once_for_the_libraries_sharing_it() {
    let library = |wave: &str| {
        format!(
            "type = \"animation_library\"\n\n\
             [clips.wave]\nlength = 1.0\n\n\
             [[clips.wave.tracks]]\ntarget = \"Arm\"\nproperty = \"rotation\"\n\
             keys = [{{ time = 0.0, value = {wave} }}]\n\n\
             [clips.rest]\nlength = 1.0\n\n\
             [[clips.rest.tracks]]\ntarget = \"Arm\"\nproperty = \"visible\"\n\
             keys = [{{ time = 0.0, value = 1.0 }}]\n"
        )
    };
    assert_eq!(
        found(&[
            ("anims/a.toml", &library("0.5")),
            ("anims/b.toml", &library("0.5")),
            ("anims/c.toml", &library("0.9")),
        ]),
        [
            (
                "clip-same",
                "anims/a.toml:0: 1 clips (wave) are the same in anims/a.toml, anims/b.toml".to_string()
            ),
            (
                "clip-same",
                "anims/a.toml:0: 1 clips (rest) are the same in anims/a.toml, anims/b.toml, anims/c.toml".to_string()
            ),
        ]
    );
}
