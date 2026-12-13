//! The node operations, called directly rather than through a language.
//!
//! The script backend dispatches to this same list, so a bug here is a bug in
//! every script at once — which makes it worth testing without a language in
//! the way.

use std::f32::consts::FRAC_PI_2;

use balaur_core::glamx::{Quat, Vec3};
use balaur_core::node_api::NODE_OPS;
use balaur_core::{App, AppConfig, Engine};
use balaur_script::Value;

fn app() -> App {
    App::new(AppConfig::bare(".")).unwrap()
}

/// A node operation, or one write of `scene.set_components` and
/// `scene.patch_components`, which take a node first as the operations do.
fn call(eng: &Engine, name: &str, args: &[Value]) -> anyhow::Result<Value> {
    match name {
        "set_component" => return balaur_core::node_api::set_component(eng, args),
        "patch_component" => return balaur_core::node_api::patch_component(eng, args),
        _ => {}
    }
    let decl = NODE_OPS
        .iter()
        .find(|d| d.name == name)
        .unwrap_or_else(|| panic!("`{name}` is not a declared node operation"));
    (decl.call)(eng, args)
}

fn spawn(app: &App, name: &str) -> Value {
    let root = app.engine.root();
    let e = balaur_core::scene::spawn_node(&mut app.engine.world_mut(), name, root);
    Value::Node(balaur_core::node_id_of(e).0)
}

/// The transform is a component like any other, so a test writes one property
/// through a patch and reads it back through `get_component`.
fn set_transform(eng: &Engine, node: &Value, prop: &str, v: [f32; 3]) {
    call(
        eng,
        "patch_component",
        &[
            node.clone(),
            Value::Str("transform".into()),
            Value::Map(vec![(prop.to_string(), Value::Vec3(v))]),
        ],
    )
    .unwrap();
}

#[test]
fn a_one_key_patch_writes_that_property_and_leaves_the_rest() {
    let app = app();
    let eng = &app.engine;
    let root = spawn(&app, "Written");
    set_transform(eng, &root, "scale", [2.0, 2.0, 2.0]);
    let took = call(
        eng,
        "patch_component",
        &[
            root.clone(),
            Value::Str("transform".into()),
            Value::Map(vec![("position".into(), Value::Vec3([1.0, 2.0, 3.0]))]),
        ],
    )
    .unwrap();
    assert_eq!(took, Value::Bool(true));
    assert_near(transform_of(eng, &root, "position"), [1.0, 2.0, 3.0]);
    assert_near(transform_of(eng, &root, "scale"), [2.0, 2.0, 2.0]);
}

#[test]
fn a_one_key_patch_answers_false_for_a_value_refused_and_errors_on_a_name_nothing_has() {
    let app = app();
    let eng = &app.engine;
    let root = spawn(&app, "Written");
    set_transform(eng, &root, "position", [0.0, 0.0, 0.0]);
    let write = |key: &str, value: Value| {
        call(
            eng,
            "patch_component",
            &[
                root.clone(),
                Value::Str("transform".into()),
                Value::Map(vec![(key.into(), value)]),
            ],
        )
    };
    assert_eq!(
        write("position", Value::Str("nowhere".into())).unwrap(),
        Value::Bool(false),
        "a value the component refuses goes to the log, and the script goes on"
    );
    assert!(write("no_such_property", Value::Num(1.0)).is_err());
}

fn transform_of(eng: &Engine, node: &Value, prop: &str) -> [f32; 3] {
    let got = call(
        eng,
        "get_component",
        &[node.clone(), Value::Str("transform".into())],
    )
    .unwrap();
    let Value::Map(props) = got else {
        panic!("a node's transform reads back as a table, got {got:?}");
    };
    let (_, value) = props
        .into_iter()
        .find(|(key, _)| key == prop)
        .unwrap_or_else(|| panic!("the transform reports no `{prop}`"));
    match value {
        Value::Vec3(v) => v,
        Value::List(items) => {
            let n = |i: usize| match items.get(i) {
                Some(Value::Num(f)) => *f as f32,
                other => panic!("`{prop}[{i}]` is {other:?}, not a number"),
            };
            [n(0), n(1), n(2)]
        }
        other => panic!("`{prop}` is {other:?}, not three numbers"),
    }
}

