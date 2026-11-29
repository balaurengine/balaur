//! The `graph` kind: children as boxes on a canvas, links a drag makes
//! between their ports, and the view kept in the scene.

use balaur_core::hecs::Entity;
use balaur_script::Value;
use egui::{Pos2, pos2, vec2};

use crate::support::{
    add_child_widget, add_widget, app, beside_property, consume_input, pass, press, settle, texts,
    wheel,
};

fn heard(app: &balaur::App, entity: Entity, event: &str) -> Vec<Value> {
    balaur_core::events::delivered_from(&app.engine, entity, event)
}

/// A graph filling the window's top left with `idle` and `run` on it, and
/// `links` between them.
fn two_states(app: &balaur::App, links: toml::Value) -> (Entity, Entity, Entity) {
    let mut graph = toml::toml! { kind = "graph" x = 0.0 y = 0.0 width = 600.0 height = 400.0 };
    graph.insert(
        "widget_graph".into(),
        toml::Value::Table(toml::toml! { links = [] }),
    );
    graph["widget_graph"]["links"] = links;
    let graph = add_widget(app, &graph.into());
    let idle = add_child_widget(
        app,
        graph,
        "idle",
        &toml::toml! { kind = "label" text = "idle" widget_child = { graph_position = [40.0, 40.0] } }
            .into(),
    );
    let run = add_child_widget(
        app,
        graph,
        "run",
        &toml::toml! { kind = "label" text = "run" widget_child = { graph_position = [300.0, 200.0] } }
            .into(),
    );
    (graph, idle, run)
}

/// Each port's dot, left to right: a child's input, then its output.
fn ports(out: &egui::FullOutput) -> Vec<Pos2> {
    let mut dots: Vec<Pos2> = out
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::epaint::Shape::Circle(circle) if (circle.radius - 4.0).abs() < 0.01 => {
                Some(circle.center)
            }
            _ => None,
        })
        .collect();
    dots.sort_by(|a, b| a.x.total_cmp(&b.x));
    dots
}

/// Where the `n`th child's caption is drawn, left to right: a caption is a
/// mesh of `balaur_text`'s glyphs.
fn caption(out: &egui::FullOutput, n: usize) -> Pos2 {
    let mut found: Vec<Pos2> = out
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::epaint::Shape::Mesh(mesh) => Some(mesh.calc_bounds().min),
            _ => None,
        })
        .collect();
    found.sort_by(|a, b| a.x.total_cmp(&b.x));
    *found
        .get(n)
        .unwrap_or_else(|| panic!("caption {n} is drawn: {found:?}"))
}

fn text_at(out: &egui::FullOutput, word: &str) -> Pos2 {
    texts(out)
        .into_iter()
        .find(|(text, _)| text == word)
        .unwrap_or_else(|| panic!("`{word}` is drawn"))
        .1
}

/// A drag as a pointer makes one, in small steps: egui keeps the first
/// step's few pixels as the press, before the drag starts.
fn drag(app: &balaur::App, ctx: &egui::Context, from: Pos2, to: Pos2) {
    pass(app, ctx, vec![egui::Event::PointerMoved(from)]);
    pass(app, ctx, press(from, true));
    for step in 1..=STEPS {
        let at = from.lerp(to, step as f32 / STEPS as f32);
        pass(app, ctx, vec![egui::Event::PointerMoved(at)]);
    }
    pass(app, ctx, press(to, false));
}

const STEPS: usize = 12;

fn click(app: &balaur::App, ctx: &egui::Context, at: Pos2) {
    pass(app, ctx, vec![egui::Event::PointerMoved(at)]);
    pass(app, ctx, press(at, true));
    pass(app, ctx, press(at, false));
}

