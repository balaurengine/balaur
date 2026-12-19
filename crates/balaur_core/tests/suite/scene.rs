//! The scene tree: naming, paths, parenting, and world transforms.

use balaur_core::Engine;
use balaur_core::scene::{
    self, Children, GlobalTransform, Name, Parent, Transform, collect_subtree, find_node,
    free_subtree, node_path, propagate_transforms,
};
use glamx::Vec3;
use hecs::Entity;

fn tree() -> (Engine, Entity, Entity, Entity) {
    let engine = Engine::new();
    let root = engine.root();
    let (a, b, c);
    {
        let mut world = engine.world_mut();
        a = scene::spawn_node(&mut world, "A", root);
        b = scene::spawn_node(&mut world, "B", a);
        c = scene::spawn_node(&mut world, "C", b);
    }
    (engine, a, b, c)
}

#[test]
fn a_spawned_node_is_named_parented_and_has_a_transform() {
    let (engine, a, _, _) = tree();
    let world = engine.world();
    assert_eq!(world.get::<&Name>(a).unwrap().0, "A");
    assert_eq!(world.get::<&Parent>(a).unwrap().0, engine.root());
    assert!(
        world.get::<&Transform>(a).is_ok(),
        "no transform on a new node"
    );
    assert!(
        world
            .get::<&Children>(engine.root())
            .unwrap()
            .0
            .contains(&a)
    );
}

#[test]
fn a_path_finds_a_descendant_and_missing_ones_are_none() {
    let (engine, _, _, c) = tree();
    let world = engine.world();
    assert_eq!(find_node(&world, engine.root(), "A/B/C"), Some(c));
    assert_eq!(find_node(&world, engine.root(), "A/B/Nope"), None);
    // An empty path is the node you started from, not a miss.
    assert_eq!(find_node(&world, engine.root(), ""), Some(engine.root()));
}

#[test]
fn a_leading_slash_starts_from_the_top_of_the_tree() {
    let (engine, a, b, c) = tree();
    let world = engine.world();
    assert_eq!(find_node(&world, c, "/A/B"), Some(b));
    assert_eq!(find_node(&world, a, "/A/B/C"), Some(c));
    assert_eq!(
        find_node(&world, c, "A"),
        None,
        "without the slash it is relative"
    );
}

#[test]
fn a_node_path_round_trips_through_find() {
    let (engine, _, _, c) = tree();
    let world = engine.world();
    // node_path is absolute: it includes the root's own name.
    let path = node_path(&world, c);
    assert_eq!(path, "Root/A/B/C");
    let below_root = path.strip_prefix("Root/").expect("paths start at the root");
    assert_eq!(find_node(&world, engine.root(), below_root), Some(c));
}

#[test]
fn world_transforms_compose_down_the_chain() {
    let (engine, a, b, c) = tree();
    {
        let world = engine.world();
        for e in [a, b, c] {
            world.get::<&mut Transform>(e).unwrap().position = Vec3::new(1.0, 0.0, 0.0);
        }
    }
    let root = engine.root();
    propagate_transforms(&mut engine.world_mut(), root);

    let world = engine.world();
    assert!((world.get::<&GlobalTransform>(c).unwrap().position.x - 3.0).abs() < 1e-5);
    assert!((world.get::<&GlobalTransform>(b).unwrap().position.x - 2.0).abs() < 1e-5);
}

#[test]
fn moving_a_parent_moves_the_subtree() {
    let (engine, a, _, c) = tree();
    engine.world().get::<&mut Transform>(a).unwrap().position = Vec3::new(0.0, 5.0, 0.0);
    let root = engine.root();
    propagate_transforms(&mut engine.world_mut(), root);
    assert!(
        (engine
            .world()
            .get::<&GlobalTransform>(c)
            .unwrap()
            .position
            .y
            - 5.0)
            .abs()
            < 1e-5
    );
}

#[test]
fn a_subtree_is_collected_parent_first() {
    let (engine, a, b, c) = tree();
    let collected = collect_subtree(&engine.world(), a);
    assert_eq!(collected.len(), 3, "expected A, B and C: {collected:?}");
    assert_eq!(collected[0], a, "the root of the subtree comes first");
    assert!(collected.contains(&b) && collected.contains(&c));
}