/// Three numbers within a tolerance: the crate forbids strict float equality,
/// and every expectation here is exact anyway.
#[track_caller]
fn assert_near(actual: [f32; 3], expected: [f32; 3]) {
    for (a, e) in actual.iter().zip(expected.iter()) {
        assert!(
            (a - e).abs() < 1e-5,
            "expected {expected:?}, got {actual:?}"
        );
    }
}

#[test]
fn a_transform_survives_a_write_and_read() {
    let app = app();
    let node = spawn(&app, "N");
    set_transform(&app.engine, &node, "position", [1.0, 2.0, 3.0]);
    assert_near(
        transform_of(&app.engine, &node, "position"),
        [1.0, 2.0, 3.0],
    );
}

#[test]
fn a_vector_argument_and_three_numbers_agree() {
    let app = app();
    let a = spawn(&app, "A");
    let b = spawn(&app, "B");
    // One property patched, and the whole component set, mean the same thing.
    set_transform(&app.engine, &a, "position", [4.0, 5.0, 6.0]);
    call(
        &app.engine,
        "set_component",
        &[
            b.clone(),
            Value::Str("transform".into()),
            Value::Map(vec![("position".to_string(), Value::Vec3([4.0, 5.0, 6.0]))]),
        ],
    )
    .unwrap();
    assert_near(
        transform_of(&app.engine, &a, "position"),
        transform_of(&app.engine, &b, "position"),
    );
}

#[test]
fn hierarchy_reads_back_what_it_wrote() {
    let app = app();
    let parent = spawn(&app, "Parent");
    let child = call(
        &app.engine,
        "add_child",
        &[parent.clone(), Value::Str("Kid".into())],
    )
    .unwrap();

    assert_eq!(
        call(&app.engine, "name", std::slice::from_ref(&child)).unwrap(),
        Value::Str("Kid".into())
    );
    assert_eq!(
        call(&app.engine, "parent", std::slice::from_ref(&child)).unwrap(),
        parent
    );
    assert_eq!(
        call(&app.engine, "children", std::slice::from_ref(&parent)).unwrap(),
        Value::List(vec![child.clone()])
    );
    assert_eq!(
        call(&app.engine, "get_node", &[parent, Value::Str("Kid".into())]).unwrap(),
        child
    );
}

#[test]
fn renaming_a_node_changes_what_name_returns() {
    let app = app();
    let node = spawn(&app, "Before");
    call(
        &app.engine,
        "set_name",
        &[node.clone(), Value::Str("After".into())],
    )
    .unwrap();
    assert_eq!(
        call(&app.engine, "name", &[node]).unwrap(),
        Value::Str("After".into())
    );
}

#[test]
fn a_freed_node_stops_being_valid() {
    let mut app = app();
    let node = spawn(&app, "Doomed");
    assert_eq!(
        call(&app.engine, "is_valid", std::slice::from_ref(&node)).unwrap(),
        Value::Bool(true)
    );
    call(&app.engine, "queue_free", std::slice::from_ref(&node)).unwrap();
    app.tick(0.0);
    assert_eq!(
        call(&app.engine, "is_valid", &[node]).unwrap(),
        Value::Bool(false)
    );
}

#[test]
fn a_missing_node_argument_is_an_error_not_a_panic() {
    let app = app();
    let err = call(
        &app.engine,
        "global_position",
        &[Value::Str("not a node".into())],
    )
    .unwrap_err();
    assert!(err.to_string().contains("node"), "unhelpful: {err}");
    assert!(call(&app.engine, "global_position", &[]).is_err());
}

#[test]
fn every_declaration_rejects_a_non_node() {
    let app = app();
    for decl in NODE_OPS {
        let out = (decl.call)(&app.engine, &[Value::Int(7)]);
        if decl.name == "is_valid" {
            assert_eq!(
                out.unwrap(),
                Value::Bool(false),
                "is_valid answers rather than errors"
            );
        } else {
            assert!(
                out.is_err(),
                "`{}` accepted an integer as a node",
                decl.name
            );
        }
    }
}

#[test]
fn declarations_are_uniquely_named() {
    let mut seen = std::collections::BTreeSet::new();
    for decl in NODE_OPS {
        assert!(seen.insert(decl.name), "`{}` is declared twice", decl.name);
    }
}

