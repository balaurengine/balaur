//! What an export can say about a pack: the bytes it weighs by section, and
//! the files nothing in it names. A file a scene still names must never be
//! reported, or `strip` ships a game missing its art.

use std::collections::BTreeMap;

use balaur_core::Pack;
use balaur_core::packs::{Load, PackConfig};
use balaur_project::packing::split;

/// A pack with a scene naming one texture and a second texture nothing names.
fn two_textures() -> Pack {
    let mut pack = Pack {
        manifest: "[application]\nname = \"p\"\n".to_string(),
        ..Pack::default()
    };
    pack.scenes.insert(
        "main.toml".to_string(),
        "[[nodes]]\nid = \"hero\"\ntexture = \"art/hero.png\"\n".to_string(),
    );
    pack.assets.insert("art/hero.png".to_string(), vec![1; 64]);
    pack.assets.insert("art/spare.png".to_string(), vec![2; 32]);
    pack
}

#[test]
fn a_texture_a_scene_names_is_not_reported_as_unreferenced() {
    assert!(
        !balaur_project::packing::unreferenced(&two_textures(), &[])
            .contains(&"art/hero.png".to_string())
    );
}

#[test]
fn an_asset_no_scene_names_is_reported_as_unreferenced() {
    assert_eq!(
        balaur_project::packing::unreferenced(&two_textures(), &[]),
        vec!["art/spare.png"]
    );
}

#[test]
fn stripping_removes_exactly_what_the_report_named() {
    let mut pack = two_textures();
    let report = balaur_project::packing::report(&pack);
    assert_eq!(
        balaur_project::packing::strip(&mut pack, &[]),
        report.unreferenced
    );
    assert!(pack.assets.contains_key("art/hero.png"));
    assert!(!pack.assets.contains_key("art/spare.png"));
    assert!(balaur_project::packing::unreferenced(&pack, &[]).is_empty());
}

#[test]
fn a_keep_glob_protects_an_asset_nothing_names() {
    let mut pack = two_textures();
    pack.assets
        .insert("sfx/deep/step.wav".to_string(), vec![3; 16]);
    let keep = vec!["sfx/**".to_string(), "art/sp*.png".to_string()];
    assert!(balaur_project::packing::unreferenced(&pack, &keep).is_empty());
    assert_eq!(
        balaur_project::packing::strip(&mut pack, &keep),
        Vec::<String>::new()
    );
    assert_eq!(
        balaur_project::packing::unreferenced(&pack, &["art/**".to_string()]),
        vec!["sfx/deep/step.wav"]
    );
}

#[test]
fn a_path_in_a_script_literal_counts_as_a_reference() {
    let mut pack = two_textures();
    pack.scripts.insert(
        "player.bs".to_string(),
        b"pub class Player { node: Node }\nimpl Player { pub fn init() { self.node.sprite.texture = \"art/spare.png\"; } }"
            .to_vec(),
    );
    assert!(balaur_project::packing::unreferenced(&pack, &[]).is_empty());
}

// The window shows the icon while the game runs, from the pack.
#[test]
fn a_picture_the_manifest_names_survives_a_strip() {
    let mut pack = two_textures();
    pack.manifest = "[application]\nname = \"p\"\nicon = \"art/spare.png\"\n".to_string();
    assert!(balaur_project::packing::strip(&mut pack, &[]).is_empty());
    assert!(pack.assets.contains_key("art/spare.png"));
}

#[test]
fn a_script_that_is_bytecode_leaves_the_walk_alone() {
    let mut pack = two_textures();
    pack.scripts
        .insert("player.bs".to_string(), vec![0xff, 0xfe, 0x00, 0x01]);
    assert_eq!(
        balaur_project::packing::unreferenced(&pack, &[]),
        vec!["art/spare.png"]
    );
}

#[test]
fn a_compiled_script_names_what_its_source_spelled() {
    let mut pack = two_textures();
    pack.scripts
        .insert("player.bs".to_string(), vec![0xff, 0xfe, 0x00, 0x01]);
    pack.script_paths.insert("art/spare.png".to_string());
    assert!(balaur_project::packing::unreferenced(&pack, &[]).is_empty());
}