#[test]
fn a_leaf_subtree_is_just_itself() {
    let (engine, _, _, c) = tree();
    assert_eq!(collect_subtree(&engine.world(), c), vec![c]);
}

#[test]
fn freeing_a_subtree_removes_all_of_it_and_unlinks_the_parent() {
    let (engine, a, b, c) = tree();
    let root = engine.root();
    free_subtree(&mut engine.world_mut(), a);

    let world = engine.world();
    for e in [a, b, c] {
        assert!(!world.contains(e), "{e:?} survived");
    }
    assert!(
        !world.get::<&Children>(root).unwrap().0.contains(&a),
        "the parent still lists a freed child"
    );
}

#[test]
fn freeing_many_siblings_at_once_keeps_the_survivors_in_order() {
    let engine = Engine::new();
    let root = engine.root();
    let made: Vec<Entity> = {
        let mut world = engine.world_mut();
        (0..10)
            .map(|i| scene::spawn_node(&mut world, &format!("n{i}"), root))
            .collect()
    };
    // Every other one, with a child under one of them so the subtree goes too.
    let grandchild = scene::spawn_node(&mut engine.world_mut(), "under", made[2]);
    let doomed: Vec<Entity> = made.iter().copied().step_by(2).collect();
    scene::free_nodes(&engine, &doomed);

    let world = engine.world();
    for e in doomed.iter().chain([&grandchild]) {
        assert!(!world.contains(*e), "{e:?} survived");
    }
    let left: Vec<Entity> = world.get::<&Children>(root).unwrap().0.clone();
    let expected: Vec<Entity> = made.iter().copied().skip(1).step_by(2).collect();
    assert_eq!(left, expected, "the survivors changed order");
}

#[test]
fn siblings_keep_their_order() {
    let engine = Engine::new();
    let root = engine.root();
    let made: Vec<Entity> = {
        let mut world = engine.world_mut();
        ["one", "two", "three"]
            .iter()
            .map(|n| scene::spawn_node(&mut world, n, root))
            .collect()
    };
    assert_eq!(engine.world().get::<&Children>(root).unwrap().0, made);
}

#[test]
fn a_duplicate_name_resolves_the_same_way_every_time() {
    let engine = Engine::new();
    let root = engine.root();
    {
        let mut world = engine.world_mut();
        scene::spawn_node(&mut world, "Same", root);
        scene::spawn_node(&mut world, "Same", root);
    }
    let world = engine.world();
    let first = find_node(&world, root, "Same");
    assert!(first.is_some());
    for _ in 0..5 {
        assert_eq!(find_node(&world, root, "Same"), first);
    }
}

// Propagation recurses once per nesting level; a 2 MiB debug test thread gives out between 4000 and
// 4500 levels, so this pins a depth well inside that.
#[test]
fn deep_nesting_propagates_without_overflowing() {
    let engine = Engine::new();
    let root = engine.root();
    {
        let mut world = engine.world_mut();
        let mut parent = root;
        for i in 0..1000 {
            parent = scene::spawn_node(&mut world, &format!("n{i}"), parent);
        }
    }
    propagate_transforms(&mut engine.world_mut(), root);
}

#[test]
fn a_dot_dot_segment_climbs_to_the_parent() {
    let (engine, a, b, c) = tree();
    let world = engine.world();
    assert_eq!(find_node(&world, c, ".."), Some(b));
    assert_eq!(find_node(&world, c, "../.."), Some(a));
    assert_eq!(find_node(&world, b, "../B/C"), Some(c));
    assert_eq!(find_node(&world, engine.root(), ".."), None);
}