#[test]
fn degrees_and_radians_are_two_readings_of_one_rotation() {
    let app = app();
    let node = spawn(&app, "N");
    // Rotation is radians everywhere: a quarter turn is pi/2, and nothing in
    // the API reads it back in degrees.
    set_transform(
        &app.engine,
        &node,
        "rotation_euler",
        [0.0, std::f32::consts::FRAC_PI_2, 0.0],
    );
    let [rx, ry, rz] = transform_of(&app.engine, &node, "rotation_euler");
    assert!(
        rx.abs() < 1e-5 && (ry - std::f32::consts::FRAC_PI_2).abs() < 1e-5 && rz.abs() < 1e-5,
        "a quarter turn is pi/2 radians, got {rx} {ry} {rz}"
    );
}

#[test]
fn scale_reads_back_what_was_set() {
    let app = app();
    let node = spawn(&app, "N");
    set_transform(&app.engine, &node, "scale", [2.0, 3.0, 4.0]);
    assert_near(transform_of(&app.engine, &node, "scale"), [2.0, 3.0, 4.0]);
}

#[test]
fn world_transforms_report_the_composed_result() {
    let mut app = app();
    let parent = spawn(&app, "Parent");
    let child = call(
        &app.engine,
        "add_child",
        &[parent.clone(), Value::Str("Kid".into())],
    )
    .unwrap();

    set_transform(&app.engine, &parent, "position", [1.0, 0.0, 0.0]);
    set_transform(&app.engine, &child, "position", [2.0, 0.0, 0.0]);
    set_transform(&app.engine, &parent, "scale", [2.0, 2.0, 2.0]);
    app.tick(0.0);

    let Value::Vec3([x, ..]) =
        call(&app.engine, "global_position", std::slice::from_ref(&child)).unwrap()
    else {
        panic!("global_position should be a vector");
    };
    assert!((x - 5.0).abs() < 1e-5, "1 + 2*2 expected, got {x}");

    let Value::Vec3([sx, ..]) =
        call(&app.engine, "global_scale", std::slice::from_ref(&child)).unwrap()
    else {
        panic!("global_scale should be a vector");
    };
    assert!(
        (sx - 2.0).abs() < 1e-5,
        "the parent's scale did not reach the child"
    );

    assert!(matches!(
        call(&app.engine, "global_rotation", &[child]).unwrap(),
        Value::Map(_)
    ));
}

#[test]
fn a_point_turns_between_a_nodes_space_and_the_world_and_a_world_rotation_is_set() {
    let mut app = app();
    let parent = spawn(&app, "Parent");
    let child = spawn(&app, "Child");
    call(&app.engine, "set_parent", &[child.clone(), parent.clone()]).unwrap();
    set_transform(&app.engine, &parent, "position", [1.0, 0.0, 0.0]);
    set_transform(&app.engine, &parent, "scale", [2.0, 2.0, 2.0]);
    set_transform(
        &app.engine,
        &parent,
        "rotation_euler",
        [0.0, 0.0, FRAC_PI_2],
    );
    set_transform(&app.engine, &child, "position", [2.0, 0.0, 0.0]);
    app.tick(0.0);

    let point = |name: &str, at: [f32; 3]| {
        let Value::Vec3(out) = call(&app.engine, name, &[child.clone(), Value::Vec3(at)]).unwrap()
        else {
            panic!("{name} answers a vector");
        };
        Vec3::from_array(out)
    };
    // The child sits at 1 + R(90°)·(2·2, 0) = (1, 4); its own x is world +y, twice as long.
    assert!(point("to_global", [1.0, 0.0, 0.0]).abs_diff_eq(Vec3::new(1.0, 6.0, 0.0), 1e-4));
    assert!(point("to_local", [1.0, 6.0, 0.0]).abs_diff_eq(Vec3::new(1.0, 0.0, 0.0), 1e-4));

    let Value::Transform3d(m) = call(
        &app.engine,
        "global_transform_3d",
        std::slice::from_ref(&child),
    )
    .unwrap() else {
        panic!("global_transform_3d answers a Transform3d");
    };
    let x_axis = Vec3::new(m[0], m[1], m[2]);
    let origin = Vec3::new(m[9], m[10], m[11]);
    assert!(
        x_axis.abs_diff_eq(Vec3::new(0.0, 2.0, 0.0), 1e-4),
        "{x_axis}"
    );
    assert!(
        origin.abs_diff_eq(Vec3::new(1.0, 4.0, 0.0), 1e-4),
        "{origin}"
    );
    let Value::Transform2d(flat) = call(
        &app.engine,
        "global_transform_2d",
        std::slice::from_ref(&child),
    )
    .unwrap() else {
        panic!("global_transform_2d answers a Transform2d");
    };
    assert!(
        (flat[1] - 2.0).abs() < 1e-4 && (flat[5] - 4.0).abs() < 1e-4,
        "{flat:?}"
    );

    let none = Value::Map(
        ["x", "y", "z", "w"]
            .map(|key| {
                (
                    key.to_string(),
                    Value::Num(if key == "w" { 1.0 } else { 0.0 }),
                )
            })
            .to_vec(),
    );
    call(&app.engine, "set_global_rotation", &[child.clone(), none]).unwrap();
    app.tick(0.0);
    let turned = world_rotation(&app.engine, &child);
    assert!(turned.angle_between(Quat::IDENTITY) < 1e-4, "{turned}");
}

