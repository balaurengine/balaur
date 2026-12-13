//! `settings::merge`, `load` and `save`: settings from a table and a file.

use balaur_script::Value::{Bool, Num};

use super::bs::{booted, field, one_script};

const KEEPER_BS: &str = r##"pub class Keeper { node: Node, merged: float, loaded: bool, missing: bool, reloaded: float, ran: bool }

impl Keeper {
    pub fn init() {
        settings::define("game/volume", { "type": "float", "default": 1.0 });
        settings::merge({ "game": { "volume": 0.25 } });
        self.merged = settings::get("game/volume").as_float();
        fs::write("prefs.toml", "# mine\n[game]\nvolume = 0.75\n");
        self.loaded = settings::load("prefs.toml");
        self.missing = settings::load("none.toml");
        settings::set("game/volume", 0.5);
        settings::save("project", "prefs.toml");
        settings::set("game/volume", 0.0);
        settings::load("prefs.toml");
        self.reloaded = settings::get("game/volume").as_float();
        self.ran = true;
    }
}
"##;

#[test]
fn settings_merge_a_table_and_load_and_save_a_file_keeping_its_comments() {
    let dir = one_script("Keeper", KEEPER_BS);
    let app = booted(dir.path());
    assert_eq!(
        field(&app, "Keeper", "ran"),
        Some(Bool(true)),
        "the script ran"
    );
    assert_eq!(field(&app, "Keeper", "merged"), Some(Num(0.25)));
    assert_eq!(field(&app, "Keeper", "loaded"), Some(Bool(true)));
    assert_eq!(field(&app, "Keeper", "missing"), Some(Bool(false)));
    assert_eq!(field(&app, "Keeper", "reloaded"), Some(Num(0.5)));
    let saved = std::fs::read_to_string(dir.path().join("prefs.toml")).unwrap();
    assert!(saved.starts_with("# mine\n[game]\nvolume = 0.5"), "{saved}");
}
