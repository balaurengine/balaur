//! What a screen of form controls costs to fill, as the editor's inspector
//! and a game's settings screen fill theirs: a hundred controls of five
//! kinds, through each control's own script (`editor/scripts/items/control.bs`)
//! and through `scene::set_components`, the latter with and without a
//! `bindings` row on each control heard.
//!
//! *same* writes the table the last fill wrote, which is what a form pays
//! every pass it redraws with nothing changed. *moved* changes the value of
//! ten number fields, which is what a form pays as a value slides.

use std::fmt::Write as _;

use balaur::{AppConfig, standard_app};
use balaur_core::App;
use balaur_script::{NodeId, Value};
use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};

const COUNT: usize = 100;

const FORM_SCRIPT: &str = r#"
use items::control;

pub class Form { node: Node, nodes: [Node] }

impl Form {
    pub fn init() {
        for i in 0..COUNT {
            self.nodes.push(self.node.get_node("C{i}"));
        }
    }

    pub fn fill(moved: int) {
        for i in 0..COUNT {
            let value = if i % 10 == 1 { moved } else { i };
            let spec = match i % 5 {
                0 => ui::Control { kind: "label", text: "Row {i}", width: 120 },
                1 => ui::Control { kind: "number_field", value: value, min: 0, max: 1000, on_change: "changed", target: self.node, data: i },
                2 => ui::Control { kind: "checkbox", checked: value % 2 == 0, on_change: "changed", target: self.node, data: i },
                3 => ui::Control { kind: "text_field", text: "field {value}", placeholder: "Name", on_change: "changed", target: self.node, data: i },
                _ => ui::Control { kind: "button", text: "Go {value}", role: "primary", on_click: "changed", target: self.node, data: i },
            };
            let held: control::Control? = self.nodes[i].script;
            held.unwrap().write(spec);
            held.unwrap().bind(spec);
        }
    }

    pub fn fill_components(moved: int, heard: bool) {
        let writes: [scene::ComponentWrite] = [];
        for i in 0..COUNT {
            let value = if i % 10 == 1 { moved } else { i };
            let node = self.nodes[i];
            let kind = i % 5;
            if kind == 0 {
                writes.push(scene::ComponentWrite { node: node, component: "widget", values: { "kind": "label", "text": "Row {i}", "width": 120 } });
            } else if kind == 1 {
                writes.push(scene::ComponentWrite { node: node, component: "widget", values: { "kind": "number_field" } });
                writes.push(scene::ComponentWrite { node: node, component: "widget_range", values: { "value": value, "min": 0, "max": 1000 } });
            } else if kind == 2 {
                writes.push(scene::ComponentWrite { node: node, component: "widget", values: { "kind": "checkbox" } });
                writes.push(scene::ComponentWrite { node: node, component: "widget_check", values: { "checked": value % 2 == 0 } });
            } else if kind == 3 {
                writes.push(scene::ComponentWrite { node: node, component: "widget", values: { "kind": "text_field", "text": "field {value}" } });
                writes.push(scene::ComponentWrite { node: node, component: "widget_field", values: { "placeholder": "Name" } });
            } else {
                writes.push(scene::ComponentWrite { node: node, component: "widget", values: { "kind": "button", "text": "Go {value}", "role": "primary" } });
            }
            if heard && kind != 0 {
                let row: any = { "event": if kind == 4 { "pointer_click" } else { "emitted:value_changed" }, "action": "call", "target": "..", "value": "changed" };
                writes.push(scene::ComponentWrite { node: node, component: "bindings", values: { "rows": [row] } });
            }
        }
        scene::set_components(writes);
    }
}
"#;

fn app() -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "project.toml",
        "[application]\nname = \"controls\"\nmain_scene = \"main.toml\"\n",
    );
    let mut scene = String::from(
        "[[nodes]]\nid = \"form\"\nname = \"Form\"\nscript = { source = \"scripts/form.bs\" }\n\
         widget = { kind = \"column\" }\n",
    );
    for i in 0..COUNT {
        writeln!(
            scene,
            "\n[[nodes]]\nid = \"c{i}\"\nname = \"C{i}\"\nparent = \"form\"\n\
             script = {{ source = \"scripts/items/control.bs\" }}\nwidget = {{ kind = \"label\" }}"
        )
        .unwrap();
    }
    write("main.toml", &scene);
    write(
        "scripts/form.bs",
        &FORM_SCRIPT.replace("COUNT", &COUNT.to_string()),
    );
    write(
        "scripts/items/control.bs",
        include_str!("../../../editor/scripts/items/control.bs"),
    );
    write(
        "scripts/words/binding_fields.bs",
        include_str!("../../../editor/scripts/words/binding_fields.bs"),
    );
    let mut config = AppConfig::dev(dir.path().to_string_lossy().as_ref());
    config.watch = false;
    config.script_backend = Some(balaur::script_bs::factory());
    let mut app = standard_app(config).unwrap();
    app.load_project().unwrap();
    (dir, app)
}

fn form(app: &App) -> NodeId {
    let world = app.engine.world();
    let entity = balaur_core::scene::find_node(&world, app.engine.root(), "Form").unwrap();
    balaur_core::node_id_of(entity)
}

fn controls(c: &mut Criterion) {
    let mut group = c.benchmark_group("form_controls");
    let (_dir, mut app) = app();
    app.tick(1.0 / 60.0);
    let host = app.engine.script_host().unwrap();
    let node = form(&app);
    let fill = |moved: i64| {
        host.call_on(node, "fill", &[Value::Int(moved)])
            .expect("fill ran");
    };
    fill(0);
    group.throughput(Throughput::Elements(COUNT as u64));
    group.bench_function(BenchmarkId::new("same", COUNT), |b| b.iter(|| fill(0)));
    let mut moved = 0i64;
    group.bench_function(BenchmarkId::new("moved", COUNT), |b| {
        b.iter(|| {
            moved += 1;
            fill(moved);
        });
    });
    for (name, heard) in [("components", false), ("components_heard", true)] {
        let fill = |moved: i64| {
            host.call_on(
                node,
                "fill_components",
                &[Value::Int(moved), Value::Bool(heard)],
            )
            .expect("fill ran");
        };
        fill(0);
        group.bench_function(BenchmarkId::new(format!("{name}_same"), COUNT), |b| {
            b.iter(|| fill(0));
        });
        group.bench_function(BenchmarkId::new(format!("{name}_moved"), COUNT), |b| {
            b.iter(|| {
                moved += 1;
                fill(moved);
            });
        });
    }
    group.finish();
}

criterion_group!(benches, controls);
criterion_main!(benches);