#[test]
fn a_directory_a_scene_names_covers_the_files_under_it() {
    let mut pack = two_textures();
    pack.scenes.insert(
        "sounds.toml".to_string(),
        "[bank]\nfolder = \"sfx\"\n".to_string(),
    );
    pack.assets.insert("sfx/step.wav".to_string(), vec![3; 16]);
    assert_eq!(
        balaur_project::packing::unreferenced(&pack, &[]),
        vec!["art/spare.png"]
    );
}

#[test]
fn a_reference_with_an_entry_still_names_its_file() {
    let mut pack = two_textures();
    pack.scenes.insert(
        "clip.toml".to_string(),
        "[clip]\nsource = \"art/spare.png#run\"\n".to_string(),
    );
    assert!(balaur_project::packing::unreferenced(&pack, &[]).is_empty());
}

#[test]
fn an_id_reference_resolves_through_the_asset_index() {
    let mut pack = two_textures();
    pack.scenes.insert(
        "assets/index.toml".to_string(),
        "abc123 = \"art/spare.png\"\n".to_string(),
    );
    assert_eq!(
        balaur_project::packing::unreferenced(&pack, &[]),
        vec!["art/spare.png"],
        "the index alone is a map, not a reference"
    );
    pack.scenes.insert(
        "props.toml".to_string(),
        "[node]\ntexture = \"id://abc123\"\n".to_string(),
    );
    assert!(balaur_project::packing::unreferenced(&pack, &[]).is_empty());
}

#[test]
fn a_bitmap_fonts_page_counts_as_referenced() {
    let mut pack = two_textures();
    pack.scenes.insert(
        "label.toml".to_string(),
        "[text]\nfont = \"fonts/pixel.fnt\"\n".to_string(),
    );
    pack.assets.insert(
        "fonts/pixel.fnt".to_string(),
        b"info face=\"pixel\" size=16\npage id=0 file=\"pixel_0.png\"\nchar id=65 x=0\n".to_vec(),
    );
    pack.assets
        .insert("fonts/pixel_0.png".to_string(), vec![4; 48]);
    assert_eq!(
        balaur_project::packing::unreferenced(&pack, &[]),
        vec!["art/spare.png"]
    );
}

#[test]
fn a_fnt_descriptor_is_an_extension_a_pack_ships() {
    assert!(balaur_project::packing::ASSET_EXTENSIONS.contains(&"fnt"));
}

#[test]
fn the_reports_section_bytes_add_up_to_the_encoded_pack() {
    let mut pack = two_textures();
    pack.scripts.insert("player.bs".to_string(), vec![7; 100]);
    let report = balaur_project::packing::report(&pack);
    assert_eq!(report.total, pack.encode().len());
    assert_eq!(
        report.sections.iter().map(|s| s.bytes).sum::<usize>(),
        report.total
    );
    assert_eq!(report.sections.len(), 5);
}

#[test]
fn the_report_counts_assets_by_extension_and_names_the_heaviest() {
    let mut pack = two_textures();
    pack.assets
        .insert("sfx/step.wav".to_string(), vec![3; 1000]);
    let report = balaur_project::packing::report(&pack);
    let png = report
        .extensions
        .iter()
        .find(|e| e.extension == "png")
        .expect("two png assets were packed");
    assert_eq!((png.entries, png.bytes), (2, 96));
    assert_eq!(report.extensions[0].extension, "wav");
    assert_eq!(report.largest[0].key, "sfx/step.wav");
    assert_eq!(report.unreferenced_bytes, 32 + 1000);
}

#[test]
fn the_reports_display_names_every_section_and_the_unreferenced_count() {
    let printed = balaur_project::packing::report(&two_textures()).to_string();
    for expected in [
        "manifest",
        "scenes",
        "scripts",
        "assets",
        "api",
        "png",
        "art/hero.png",
    ] {
        assert!(
            printed.contains(expected),
            "{expected} missing from\n{printed}"
        );
    }
    assert!(printed.contains("1 file nothing references, 32 B"));
}

