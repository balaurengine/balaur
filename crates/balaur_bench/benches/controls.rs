//! What a screen of form controls costs to fill through `ui::write`, as the
//! editor's inspector and a game's settings screen fill theirs: a hundred
//! controls of five kinds, written in one call from a script.
//!
//! *same* writes the table the last fill wrote, which is what a form pays
//! every pass it redraws with nothing changed. *moved* changes one value in
//! ten controls, which is what a form pays as a value slides.

use std::fmt::Write as _;

use balaur::{AppConfig, standard_app};
use balaur_core::App;
use balaur_script::{NodeId, Value};
use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};

const COUNT: usize = 100;

const FORM_SCRIPT: &str = r#"
pub class Form { node: Node, nodes: [Node] }

impl Form {
    pub fn init() {
        for i in 0..COUNT {
            self.nodes.push(self.node.get_node("C{i}"));
        }
    }

    pub fn fill(moved: int) {
        let controls: [ui::Control] = [];
        for i in 0..COUNT {
            let value = if i % 10 == 0 { moved } else { i };
            let control = match i % 5 {
                0 => ui::Control { kind: "label", text: "Row {i}", width: 120 },
                1 => ui::Control { kind: "number_field", value: value, min: 0, max: 1000, on_change: "changed", target: self.node, data: i },
                2 => ui::Control { kind: "checkbox", checked: value % 2 == 0, on_change: "changed", target: self.node, data: i },
                3 => ui::Control { kind: "text_field", text: "field {value}", placeholder: "Name", on_change: "changed", target: self.node, data: i },
                _ => ui::Control { kind: "button", text: "Go {value}", role: "primary", on_click: "changed", target: self.node, data: i },
            };
            controls.push(control);
        }
        ui::write(self.nodes, controls);
    }

    pub fn changed(data: any, value: any) {}
}
"#;

fn app() -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.path().join(name), text).unwrap();
    write(
        "project.toml",
        "[application]\nname = \"controls\"\nmain_scene = \"main.toml\"\n",
    );
    let mut scene = String::from(
        "[[nodes]]\nid = \"form\"\nname = \"Form\"\nscript = { source = \"form.bs\" }\n\
         widget = { kind = \"column\" }\n",
    );
    for i in 0..COUNT {
        writeln!(
            scene,
            "\n[[nodes]]\nid = \"c{i}\"\nname = \"C{i}\"\nparent = \"form\"\nwidget = {{ kind = \"label\" }}"
        )
        .unwrap();
    }
    write("main.toml", &scene);
    write("form.bs", &FORM_SCRIPT.replace("COUNT", &COUNT.to_string()));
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
    group.finish();
}

criterion_group!(benches, controls);
criterion_main!(benches);
