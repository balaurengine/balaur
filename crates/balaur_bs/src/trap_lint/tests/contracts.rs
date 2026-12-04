//! Parameter needs, loops, scene children and writes: what the checker
//! keeps across a call, a pass of a loop and a write.

use super::*;

#[test]
fn a_function_that_uses_a_node_first_holds_its_callers_to_it() {
    let source = r"fn show(node: Node) { node.set_visible(true); }
fn named(node: Node) -> str { node.name() }
fn forward(node: Node) { show(node); }
pub fn unchecked(node: Node) {
    show(node);
}
pub fn checked(node: Node) {
    if node.is_valid() { forward(node); }
}
pub fn empty() {
    let node: Node = nil;
    named(node);
}
pub fn freed(node: Node) {
    if !node.is_valid() { return; }
    node.free();
    forward(node);
}
pub fn after_check(node: Node) {
    if node.is_valid() { node.set_visible(true); }
    show(node);
}
";
    let mut options = freeing_options();
    options
        .host
        .functions
        .push(host("node.name", vec![Ty::Node], Ty::Str));
    let found = all(source, &options)
        .into_iter()
        .map(|one| (one.pos.line, one.code, one.definite))
        .collect::<Vec<_>>();
    assert_eq!(
        found,
        [
            (12, INVALID_NODE, true),
            (17, INVALID_NODE, true),
            (21, INVALID_NODE, false)
        ]
    );
}

#[test]
fn loops_keep_the_facts_their_bodies_preserve() {
    let source = r#"fn label(n: int) -> str { "{n}" }
pub fn logs(xs: [int]) {
    for i in 0..xs.len() { log::info(label(xs[i])); }
}
pub fn draws(xs: [int], node: Node) -> int {
    if xs.len() == 0 || !node.is_valid() { return 0; }
    let i = 0;
    while i < 3 {
        node.set_visible(true);
        i += 1;
    }
    xs[0]
}
pub fn frees(node: Node) {
    if !node.is_valid() { return; }
    for i in 0..3 {
        node.set_visible(i > 0);
        scene::root().free();
    }
}
pub fn breaks(xs: [int]) -> int {
    loop {
        if xs.len() > 0 { break; }
    }
    xs[0]
}
pub fn shrinks(xs: [int]) -> int {
    if xs.len() == 0 { return 0; }
    let total = 0;
    for i in 0..3 {
        total += xs[0];
        xs.pop();
    }
    total
}
"#;
    let mut options = freeing_options();
    options
        .host
        .functions
        .push(host("log::info", vec![Ty::Str], Ty::Void));
    let found = all(source, &options)
        .into_iter()
        .map(|one| (one.pos.line, one.code, one.definite))
        .collect::<Vec<_>>();
    assert_eq!(found, [(17, INVALID_NODE, false), (31, LIST_BOUNDS, false)]);
}

#[test]
fn a_scripts_own_children_are_checked_against_its_scenes() {
    let source = r#"fn elsewhere() { scene::root().free(); }
pub class Panel { node: Node }
impl Panel {
    pub fn init() {
        self.node.get_node("hud/label").set_visible(true);
        let hud = self.node.get_node("hud");
        hud.get_node("label").set_visible(false);
        self.node.get_node("missing").set_visible(true);
    }
    pub fn later() {
        elsewhere();
        self.node.get_node("hud").set_visible(true);
    }
}
"#;
    let mut options = freeing_options();
    options.path = "scripts/panel.bs".into();
    options
        .host
        .functions
        .push(host("node.get_node", vec![Ty::Node, Ty::Str], Ty::Node));
    options.scenes = Some(
        vec![crate::BoundScene {
            scene: "scenes/panel.scn".into(),
            paths: ["hud", "hud/label"].into_iter().map(String::from).collect(),
        }]
        .into(),
    );
    let found = all(source, &options)
        .into_iter()
        .map(|one| (one.pos.line, one.code, one.message.into_owned()))
        .collect::<Vec<_>>();
    assert_eq!(
        found,
        [
            (
                8,
                INVALID_NODE,
                "scenes/panel.scn has no `missing` under the node binding this script: \
                 check the handle if the script adds it"
                    .to_owned()
            ),
            (
                12,
                INVALID_NODE,
                "node operation needs a valid handle".to_owned()
            )
        ]
    );
}

#[test]
fn a_write_forgets_only_what_it_can_change() {
    let source = r"pub class Mood { node: Node, label: Node, moods: [int], left: int }
impl Mood {
    pub fn step() -> int {
        if !self.label.is_valid() || self.moods.len() == 0 { return 0; }
        self.left -= 1;
        self.label.set_visible(true);
        self.moods[0]
    }
    pub fn replace(other: Mood) -> int {
        if !self.label.is_valid() || self.moods.len() == 0 { return 0; }
        other.label = nil;
        self.label.set_visible(true);
        other.moods = [];
        self.moods[0]
    }
    pub fn element() -> int {
        if self.moods.len() < 2 { return 0; }
        self.moods[0] = 5;
        self.moods[1]
    }
}
";
    assert_eq!(
        script_findings("scripts/mood.bs", source),
        [(12, INVALID_NODE, false), (14, LIST_BOUNDS, false)]
    );
}
