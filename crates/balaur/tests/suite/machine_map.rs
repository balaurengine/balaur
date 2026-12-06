//! What `balaur check` finds in the state machines a project's scenes run:
//! each finding beside a control the same project, fixed, keeps silent.

use std::path::Path;

fn project(machine: &str, script: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let files = [
        (
            "project.toml",
            "[application]\nname = \"fixture\"\nmain_scene = \"main.toml\"\n",
        ),
        (
            "main.toml",
            "[[nodes]]\nid = \"ship\"\nname = \"Ship\"\nscript = { source = \"ship.bs\" }\n\n\
             [nodes.state_machine]\nmachine = \"sail.toml\"\n",
        ),
        ("sail.toml", machine),
        ("ship.bs", script),
    ];
    for (rel, text) in files {
        std::fs::write(dir.path().join(rel), text).unwrap();
    }
    dir
}

const SAIL: &str = r#"type = "state_machine"
start = "furled"

[states]
furled = ""
open = ""

[[transitions]]
from = "furled"
to = "open"
advance_mode = "auto"
condition = "wind"
check = "can_open"
"#;

fn codes(root: &Path) -> Vec<String> {
    balaur::event_map::of(root, &mut [])
        .unwrap()
        .findings
        .into_iter()
        .filter(|f| f.code.is_some_and(|code| code.starts_with("machine-")))
        .map(|f| format!("{}:{} {}", f.file, f.line, f.code.unwrap_or_default()))
        .collect()
}

#[test]
fn a_condition_no_script_turns_on_and_a_check_nobody_answers_are_found() {
    let dir = project(SAIL, "pub class Ship { node: Node }\n");
    assert_eq!(
        codes(dir.path()),
        [
            "main.toml:7 machine-check-missing",
            "sail.toml:6 machine-state-unreached",
            "sail.toml:12 machine-condition-unset",
        ]
    );
}

#[test]
fn a_script_turning_the_condition_on_and_answering_the_check_is_silent() {
    let dir = project(
        SAIL,
        "pub class Ship { node: Node }\nimpl Ship {\n    pub fn init() { self.node.state_machine.set_condition(\"wind\", true); }\n    pub fn can_open() -> bool { true }\n}\n",
    );
    assert_eq!(codes(dir.path()), Vec::<String>::new());
}

#[test]
fn a_state_a_script_jumps_to_is_reached() {
    let jumped = SAIL.replace("advance_mode = \"auto\"", "advance_mode = \"disabled\"");
    let dir = project(
        &jumped,
        "pub class Ship { node: Node }\nimpl Ship {\n    pub fn init() { self.node.state_machine.jump(\"open\"); }\n    pub fn can_open() -> bool { true }\n}\n",
    );
    assert_eq!(codes(dir.path()), Vec::<String>::new());
    let alone = project(
        &jumped,
        "pub class Ship { node: Node }\nimpl Ship {\n    pub fn can_open() -> bool { true }\n}\n",
    );
    assert_eq!(codes(alone.path()), ["sail.toml:6 machine-state-unreached"]);
}

#[test]
fn a_string_built_with_text_only_between_values_names_no_state() {
    let sail = SAIL
        .replace("open = \"\"", "open_wide = \"\"")
        .replace("to = \"open\"", "to = \"open_wide\"")
        .replace("advance_mode = \"auto\"", "advance_mode = \"disabled\"");
    let script = |built: &str| {
        format!(
            "pub class Ship {{ node: Node }}\nimpl Ship {{\n    pub fn can_open() -> bool {{ true }}\n    pub fn say(a: str, b: str) -> str {{ \"{built}\" }}\n}}\n"
        )
    };
    let between = project(&sail, &script("{a}_{b}"));
    assert_eq!(
        codes(between.path()),
        ["sail.toml:6 machine-state-unreached"]
    );
    let anchored = project(&sail, &script("open_{b}"));
    assert_eq!(codes(anchored.path()), Vec::<String>::new());
}