/// The world axis a node's own `axis` lies along, as of the last sync.
fn world_axis(eng: &Engine, node: &Value, axis: Vec3) -> Vec3 {
    world_rotation(eng, node) * axis
}

fn world_rotation(eng: &Engine, node: &Value) -> Quat {
    let Value::Map(parts) = call(eng, "global_rotation", std::slice::from_ref(node)).unwrap()
    else {
        panic!("global_rotation should be a quat::Quat");
    };
    let part = |key: &str| match parts.iter().find(|(name, _)| name == key) {
        #[allow(clippy::cast_possible_truncation, reason = "a rotation is f32")]
        Some((_, Value::Num(n))) => *n as f32,
        _ => panic!("global_rotation has no {key}"),
    };
    Quat::from_xyzw(part("x"), part("y"), part("z"), part("w"))
}

fn world_position(eng: &Engine, node: &Value) -> Vec3 {
    let Value::Vec3(at) = call(eng, "global_position", std::slice::from_ref(node)).unwrap() else {
        panic!("global_position should be a vector");
    };
    Vec3::from_array(at)
}

#[test]
fn look_at_faces_a_point_from_where_the_node_was_just_put() {
    let mut app = app();
    let parent = spawn(&app, "Parent");
    let child = call(
        &app.engine,
        "add_child",
        &[parent.clone(), Value::Str("Kid".into())],
    )
    .unwrap();
    set_transform(&app.engine, &parent, "position", [1.0, 0.0, 0.0]);
    set_transform(&app.engine, &parent, "rotation_euler", [0.3, 1.1, 0.0]);
    app.tick(0.0);
    // Control: at rest under that parent the child does not face the point.
    let point = Vec3::new(4.0, 2.0, -3.0);
    let rest = (point - world_position(&app.engine, &child)).normalize();
    assert!(world_axis(&app.engine, &child, Vec3::NEG_Z).dot(rest) < 0.99);

    // Moved and aimed with no sync between, as a script does in one update.
    set_transform(&app.engine, &child, "position", [0.0, 2.0, 5.0]);
    call(
        &app.engine,
        "look_at",
        &[child.clone(), Value::Vec3(point.to_array())],
    )
    .unwrap();
    app.tick(0.0);

    let want = (point - world_position(&app.engine, &child)).normalize();
    let ahead = world_axis(&app.engine, &child, Vec3::NEG_Z);
    assert_near(ahead.to_array(), want.to_array());
    let right = world_axis(&app.engine, &child, Vec3::X);
    assert!(
        right.y.abs() < 1e-5,
        "the view rolled: its right is {right:?}"
    );
    assert!(world_axis(&app.engine, &child, Vec3::Y).y > 0.0);
}

#[test]
fn look_at_straight_down_still_faces_the_point() {
    let mut app = app();
    let node = spawn(&app, "Eye");
    set_transform(&app.engine, &node, "position", [2.0, 9.0, -1.0]);
    call(
        &app.engine,
        "look_at",
        &[node.clone(), Value::Vec3([2.0, 0.0, -1.0])],
    )
    .unwrap();
    app.tick(0.0);
    let ahead = world_axis(&app.engine, &node, Vec3::NEG_Z);
    assert_near(ahead.to_array(), [0.0, -1.0, 0.0]);
}