#[test]
fn reparenting_keeps_the_world_pose_and_moves_the_child() {
    let (engine, a, b, c) = tree();
    {
        let world = engine.world_mut();
        world.get::<&mut Transform>(a).unwrap().position = Vec3::new(10.0, 0.0, 0.0);
        world.get::<&mut Transform>(b).unwrap().position = Vec3::new(0.0, 5.0, 0.0);
        world.get::<&mut Transform>(c).unwrap().position = Vec3::new(1.0, 1.0, 0.0);
    }
    let before = scene::composed_global(&engine.world(), c).position;
    scene::reparent(&mut engine.world_mut(), c, a).unwrap();
    let world = engine.world();
    assert_eq!(world.get::<&Parent>(c).unwrap().0, a);
    assert!(world.get::<&Children>(a).unwrap().0.contains(&c));
    assert!(!world.get::<&Children>(b).unwrap().0.contains(&c));
    let after = scene::composed_global(&world, c).position;
    assert!(
        (after - before).length() < 1e-5,
        "{before:?} became {after:?}"
    );
    // Its local transform absorbed the move: it is now B's old offset plus
    // its own, relative to A.
    let local = world.get::<&Transform>(c).unwrap().position;
    assert!(
        (local - Vec3::new(1.0, 6.0, 0.0)).length() < 1e-5,
        "{local:?}"
    );
}

#[test]
fn a_node_cannot_be_moved_under_itself_or_its_descendants() {
    let (engine, a, _, c) = tree();
    assert!(scene::reparent(&mut engine.world_mut(), a, a).is_err());
    assert!(scene::reparent(&mut engine.world_mut(), a, c).is_err());
    let world = engine.world();
    assert_eq!(world.get::<&Parent>(a).unwrap().0, engine.root());
}

#[test]
fn hiding_a_node_hides_everything_under_it() {
    let (engine, a, b, c) = tree();
    {
        let world = engine.world();
        world.get::<&mut scene::Appearance>(a).unwrap().visible = false;
    }
    propagate_transforms(&mut engine.world_mut(), engine.root());
    let world = engine.world();
    for entity in [a, b, c] {
        assert!(
            !world
                .get::<&scene::GlobalAppearance>(entity)
                .unwrap()
                .visible,
            "a hidden ancestor should hide the whole subtree"
        );
    }
}

#[test]
fn an_ancestors_overlay_lays_over_the_nodes_own_as_one_colour() {
    let (engine, a, b, c) = tree();
    let gold = glamx::Vec4::new(1.0, 0.8, 0.2, 0.6);
    let white = glamx::Vec4::new(1.0, 1.0, 1.0, 0.5);
    {
        let world = engine.world();
        world.get::<&mut scene::Appearance>(a).unwrap().overlay = gold;
        world.get::<&mut scene::Appearance>(b).unwrap().overlay = white;
    }
    propagate_transforms(&mut engine.world_mut(), engine.root());
    let world = engine.world();
    let overlay = |e| world.get::<&scene::GlobalAppearance>(e).unwrap().overlay;
    assert_eq!(overlay(a), gold);
    assert_eq!(
        overlay(c),
        overlay(b),
        "a node with none takes its parent's"
    );
    // White at a half, then gold at 0.6 over it, on a black pixel.
    let pixel = glamx::Vec3::ZERO;
    let twice = pixel
        .lerp(white.truncate(), white.w)
        .lerp(gold.truncate(), gold.w);
    let laid = overlay(b);
    let once = pixel.lerp(laid.truncate(), laid.w);
    assert!(
        (twice - once).abs().max_element() < 1e-6,
        "{twice} against {once}"
    );
    assert!((laid.w - 0.8).abs() < 1e-6, "{laid}");
}

#[test]
fn a_transparent_overlay_lays_nothing() {
    let laid = scene::overlay_under(glamx::Vec4::ZERO, glamx::Vec4::ZERO);
    assert_eq!(laid, glamx::Vec4::ZERO);
    let gold = glamx::Vec4::new(1.0, 0.8, 0.2, 0.6);
    assert_eq!(scene::overlay_under(gold, glamx::Vec4::ZERO), gold);
    assert_eq!(scene::overlay_under(glamx::Vec4::ZERO, gold), gold);
}

