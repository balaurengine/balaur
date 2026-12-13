//! What a `.bs` script waits on: an engine call answered later, a node
//! freed under a wait, a deadline, a parse done off the frame.

#![cfg(any(feature = "bs", feature = "bs-jit"))]

use super::bs::{booted, field, one_script, ticked};

const ORC_BS: &str = "pub class Orc { node: Node }

impl Orc {
    pub fn info() -> any {
        { \"hp\": 7, \"name\": \"orc\" }
    }
}
";

const ASKER_BS: &str = "pub class Asker { node: Node, hp: int, name: str }

impl Asker {
    pub async fn init() {
        let asked = self.node.get_node(\"Orc\").call_async(\"info\", nil);
        let info = await task::wait(asked);
        self.hp = info[\"hp\"].as_int();
        self.name = info[\"name\"].as_str();
    }
}
";

#[test]
fn task_wait_hands_an_async_init_what_the_engine_answered() {
    use balaur_script::Value::{Int, Str};
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("scripts")).unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"fixture\"\nmain_scene = \"main.toml\"\n",
    )
    .unwrap();
    let scene = "[[nodes]]\nid = \"asker\"\nname = \"Asker\"\nscript = { source = \"scripts/asker.bs\" }\n\n\
                 [[nodes]]\nid = \"orc\"\nname = \"Orc\"\nparent = \"asker\"\nscript = { source = \"scripts/orc.bs\" }\n";
    std::fs::write(dir.path().join("main.toml"), scene).unwrap();
    std::fs::write(dir.path().join("scripts/asker.bs"), ASKER_BS).unwrap();
    std::fs::write(dir.path().join("scripts/orc.bs"), ORC_BS).unwrap();
    let mut app = booted(dir.path());
    assert_eq!(
        field(&app, "Asker", "hp"),
        Some(Int(0)),
        "the answer comes a step later"
    );
    ticked(&mut app, 3);
    assert_eq!(field(&app, "Asker", "hp"), Some(Int(7)));
    assert_eq!(field(&app, "Asker", "name"), Some(Str("orc".into())));
}

const SLOW_BS: &str = "pub class Slow { node: Node }

impl Slow {
    pub async fn info() -> any {
        await task::seconds(10.0);
        7
    }
}
";

const PATIENT_BS: &str = "pub class Patient { node: Node, step: int, asked_nil: bool, heard_nil: bool, ran_out: str, quick: int, late: str }

impl Patient {
    pub async fn init() {
        let slow = self.node.get_node(\"Slow\");
        let asked = slow.call_async(\"info\", nil);
        let said = events::next(\"done\", slow);
        slow.queue_free();
        let answered = await task::wait(asked);
        self.asked_nil = answered == nil;
        let heard = await task::wait(said);
        self.heard_nil = heard == nil;
        self.step = 1;
        let never = await task::within(0.1, events::next(\"never\", nil));
        self.ran_out = never[\"kind\"].as_str();
        let quick = self.node.call_async(\"quick\", nil);
        await task::frames(2);
        let quick_answer = await task::within(5.0, quick);
        self.quick = quick_answer.as_int();
        let late = await task::within(5.0, events::next(\"late\", nil));
        self.late = late.as_str();
    }

    pub fn quick() -> int {
        3
    }

    pub fn say_late() {
        events::emit(\"late\", \"heard\");
    }
}
";

#[test]
fn a_wait_on_a_freed_node_wakes_and_task_within_ends_at_its_deadline() {
    use balaur_script::Value::{Bool, Int, Str};
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("scripts")).unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"fixture\"\nmain_scene = \"main.toml\"\n",
    )
    .unwrap();
    let scene = "[[nodes]]\nid = \"patient\"\nname = \"Patient\"\nscript = { source = \"scripts/patient.bs\" }\n\n\
                 [[nodes]]\nid = \"slow\"\nname = \"Slow\"\nparent = \"patient\"\nscript = { source = \"scripts/slow.bs\" }\n";
    std::fs::write(dir.path().join("main.toml"), scene).unwrap();
    std::fs::write(dir.path().join("scripts/patient.bs"), PATIENT_BS).unwrap();
    std::fs::write(dir.path().join("scripts/slow.bs"), SLOW_BS).unwrap();
    let mut app = booted(dir.path());
    ticked(&mut app, 3);
    assert_eq!(
        field(&app, "Patient", "step"),
        Some(Int(1)),
        "a wait on the freed node hung"
    );
    assert_eq!(field(&app, "Patient", "asked_nil"), Some(Bool(true)));
    assert_eq!(field(&app, "Patient", "heard_nil"), Some(Bool(true)));
    assert_eq!(
        field(&app, "Patient", "ran_out"),
        Some(Str(String::new())),
        "the deadline is a tenth of a second away"
    );
    ticked(&mut app, 8);
    assert_eq!(
        field(&app, "Patient", "ran_out"),
        Some(Str("timeout".into()))
    );
    ticked(&mut app, 4);
    assert_eq!(
        field(&app, "Patient", "quick"),
        Some(Int(3)),
        "an answer before the race is kept for it"
    );
    let host = app.engine.script_host().unwrap();
    let patient = {
        let world = app.engine.world();
        balaur_core::scene::find_node(&world, app.engine.root(), "Patient").unwrap()
    };
    host.call_on(balaur_core::node_id_of(patient), "say_late", &[]);
    ticked(&mut app, 2);
    assert_eq!(
        field(&app, "Patient", "late"),
        Some(Str("heard".into())),
        "the watched token won its race"
    );
    ticked(&mut app, 400);
    assert_eq!(
        field(&app, "Patient", "late"),
        Some(Str("heard".into())),
        "the deadline after the answer woke nothing"
    );
}

const PARSER_BS: &str = r#"pub class Parser { node: Node, n: int, word: str, same: bool }

impl Parser {
    pub async fn init() {
        let text = "{{\"words\": [{{\"word\": \"café\"}}, null], \"n\": 3}}";
        let value = await task::wait(json::parse_async(text));
        self.n = value["n"].as_int();
        self.word = value["words"][0]["word"].as_str();
        self.same = value == json::parse(text);
    }
}
"#;

#[test]
fn json_parse_async_answers_task_wait_with_what_parse_gives_once_it_is_done() {
    use balaur_script::Value::{Bool, Int, Str};
    let dir = one_script("Parser", PARSER_BS);
    let mut app = booted(dir.path());
    assert_eq!(
        field(&app, "Parser", "n"),
        Some(Int(0)),
        "parsed off the frame that asked"
    );
    // The answer comes on the first tick the worker is done by.
    for _ in 0..500 {
        if field(&app, "Parser", "n") == Some(Int(3)) {
            break;
        }
        ticked(&mut app, 1);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(field(&app, "Parser", "n"), Some(Int(3)));
    assert_eq!(field(&app, "Parser", "word"), Some(Str("café".into())));
    assert_eq!(
        field(&app, "Parser", "same"),
        Some(Bool(true)),
        "the value parse gives"
    );
}

const TWINS_BS: &str = r##"pub class Twins { node: Node, same: int, failed: bool, done: bool }

impl Twins {
    pub async fn init() {
        let doc = "# kept\nname = \"orc\"\nhp = 7\n";
        let table = toml::parse(doc);
        let text = "a1 b22 c333";
        let parsed = await task::wait(toml::parse_async(doc));
        if json::encode(parsed) == json::encode(table) { self.same += 1; }
        let encoded = await task::wait(toml::encode_async(table));
        if encoded.as_str() == toml::encode(table) { self.same += 1; }
        let patched = await task::wait(toml::patch_async(doc, { "hp": 9 }));
        if patched.as_str() == toml::patch(doc, { "hp": 9 }) { self.same += 1; }
        let jsoned = await task::wait(json::encode_async(table));
        if jsoned.as_str() == json::encode(table) { self.same += 1; }
        let hashed = await task::wait(hash::sha256_text_async(text));
        if hashed.as_str() == hash::sha256_text(text) { self.same += 1; }
        let found = await task::wait(regex::search_all_async("[a-z](\\d+)", text));
        if json::encode(found) == json::encode(regex::search_all("[a-z](\\d+)", text)) { self.same += 1; }
        let replaced = await task::wait(regex::replace_async("\\d+", text, "#", true));
        if replaced.as_str() == regex::replace("\\d+", text, "#", true) { self.same += 1; }
        let bad = await task::wait(toml::patch_async("= =", { "hp": 1 }));
        self.failed = bad["kind"].as_str() == "error";
        self.done = true;
    }
}
"##;

#[test]
fn each_async_twin_answers_what_its_sync_call_does() {
    use balaur_script::Value::{Bool, Int};
    let dir = one_script("Twins", TWINS_BS);
    let mut app = booted(dir.path());
    for _ in 0..2000 {
        if field(&app, "Twins", "done") == Some(Bool(true)) {
            break;
        }
        ticked(&mut app, 1);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(
        field(&app, "Twins", "done"),
        Some(Bool(true)),
        "the script ran to its end"
    );
    assert_eq!(field(&app, "Twins", "same"), Some(Int(7)));
    assert_eq!(
        field(&app, "Twins", "failed"),
        Some(Bool(true)),
        "a document that does not parse answers an error map"
    );
}

const HEARER_BS: &str = "pub class Hearer { node: Node, pub heard: str }

impl Hearer {
    pub async fn waits_on(token: int) {
        let said = await task::wait(token);
        self.heard = said[\"name\"].as_str();
    }
}
";

#[test]
fn a_wake_hands_its_payload_to_the_await_in_every_instance() {
    use balaur_script::Value;
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("scripts")).unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"fixture\"\nmain_scene = \"main.toml\"\n",
    )
    .unwrap();
    let scene = "[[nodes]]\nid = \"near\"\nname = \"Near\"\nscript = { source = \"scripts/hearer.bs\" }\n\n\
                 [[nodes]]\nid = \"far\"\nname = \"Far\"\nparent = \"near\"\n";
    std::fs::write(dir.path().join("main.toml"), scene).unwrap();
    std::fs::write(dir.path().join("scripts/hearer.bs"), HEARER_BS).unwrap();
    let mut app = booted(dir.path());
    // A file from outside the project runs in an instance of its own.
    let outside = tempfile::tempdir().unwrap();
    let root = outside.path().canonicalize().unwrap();
    let visitor = root.join("visitor.bs");
    std::fs::write(&visitor, HEARER_BS.replace("Hearer", "Visitor")).unwrap();
    balaur::file_api::add_root(&app.engine, &root);
    let host = app.engine.script_host().unwrap();
    let find = |id: &str| {
        let world = app.engine.world();
        balaur::node_id_of(balaur_core::ids::find(&world, app.engine.root(), id).unwrap())
    };
    let (near, far) = (find("near"), find("far"));
    host.attach_with_props(far, &visitor.to_string_lossy(), &[])
        .unwrap();
    let token = [Value::Int(9_001)];
    for at in [near, far] {
        assert_eq!(host.call_on(at, "waits_on", &token), None);
    }
    let said = Value::Map(vec![("name".into(), Value::text("ţară"))]);
    host.wake(9_001, said);
    ticked(&mut app, 1);
    for at in [near, far] {
        assert_eq!(host.script_field(at, "heard"), Some(Value::text("ţară")));
    }
}

const FILER_BS: &str = r##"pub class Filer { node: Node, hp: int, kept: str, name: str, done: bool }

impl Filer {
    pub async fn init() {
        await task::wait(toml::write_async("saves/a.toml", { "hp": 3 }));
        let read = await task::wait(toml::read_async("saves/a.toml"));
        self.hp = read["hp"].as_int();
        fs::write("saves/b.toml", "# kept\nhp = 1\n");
        await task::wait(toml::patch_file_async("saves/b.toml", { "hp": 2 }));
        let kept = fs::read("saves/b.toml");
        self.kept = if kept == nil { "" } else { kept.unwrap() };
        await task::wait(json::write_async("saves/c.json", { "name": "café" }));
        let json = await task::wait(json::read_async("saves/c.json"));
        self.name = json["name"].as_str();
        self.done = true;
    }
}
"##;

#[test]
fn a_file_written_read_and_patched_off_the_frame_answers_what_the_frame_calls_would() {
    use balaur_script::Value::{Bool, Int, Str};
    let dir = one_script("Filer", FILER_BS);
    let mut app = booted(dir.path());
    for _ in 0..2000 {
        if field(&app, "Filer", "done") == Some(Bool(true)) {
            break;
        }
        ticked(&mut app, 1);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(
        field(&app, "Filer", "done"),
        Some(Bool(true)),
        "the script ran"
    );
    assert_eq!(field(&app, "Filer", "hp"), Some(Int(3)));
    assert_eq!(
        field(&app, "Filer", "kept"),
        Some(Str("# kept\nhp = 2\n".into()))
    );
    assert_eq!(field(&app, "Filer", "name"), Some(Str("café".into())));
}