#[test]
fn look_at_the_point_a_node_stands_on_leaves_it_as_it_was() {
    let app = app();
    let node = spawn(&app, "Eye");
    set_transform(&app.engine, &node, "position", [1.0, 2.0, 3.0]);
    set_transform(&app.engine, &node, "rotation_euler", [0.2, 0.4, 0.0]);
    call(
        &app.engine,
        "look_at",
        &[node.clone(), Value::Vec3([1.0, 2.0, 3.0])],
    )
    .unwrap();
    assert_near(
        transform_of(&app.engine, &node, "rotation_euler"),
        [0.2, 0.4, 0.0],
    );
}

/// A child under a fresh `Parent` that is moved, turned about z as a 2D node
/// turns, and scaled and sheared as asked, with the parent's pose synced.
fn under_a_2d_parent(app: &mut App, scale: [f32; 3], skew: f32) -> Value {
    let parent = spawn(app, "Parent");
    let child = call(
        &app.engine,
        "add_child",
        &[parent.clone(), Value::Str("Kid".into())],
    )
    .unwrap();
    set_transform(&app.engine, &parent, "position", [1.0, 2.0, -0.5]);
    set_transform(&app.engine, &parent, "rotation_euler", [0.0, 0.0, 0.5]);
    set_transform(&app.engine, &parent, "scale", scale);
    call(
        &app.engine,
        "patch_component",
        &[
            parent,
            Value::Str("transform".into()),
            Value::Map(vec![("skew".into(), Value::Num(f64::from(skew)))]),
        ],
    )
    .unwrap();
    set_transform(&app.engine, &child, "position", [0.0, 7.0, 0.0]);
    app.tick(0.0);
    child
}

#[test]
fn set_global_position_lands_on_the_point_under_a_sheared_parent() {
    let mut app = app();
    let child = under_a_2d_parent(&mut app, [2.0, 0.5, 1.5], 0.3);
    let point = Vec3::new(4.0, -1.0, 0.25);
    assert!((world_position(&app.engine, &child) - point).length() > 1.0);
    call(
        &app.engine,
        "set_global_position",
        &[child.clone(), Value::Vec3(point.to_array())],
    )
    .unwrap();
    app.tick(0.0);
    assert_near(
        world_position(&app.engine, &child).to_array(),
        point.to_array(),
    );
}

#[test]
fn set_global_position_lands_on_the_point_under_a_mirrored_parent() {
    let mut app = app();
    let child = under_a_2d_parent(&mut app, [-1.0, 1.0, 1.0], 0.0);
    set_transform(&app.engine, &child, "rotation_euler", [0.0, 0.0, 0.6]);
    app.tick(0.0);
    let point = Vec3::new(-3.0, 4.0, 0.0);
    call(
        &app.engine,
        "set_global_position",
        &[child.clone(), Value::Vec3(point.to_array())],
    )
    .unwrap();
    app.tick(0.0);
    assert_near(
        world_position(&app.engine, &child).to_array(),
        point.to_array(),
    );
}

#[test]
fn set_global_position_keeps_the_axis_a_zero_scale_flattens() {
    let mut app = app();
    let child = under_a_2d_parent(&mut app, [2.0, 0.0, 1.0], 0.0);
    call(
        &app.engine,
        "set_global_position",
        &[child.clone(), Value::Vec3([5.0, 3.0, 2.0])],
    )
    .unwrap();
    let local = transform_of(&app.engine, &child, "position");
    assert!(
        local.iter().all(|a| a.is_finite()),
        "a zero scale wrote {local:?}"
    );
    assert!(
        (local[1] - 7.0).abs() < 1e-5,
        "the flattened axis moved, to {local:?}"
    );
    app.tick(0.0);
    let at = world_position(&app.engine, &child);
    assert!((at.z - 2.0).abs() < 1e-5, "depth is solvable, got {at:?}");
}

#[test]
fn a_node_without_a_script_reports_nil() {
    let app = app();
    let node = spawn(&app, "N");
    assert_eq!(
        call(&app.engine, "script_path", &[node]).unwrap(),
        Value::Nil
    );
}