#[test]
fn a_tint_multiplies_down_the_subtree() {
    let (engine, a, b, c) = tree();
    {
        let world = engine.world();
        world.get::<&mut scene::Appearance>(a).unwrap().tint = glamx::Vec4::new(1.0, 0.5, 1.0, 0.5);
        world.get::<&mut scene::Appearance>(b).unwrap().tint = glamx::Vec4::new(1.0, 1.0, 1.0, 0.5);
    }
    propagate_transforms(&mut engine.world_mut(), engine.root());
    let world = engine.world();
    let tint = |e| world.get::<&scene::GlobalAppearance>(e).unwrap().tint;
    assert_eq!(tint(a), glamx::Vec4::new(1.0, 0.5, 1.0, 0.5));
    assert_eq!(tint(b), glamx::Vec4::new(1.0, 0.5, 1.0, 0.25));
    assert_eq!(
        tint(c),
        glamx::Vec4::new(1.0, 0.5, 1.0, 0.25),
        "a node with no tint of its own takes its parent's"
    );
}

#[test]
fn a_relative_z_index_adds_to_its_parents_and_an_absolute_one_does_not() {
    let (engine, a, b, c) = tree();
    {
        let world = engine.world();
        world.get::<&mut scene::Appearance>(a).unwrap().z_index = 10;
        world.get::<&mut scene::Appearance>(b).unwrap().z_index = 5;
        let mut leaf = world.get::<&mut scene::Appearance>(c).unwrap();
        leaf.z_index = 2;
        leaf.z_as_relative = false;
    }
    propagate_transforms(&mut engine.world_mut(), engine.root());
    let world = engine.world();
    assert_eq!(
        world.get::<&scene::GlobalAppearance>(b).unwrap().z_index,
        15
    );
    assert_eq!(world.get::<&scene::GlobalAppearance>(c).unwrap().z_index, 2);
}

#[test]
fn composed_appearance_matches_what_propagation_wrote() {
    let (engine, a, b, c) = tree();
    {
        let world = engine.world();
        world.get::<&mut scene::Appearance>(b).unwrap().visible = false;
        world.get::<&mut scene::Appearance>(a).unwrap().z_index = 3;
    }
    propagate_transforms(&mut engine.world_mut(), engine.root());
    let world = engine.world();
    for entity in [a, b, c] {
        let propagated = *world.get::<&scene::GlobalAppearance>(entity).unwrap();
        let composed = scene::composed_appearance(&world, entity);
        assert_eq!(propagated.visible, composed.visible);
        assert_eq!(propagated.tint, composed.tint);
        assert_eq!(propagated.z_index, composed.z_index);
    }
}

#[test]
fn a_scene_files_a_node_under_its_tags() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        "[application]\nname = \"t\"\nmain_scene = \"main.toml\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("main.toml"),
        "[[nodes]]\nname = \"Scene\"\n[[nodes]]\nname = \"Gate\"\nparent = \"Scene\"\n\
         tags = [\"door\", \"exit\"]\n[[nodes]]\nname = \"Rock\"\nparent = \"Scene\"\n",
    )
    .unwrap();
    let mut app =
        balaur_core::App::new(balaur_core::AppConfig::bare(dir.path().to_path_buf())).unwrap();
    app.load_project().unwrap();
    let world = app.engine.world();
    let found = scene::tagged(&world, app.engine.root(), "door");
    assert_eq!(found.len(), 1);
    assert_eq!(world.get::<&Name>(found[0]).unwrap().0, "Gate");
    assert!(scene::tagged(&world, app.engine.root(), "lava").is_empty());
}

#[test]
fn freeing_the_first_of_two_namesakes_finds_the_second() {
    let engine = Engine::new();
    let root = engine.root();
    let (first, second) = {
        let mut world = engine.world_mut();
        let first = scene::spawn_node(&mut world, "Same", root);
        let second = scene::spawn_node(&mut world, "Same", root);
        scene::spawn_node(&mut world, "Other", root);
        (first, second)
    };
    assert_eq!(find_node(&engine.world(), root, "Same"), Some(first));
    free_subtree(&mut engine.world_mut(), first);
    assert_eq!(find_node(&engine.world(), root, "Same"), Some(second));
    free_subtree(&mut engine.world_mut(), second);
    assert_eq!(find_node(&engine.world(), root, "Same"), None);
    assert!(find_node(&engine.world(), root, "Other").is_some());
}

