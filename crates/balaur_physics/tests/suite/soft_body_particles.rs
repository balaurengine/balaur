//! What a script does to a soft body's particles from one step to the next:
//! pins, targets, impulses and ties, and the per-particle rows it builds.

use crate::soft_bodies::{run, run_checked};

#[test]
fn pinning_a_free_particle_holds_it_and_unpinning_lets_it_fall() {
    run_checked(
        r#"pub class Scenario { node: Node, first: float, ticks: int }
impl Scenario {
    pub fn init() {
        let n = self.node;
        scene::set_components([scene::ComponentWrite { node: n, component: "soft_rope3d", values: { "particle_count": 8 } }]); scene::set_components([scene::ComponentWrite { node: n, component: "softbody3d", values: { "kind": physics3d::SOFT_ROPE } }]);
        n.softbody3d.pin_particle(0);
        self.first = n.softbody3d.particle(0).position.y;
    }

    pub fn fixed_update(dt: float) {
        self.ticks += 1;
        let n = self.node;
        if self.ticks == 4 {
            if math::abs(n.softbody3d.particle(0).position.y - self.first) >= 0.001 { log::error("the pinned particle fell"); }
            if n.softbody3d.particle(7).position.y >= self.first { log::error("the free end did not fall"); }
            n.softbody3d.unpin_particle(0);
        }
        if self.ticks == 10 {
            if n.softbody3d.particle(0).position.y >= self.first - 0.001 { log::error("the released particle stayed put"); }
            log::error("checked: held and let go");
        }
    }
}
"#,
        12,
        "checked: held and let go",
    );
}

#[test]
fn a_held_particle_is_dragged_to_its_target() {
    run_checked(
        r#"pub class Scenario { node: Node, ticks: int }
impl Scenario {
    pub fn init() {
        let n = self.node;
        scene::set_components([scene::ComponentWrite { node: n, component: "soft_rope3d", values: { "particle_count": 8 } }]); scene::set_components([scene::ComponentWrite { node: n, component: "softbody3d", values: { "kind": physics3d::SOFT_ROPE, "pinned_particles": [0] } }]);
        n.softbody3d.set_particle_target(0, vec3(2.0, 1.0, 0.0));
    }

    pub fn fixed_update(dt: float) {
        self.ticks += 1;
        if self.ticks == 3 {
            let at = self.node.softbody3d.particle(0).position;
            if !(math::abs(at.x - 2.0) < 0.01 && math::abs(at.y - 1.0) < 0.01) { log::error("the held particle did not move to its target"); }
            log::error("checked: dragged");
        }
    }
}
"#,
        5,
        "checked: dragged",
    );
}

#[test]
fn an_impulse_kicks_the_body_and_the_edges_report_their_stress() {
    run_checked(
        r#"pub class Scenario { node: Node, first: float, ticks: int }
impl Scenario {
    pub fn init() {
        let n = self.node;
        scene::set_components([scene::ComponentWrite { node: n, component: "soft_rope3d", values: { "particle_count": 8 } }]); scene::set_components([scene::ComponentWrite { node: n, component: "softbody3d", values: { "kind": physics3d::SOFT_ROPE, "pinned_particles": [0] } }]);
        n.softbody3d.apply_impulse(vec3(0.0, 20.0, 0.0));
        self.first = n.softbody3d.particle(7).position.y;
    }

    pub fn fixed_update(dt: float) {
        self.ticks += 1;
        let n = self.node;
        if self.ticks == 2 {
            if n.softbody3d.particle(7).position.y <= self.first { log::error("the kick did not lift the free end"); }
            if n.softbody3d.particle(7).velocity.y <= 0.0 { log::error("and it is not moving up"); }
            let edges = n.softbody3d.edges();
            if !(edges.len() > 0 && edges.len() == n.softbody3d.stress().len()) { log::error("the edges and their stress do not line up"); }
            if edges[0].len() != 2 { log::error("an edge is two particle indices"); }
            log::error("checked: kicked");
        }
    }
}
"#,
        4,
        "checked: kicked",
    );
}

