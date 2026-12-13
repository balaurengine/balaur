//! A component property set through a node's handle is what a save writes.

use balaur_script::Value::{Bool, Str};

use super::bs::{booted, field, one_script};

const BONER_BS: &str = r#"pub class Boner { node: Node, saved: str, ran: bool }

impl Boner {
    pub fn init() {
        let bone = self.node.add_child("Bone");
        let none: any = {};
        scene::set_components([scene::ComponentWrite { node: bone, component: "bone2d", values: none }]);
        bone.bone2d.length = 3.5;
        bone.bone2d.rest_rotation = 0.25;
        self.saved = scene::to_toml(bone, nil);
        self.ran = true;
    }
}
"#;

#[test]
fn a_property_set_through_a_handle_is_what_a_save_writes() {
    let dir = one_script("Boner", BONER_BS);
    let app = booted(dir.path());
    assert_eq!(
        field(&app, "Boner", "ran"),
        Some(Bool(true)),
        "the script ran"
    );
    let Some(Str(saved)) = field(&app, "Boner", "saved") else {
        panic!("a saved scene");
    };
    assert!(saved.contains("length = 3.5"), "{saved}");
    assert!(saved.contains("rest_rotation = 0.25"), "{saved}");
}