#[test]
fn a_renamed_node_is_found_by_its_new_name_only() {
    let (engine, a, b, _) = tree();
    scene::rename(&engine.world(), b, "Q");
    let world = engine.world();
    assert_eq!(find_node(&world, a, "Q"), Some(b));
    assert_eq!(find_node(&world, a, "B"), None);
    assert!(find_node(&world, engine.root(), "A/Q/C").is_some());
}

#[test]
fn renaming_onto_a_later_siblings_name_makes_the_earlier_one_the_answer() {
    let engine = Engine::new();
    let root = engine.root();
    let (early, late) = {
        let mut world = engine.world_mut();
        let early = scene::spawn_node(&mut world, "Early", root);
        let late = scene::spawn_node(&mut world, "Same", root);
        (early, late)
    };
    assert_eq!(find_node(&engine.world(), root, "Same"), Some(late));
    scene::rename(&engine.world(), early, "Same");
    assert_eq!(find_node(&engine.world(), root, "Same"), Some(early));
    scene::rename(&engine.world(), early, "Early");
    assert_eq!(find_node(&engine.world(), root, "Same"), Some(late));
}

#[test]
fn moving_a_namesake_to_the_front_makes_it_the_answer() {
    let engine = Engine::new();
    let root = engine.root();
    let (first, second) = {
        let mut world = engine.world_mut();
        (
            scene::spawn_node(&mut world, "Same", root),
            scene::spawn_node(&mut world, "Same", root),
        )
    };
    scene::move_child_to(&engine.world(), root, second, 0);
    let world = engine.world();
    assert_eq!(world.get::<&Children>(root).unwrap().0, vec![second, first]);
    assert_eq!(find_node(&world, root, "Same"), Some(second));
}

#[test]
fn reparenting_moves_a_node_between_its_parents_lookups() {
    let (engine, a, b, _) = tree();
    let root = engine.root();
    let other = scene::spawn_node(&mut engine.world_mut(), "Other", root);
    scene::reparent(&mut engine.world_mut(), b, other).unwrap();
    let world = engine.world();
    assert_eq!(find_node(&world, a, "B"), None);
    assert_eq!(find_node(&world, root, "Other/B"), Some(b));
}

#[test]
fn freeing_every_child_at_once_forgets_all_their_names() {
    let engine = Engine::new();
    let root = engine.root();
    let holder = scene::spawn_node(&mut engine.world_mut(), "Holder", root);
    let made: Vec<Entity> = {
        let mut world = engine.world_mut();
        (0..5)
            .map(|i| scene::spawn_node(&mut world, &format!("n{i}"), holder))
            .collect()
    };
    scene::free_nodes(&engine, &made);
    assert_eq!(find_node(&engine.world(), holder, "n3"), None);
    let again = scene::spawn_node(&mut engine.world_mut(), "n3", holder);
    assert_eq!(find_node(&engine.world(), holder, "n3"), Some(again));
}

fn material(world: &hecs::World, e: Entity) -> String {
    world
        .get::<&scene::GlobalAppearance>(e)
        .unwrap()
        .material
        .reference()
        .to_string()
}

fn set_material(eng: &Engine, e: Entity, reference: &str) {
    eng.world()
        .get::<&mut scene::Appearance>(e)
        .unwrap()
        .material = scene::MaterialId::intern(reference);
}

#[test]
fn a_material_is_inherited_by_everything_under_it() {
    let (engine, a, b, c) = tree();
    set_material(&engine, a, "materials/metal.toml");
    propagate_transforms(&mut engine.world_mut(), engine.root());
    let world = engine.world();
    for entity in [a, b, c] {
        assert_eq!(material(&world, entity), "materials/metal.toml");
    }
    assert_eq!(
        material(&world, engine.root()),
        "",
        "the root above names none"
    );
}