#[test]
fn a_particle_tied_to_a_body_hangs_from_it() {
    run_checked(
        r#"pub class Scenario { node: Node, hook: Node, ticks: int, first: float }
impl Scenario {
    pub fn init() {
        let hook = self.node.add_child("Hook");
        scene::set_components([scene::ComponentWrite { node: hook, component: "transform", values: { "position": [0.0, 0.0, 0.0] } }]);
        scene::set_components([scene::ComponentWrite { node: hook, component: "body3d", values: { "kind": physics3d::BODY_STATIC } }]);
        scene::set_components([scene::ComponentWrite { node: self.node, component: "soft_rope3d", values: { "particle_count": 8 } }]); scene::set_components([scene::ComponentWrite { node: self.node, component: "softbody3d", values: { "kind": physics3d::SOFT_ROPE } }]);
        self.hook = hook;
        self.first = self.node.softbody3d.particle(0).position.y;
    }

    pub fn fixed_update(dt: float) {
        self.ticks += 1;
        let n = self.node;
        if self.ticks == 1 {
            n.softbody3d.attach_particle(0, self.hook);
        }
        if self.ticks == 20 {
            if n.softbody3d.particle(0).position.y <= self.first - 0.2 { log::error("the tied particle fell away from the body"); }
            if !n.softbody3d.detach_particle(0) { log::error("the particle was not attached"); }
            log::error("checked: tied");
        }
    }
}
"#,
        22,
        "checked: tied",
    );
}

#[test]
fn the_2d_body_takes_the_same_calls() {
    run_checked(
        r#"pub class Scenario { node: Node, ticks: int }
impl Scenario {
    pub fn init() {
        let blob = self.node.get_node("Blob2d");
        scene::set_components([scene::ComponentWrite { node: blob, component: "soft_rope2d", values: { "particle_count": 6 } }]); scene::set_components([scene::ComponentWrite { node: blob, component: "softbody2d", values: { "kind": physics2d::SOFT_ROPE } }]);
        blob.softbody2d.pin_particle(0);
        blob.softbody2d.apply_radial_impulse(vec2(0.0, 0.0), 5.0, 0.0);
    }

    pub fn fixed_update(dt: float) {
        self.ticks += 1;
        if self.ticks == 2 {
            let blob = self.node.get_node("Blob2d");
            if blob.softbody2d.edges().len() != blob.softbody2d.stress().len() { log::error("the edges and their stress do not line up"); }
            if blob.softbody2d.is_sleeping() { log::error("a body just struck is asleep"); }
            let held = blob.softbody2d.particle(0);
            if !held.pinned { log::error("the pinned particle reads free"); }
            if held.position.x != blob.softbody2d.particle(0).position.x { log::error("the particle's row is elsewhere"); }
            log::error("checked: 2d");
        }
    }
}
"#,
        4,
        "checked: 2d",
    );
}

#[test]
fn per_particle_and_per_edge_rows_build_and_name_what_they_cannot() {
    run_checked(
        r#"pub class Scenario { node: Node }
impl Scenario {
    pub fn init() {
        scene::set_components([scene::ComponentWrite { node: self.node, component: "soft_rope3d", values: { "particle_count": 4 } }]);
        scene::set_components([scene::ComponentWrite { node: self.node, component: "softbody3d", values: {
            "kind": physics3d::SOFT_ROPE,
            "masses": [1.0, 1.0, 1.0, 50.0],
            "tear_resistance": [{ "a": 1, "b": 2, "resistance": 0.2 }],
            "edge_springs": [{ "a": 0, "b": 1, "frequency": 90.0, "damping": 1.0 }],
        } }]);
        if self.node.softbody3d.particle_count() != 4 { log::error("the rows changed the layout"); }
        log::error("checked: rows built");
    }
}
"#,
        1,
        "checked: rows built",
    );
    let short = run(r#"pub class Scenario { node: Node }
impl Scenario {
    pub fn init() {
        scene::set_components([scene::ComponentWrite { node: self.node, component: "soft_rope3d", values: { "particle_count": 4 } }]); scene::set_components([scene::ComponentWrite { node: self.node, component: "softbody3d", values: { "kind": physics3d::SOFT_ROPE, "masses": [1.0, 2.0] } }]);
    }
}
"#);
    assert!(short.iter().any(|e| e.contains("masses")), "{short:#?}");
    let stray = run(r#"pub class Scenario { node: Node }
impl Scenario {
    pub fn init() {
        scene::set_components([scene::ComponentWrite { node: self.node, component: "soft_rope3d", values: { "particle_count": 4 } }]); scene::set_components([scene::ComponentWrite { node: self.node, component: "softbody3d", values: { "kind": physics3d::SOFT_ROPE, "tear_resistance": [{ "a": 0, "b": 3, "resistance": 0.5 }] } }]);
    }
}
"#);
    assert!(
        stray
            .iter()
            .any(|e| e.contains("no edge joins particles 0 and 3")),
        "{stray:#?}"
    );
}
