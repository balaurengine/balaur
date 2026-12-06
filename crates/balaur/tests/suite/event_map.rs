//! The event map `balaur events` prints and `balaur check` holds a project
//! to: who sends and hears each name, what a handler sends, and each finding
//! with a control that stays silent.

use std::path::Path;

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"fixture\"\nmain_scene = \"main.toml\"\n",
    )
    .unwrap();
    for (rel, text) in files {
        let path = dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

/// A scene of a `Bell` that runs `bell.bs` under an `Ear` that runs `ear.bs`,
/// with `rows` on the ear.
fn scene(rows: &str) -> String {
    format!(
        "[[nodes]]\nid = \"ear\"\nname = \"Ear\"\nscript = {{ source = \"ear.bs\" }}\n\
         bindings = {{ rows = [{rows}] }}\n\n\
         [[nodes]]\nid = \"bell\"\nname = \"Bell\"\nparent = \"ear\"\nscript = {{ source = \"bell.bs\" }}\n"
    )
}

const BELL: &str = "pub class Bell { node: Node }
/// It rang.
event rang;
impl Bell {
    pub fn ring() { self.node.emit(\"rang\", 1); }
    pub fn hush() {}
}
";

fn codes(root: &Path) -> Vec<String> {
    balaur::event_map::of(root, &mut [])
        .unwrap()
        .findings
        .into_iter()
        .map(|f| format!("{}:{} {}", f.file, f.line, f.code.unwrap_or_default()))
        .collect()
}

#[test]
fn the_map_says_who_sends_an_event_and_who_hears_it() {
    let dir = project(&[
        (
            "main.toml",
            &scene(r#"{ event = "emitted:rang", from = "Bell" }"#),
        ),
        ("bell.bs", BELL),
        (
            "ear.bs",
            "pub class Ear { node: Node }\nimpl Ear {\n    pub fn on_rang(n: any, from: any) {}\n}\n",
        ),
    ]);
    let map = balaur::event_map::of(dir.path(), &mut []).unwrap();
    let rang = &map.events["rang"];
    let senders: Vec<_> = rang
        .senders
        .iter()
        .map(|p| (p.how, p.file.as_str(), p.line))
        .collect();
    assert_eq!(senders, [("event", "bell.bs", 3), ("emit", "bell.bs", 5)]);
    let hearers: Vec<_> = rang
        .hearers
        .iter()
        .map(|p| (p.how, p.from.as_str(), p.handler.as_str()))
        .collect();
    assert_eq!(hearers, [("row", "Bell", "on_rang")]);
    assert!(map.findings.is_empty(), "{:?}", map.findings);
}

#[test]
fn an_event_nothing_hears_and_one_nothing_sends_are_warnings() {
    let dir = project(&[
        ("main.toml", &scene("")),
        (
            "bell.bs",
            "pub class Bell { node: Node }\n/// Never sent.\nevent tolled;\n/// Sent, heard by nobody.\nevent rang;\nimpl Bell {\n    pub fn ring() { self.node.emit(\"rang\", 1); }\n}\n",
        ),
        (
            "ear.bs",
            "pub class Ear { node: Node }\nimpl Ear {\n    pub fn init() { events::listen(self.node, \"tolled\", self.node.get_node(\"Bell\")); }\n    pub fn on_tolled(n: any, from: any) {}\n}\n",
        ),
    ]);
    let found = codes(dir.path());
    assert!(
        found.contains(&"bell.bs:3 event-unsent".to_string()),
        "{found:?}"
    );
    assert!(
        found.contains(&"bell.bs:5 event-unheard".to_string()),
        "{found:?}"
    );
    assert!(
        !found.contains(&"bell.bs:3 event-unheard".to_string()),
        "a listen hears `tolled`: {found:?}"
    );
}

#[test]
fn a_hearing_written_twice_is_a_warning() {
    let dir = project(&[
        (
            "main.toml",
            &scene(r#"{ event = "emitted:rang", from = "Bell" }"#),
        ),
        ("bell.bs", BELL),
        (
            "ear.bs",
            "pub class Ear { node: Node }\nimpl Ear {\n    pub fn init() { events::listen(self.node, \"rang\", self.node.get_node(\"Bell\")); }\n    pub fn on_rang(n: any, from: any) {}\n}\n",
        ),
    ]);
    let found = codes(dir.path());
    assert!(
        found.contains(&"main.toml:5 event-heard-twice".to_string()),
        "{found:?}"
    );
}

#[test]
fn a_row_calling_a_method_its_target_lacks_or_hearing_no_node_is_a_warning() {
    let dir = project(&[
        (
            "main.toml",
            &scene(
                r#"{ event = "emitted:rang", from = "Bel" }, { event = "emitted:rang", from = "Bell", target = "Bell", value = "chime" }, { event = "emitted:rang", from = "Bell", target = "Bell", value = "hush" }"#,
            ),
        ),
        ("bell.bs", BELL),
        (
            "ear.bs",
            "pub class Ear { node: Node }\nimpl Ear {\n    pub fn on_rang(n: any, from: any) {}\n}\n",
        ),
    ]);
    let found = codes(dir.path());
    assert_eq!(
        found,
        [
            "main.toml:5 row-from-nowhere",
            "main.toml:5 row-calls-nothing"
        ],
        "`hush` is there, so the third row is silent"
    );
}

#[test]
fn a_library_script_keeps_its_listen_since_its_user_owns_the_scene() {
    const EAR: &str = "pub class Ear { node: Node }\nimpl Ear {\n    pub fn init() { events::listen(self.node, \"rang\", self.node.get_node(\"Bell\")); }\n    pub fn on_rang(n: any, from: any) {}\n}\n";
    let own = project(&[
        ("main.toml", &scene("")),
        ("bell.bs", BELL),
        ("ear.bs", EAR),
    ]);
    assert_eq!(codes(own.path()), ["ear.bs:3 listen-as-row"]);
    let library = project(&[
        (
            "main.toml",
            &scene("").replace("\"ear.bs\"", "\"addons/kit/ear.bs\""),
        ),
        ("bell.bs", BELL),
        ("addons/kit/ear.bs", EAR),
    ]);
    assert_eq!(codes(library.path()), Vec::<String>::new());
}

#[test]
fn the_map_warns_on_a_handler_naming_an_event_nothing_announces() {
    let dir = project(&[
        (
            "main.toml",
            &scene(r#"{ event = "emitted:rang", from = "Bell" }"#),
        ),
        ("bell.bs", BELL),
        (
            "ear.bs",
            "pub class Ear { node: Node }\nimpl Ear {\n    pub fn on_rang(n: any, from: any) {}\n    pub fn on_rnag(n: any, from: any) {}\n}\n",
        ),
    ]);
    let found = balaur::event_map::of(dir.path(), &mut []).unwrap().findings;
    let said: Vec<String> = found
        .iter()
        .map(|f| format!("{}:{} {}", f.file, f.line, f.message))
        .collect();
    assert!(
        said.iter()
            .any(|s| s.starts_with("ear.bs:4 ") && s.contains("rnag")),
        "{said:?}"
    );
    assert!(
        !said.iter().any(|s| s.starts_with("ear.bs:3 ")),
        "control: `on_rang` hears what the bell sends: {said:?}"
    );
}

#[test]
fn a_listen_on_another_node_s_core_hook_is_no_row_to_write() {
    const EAR: &str = "pub class Ear { node: Node }\nimpl Ear {\n    pub fn init() {\n        events::listen(self.node, \"pointer_click\", self.node.get_node(\"Bell\"));\n        events::listen(self.node, \"rang\", self.node.get_node(\"Bell\"));\n    }\n    pub fn on_pointer_click(n: any, from: any) {}\n    pub fn on_rang(n: any, from: any) {}\n}\n";
    let dir = project(&[
        ("main.toml", &scene("")),
        ("bell.bs", BELL),
        ("ear.bs", EAR),
    ]);
    assert_eq!(
        codes(dir.path()),
        ["ear.bs:5 listen-as-row"],
        "the `rang` listen is the control"
    );
}

#[test]
fn a_listen_a_row_could_say_names_the_row() {
    let dir = project(&[
        ("main.toml", &scene("")),
        ("bell.bs", BELL),
        (
            "ear.bs",
            "pub class Ear { node: Node }\nimpl Ear {\n    pub fn init() {\n        events::listen(self.node, \"rang\", self.node.get_node(\"Bell\"));\n        let made = self.node.add_child(\"Late\");\n        events::listen(self.node, \"rang\", made);\n    }\n    pub fn on_rang(n: any, from: any) {}\n}\n",
        ),
    ]);
    let map = balaur::event_map::of(dir.path(), &mut []).unwrap();
    let said: Vec<_> = map
        .findings
        .iter()
        .map(|f| (f.line, f.message.clone()))
        .collect();
    assert_eq!(said.len(), 1, "a sender code makes stays code: {said:?}");
    assert_eq!(said[0].0, 4);
    assert!(
        said[0]
            .1
            .contains(r#"{ event = "emitted:rang", from = "Bell" }"#),
        "{said:?}"
    );
}

#[test]
fn a_cycle_is_listed_and_warned_unless_expected() {
    let pinger = |expect: &str| {
        format!(
            "pub class Ear {{ node: Node }}\n/// One.\nevent ping;\n/// Two.\nevent pong;\nimpl Ear {{\n    pub fn init() {{\n        events::listen(self.node, \"ping\");\n        events::listen(self.node, \"pong\");\n    }}\n    pub fn on_ping(n: any, from: any) {{ self.node.emit(\"pong\", n); }}\n    pub fn on_pong(n: any, from: any) {{\n{expect}        self.node.emit(\"ping\", n);\n    }}\n}}\n"
        )
    };
    let dir = project(&[
        (
            "main.toml",
            "[[nodes]]\nid = \"ear\"\nname = \"Ear\"\nscript = { source = \"ear.bs\" }\n",
        ),
        ("ear.bs", &pinger("")),
    ]);
    let map = balaur::event_map::of(dir.path(), &mut []).unwrap();
    assert_eq!(map.cycles, [vec!["ping".to_string(), "pong".to_string()]]);
    let cycles = |root: &Path| -> Vec<String> {
        codes(root)
            .into_iter()
            .filter(|c| c.ends_with("event-cycle"))
            .collect()
    };
    assert_eq!(cycles(dir.path()), ["ear.bs:13 event-cycle"]);
    std::fs::write(
        dir.path().join("ear.bs"),
        pinger("        // expect-lint event-cycle it stops at ten\n"),
    )
    .unwrap();
    assert!(cycles(dir.path()).is_empty(), "{:?}", codes(dir.path()));
}

#[test]
fn a_helper_that_sends_what_its_caller_names_is_followed() {
    let dir = project(&[
        (
            "main.toml",
            "[[nodes]]\nid = \"ear\"\nname = \"Ear\"\nscript = { source = \"ear.bs\" }\n",
        ),
        (
            "tell.bs",
            "pub fn tell(node: Node, what: str) { node.emit(\"{what}_changed\", 0); }\n",
        ),
        (
            "ear.bs",
            "use tell;\npub class Ear { node: Node }\n/// Moved.\nevent docks_changed;\nimpl Ear {\n    pub fn init() { events::listen(self.node, \"docks_changed\", self.node); }\n    pub fn update(dt: float) { tell::tell(self.node, \"docks\"); }\n    pub fn on_docks_changed(n: any, from: any) {}\n}\n",
        ),
    ]);
    let map = balaur::event_map::of(dir.path(), &mut []).unwrap();
    let senders: Vec<_> = map.events["docks_changed"]
        .senders
        .iter()
        .map(|p| (p.how, p.line))
        .collect();
    assert_eq!(senders, [("event", 4), ("emit", 7)]);
}