#[test]
fn the_nearest_material_wins_over_one_further_up() {
    let (engine, a, b, c) = tree();
    set_material(&engine, a, "materials/metal.toml");
    set_material(&engine, b, "materials/glass.toml");
    propagate_transforms(&mut engine.world_mut(), engine.root());
    let world = engine.world();
    assert_eq!(material(&world, a), "materials/metal.toml");
    assert_eq!(material(&world, b), "materials/glass.toml");
    assert_eq!(material(&world, c), "materials/glass.toml");
}

#[test]
fn a_reparented_subtree_takes_its_new_parents_material() {
    let (engine, a, b, c) = tree();
    let other = scene::spawn_node(&mut engine.world_mut(), "Other", engine.root());
    set_material(&engine, a, "materials/metal.toml");
    set_material(&engine, other, "materials/glass.toml");
    propagate_transforms(&mut engine.world_mut(), engine.root());
    assert_eq!(material(&engine.world(), c), "materials/metal.toml");

    scene::reparent(&mut engine.world_mut(), b, other).unwrap();
    propagate_transforms(&mut engine.world_mut(), engine.root());
    let world = engine.world();
    assert_eq!(material(&world, b), "materials/glass.toml");
    assert_eq!(material(&world, c), "materials/glass.toml");
}

#[test]
fn clearing_a_material_returns_the_subtree_to_none() {
    let (engine, a, _, c) = tree();
    set_material(&engine, a, "materials/metal.toml");
    propagate_transforms(&mut engine.world_mut(), engine.root());
    set_material(&engine, a, "");
    propagate_transforms(&mut engine.world_mut(), engine.root());
    let world = engine.world();
    assert!(
        world
            .get::<&scene::GlobalAppearance>(c)
            .unwrap()
            .material
            .is_none()
    );
}

#[test]
fn composed_appearance_finds_the_same_material_propagation_does() {
    let (engine, a, b, c) = tree();
    set_material(&engine, b, "materials/metal.toml");
    propagate_transforms(&mut engine.world_mut(), engine.root());
    let world = engine.world();
    for entity in [a, b, c] {
        let propagated = world
            .get::<&scene::GlobalAppearance>(entity)
            .unwrap()
            .material;
        assert_eq!(
            propagated,
            scene::composed_appearance(&world, entity).material
        );
    }
}

#[test]
fn a_material_reference_interns_to_one_id_and_back() {
    let first = scene::MaterialId::intern("materials/interned.toml");
    assert_eq!(first, scene::MaterialId::intern("materials/interned.toml"));
    assert_ne!(first, scene::MaterialId::intern("materials/other.toml"));
    assert_eq!(&*first.reference(), "materials/interned.toml");
    assert!(scene::MaterialId::intern("").is_none());
    assert_eq!(&*scene::MaterialId::NONE.reference(), "");
}

/// Godot's `Transform2D` with skew, written out independently: the x axis is
/// the rotation times the x scale, and the y axis is turned `skew` further.
fn godot_2d(angle: f32, skew: f32, sx: f32, sy: f32, at: [f32; 2]) -> glamx::Mat3 {
    glamx::Mat3::from_cols(
        glamx::Vec3::new(
            balaur_core::libm::cosf(angle) * sx,
            balaur_core::libm::sinf(angle) * sx,
            0.0,
        ),
        glamx::Vec3::new(
            -balaur_core::libm::sinf(angle + skew) * sy,
            balaur_core::libm::cosf(angle + skew) * sy,
            0.0,
        ),
        glamx::Vec3::new(at[0], at[1], 1.0),
    )
}

fn close(a: glamx::Mat3, b: glamx::Mat3) -> bool {
    a.to_cols_array()
        .iter()
        .zip(b.to_cols_array())
        .all(|(x, y)| (x - y).abs() < 1e-4)
}