// The UI finds faces by listing `fonts/`, so no scene names one and a strip
// that trusted references alone would take a project's text away.
#[test]
fn a_font_is_never_unreferenced_though_nothing_names_it() {
    let mut pack = Pack {
        manifest: "[application]\nname = \"fixture\"\nmain_scene = \"scenes/main.toml\"\n".into(),
        ..Pack::default()
    };
    pack.scenes
        .insert("scenes/main.toml".into(), "nodes = []\n".into());
    pack.assets
        .insert("fonts/ui-Regular.ttf".into(), vec![1, 2, 3]);
    pack.assets.insert("art/unused.png".into(), vec![4, 5, 6]);
    assert_eq!(
        balaur_project::packing::unreferenced(&pack, &[]),
        vec!["art/unused.png".to_string()]
    );
}

/// [`two_textures`], with a second scene that names the spare texture.
fn with_a_later_scene() -> Pack {
    let mut pack = two_textures();
    pack.scenes.insert(
        "levels/two.toml".to_string(),
        "[[nodes]]\nid = \"far\"\ntexture = \"art/spare.png\"\n".to_string(),
    );
    pack
}

/// `[export.packs]` with the one pack `far`.
fn one_pack(config: PackConfig) -> BTreeMap<String, PackConfig> {
    [("far".to_string(), config)].into()
}

fn levels() -> PackConfig {
    PackConfig {
        scenes: vec!["levels/*".into()],
        load: Load::Background,
        ..PackConfig::default()
    }
}

#[test]
fn a_pack_of_scenes_takes_what_they_alone_name() {
    let mut pack = with_a_later_scene();
    let named = split(&mut pack, &one_pack(levels()), "game.bpak").unwrap();
    let [far] = named.as_slice() else {
        panic!("one pack, not {named:?}");
    };
    assert_eq!(
        far.pack.assets.keys().collect::<Vec<_>>(),
        ["art/spare.png"]
    );
    assert!(pack.assets.contains_key("art/hero.png"));
    assert_eq!(far.listed.file, "game.bpak.far");
    assert_eq!(far.listed.scenes, ["levels/two.toml".to_string()].into());
    assert_eq!(far.listed.holds, ["art/spare.png"]);
}

#[test]
fn an_asset_another_scene_names_stays_in_the_default_pack() {
    let mut pack = with_a_later_scene();
    pack.scenes.insert(
        "levels/two.toml".to_string(),
        "[[nodes]]\nid = \"far\"\ntexture = \"art/hero.png\"\n".to_string(),
    );
    let named = split(&mut pack, &one_pack(levels()), "game.bpak").unwrap();
    assert!(named.is_empty());
    assert!(pack.assets.contains_key("art/hero.png"));
}

#[test]
fn a_pack_of_files_takes_them_whoever_names_them_and_every_such_scene_waits() {
    let mut pack = with_a_later_scene();
    pack.scenes.insert(
        "levels/three.toml".to_string(),
        "[[nodes]]\nid = \"a\"\ninstance = \"levels/two.toml\"\n".to_string(),
    );
    pack.scenes.insert(
        "menu.toml".to_string(),
        "[[nodes]]\nid = \"b\"\ngoes_to = \"levels/two.toml\"\n".to_string(),
    );
    pack.scenes.insert(
        "levels/both.toml".to_string(),
        "[[nodes]]\nid = \"c\"\ngoes_to = \"levels/two.toml\"\n\
         [[nodes]]\nid = \"d\"\ninstance = \"levels/two.toml\"\n"
            .to_string(),
    );
    let files = PackConfig {
        files: vec!["art/spare.*".into()],
        load: Load::Request,
        ..PackConfig::default()
    };
    let named = split(&mut pack, &one_pack(files), "tide.bpak").unwrap();
    assert!(!pack.assets.contains_key("art/spare.png"));
    assert_eq!(named[0].listed.file, "tide.bpak.far");
    assert_eq!(
        named[0].listed.scenes,
        ["levels/two.toml", "levels/three.toml", "levels/both.toml"]
            .map(String::from)
            .into(),
        "the scene, and those that instance it, but not the one that only goes to it"
    );
}