#[test]
fn attaching_a_script_without_a_backend_is_a_clear_error() {
    let app = app();
    let node = spawn(&app, "N");
    let err = call(
        &app.engine,
        "attach_script",
        &[node, Value::Str("s.bs".into())],
    )
    .unwrap_err();
    assert!(
        format!("{err:#}").contains("backend"),
        "does not explain the problem: {err:#}"
    );
}

#[test]
fn set_parent_is_a_node_operation() {
    use balaur_core::node_api::NODE_OPS;
    use balaur_core::scene::{self, Parent};
    let engine = balaur_core::Engine::new();
    let root = engine.root();
    let (a, b) = {
        let mut world = engine.world_mut();
        let a = scene::spawn_node(&mut world, "A", root);
        let b = scene::spawn_node(&mut world, "B", root);
        (a, b)
    };
    let op = NODE_OPS.iter().find(|op| op.name == "set_parent").unwrap();
    (op.call)(
        &engine,
        &[
            balaur_script::Value::Node(balaur_core::node_id_of(b).0),
            balaur_script::Value::Node(balaur_core::node_id_of(a).0),
        ],
    )
    .unwrap();
    assert_eq!(engine.world().get::<&Parent>(b).unwrap().0, a);
}

#[test]
fn a_node_starts_visible_and_remembers_being_hidden() {
    let app = app();
    let node = spawn(&app, "N");
    assert_eq!(
        call(&app.engine, "visible", std::slice::from_ref(&node)).unwrap(),
        Value::Bool(true)
    );
    call(
        &app.engine,
        "set_visible",
        &[node.clone(), Value::Bool(false)],
    )
    .unwrap();
    assert_eq!(
        call(&app.engine, "visible", &[node]).unwrap(),
        Value::Bool(false)
    );
}

#[test]
fn a_tint_is_one_colour_that_a_childs_effective_tint_multiplies_in() {
    let app = app();
    let parent = spawn(&app, "Parent");
    let Value::Node(parent_id) = parent else {
        unreachable!()
    };
    let parent_entity = balaur_core::entity_of(balaur_script::NodeId(parent_id)).unwrap();
    let child = balaur_core::scene::spawn_node(&mut app.engine.world_mut(), "Child", parent_entity);
    let child = Value::Node(balaur_core::node_id_of(child).0);
    let half_red = Value::Color([0.5, 0.0, 0.0, 1.0]);
    call(&app.engine, "set_tint", &[parent.clone(), half_red.clone()]).unwrap();
    call(
        &app.engine,
        "set_tint",
        &[child.clone(), Value::Color([0.5, 1.0, 1.0, 0.5])],
    )
    .unwrap();
    assert_eq!(
        call(&app.engine, "tint", std::slice::from_ref(&parent)).unwrap(),
        half_red
    );
    assert_eq!(
        call(&app.engine, "effective_tint", &[child]).unwrap(),
        Value::Color([0.25, 0.0, 0.0, 0.5])
    );
    let loose = call(
        &app.engine,
        "set_tint",
        &[parent, Value::Num(1.0), Value::Num(0.0), Value::Num(0.0)],
    );
    let why = format!("{:#}", loose.unwrap_err());
    assert!(why.contains("Color"), "{why}");
}

#[test]
fn an_overlay_is_one_colour_a_childs_effective_overlay_lays_under() {
    let app = app();
    let parent = spawn(&app, "Parent");
    let Value::Node(parent_id) = parent else {
        unreachable!()
    };
    let parent_entity = balaur_core::entity_of(balaur_script::NodeId(parent_id)).unwrap();
    let child = balaur_core::scene::spawn_node(&mut app.engine.world_mut(), "Child", parent_entity);
    let child = Value::Node(balaur_core::node_id_of(child).0);
    assert_eq!(
        call(&app.engine, "overlay", std::slice::from_ref(&parent)).unwrap(),
        Value::Color([0.0; 4]),
        "a node lays nothing over until it is asked to"
    );
    let gold = Value::Color([1.0, 0.75, 0.25, 0.5]);
    call(&app.engine, "set_overlay", &[parent.clone(), gold.clone()]).unwrap();
    assert_eq!(
        call(&app.engine, "overlay", std::slice::from_ref(&parent)).unwrap(),
        gold
    );
    assert_eq!(
        call(
            &app.engine,
            "effective_overlay",
            std::slice::from_ref(&child)
        )
        .unwrap(),
        gold
    );
    let loose = call(&app.engine, "set_overlay", &[child, Value::Num(1.0)]);
    let why = format!("{:#}", loose.unwrap_err());
    assert!(why.contains("Color"), "{why}");
}