// A skewed parent carries its shear into its child, as Godot's does: the
// child's world matrix is the parent's times its own, exactly.
#[test]
fn a_skewed_parent_places_its_child_by_the_full_matrix() {
    let (engine, a, b, _) = tree();
    {
        let world = engine.world();
        let mut parent = world.get::<&mut scene::Transform>(a).unwrap();
        parent.position = glamx::Vec3::new(3.0, -1.0, 0.0);
        parent.rotation = glamx::Quat::from_rotation_z(0.2);
        parent.scale = glamx::Vec3::new(2.0, 0.5, 1.0);
        parent.skew = 0.3;
        drop(parent);
        let mut child = world.get::<&mut scene::Transform>(b).unwrap();
        child.position = glamx::Vec3::new(1.0, 1.0, 0.0);
        child.rotation = glamx::Quat::from_rotation_z(0.1);
        child.skew = -0.15;
    }
    propagate_transforms(&mut engine.world_mut(), engine.root());
    let world = engine.world();
    let expected =
        godot_2d(0.2, 0.3, 2.0, 0.5, [3.0, -1.0]) * godot_2d(0.1, -0.15, 1.0, 1.0, [1.0, 1.0]);
    let got = world.get::<&scene::GlobalTransform>(b).unwrap().affine_2d();
    assert!(close(got, expected), "got {got:?}\nwanted {expected:?}");
}

/// A, B and C posed as given, `(angle, skew, scale, position)` each, and
/// synced: C's world matrix beside the product of the three Godot draws.
fn chain_2d(poses: [(f32, f32, [f32; 2], [f32; 2]); 3]) -> (glamx::Mat3, glamx::Mat3) {
    let (engine, a, b, c) = tree();
    let mut expected = glamx::Mat3::IDENTITY;
    {
        let world = engine.world();
        for (node, (angle, skew, scale, at)) in [a, b, c].into_iter().zip(poses) {
            let mut t = world.get::<&mut scene::Transform>(node).unwrap();
            t.position = glamx::Vec3::new(at[0], at[1], 0.0);
            t.rotation = glamx::Quat::from_rotation_z(angle);
            t.scale = glamx::Vec3::new(scale[0], scale[1], 1.0);
            t.skew = skew;
            expected *= godot_2d(angle, skew, scale[0], scale[1], at);
        }
    }
    propagate_transforms(&mut engine.world_mut(), engine.root());
    let got = engine
        .world()
        .get::<&scene::GlobalTransform>(c)
        .unwrap()
        .affine_2d();
    (got, expected)
}

// A rig mirrored to face the other way is its mirror image: a bone turned
// under an x scale of -1 turns the other way on screen, as Godot's does.
#[test]
fn a_mirrored_parent_places_its_turned_children_by_the_full_matrix() {
    let (got, expected) = chain_2d([
        (0.2, 0.0, [-1.0, 1.0], [1.0, -2.0]),
        (0.5, 0.0, [1.0, 1.0], [0.5, 0.25]),
        (-0.4, 0.0, [1.0, 1.0], [0.3, 0.6]),
    ]);
    assert!(close(got, expected), "got {got:?}\nwanted {expected:?}");
}

// A squashed parent shears a turned child, as Godot's does: the octopus's
// tentacles under its squashed head.
#[test]
fn a_squashed_parent_shears_its_turned_child() {
    let (got, expected) = chain_2d([
        (0.0, 0.0, [1.0, 0.4], [0.0, 0.0]),
        (0.7, 0.0, [1.0, 1.0], [1.0, 1.0]),
        (0.3, 0.0, [1.2, 0.8], [0.5, 0.0]),
    ]);
    assert!(close(got, expected), "got {got:?}\nwanted {expected:?}");
}

#[test]
fn reparenting_under_a_mirrored_parent_keeps_the_world_pose() {
    let (engine, a, b, c) = tree();
    {
        let world = engine.world();
        let mut parent = world.get::<&mut scene::Transform>(a).unwrap();
        parent.rotation = glamx::Quat::from_rotation_z(0.4);
        parent.scale = glamx::Vec3::new(-1.0, 1.0, 1.0);
        drop(parent);
        let mut child = world.get::<&mut scene::Transform>(b).unwrap();
        child.rotation = glamx::Quat::from_rotation_z(0.9);
        child.position = glamx::Vec3::new(2.0, 0.5, 0.0);
        drop(child);
        world.get::<&mut scene::Transform>(c).unwrap().rotation =
            glamx::Quat::from_rotation_z(-0.3);
    }
    propagate_transforms(&mut engine.world_mut(), engine.root());
    let before = scene::composed_global(&engine.world(), c).affine_2d();
    scene::reparent(&mut engine.world_mut(), c, a).unwrap();
    propagate_transforms(&mut engine.world_mut(), engine.root());
    let after = engine
        .world()
        .get::<&scene::GlobalTransform>(c)
        .unwrap()
        .affine_2d();
    assert!(close(before, after), "moved from {before:?}\nto {after:?}");
}