#[test]
fn a_graph_draws_its_children_where_they_sit_with_a_port_each_side() {
    let (_dir, app) = app();
    two_states(&app, toml::Value::Array(vec![]));
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let (idle, run) = (caption(&out, 0), caption(&out, 1));
    assert!(
        (0.0..24.0).contains(&(idle.y - 40.0)) && (0.0..24.0).contains(&(run.y - 200.0)),
        "each child is drawn at its graph_position: idle {idle:?}, run {run:?}"
    );
    assert!(
        run.x - idle.x > 240.0,
        "run sits 260 to the right of idle: {idle:?}, {run:?}"
    );
    let dots = ports(&out);
    assert_eq!(dots.len(), 4, "an input and an output on each: {dots:?}");
    assert!(
        dots[0].x < idle.x && dots[1].x > idle.x,
        "idle's input is left of its caption and its output right of it: {dots:?}"
    );
}

#[test]
fn a_drag_from_an_output_to_an_input_links_two_children() {
    let (_dir, mut app) = app();
    let (graph, _, _) = two_states(&app, toml::Value::Array(vec![]));
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let dots = ports(&pass(&app, &ctx, vec![]));
    drag(&app, &ctx, dots[1], dots[2]);
    consume_input(&mut app);
    let said = heard(&app, graph, "linked");
    let [Value::Map(fields)] = said.as_slice() else {
        panic!("one link said: {said:?}");
    };
    let field = |key: &str| {
        fields
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
    };
    assert_eq!(field("from"), Some(Value::Str("idle".into())));
    assert_eq!(field("to"), Some(Value::Str("run".into())));
    assert_eq!(field("input"), Some(Value::Int(0)));
    let links = beside_property(&app, graph, "widget_graph", "links");
    let links = links.as_array().expect("links is a list");
    assert_eq!(links.len(), 1, "the link is written down: {links:?}");
    assert_eq!(links[0]["from"].as_str(), Some("idle"));
    assert_eq!(links[0]["to"].as_str(), Some("run"));
}

#[test]
fn a_dragged_child_is_written_where_it_lands_and_says_so_once_let_go() {
    let (_dir, mut app) = app();
    let (graph, idle, _) = two_states(&app, toml::Value::Array(vec![]));
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let caption = caption(&pass(&app, &ctx, vec![]), 0) + vec2(4.0, 4.0);
    pass(&app, &ctx, vec![egui::Event::PointerMoved(caption)]);
    pass(&app, &ctx, press(caption, true));
    for step in 1..=STEPS {
        let at = caption + vec2(60.0, 40.0) * (step as f32 / STEPS as f32);
        pass(&app, &ctx, vec![egui::Event::PointerMoved(at)]);
    }
    consume_input(&mut app);
    assert!(
        heard(&app, graph, "node_moved").is_empty(),
        "nothing said while the drag is held"
    );
    pass(&app, &ctx, press(caption + vec2(60.0, 40.0), false));
    consume_input(&mut app);
    let at = beside_property(&app, idle, "widget_child", "graph_position");
    let at: Vec<f64> = at
        .as_array()
        .expect("a position")
        .iter()
        .map(|n| n.as_float().unwrap_or(0.0))
        .collect();
    assert!(
        (at[0] - 100.0).abs() < 8.0 && (at[1] - 80.0).abs() < 8.0,
        "the child moved with the pointer, from [40, 40]: {at:?}"
    );
    let said = heard(&app, graph, "node_moved");
    let [Value::Map(fields)] = said.as_slice() else {
        panic!("one move said on release: {said:?}");
    };
    assert!(
        fields
            .iter()
            .any(|(k, v)| k == "node" && *v == Value::Str("idle".into())),
        "the move names the child: {fields:?}"
    );
}

#[test]
fn a_click_picks_a_child_and_a_click_on_a_link_picks_the_link() {
    let (_dir, mut app) = app();
    let links = toml::toml! { links = [{ from = "idle", to = "run", text = "go" }] };
    let (graph, _, _) = two_states(&app, links["links"].clone());
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    click(&app, &ctx, caption(&out, 1) + vec2(4.0, 4.0));
    consume_input(&mut app);
    assert_eq!(
        heard(&app, graph, "node_picked"),
        vec![Value::Str("run".into())]
    );
    click(&app, &ctx, text_at(&out, "go") + vec2(2.0, 2.0));
    consume_input(&mut app);
    assert_eq!(heard(&app, graph, "link_picked"), vec![Value::Int(0)]);
    assert_eq!(
        beside_property(&app, graph, "widget_graph", "picked_link").as_integer(),
        Some(0)
    );
}

