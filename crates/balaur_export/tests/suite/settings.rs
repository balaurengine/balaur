//! `--set` and `--scene`: one export's manifest over the project's.

use balaur_export::Options;

#[test]
fn an_export_carries_its_own_settings_and_scene_and_leaves_the_project_alone() {
    let dir = tempfile::tempdir().unwrap();
    let manifest = "[application]\nname = \"t\"\nmain_scene = \"main.toml\"\n\n[gamend]\nurl = \"https://gamend.org\"\n";
    std::fs::write(dir.path().join("project.toml"), manifest).unwrap();
    std::fs::write(dir.path().join("main.toml"), "").unwrap();
    std::fs::write(dir.path().join("map.toml"), "").unwrap();
    let out = dir.path().join("game.bpak");
    balaur_export::export(&Options {
        path: dir.path().to_path_buf(),
        output: Some(out.clone()),
        settings: vec![
            balaur_export::parse_setting("gamend/url=http://localhost:4020").unwrap(),
            balaur_export::parse_setting("window/width=480").unwrap(),
        ],
        scene: Some("map.toml".into()),
        ..Options::default()
    })
    .unwrap();
    let pack = balaur::Pack::decode(&std::fs::read(&out).unwrap()).unwrap();
    let shipped: toml::Table = toml::from_str(&pack.manifest).unwrap();
    assert_eq!(
        shipped["gamend"]["url"].as_str(),
        Some("http://localhost:4020")
    );
    assert_eq!(shipped["window"]["width"].as_integer(), Some(480));
    assert_eq!(
        shipped["application"]["main_scene"].as_str(),
        Some("map.toml")
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("project.toml")).unwrap(),
        manifest
    );
}

#[test]
fn a_setting_is_a_path_and_a_value() {
    let read = |text: &str| balaur_export::parse_setting(text).map_err(|e| e.to_string());
    assert_eq!(
        read("gamend/url=http://x:1/a=b").unwrap(),
        (
            "gamend/url".into(),
            toml::Value::String("http://x:1/a=b".into())
        )
    );
    assert_eq!(
        read("check/strict=true").unwrap().1,
        toml::Value::Boolean(true)
    );
    assert_eq!(
        read("a/b=\"3\"").unwrap().1,
        toml::Value::String("3".into())
    );
    assert!(read("gamend/url").is_err());
    assert!(read("gamend//url=x").is_err());
}