#[test]
fn reparenting_under_a_skewed_parent_keeps_the_world_pose() {
    let (engine, a, _, c) = tree();
    {
        let world = engine.world();
        let mut parent = world.get::<&mut scene::Transform>(a).unwrap();
        parent.rotation = glamx::Quat::from_rotation_z(0.4);
        parent.skew = 0.5;
        parent.scale = glamx::Vec3::new(1.5, 1.0, 1.0);
    }
    propagate_transforms(&mut engine.world_mut(), engine.root());
    let before = scene::composed_global(&engine.world(), c).affine_2d();
    scene::reparent(&mut engine.world_mut(), c, a).unwrap();
    propagate_transforms(&mut engine.world_mut(), engine.root());
    let after = engine
        .world()
        .get::<&scene::GlobalTransform>(c)
        .unwrap()
        .affine_2d();
    assert!(close(before, after), "moved from {before:?}\nto {after:?}");
}

#[test]
fn query_in_tree_order_reads_a_parent_before_its_children_and_siblings_as_they_stand() {
    struct Mark(u32);
    let (engine, a, b, c) = tree();
    let d = scene::spawn_node(&mut engine.world_mut(), "D", engine.root());
    for (at, node) in (0..).zip([d, c, a, b]) {
        engine.world_mut().insert_one(node, Mark(at)).unwrap();
    }
    let world = engine.world();
    let found = scene::query_in_tree_order::<&Mark, _>(&world, |_, mark| Some(mark.0));
    assert_eq!(found, [(a, 2), (b, 3), (c, 1), (d, 0)]);

    let picked =
        scene::query_in_tree_order::<&Mark, _>(&world, |node, _| (node != b).then_some(()));
    assert_eq!(picked, [(a, ()), (c, ()), (d, ())], "left out by the pick");
}

#[test]
fn children_first_reads_a_node_after_its_children_and_siblings_as_they_stand() {
    let (engine, a, b, c) = tree();
    let d = scene::spawn_node(&mut engine.world_mut(), "D", a);
    let e = scene::spawn_node(&mut engine.world_mut(), "E", engine.root());
    let rank = scene::tree_rank(&engine.world(), engine.root());
    let mut found = [engine.root(), e, d, a, b, c];
    found.sort_by_key(|node| rank.children_first(*node));
    assert_eq!(found, [c, b, d, a, e, engine.root()]);

    let stray = engine.world_mut().spawn(());
    assert_eq!(rank.children_first(stray), None);
}

#[test]
fn the_order_revision_moves_when_a_node_takes_another_place() {
    let (engine, a, b, _) = tree();
    let d = scene::spawn_node(&mut engine.world_mut(), "D", a);
    let at = scene::order_revision();
    scene::move_child_to(&engine.world(), a, d, 0);
    let moved = scene::order_revision();
    assert_ne!(moved, at, "moved among its siblings");
    scene::reparent(&mut engine.world_mut(), d, b).unwrap();
    assert_ne!(scene::order_revision(), moved, "given another parent");
}

#[test]
fn the_order_revision_stands_while_nodes_come_go_and_take_names() {
    let (engine, a, b, _) = tree();
    let at = scene::order_revision();
    let d = scene::spawn_node(&mut engine.world_mut(), "D", a);
    assert_eq!(scene::order_revision(), at, "spawned");
    scene::rename(&engine.world(), d, "E");
    assert_eq!(scene::order_revision(), at, "renamed");
    scene::free_node(&engine, b);
    assert_eq!(scene::order_revision(), at, "freed");
    scene::move_child_to(&engine.world(), a, d, usize::MAX);
    assert_eq!(scene::order_revision(), at, "moved to where it stands");
}