#[test]
fn a_link_says_its_words_at_its_middle_and_marks_its_progress() {
    let (_dir, app) = app();
    let links =
        toml::toml! { links = [{ from = "idle", to = "run", text = "speed > 0", progress = 0.5 }] };
    two_states(&app, links["links"].clone());
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let out = pass(&app, &ctx, vec![]);
    let (idle, run) = (caption(&out, 0), caption(&out, 1));
    let words = text_at(&out, "speed > 0");
    let middle = idle.lerp(run, 0.5);
    assert!(
        words.distance(middle) < 40.0,
        "the words sit between the two boxes {middle:?}: {words:?}"
    );
    let marker = out.shapes.iter().any(|shape| {
        matches!(&shape.shape, egui::epaint::Shape::Circle(circle)
            if (circle.radius - 5.0).abs() < 0.01
                && circle.center.distance(words) < 40.0)
    });
    assert!(marker, "a marker halfway along the link");
}

#[test]
fn the_scene_pans_the_view_and_a_drag_on_the_canvas_writes_it_back() {
    let (_dir, mut app) = app();
    let (graph, _, _) = two_states(&app, toml::Value::Array(vec![]));
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let idle = caption(&pass(&app, &ctx, vec![]), 0) + vec2(4.0, 4.0);
    balaur::components::patch(
        &app.engine,
        graph,
        "widget_graph",
        &toml::toml! { pan = [100.0, 0.0] }.into(),
    )
    .unwrap();
    settle(&app, &ctx);
    click(&app, &ctx, idle + vec2(100.0, 0.0));
    consume_input(&mut app);
    assert_eq!(
        heard(&app, graph, "node_picked"),
        vec![Value::Str("idle".into())],
        "a pan of 100 moves idle 100 to the right"
    );
    drag(&app, &ctx, pos2(500.0, 60.0), pos2(460.0, 60.0));
    consume_input(&mut app);
    let pan = beside_property(&app, graph, "widget_graph", "pan");
    let x = pan[0].as_float().unwrap_or(0.0);
    assert!(
        (x - 60.0).abs() < 8.0,
        "dragging the canvas 40 left leaves it panned 60: {pan:?}"
    );
}

#[test]
fn ctrl_and_the_wheel_zoom_the_graph() {
    let (_dir, mut app) = app();
    let (graph, _, _) = two_states(&app, toml::Value::Array(vec![]));
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let over = pos2(500.0, 300.0);
    pass(&app, &ctx, vec![egui::Event::PointerMoved(over)]);
    let held = egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    pass(
        &app,
        &ctx,
        wheel(over, egui::MouseWheelUnit::Line, 3.0, held),
    );
    settle(&app, &ctx);
    consume_input(&mut app);
    let zoom = beside_property(&app, graph, "widget_graph", "zoom")
        .as_float()
        .unwrap_or(1.0);
    assert!(zoom > 1.05, "the wheel up zoomed in: {zoom}");
}

#[test]
fn a_hidden_child_is_no_box_on_the_graph() {
    let (_dir, app) = app();
    let (graph, _, _) = two_states(&app, toml::Value::Array(vec![]));
    let spare = add_child_widget(
        &app,
        graph,
        "spare",
        &toml::toml! { kind = "label" text = "spare" widget_child = { graph_position = [40.0, 200.0] } }
            .into(),
    );
    crate::support::set_shown(&app, spare, false);
    let ctx = egui::Context::default();
    settle(&app, &ctx);
    let dots = ports(&pass(&app, &ctx, vec![]));
    assert_eq!(
        dots.len(),
        4,
        "only the shown children have ports: {dots:?}"
    );
}