#[test]
fn what_two_packs_scenes_share_goes_where_one_lists_it_and_both_wait_for_it() {
    let mut pack = with_a_later_scene();
    pack.scenes.insert(
        "caves/one.toml".to_string(),
        "[[nodes]]\nid = \"cave\"\ntexture = \"art/spare.png\"\n".to_string(),
    );
    let caves = PackConfig {
        scenes: vec!["caves/*".into()],
        ..levels()
    };
    let mut packs = one_pack(levels());
    packs.insert("caves".into(), caves);
    let why = split(&mut pack.clone(), &packs, "g")
        .unwrap_err()
        .to_string();
    assert!(
        why.contains("art/spare.png") && why.contains("`files`"),
        "{why}"
    );
    if let Some(far) = packs.get_mut("far") {
        far.files.push("art/spare.png".into());
    }
    let named = split(&mut pack, &packs, "g").unwrap();
    let [far] = named.as_slice() else {
        panic!("one pack, not {named:?}");
    };
    assert_eq!(
        far.listed.scenes,
        ["caves/one.toml", "levels/two.toml"]
            .map(String::from)
            .into()
    );
}

#[test]
fn a_split_refuses_two_owners_and_a_start_without_its_assets() {
    let files = |glob: &str, load| PackConfig {
        files: vec![glob.into()],
        load,
        ..PackConfig::default()
    };
    let two = [
        ("near".to_string(), files("art/*", Load::Start)),
        ("far".to_string(), files("art/spare.png", Load::Start)),
    ]
    .into();
    let why = split(&mut with_a_later_scene(), &two, "g")
        .unwrap_err()
        .to_string();
    assert!(
        ["art/spare.png", "near", "far"]
            .iter()
            .all(|w| why.contains(w)),
        "{why}"
    );
    let mut pack = with_a_later_scene();
    pack.manifest = "[application]\nname = \"t\"\nmain_scene = \"levels/two.toml\"\n".to_string();
    let why = split(&mut pack, &one_pack(levels()), "g")
        .unwrap_err()
        .to_string();
    assert!(
        why.contains("levels/two.toml") && why.contains("far"),
        "{why}"
    );
}

#[test]
fn print_a_real_report() {
    use balaur_core::pack::Pack;
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut pack = Pack {
        manifest: std::fs::read_to_string(root.join("editor/project.toml")).unwrap(),
        ..Pack::default()
    };
    for (rel, p) in files_under(&root.join("editor"), "scripts") {
        pack.scripts.insert(rel, std::fs::read(&p).unwrap());
    }
    for (rel, p) in files_under(&root.join("editor"), "scenes") {
        pack.scenes
            .insert(rel, std::fs::read_to_string(&p).unwrap());
    }
    for (dir, prefix) in [("editor/fonts", "fonts"), ("editor/assets", "assets")] {
        for entry in std::fs::read_dir(root.join(dir)).unwrap() {
            let p = entry.unwrap().path();
            let name = format!("{prefix}/{}", p.file_name().unwrap().to_string_lossy());
            pack.assets.insert(name, std::fs::read(&p).unwrap());
        }
    }
    println!(
        "----8<----\n{}\n---->8----",
        balaur_project::packing::report(&pack)
    );
}

/// Every file under `base/dir`, at any depth, by its path from `base`: the
/// editor keeps a panel's scene and script a folder down. A dotfile is the
/// file manager's, not the project's.
fn files_under(base: &std::path::Path, dir: &str) -> Vec<(String, std::path::PathBuf)> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(base.join(dir)).unwrap() {
        let p = entry.unwrap().path();
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let rel = format!("{dir}/{name}");
        if p.is_dir() {
            out.extend(files_under(base, &rel));
        } else {
            out.push((rel, p));
        }
    }
    out
}
