//! What scripting costs, measured the same way on every backend.
//!
//! The interesting number is per node per frame: a game's budget is 16.6 ms,
//! and `update` runs on every scripted node in it. Everything here is headless.

use balaur_bench::{Backend, Project, app, attach_many, script};
use balaur_core::Engine;
use balaur_script::Module;
use criterion::{BatchSize, BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};

/// A map a script builds, three keys.
const MAP: &str = "{ \"x\": 1.0, \"y\": 2.0, \"name\": \"widget\" }";

/// Bodies that do the same work in each language.
fn source(backend: Backend, body: Body) -> String {
    match (backend, body) {
        (Backend::Bs, Body::Empty) => {
            script("", "    pub fn init() {}\n    pub fn update(dt: float) {}")
        }
        (Backend::Bs, Body::State) => script(
            ", n: float",
            "    pub fn init() { self.n = 0.0; }\n    pub fn update(dt: float) { self.n = self.n + dt; }",
        ),
        (Backend::Bs, Body::NodeApi) => script(
            "",
            "    pub fn init() {}\n    pub fn update(dt: float) { let at = self.node.transform.position; self.node.transform.position = vec3(at.x + dt, at.y, at.z); }",
        ),
    }
}

#[derive(Clone, Copy)]
enum Body {
    /// The floor: dispatch and nothing else.
    Empty,
    /// Dispatch plus reading and writing instance state.
    State,
    /// Dispatch plus a call back into the engine through the seam.
    NodeApi,
}

impl Body {
    fn name(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::State => "state",
            Self::NodeApi => "node_api",
        }
    }
}

/// One `update` across N scripted nodes — the shape of a real frame.
fn update_across_nodes(c: &mut Criterion) {
    let mut group = c.benchmark_group("update_per_node");
    for body in [Body::Empty, Body::State, Body::NodeApi] {
        for count in [1000usize] {
            group.throughput(Throughput::Elements(count as u64));
            for backend in Backend::ALL {
                let project = Project::new(backend, &source(backend, body)).unwrap();
                let app = app(backend, &project).unwrap();
                attach_many(&app, backend, count).unwrap();
                let host = app.engine.script_host().unwrap();
                group.bench_with_input(
                    BenchmarkId::new(format!("{}/{}", body.name(), backend.name()), count),
                    &count,
                    |b, _| b.iter(|| host.update(1.0 / 60.0)),
                );
            }
        }
    }
    group.finish();
}

/// A hook called on every scripted node, as `on_hot_reload` is: what
/// `call_all` costs where the scripts declare it and where most do not.
fn call_all_across_nodes(c: &mut Criterion) {
    let mut group = c.benchmark_group("call_all");
    let count = 1000usize;
    for (name, declared) in [("declared", true), ("undeclared", false)] {
        group.throughput(Throughput::Elements(count as u64));
        for backend in Backend::ALL {
            let body = match (backend, declared) {
                (Backend::Bs, true) => {
                    script("", "    pub fn init() {}\n    pub fn on_hot_reload() {}")
                }
                (Backend::Bs, false) => script("", "    pub fn init() {}"),
            };
            let project = Project::new(backend, &body).unwrap();
            let app = app(backend, &project).unwrap();
            attach_many(&app, backend, count).unwrap();
            let host = app.engine.script_host().unwrap();
            group.bench_function(BenchmarkId::new(backend.name(), name), |b| {
                b.iter(|| host.call_all("on_hot_reload"));
            });
        }
    }
    group.finish();
}

/// A binding call on its own: script in, Rust out, value back.
fn binding_call(c: &mut Criterion) {
    let mut group = c.benchmark_group("binding_call");
    for backend in Backend::ALL {
        let body = match backend {
            Backend::Bs => script(
                "",
                "    pub fn update(dt: float) { bench::noop(1, 2.0, \"three\"); }",
            ),
        };
        let project = Project::new(backend, &body).unwrap();
        let mut app = app(backend, &project).unwrap();
        {
            let mut m = app.script_module("bench").unwrap();
            let m: &mut Module<Engine> = &mut m;
            m.function("noop", |_: &Engine, (a, b, c): (i64, f64, String)| {
                Ok(a as f64 + b + c.len() as f64)
            });
        }
        attach_many(&app, backend, 1).unwrap();
        let host = app.engine.script_host().unwrap();
        group.bench_function(backend.name(), |b| b.iter(|| host.update(1.0 / 60.0)));
    }
    group.finish();
}