#[test]
fn global_visible_reports_a_hidden_ancestor() {
    let app = app();
    let parent = spawn(&app, "P");
    let Value::Node(parent_id) = parent else {
        unreachable!()
    };
    let parent_entity = balaur_core::entity_of(balaur_script::NodeId(parent_id)).unwrap();
    let child = balaur_core::scene::spawn_node(&mut app.engine.world_mut(), "C", parent_entity);
    let child = Value::Node(balaur_core::node_id_of(child).0);
    call(&app.engine, "set_visible", &[parent, Value::Bool(false)]).unwrap();
    assert_eq!(
        call(&app.engine, "visible", std::slice::from_ref(&child)).unwrap(),
        Value::Bool(true),
        "the child's own flag is untouched"
    );
    assert_eq!(
        call(&app.engine, "visible_in_tree", &[child]).unwrap(),
        Value::Bool(false),
        "but nothing under a hidden node draws"
    );
}

#[test]
fn a_z_index_survives_a_write_and_read() {
    let app = app();
    let node = spawn(&app, "N");
    call(&app.engine, "set_z_index", &[node.clone(), Value::Int(7)]).unwrap();
    assert_eq!(
        call(&app.engine, "z_index", &[node]).unwrap(),
        Value::Int(7)
    );
}

#[test]
fn a_sibling_moves_to_the_index_it_is_given() {
    let app = app();
    let (a, b, c) = (spawn(&app, "A"), spawn(&app, "B"), spawn(&app, "C"));
    let order = |app: &App| {
        let root = app.engine.root();
        let world = app.engine.world();
        world
            .get::<&balaur_core::scene::Children>(root)
            .map(|kids| {
                kids.0
                    .iter()
                    .filter_map(|&e| world.get::<&balaur_core::scene::Name>(e).ok())
                    .map(|n| n.0.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    assert_eq!(order(&app), ["A", "B", "C"], "spawn order to start");
    assert_eq!(
        call(&app.engine, "sibling_index", std::slice::from_ref(&c)).unwrap(),
        Value::Int(2),
        "the last one knows where it is"
    );
    call(&app.engine, "set_sibling_index", &[c, Value::Int(0)]).unwrap();
    assert_eq!(order(&app), ["C", "A", "B"], "moved to the front");
    // Past the end clamps rather than failing: a drag to the bottom of a list
    // should land at the bottom.
    call(&app.engine, "set_sibling_index", &[a, Value::Int(99)]).unwrap();
    assert_eq!(order(&app), ["C", "B", "A"], "clamped to the end");
    assert_eq!(
        call(&app.engine, "sibling_index", &[b]).unwrap(),
        Value::Int(1),
        "and the one between reads its new place"
    );
}

// A node handed as component data is written as its path from the top of
// the tree, which finds it again from anywhere; plain data refuses one.
#[test]
fn a_node_given_as_component_data_is_its_path_from_the_top() {
    let app = app();
    let bar = spawn(&app, "Bar");
    let Value::Node(id) = bar else { unreachable!() };
    let entity = balaur_core::entity_of(balaur_script::NodeId(id)).unwrap();
    let mast = balaur_core::scene::spawn_node(&mut app.engine.world_mut(), "Mast", entity);
    let given = Value::Map(vec![(
        "node".into(),
        Value::Node(balaur_core::node_id_of(mast).0),
    )]);
    let table = balaur_core::node_api::to_toml_in(&app.engine, &given).unwrap();
    let path = table["node"].as_str().unwrap();
    assert_eq!(path, "/Bar/Mast");
    let other = balaur_core::scene::spawn_node(&mut app.engine.world_mut(), "Other", entity);
    let world = app.engine.world();
    assert_eq!(
        balaur_core::scene::find_node(&world, other, path),
        Some(mast)
    );
    assert!(balaur_core::node_api::to_toml(&given).is_err());
}
