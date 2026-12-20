//! `[export] runtime`: which runtime a target puts the game on, and the games
//! a one-world runtime refuses.

use balaur::packs::{NamedPacks, PackConfig};
use balaur_export::{ExportConfig, Options, seal};

fn project(manifest: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("project.toml"),
        format!("[application]\nname = \"t\"\n\n{manifest}"),
    )
    .unwrap();
    dir
}

fn export_for(dir: &std::path::Path, target: &str) -> anyhow::Result<()> {
    balaur_export::export(&Options {
        path: dir.to_path_buf(),
        output: Some(dir.join("game")),
        target: Some(target.into()),
        runtime_roots: vec![dir.join("runtimes")],
        ..Options::default()
    })
}

fn install(dir: &std::path::Path, runtime: &str) {
    std::fs::create_dir_all(dir.join("runtimes")).unwrap();
    std::fs::write(dir.join("runtimes").join(runtime), b"a runtime").unwrap();
}

#[test]
fn a_target_goes_on_the_runtime_the_project_names() {
    let dir = project("[export]\nruntime = \"2d\"\n");
    install(dir.path(), "balaur-runtime-linux-x64");
    let missing = format!("{:#}", export_for(dir.path(), "linux-x64").unwrap_err());
    assert!(missing.contains("linux-x64-2d"), "{missing}");

    install(dir.path(), "balaur-runtime-linux-x64-2d");
    export_for(dir.path(), "linux-x64").unwrap();
    assert!(
        std::fs::read(dir.path().join("game"))
            .unwrap()
            .starts_with(b"a runtime")
    );
}

#[test]
fn a_server_keeps_its_own_runtime() {
    let dir = project("[export]\nruntime = \"3d\"\n");
    install(dir.path(), "balaur-runtime-linux-x64-server");
    export_for(dir.path(), "linux-x64-server").unwrap();
}

#[test]
fn a_target_override_picks_a_runtime_for_that_target_alone() {
    let dir = project("[export]\nruntime = \"2d\"\n\n[override.web.export]\nruntime = \"3d\"\n");
    assert_eq!(
        balaur_export::runtime_of(
            dir.path(),
            "web",
            &balaur_export::SmallestRuntime::default()
        )
        .unwrap(),
        "web-3d"
    );
    assert_eq!(
        balaur_export::runtime_of(
            dir.path(),
            "android",
            &balaur_export::SmallestRuntime::default()
        )
        .unwrap(),
        "android-2d"
    );
    assert_eq!(
        balaur_export::runtime_of(
            dir.path(),
            "linux-x64-server",
            &balaur_export::SmallestRuntime::default()
        )
        .unwrap(),
        "linux-x64-server"
    );
}

#[test]
fn a_one_world_runtime_named_as_a_target_points_at_the_setting() {
    let dir = project("");
    let why = format!("{:#}", export_for(dir.path(), "web-2d").unwrap_err());
    assert!(why.contains("runtime = \"2d\""), "{why}");
}

#[test]
fn a_bare_runtime_named_as_a_target_points_at_the_setting() {
    let dir = project("");
    let why = format!("{:#}", export_for(dir.path(), "web-bare").unwrap_err());
    assert!(why.contains("runtime = \"bare\""), "{why}");
}

#[test]
fn a_bare_runtime_refuses_a_game_with_a_body() {
    let dir = project("[export]\nruntime = \"bare\"\n");
    install(dir.path(), "balaur-runtime-linux-x64-bare");
    std::fs::create_dir(dir.path().join("scenes")).unwrap();
    std::fs::write(
        dir.path().join("scenes/main.toml"),
        "[[nodes]]\nid = \"n\"\nname = \"Ball\"\n\n[nodes.body2d]\nkind = \"dynamic\"\n",
    )
    .unwrap();
    let why = format!("{:#}", export_for(dir.path(), "linux-x64").unwrap_err());
    assert!(why.contains("node \"Ball\" has body2d"), "{why}");
    assert!(!dir.path().join("game").exists());
}

#[test]
fn a_game_with_no_physics_exports_onto_the_bare_runtime() {
    let dir = project("");
    install(dir.path(), "balaur-runtime-linux-x64-bare");
    export_for(dir.path(), "linux-x64").unwrap();
    assert!(
        std::fs::read(dir.path().join("game"))
            .unwrap()
            .starts_with(b"a runtime")
    );
}

#[test]
fn a_2d_runtime_refuses_a_game_with_a_3d_body() {
    let dir = project("[export]\nruntime = \"2d\"\n");
    install(dir.path(), "balaur-runtime-linux-x64-2d");
    std::fs::create_dir(dir.path().join("scenes")).unwrap();
    std::fs::write(
        dir.path().join("scenes/main.toml"),
        "[[nodes]]\nid = \"n\"\nname = \"Crate\"\n\n[nodes.body3d]\nkind = \"dynamic\"\n",
    )
    .unwrap();
    let why = format!("{:#}", export_for(dir.path(), "linux-x64").unwrap_err());
    assert!(why.contains("node \"Crate\" has body3d"), "{why}");
    assert!(!dir.path().join("game").exists());
}