/// First attach: compiling the script and instancing it.
///
/// Separated from the per-node cost because they are different problems. This
/// one is paid once per script file, and again on every hot reload.
fn attach_first(c: &mut Criterion) {
    let mut group = c.benchmark_group("attach_first");
    for backend in Backend::ALL {
        let project = Project::new(backend, &source(backend, Body::State)).unwrap();
        group.bench_function(backend.name(), |b| {
            b.iter_batched(
                || app(backend, &project).unwrap(),
                |app| attach_many(&app, backend, 1).unwrap(),
                BatchSize::SmallInput,
            );
        });
    }
    group.finish();
}

/// Attaching to more nodes once the script is compiled — what spawning a wave
/// of enemies actually costs.
fn attach_more(c: &mut Criterion) {
    let mut group = c.benchmark_group("attach_more");
    let count = 100usize;
    for backend in Backend::ALL {
        let project = Project::new(backend, &source(backend, Body::State)).unwrap();
        group.throughput(Throughput::Elements(count as u64));
        group.bench_function(BenchmarkId::new(backend.name(), count), |b| {
            b.iter_batched(
                || {
                    let app = app(backend, &project).unwrap();
                    // Pay the compile in setup, so it is not in the number.
                    attach_many(&app, backend, 1).unwrap();
                    app
                },
                |app| attach_many(&app, backend, count).unwrap(),
                BatchSize::SmallInput,
            );
        });
    }
    group.finish();
}

/// Compiling a second script once the first has.
///
/// Splits `attach_first` in two: if this is cheap, the cost there is paid once
/// at startup. If it is expensive, every hot reload pays it, which is a very
/// different problem.
fn compile_second_script(c: &mut Criterion) {
    let mut group = c.benchmark_group("compile_second_script");
    for backend in Backend::ALL {
        let project = Project::new(backend, &source(backend, Body::State)).unwrap();
        let second = format!("s2.{}", backend.extension());
        // A script's class is named after its file.
        let named = source(backend, Body::Empty).replace("Bench", "S2");
        std::fs::write(project.path().join(&second), named).unwrap();
        group.bench_function(backend.name(), |b| {
            b.iter_batched(
                || {
                    let app = app(backend, &project).unwrap();
                    attach_many(&app, backend, 1).unwrap();
                    app
                },
                |app| {
                    let host = app.engine.script_host().unwrap();
                    let e = balaur_core::scene::spawn_node(
                        &mut app.engine.world_mut(),
                        "second",
                        app.engine.root(),
                    );
                    host.attach(balaur_core::node_id_of(e), &second).unwrap();
                },
                BatchSize::SmallInput,
            );
        });
    }
    group.finish();
}

/// What each argument shape costs to cross the seam. Every binding argument
/// is converted to a neutral value and back, so a map is not a free parameter.
fn binding_arg_shapes(c: &mut Criterion) {
    let mut group = c.benchmark_group("binding_arg");
    // A scalar and a table: the two shapes the seam converts differently.
    let shapes: [(&str, &str); 2] = [("int", "42"), ("map", MAP)];
    // A literal is rebuilt by the script on every call, so those numbers are
    // allocation plus conversion. `map_reused` passes one built up front, which
    // isolates what crossing the seam actually costs.
    let reused: [(&str, &str); 1] = [("map_reused", "self.opts")];
    for (name, arg) in shapes.into_iter().chain(reused) {
        for backend in Backend::ALL {
            let setup = if name == "map_reused" {
                format!("self.opts = {MAP};")
            } else {
                String::new()
            };
            let body = match backend {
                Backend::Bs => script(
                    ", opts: any",
                    &format!(
                        "    pub fn init() {{ {setup} }}\n    pub fn update(dt: float) {{ bench::take({arg}); }}"
                    ),
                ),
            };
            let project = Project::new(backend, &body).unwrap();
            let mut app = app(backend, &project).unwrap();
            {
                let mut m = app.script_module("bench").unwrap();
                let m: &mut Module<Engine> = &mut m;
                m.function_raw("take", Box::new(|_, _| Ok(balaur_script::Value::Nil)));
                m.describe(&[("take", &[], "(value: any)", "Takes a value, does nothing.")]);
            }
            attach_many(&app, backend, 1).unwrap();
            let host = app.engine.script_host().unwrap();
            group.bench_function(BenchmarkId::new(backend.name(), name), |b| {
                b.iter(|| host.update(1.0 / 60.0));
            });
        }
    }
    group.finish();
}

criterion_group!(
    benches,
    update_across_nodes,
    call_all_across_nodes,
    binding_call,
    binding_arg_shapes,
    attach_first,
    attach_more,
    compile_second_script
);
criterion_main!(benches);
