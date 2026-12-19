//! How the `.bs` host runs a scene's scripts: a call back into a script that
//! is busy, a script taken away mid-frame, and the profiler's rebuilds.

#![cfg(any(feature = "bs", feature = "bs-jit"))]

use super::bs::{booted, field, one_script, project, spun, ticked};

const PAIR: &str = "pub class Pair { node: Node, hits: int, answer: int, seen: int }
impl Pair {
    pub fn update(dt: float) {
        if self.node.name() == \"Outer\" {
            let inner = self.node.get_node(\"Inner\");
            self.answer = inner.call(\"hit\", 5).as_int();
            self.seen = inner.script_field(\"hits\").as_int();
        }
    }
    pub fn hit(amount: any) -> int {
        self.hits += amount.as_int();
        self.hits
    }
}
";

#[test]
fn a_script_calls_a_node_running_its_own_file() {
    use balaur_script::Value::Int;
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("scripts")).unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"fixture\"\nmain_scene = \"main.toml\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("main.toml"),
        "[[nodes]]\nid = \"outer\"\nname = \"Outer\"\nscript = { source = \"scripts/pair.bs\" }\n\n\
         [[nodes]]\nid = \"inner\"\nname = \"Inner\"\nparent = \"outer\"\nscript = { source = \"scripts/pair.bs\" }\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("scripts/pair.bs"), PAIR).unwrap();
    let mut app = booted(dir.path());
    ticked(&mut app, 1);
    assert_eq!(field(&app, "Outer", "answer"), Some(Int(5)));
    assert_eq!(field(&app, "Outer", "seen"), Some(Int(5)));
    assert_eq!(field(&app, "Outer/Inner", "hits"), Some(Int(5)));
    ticked(&mut app, 1);
    assert_eq!(field(&app, "Outer", "answer"), Some(Int(10)));
    assert_eq!(field(&app, "Outer/Inner", "hits"), Some(Int(10)));
}

const SHARER: &str = "pub class Sharer { node: Node, kept: any, size: int, typed: int }
impl Sharer {
    pub fn update(dt: float) {
        if self.node.name() == \"Outer\" && self.size == 0 {
            self.kept = [1];
            let inner = self.node.get_node(\"Inner\");
            inner.call(\"grow\", self.kept);
            self.typed = inner.call(\"count\", self.kept).as_int();
            self.size = self.kept.len();
        }
    }
    pub fn grow(items: any) {
        items.push(2);
    }
    pub fn count(items: [any]) -> int {
        items.len()
    }
}
";

#[test]
fn a_list_passed_to_a_script_of_the_same_instance_is_the_callers_list() {
    use balaur_script::Value::Int;
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("scripts")).unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"fixture\"\nmain_scene = \"main.toml\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("main.toml"),
        "[[nodes]]\nid = \"outer\"\nname = \"Outer\"\nscript = { source = \"scripts/sharer.bs\" }\n\n\
         [[nodes]]\nid = \"inner\"\nname = \"Inner\"\nparent = \"outer\"\nscript = { source = \"scripts/sharer.bs\" }\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("scripts/sharer.bs"), SHARER).unwrap();
    let mut app = booted(dir.path());
    ticked(&mut app, 1);
    assert_eq!(field(&app, "Outer", "typed"), Some(Int(2)));
    assert_eq!(field(&app, "Outer", "size"), Some(Int(2)));
}

const CODER: &str = "struct Row { name: str, score: float, tag: str? }
pub class Coder { node: Node, text: str, rows: str, point: str, done: int }
impl Coder {
    pub fn update(dt: float) {
        if self.done == 0 {
            let doc: any = { \"zeta\": 1, \"alpha\": [true, nil, 2.5, \"q\\\"uote\"], \"mid\": { \"b\": 1, \"a\": \"x\" }, \"Alpha\": -3, \"a b\": 0, \"a\": 9 };
            self.text = json::encode(doc);
            self.rows = json::encode([Row { name: \"a\", score: 1.5, tag: nil }, Row { name: \"b\", score: 2.0, tag: \"t\" }]);
            self.point = json::encode([vec2(1.0, 2.5)]);
            self.done = 1;
        }
    }
}
";

// The text is the one a built value writes: keys sorted, records as maps
// without their nil fields, vectors as their numbers.
#[test]
fn json_encode_writes_a_list_from_where_the_script_holds_it() {
    use balaur_script::Value::{Int, Str};
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("scripts")).unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"fixture\"\nmain_scene = \"main.toml\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("main.toml"),
        "[[nodes]]\nid = \"coder\"\nname = \"Coder\"\nscript = { source = \"scripts/coder.bs\" }\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("scripts/coder.bs"), CODER).unwrap();
    let mut app = booted(dir.path());
    ticked(&mut app, 1);
    assert_eq!(field(&app, "Coder", "done"), Some(Int(1)));
    assert_eq!(
        field(&app, "Coder", "text"),
        Some(Str(
            r#"{"Alpha":-3,"a":9,"a b":0,"alpha":[true,null,2.5,"q\"uote"],"mid":{"a":"x","b":1},"zeta":1}"#.into()
        ))
    );
    assert_eq!(
        field(&app, "Coder", "rows"),
        Some(Str(
            r#"[{"name":"a","score":1.5},{"name":"b","score":2.0,"tag":"t"}]"#.into()
        ))
    );
    assert_eq!(
        field(&app, "Coder", "point"),
        Some(Str("[[1.0,2.5]]".into()))
    );
}

// `Host` calls `Guest`, which calls `Host` back while `Host`'s call runs:
// the plugin answering the Editor and calling the Editor back.
const HOST: &str = "pub class Count { n: int }

pub class Host {
    node: Node,
    count: Count,
    seen: int,
}

impl Host {
    pub fn init() {
        self.count = Count { n: 0 };
    }
    pub fn update(dt: float) {
        self.node.get_node(\"Guest\").call(\"visit\");
        self.seen = self.count.n;
    }
    pub fn note(by: int) {
        self.count.n += by;
    }
}
";

const GUEST: &str = "pub class Guest {
    node: Node,
}

impl Guest {
    pub fn visit() {
        self.node.parent().call(\"note\", 3);
    }
}
";

#[test]
fn a_call_back_into_a_busy_script_shares_the_class_it_keeps() {
    use balaur_script::Value::Int;
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("scripts")).unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"fixture\"\nmain_scene = \"main.toml\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("main.toml"),
        "[[nodes]]\nid = \"host\"\nname = \"Host\"\nscript = { source = \"scripts/host.bs\" }\n\n\
         [[nodes]]\nid = \"guest\"\nname = \"Guest\"\nparent = \"host\"\nscript = { source = \"scripts/guest.bs\" }\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("scripts/host.bs"), HOST).unwrap();
    std::fs::write(dir.path().join("scripts/guest.bs"), GUEST).unwrap();
    let mut app = booted(dir.path());
    ticked(&mut app, 1);
    assert_eq!(field(&app, "Host", "seen"), Some(Int(3)));
    ticked(&mut app, 1);
    assert_eq!(field(&app, "Host", "seen"), Some(Int(6)));
}

// Whichever of `First` and `Second` runs first takes the other's script away in the
// same frame, while the pass that runs them both still holds it: what a
// replay's scene reset does to a game while the editor's call runs.
const RIVAL: &str = "pub class Rival {
    node: Node,
    said: str,
}

impl Rival {
    pub fn update(dt: float) {
        if self.said == \"\" {
            let other = if self.node.name() == \"First\" { \"Second\" } else { \"First\" };
            self.node.parent().get_node(other).detach_script();
        }
        self.said = \"here\";
    }
}
";

#[test]
fn a_script_detached_in_a_frame_is_not_called_later_in_it() {
    use balaur_script::Value::Str;
    balaur_core::logbuf::capture_for_test();
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("scripts")).unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"fixture\"\nmain_scene = \"main.toml\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("main.toml"),
        "[[nodes]]\nid = \"root\"\nname = \"Root\"\n\n\
         [[nodes]]\nid = \"first\"\nname = \"First\"\nparent = \"root\"\nscript = { source = \"scripts/rival.bs\" }\n\n\
         [[nodes]]\nid = \"second\"\nname = \"Second\"\nparent = \"root\"\nscript = { source = \"scripts/rival.bs\" }\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("scripts/rival.bs"), RIVAL).unwrap();
    let mut app = booted(dir.path());
    // A frame at a time: the buffer keeps 500 lines, and the engine's trace
    // lines would push an error out of it over two.
    for _ in 0..2 {
        ticked(&mut app, 1);
        let errors: Vec<_> = balaur_core::logbuf::recent(500)
            .into_iter()
            .filter(|e| e.level == "error" && e.message.contains("rival.bs"))
            .collect();
        assert!(errors.is_empty(), "{errors:#?}");
    }
    let said = |name: &str| field(&app, &format!("Root/{name}"), "said");
    let left = [said("First"), said("Second")];
    assert!(
        matches!(
            &left,
            [Some(Str(said)), None] | [None, Some(Str(said))] if *said == "here"
        ),
        "the one that ran first keeps its script, the other has none: {left:?}"
    );
}

// The host keeps which scripts declare `update` and `fixed_update`, so a
// frame asks only those. `Idle` declares neither until its file changes;
// `Late` declares both and arrives after frames have run.
const IDLE: &str = "pub class Idle { node: Node, frames: int }
impl Idle {
    pub fn bring() {
        self.node.get_node(\"Other\").attach_script(\"scripts/late.bs\", nil);
    }
    pub fn send_off() {
        self.node.get_node(\"Other\").detach_script();
    }
}
";

const LATE: &str = "pub class Late { node: Node, frames: int, steps: int }
impl Late {
    pub fn update(dt: float) {
        self.frames += 1;
    }
    pub fn fixed_update(dt: float) {
        self.steps += 1;
    }
}
";

#[test]
fn a_script_that_comes_goes_or_changes_is_ticked_from_then_on() {
    use balaur_script::{ScriptHost as _, Value::Int};
    let dir = one_script("Idle", IDLE);
    std::fs::write(dir.path().join("scripts/late.bs"), LATE).unwrap();
    let scene = dir.path().join("main.toml");
    let nodes = std::fs::read_to_string(&scene).unwrap();
    std::fs::write(
        &scene,
        format!("{nodes}\n[[nodes]]\nid = \"other\"\nname = \"Other\"\nparent = \"idle\"\n"),
    )
    .unwrap();
    let mut app = booted(dir.path());
    // Frames with nothing to tick, which is what the host then keeps.
    ticked(&mut app, 2);
    let host = balaur::script_bs::BsHost::of(&app.engine).unwrap();

    host.call_all("bring");
    ticked(&mut app, 3);
    assert_eq!(field(&app, "Idle/Other", "frames"), Some(Int(3)));
    let steps = field(&app, "Idle/Other", "steps");
    assert!(
        matches!(steps, Some(Int(2..=4))),
        "a step a frame: {steps:?}"
    );

    let ticking = IDLE.replace(
        "pub fn bring()",
        "pub fn update(dt: float) {\n        self.frames += 1;\n    }\n    pub fn bring()",
    );
    std::fs::write(dir.path().join("scripts/idle.bs"), ticking).unwrap();
    host.reload(&["scripts/idle.bs"]).unwrap();
    ticked(&mut app, 2);
    assert_eq!(field(&app, "Idle", "frames"), Some(Int(2)));
    assert_eq!(field(&app, "Idle/Other", "frames"), Some(Int(5)));

    host.call_all("send_off");
    ticked(&mut app, 2);
    assert_eq!(field(&app, "Idle/Other", "frames"), None);
    assert_eq!(field(&app, "Idle", "frames"), Some(Int(4)));
}

#[test]
fn a_profiler_rebuilds_the_scripts_with_counters_and_without() {
    use balaur_script::ScriptHost as _;
    let dir = project("spinner.bs");
    let mut app = booted(dir.path());
    ticked(&mut app, 2);
    let host = balaur::script_bs::BsHost::of(&app.engine).unwrap();
    assert!(host.script_costs().is_empty(), "nothing counts until asked");
    host.set_profiling(true);
    ticked(&mut app, 3);
    let spinner = host
        .script_costs()
        .into_iter()
        .find(|(path, _, _)| path == "scripts/spinner.bs")
        .expect("the spinner is counted once rebuilt");
    assert!(spinner.1 >= 2 && spinner.2 > 0, "{spinner:?}");
    let update = host
        .function_costs()
        .into_iter()
        .find(|(name, _, _)| name == "Spinner.update")
        .expect("its update is a row");
    assert!(update.1 >= 2 && update.2 > 0, "{update:?}");
    // On again starts the count again; off rebuilds without counters.
    host.set_profiling(true);
    assert!(host.script_costs().is_empty());
    assert!(host.function_costs().is_empty());
    host.set_profiling(false);
    ticked(&mut app, 2);
    assert!(host.script_costs().is_empty());
    assert!(host.function_costs().is_empty());
    // The rebuilds carried the spinner across: it still turns.
    let before = spun(&app);
    ticked(&mut app, 2);
    assert_ne!(spun(&app), before);
}

const EDITOR: &str = "pub class Editor { node: Node, edits: int }
impl Editor {
    pub fn edit() -> int {
        self.edits += 1;
        self.edits
    }
}
";

const PANEL: &str = "use editor;
pub class Panel { node: Node, editor: editor::Editor?, seen: int }
impl Panel {
    pub fn init() {
        self.editor = self.node.parent().script;
    }
    pub fn update(dt: float) {
        if self.editor != nil {
            self.seen = self.editor.unwrap().edit();
        }
    }
}
";

/// The scene a panel's node under the editor's makes: the editor's script
/// in `scripts/editor.bs`, the panel's beside it.
fn editor_and_panel(editor: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("scripts")).unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"fixture\"\nmain_scene = \"main.toml\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("main.toml"),
        "[[nodes]]\nid = \"editor\"\nname = \"Editor\"\nscript = { source = \"scripts/editor.bs\" }\n\n\
         [[nodes]]\nid = \"panel\"\nname = \"Panel\"\nparent = \"editor\"\nscript = { source = \"scripts/panel.bs\" }\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("scripts/editor.bs"), editor).unwrap();
    std::fs::write(dir.path().join("scripts/panel.bs"), PANEL).unwrap();
    dir
}

// The project's scripts are units of one instance: the panel calls the editor's own object with
// nothing copied, and a reload keeps it the one editor.
#[test]
fn a_script_holds_another_nodes_script_as_its_class() {
    use balaur_script::Value::Int;
    let dir = editor_and_panel(EDITOR);
    let mut app = booted(dir.path());
    ticked(&mut app, 3);
    assert_eq!(field(&app, "Editor/Panel", "seen"), Some(Int(3)));
    assert_eq!(field(&app, "Editor", "edits"), Some(Int(3)));

    std::fs::write(
        dir.path().join("scripts/editor.bs"),
        EDITOR.replace("self.edits += 1;", "self.edits += 10;"),
    )
    .unwrap();
    let host = app.engine.script_host().unwrap();
    host.reload(&["scripts/editor.bs"]).unwrap();
    ticked(&mut app, 1);
    assert_eq!(field(&app, "Editor", "edits"), Some(Int(13)));
    assert_eq!(field(&app, "Editor/Panel", "seen"), Some(Int(13)));
}

// Reads the editor off its node on every update: `node.script` is nil unless
// the two share an instance.
const READER: &str = "use editor;
pub class Panel { node: Node, seen: int }
impl Panel {
    pub fn update(dt: float) {
        let found: editor::Editor? = self.node.parent().script;
        if found != nil {
            self.seen = found.unwrap().edit();
        }
    }
}
";

fn reading_panel() -> tempfile::TempDir {
    let dir = editor_and_panel(EDITOR);
    std::fs::write(dir.path().join("scripts/panel.bs"), READER).unwrap();
    dir
}

fn seen(app: &balaur::App) -> i64 {
    match field(app, "Editor/Panel", "seen") {
        Some(balaur_script::Value::Int(seen)) => seen,
        other => panic!("seen is {other:?}"),
    }
}

// A panel holding `editor::Editor?` under a profiler's counters: the two stay
// one instance, so the link is no nil, and each counts in its own rows.
#[test]
fn a_typed_link_holds_under_the_profiler() {
    use balaur_script::ScriptHost as _;
    let dir = reading_panel();
    let mut app = booted(dir.path());
    ticked(&mut app, 2);
    assert_eq!(seen(&app), 2);
    let host = balaur::script_bs::BsHost::of(&app.engine).unwrap();
    host.set_profiling(true);
    ticked(&mut app, 3);
    assert_eq!(seen(&app), 5, "the link holds through the rebuild");
    let rows = host.function_costs();
    let row = |name: &str| rows.iter().find(|(function, _, _)| function == name);
    assert!(
        row("Editor.edit").is_some_and(|(_, calls, _)| *calls >= 2),
        "{rows:?}"
    );
    assert!(
        row("Panel.update").is_some_and(|(_, calls, _)| *calls >= 2),
        "{rows:?}"
    );
    host.set_profiling(false);
    ticked(&mut app, 2);
    assert_eq!(seen(&app), 7, "and back");
    assert!(host.function_costs().is_empty());
}

// A breakpoint in the file a panel holds: the panel has no probes, its typed
// call runs into the editor's, and the stop is in the editor's file.
#[test]
fn a_typed_link_holds_under_a_debuggers_probes() {
    use balaur_script::{StepMode, Value::Int};
    let dir = reading_panel();
    let mut app = booted(dir.path());
    ticked(&mut app, 1);
    let host = app.engine.script_host().unwrap();
    assert_eq!(
        host.set_breakpoints("scripts/editor.bs", &[3]).unwrap(),
        [4]
    );
    ticked(&mut app, 1);
    let stop = host.paused().expect("the typed call stopped in the editor");
    assert_eq!((stop.path.as_str(), stop.line), ("scripts/editor.bs", 4));
    assert_eq!(stop.frames.len(), 1, "the panel has no probes");
    assert_eq!(stop.frames[0].function, "Editor.edit");
    assert_eq!(stop.frames[0].path, "scripts/editor.bs");
    assert!(app.engine.is_frozen());

    host.set_breakpoints("scripts/editor.bs", &[]).unwrap();
    host.resume(StepMode::Continue);
    assert!(host.paused().is_none());
    assert_eq!(field(&app, "Editor", "edits"), Some(Int(2)));
    ticked(&mut app, 2);
    assert_eq!(seen(&app), 4, "the link holds once the probes are gone");
}

// A debugger on the panel's own file: the cast runs in a unit with probes.
#[test]
fn a_typed_link_reads_in_a_file_with_probes() {
    use balaur_script::StepMode;
    let dir = reading_panel();
    let mut app = booted(dir.path());
    ticked(&mut app, 1);
    let host = app.engine.script_host().unwrap();
    host.set_breakpoints("scripts/panel.bs", &[7]).unwrap();
    ticked(&mut app, 1);
    let stop = host.paused().expect("the link is not nil, so line 7 runs");
    assert_eq!((stop.path.as_str(), stop.line), ("scripts/panel.bs", 7));
    host.set_breakpoints("scripts/panel.bs", &[]).unwrap();
    host.resume(StepMode::Continue);
    assert!(host.paused().is_none());
    assert_eq!(seen(&app), 2);
    ticked(&mut app, 1);
    assert_eq!(seen(&app), 3);
}

// Every file with probes, on the engine the instance runs on.
#[test]
fn a_typed_link_holds_under_break_on_error() {
    let dir = reading_panel();
    let mut app = booted(dir.path());
    ticked(&mut app, 1);
    let host = app.engine.script_host().unwrap();
    host.set_break_on_error(true);
    ticked(&mut app, 2);
    assert_eq!(seen(&app), 3);
    assert!(host.paused().is_none());
    host.set_break_on_error(false);
    ticked(&mut app, 1);
    assert_eq!(seen(&app), 4);
}

#[test]
fn a_reload_keeps_the_typed_link_under_every_build() {
    use balaur_script::ScriptHost as _;
    let dir = reading_panel();
    let mut app = booted(dir.path());
    ticked(&mut app, 1);
    let host = balaur::script_bs::BsHost::of(&app.engine).unwrap();
    host.set_profiling(true);
    ticked(&mut app, 1);
    let edit = |by: i64| EDITOR.replace("self.edits += 1;", &format!("self.edits += {by};"));
    std::fs::write(dir.path().join("scripts/editor.bs"), edit(10)).unwrap();
    host.reload(&["scripts/editor.bs"]).unwrap();
    ticked(&mut app, 1);
    assert_eq!(seen(&app), 12, "under counters");
    host.set_profiling(false);
    ticked(&mut app, 1);

    host.set_breakpoints("scripts/editor.bs", &[]).unwrap();
    host.set_break_on_error(true);
    std::fs::write(dir.path().join("scripts/editor.bs"), edit(100)).unwrap();
    host.reload(&["scripts/editor.bs"]).unwrap();
    ticked(&mut app, 1);
    assert_eq!(seen(&app), 122, "under probes");
}

// The wait is asked for while `init` runs, and answered before it returns.
const ASKER: &str = "pub class Asker { node: Node, heard: str }
impl Asker {
    pub fn init() {
        let token = events::next(\"ping\");
        self.node.call(\"hear\", token);
        events::emit(\"ping\", \"hello\");
    }
    pub async fn hear(token: int) {
        let payload = await task::wait(token);
        self.heard = payload.text();
    }
}
";

#[test]
fn a_plain_method_starts_its_own_async_method_through_its_node() {
    let dir = one_script("Asker", ASKER);
    let mut app = booted(dir.path());
    ticked(&mut app, 2);
    assert_eq!(
        field(&app, "Asker", "heard"),
        Some(balaur_script::Value::Str("hello".into()))
    );
}

const STARTER: &str = "pub class Starter { node: Node, log: str, now: int }
impl Starter {
    pub fn update(dt: float) {
        if self.now != 0 {
            return;
        }
        if self.node.name() == \"Own\" {
            self.begin();
        } else if self.node.name() == \"Outer\" {
            self.now = 1;
            self.node.get_node(\"Named\").call(\"begin\");
            let typed: Starter? = self.node.get_node(\"Typed\").script;
            if typed != nil {
                typed.unwrap().begin();
            }
        }
    }
    pub fn begin() {
        self.node.call(\"work\");
        self.log += \"back,\";
        self.now = self.node.call(\"done_now\", 2).as_int();
    }
    pub async fn work() {
        self.log += \"start,\";
        await task::frames(1);
        self.log += \"end,\";
    }
    pub async fn done_now(n: int) -> int {
        n * 2
    }
}
";

#[test]
fn an_async_method_starts_at_once_however_its_caller_was_called() {
    use balaur_script::Value::{Int, Str};
    let dir = one_script("Starter", STARTER);
    let node = |name: &str, parent: &str| {
        format!(
            "[[nodes]]\nid = \"{name}\"\nname = \"{name}\"\n{parent}script = {{ source = \"scripts/starter.bs\" }}\n\n"
        )
    };
    let under = "parent = \"Outer\"\n";
    std::fs::write(
        dir.path().join("main.toml"),
        [
            node("Outer", ""),
            node("Own", under),
            node("Named", under),
            node("Typed", under),
        ]
        .concat(),
    )
    .unwrap();
    let mut app = booted(dir.path());
    ticked(&mut app, 6);
    for path in ["Outer/Own", "Outer/Named", "Outer/Typed"] {
        assert_eq!(
            field(&app, path, "log"),
            Some(Str("start,back,end,".into())),
            "{path}"
        );
        assert_eq!(field(&app, path, "now"), Some(Int(4)), "{path}");
    }
}

// Takes its own script off its node, then waits: from a call by name, from an
// async `init`, and from a task already running.
const LEAVER: &str = "pub class Leaver { node: Node }
impl Leaver {
    pub async fn init() {
        if self.node.name() == \"Named\" {
            return;
        }
        if self.node.name() == \"Later\" {
            await task::frames(1);
        }
        self.node.detach_script();
        await task::frames(1);
        log::info(\"leaver went on\");
    }
    pub fn update(dt: float) {
        if self.node.name() == \"Named\" {
            self.node.call(\"leave\");
        }
    }
    pub async fn leave() {
        self.node.detach_script();
        await task::frames(1);
        log::info(\"leaver went on\");
    }
}
";

#[test]
fn an_async_method_that_takes_its_script_off_ends_at_its_next_await() {
    balaur_core::logbuf::capture_for_test();
    let dir = one_script("Leaver", LEAVER);
    let leaver = |name: &str| {
        format!(
            "[[nodes]]\nid = \"{name}\"\nname = \"{name}\"\nparent = \"root\"\nscript = {{ source = \"scripts/leaver.bs\" }}\n\n"
        )
    };
    let root = "[[nodes]]\nid = \"root\"\nname = \"Root\"\n\n".to_string();
    let scene = [root, leaver("Named"), leaver("Init"), leaver("Later")].concat();
    std::fs::write(dir.path().join("main.toml"), scene).unwrap();
    let mut app = booted(dir.path());
    ticked(&mut app, 5);
    let said: Vec<_> = balaur_core::logbuf::heard()
        .into_iter()
        .filter(|e| e.message.contains("leaver"))
        .collect();
    assert!(said.is_empty(), "{said:#?}");
}