#[test]
fn a_game_goes_on_the_smallest_runtime_it_fits() {
    let with_scene = |nodes: &str| {
        let dir = project("");
        std::fs::write(dir.path().join("main.toml"), nodes).unwrap();
        dir
    };
    let runtime = |dir: &tempfile::TempDir| {
        balaur_export::runtime_of(
            dir.path(),
            "web",
            &balaur_export::SmallestRuntime::default(),
        )
        .unwrap()
    };
    assert_eq!(runtime(&with_scene("")), "web-bare", "no physics at all");
    let flat = "[[nodes]]\nid = \"a\"\nname = \"A\"\n[nodes.body2d]\nkind = \"dynamic\"\n";
    assert_eq!(runtime(&with_scene(flat)), "web-2d");
    let deep = "[[nodes]]\nid = \"b\"\nname = \"B\"\n[nodes.body3d]\nkind = \"dynamic\"\n";
    assert_eq!(runtime(&with_scene(deep)), "web-3d");
    assert_eq!(runtime(&with_scene(&format!("{flat}{deep}"))), "web");
    let named = project("[export]\nruntime = \"full\"\n");
    assert_eq!(runtime(&named), "web", "a project may still name one");
}

#[test]
fn sealed_export_generates_one_key_and_requires_its_template() {
    let dir = project("[export]\nseal = true\npack_key = 'private.bin'\n");
    let output = dir.path().join("game.bpak");
    let opts = Options {
        path: dir.path().into(),
        output: Some(output.clone()),
        ..Options::default()
    };
    balaur_export::export(&opts).unwrap();
    let first = std::fs::read(&output).unwrap();
    let key_text = std::fs::read_to_string(dir.path().join("private.bin")).unwrap();
    let key = balaur::pack::seal::parse_key(&key_text).unwrap();
    let pack = balaur::Pack::decode_sealed(&first, &key).unwrap();
    assert!(!pack.assets.contains_key("private.bin"));
    assert!(
        std::fs::read_to_string(dir.path().join(".gitignore"))
            .unwrap()
            .lines()
            .any(|line| line == "/private.bin")
    );
    balaur_export::export(&opts).unwrap();
    assert_eq!(std::fs::read(&output).unwrap(), first);
    install(dir.path(), "balaur-runtime-linux-x64");
    let error = export_for(dir.path(), "linux-x64").unwrap_err();
    assert!(
        error.to_string().contains("no matching project pack key"),
        "{error:#}"
    );
    assert!(!dir.path().join("game").exists());
}

#[test]
fn a_sealed_export_keeps_a_plain_pack_plain_and_tells_both_from_another_export() {
    fn built(key: &balaur::pack::seal::Key, asset: u8) -> (NamedPacks, seal::Pieces) {
        let mut pack = balaur::Pack::default();
        for name in ["plain.bin", "secret.bin"] {
            pack.assets.insert(format!("data/{name}"), vec![asset]);
        }
        let packs = [("plain", Some(false)), ("secret", None)].map(|(name, seal)| {
            let files = vec![format!("data/{name}.*")];
            let config = PackConfig {
                files,
                seal,
                ..PackConfig::default()
            };
            (name.to_string(), config)
        });
        let config = ExportConfig {
            seal: true,
            packs: packs.into(),
            ..ExportConfig::default()
        };
        let pieces = seal::pieces(&mut pack, &config, "game.bpak", Some(key)).unwrap();
        let default = balaur::Pack::decode_sealed(&pieces.default, key).unwrap();
        (NamedPacks::of(&default).unwrap(), pieces)
    }

    let key = [39; 64];
    let (list, pieces) = built(&key, 1);
    let [plain, secret] = list.packs.as_slice() else {
        panic!("two packs, not {list:?}");
    };
    assert!(!plain.sealed && secret.sealed);
    assert_eq!(pieces.named[0].0, "game.bpak.plain");
    let open = balaur::Pack::decode(&pieces.named[0].1).unwrap();
    assert_eq!(open.digest(), plain.digest);
    assert!(balaur::Pack::decode(&pieces.named[1].1).is_err());
    let source: balaur::PackBytes = std::sync::Arc::new(pieces.named[1].1.clone());
    let closed = balaur::Pack::decode_sealed_in_place(&source, &key).unwrap();
    assert_eq!(closed.digest(), secret.digest);

    let (again, same) = built(&key, 1);
    assert_eq!((again, &same.default), (list.clone(), &pieces.default));
    let (other, _) = built(&key, 2);
    for (one, two) in list.packs.iter().zip(&other.packs) {
        assert_ne!(one.digest, two.digest);
    }
}
