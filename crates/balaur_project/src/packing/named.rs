//! Cutting a pack into the default one and the ones `[export.packs]` names.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Result, anyhow, ensure};
use balaur_core::assets::INDEX_PATH;
use balaur_core::packs::{Load, NamedPack, PackConfig};
use balaur_core::{Pack, ignore};

use super::{
    LOADED_WHOLE, by_id, extension_of, id_index, insert_reference, is_referenced, references,
};
use crate::vocabulary::words;

const INSTANCE: &str = "instance";
const NODES: &str = "nodes";

/// One pack an export cut out of the default one.
#[derive(Debug)]
pub struct Named {
    /// Its assets, and nothing else.
    pub pack: Pack,
    /// What the default pack says of it, less the digest its encoding has.
    pub listed: NamedPack,
}

/// Move what each of `packs` claims out of `pack`, the default one, whose
/// file is called `default`. Scripts, scenes, the manifest and the engine's
/// own entries stay in it. A pack nothing matches is a warning, and is left
/// out of the answer.
///
/// # Errors
/// If two packs claim one asset, or the start needs what a pack brings later.
pub fn split(
    pack: &mut Pack,
    packs: &BTreeMap<String, PackConfig>,
    default: &str,
) -> Result<Vec<Named>> {
    for name in packs.keys() {
        ensure!(
            balaur_core::packs::is_name(name),
            "[export.packs.{name}]: a pack's name is lowercase letters, digits, '-' and '_', \
             as it ends the name of a file"
        );
    }
    if packs.is_empty() {
        return Ok(Vec::new());
    }
    let claims = claims(pack, packs)?;
    let scenes = built(pack);
    let mut named: Vec<Named> = Vec::new();
    for (name, config) in packs {
        let mut cut = Pack::default();
        for (key, _) in claims.iter().filter(|(_, owner)| *owner == name) {
            if let Some(bytes) = pack.assets.remove(key) {
                // copy: the claim is read again for the scenes that wait.
                cut.assets.insert(key.clone(), bytes);
            }
        }
        if cut.assets.is_empty() {
            // One that asks for nothing is a target's override leaving it out.
            if !config.files.is_empty() || !config.scenes.is_empty() {
                tracing::warn!("[export.packs.{name}] matches no asset, so there is no such pack");
            }
            continue;
        }
        // copy: the list is written into the pack, the settings are kept.
        let mut holds = config.files.clone();
        holds.extend(
            cut.assets
                .keys()
                .filter(|key| !matches(&config.files, key))
                .cloned(),
        );
        named.push(Named {
            listed: NamedPack {
                name: name.clone(),
                file: balaur_core::packs::file_of(default, name),
                load: config.load,
                holds,
                scenes: waiting(&scenes, &cut, config),
                ..NamedPack::default()
            },
            pack: cut,
        });
    }
    there_at_the_start(pack, &claims, packs, &named)?;
    Ok(named)
}

fn matches(globs: &[String], key: &str) -> bool {
    globs.iter().any(|glob| ignore::glob_matches(glob, key))
}

/// Give `key` to the pack `name`, unless another has it.
fn claim<'p>(claims: &mut BTreeMap<String, &'p str>, key: &str, name: &'p str) -> Result<()> {
    match claims.insert(key.to_string(), name) {
        Some(other) if other != name => Err(anyhow!(
            "'{key}' is in two packs, [export.packs.{other}] and [export.packs.{name}]: \
             put it in the `files` of one of them only"
        )),
        _ => Ok(()),
    }
}

/// Each claimed asset and the pack that has it: `files` first, then what the
/// scenes of one pack name and nothing outside them does.
fn claims<'p>(
    pack: &mut Pack,
    packs: &'p BTreeMap<String, PackConfig>,
) -> Result<BTreeMap<String, &'p str>> {
    let mut claims = BTreeMap::new();
    for (name, config) in packs {
        for key in pack.assets.keys() {
            if !key.starts_with(balaur_core::pack::ENGINE_ENTRIES) && matches(&config.files, key) {
                claim(&mut claims, key, name)?;
            }
        }
    }
    if packs.values().all(|config| config.scenes.is_empty()) {
        return Ok(claims);
    }
    let (apart, now): (BTreeMap<_, _>, BTreeMap<_, _>) = std::mem::take(&mut pack.scenes)
        .into_iter()
        .partition(|(key, _)| packs.values().any(|config| matches(&config.scenes, key)));
    pack.scenes = now;
    let elsewhere = named_by(pack);
    let mut theirs: Vec<(&str, BTreeSet<String>)> = Vec::new();
    for (name, config) in packs {
        let scenes = apart
            .iter()
            .filter(|(key, _)| matches(&config.scenes, key))
            .chain(pack.scenes.get_key_value(INDEX_PATH))
            // copy: a view of the scenes, which the pack keeps.
            .map(|(key, text)| (key.clone(), text.clone()))
            .collect();
        let view = Pack {
            scenes,
            ..Pack::default()
        };
        theirs.push((name, references(&view)));
    }
    pack.scenes.extend(apart);
    for key in pack.assets.keys() {
        if claims.contains_key(key)
            || is_referenced(key, &elsewhere)
            || LOADED_WHOLE.iter().any(|dir| key.starts_with(dir))
        {
            continue;
        }
        for (name, _) in theirs.iter().filter(|(_, names)| is_referenced(key, names)) {
            claim(&mut claims, key, name)?;
        }
    }
    Ok(claims)
}

/// What the manifest, the scripts and the scenes in `pack` name, every bitmap
/// font's pages among them.
fn named_by(pack: &mut Pack) -> BTreeSet<String> {
    // The view holds the pack's own parts, handed back after the walk, which
    // reads an asset only for a font's pages.
    let mut view = Pack {
        manifest: without_exports(&pack.manifest),
        scenes: std::mem::take(&mut pack.scenes),
        scripts: std::mem::take(&mut pack.scripts),
        assets: pack
            .assets
            .iter()
            .filter(|(key, _)| extension_of(key) == words::FNT)
            // copy: the font pages stay in the pack too.
            .map(|(key, bytes)| (key.clone(), bytes.clone()))
            .collect(),
        script_paths: std::mem::take(&mut pack.script_paths),
        ..Pack::default()
    };
    let names = references(&view);
    pack.scenes = std::mem::take(&mut view.scenes);
    pack.scripts = std::mem::take(&mut view.scripts);
    pack.script_paths = std::mem::take(&mut view.script_paths);
    names
}

/// The manifest less its export settings, for any target: their globs say
/// where an asset goes, not that something reads it.
fn without_exports(manifest: &str) -> String {
    let Ok(mut doc) = toml::from_str::<toml::Table>(manifest) else {
        return String::new();
    };
    doc.remove(super::EXPORT);
    if let Some(overrides) = doc
        .get_mut(balaur_core::tags::OVERRIDE)
        .and_then(toml::Value::as_table_mut)
    {
        for (_, table) in overrides.iter_mut() {
            if let Some(table) = table.as_table_mut() {
                table.remove(super::EXPORT);
            }
        }
    }
    doc.to_string()
}

/// The scenes a switch to needs the pack `cut`: the ones its `scenes` match,
/// and every other that builds something it holds.
fn waiting(
    scenes: &BTreeMap<String, BTreeSet<String>>,
    cut: &Pack,
    config: &PackConfig,
) -> BTreeSet<String> {
    // Each asset and the directories over it: a scene may name either.
    let held: BTreeSet<&str> = cut
        .assets
        .keys()
        .flat_map(|key| {
            key.match_indices('/')
                .map(|(at, _)| &key[..at])
                .chain([key.as_str()])
        })
        .collect();
    scenes
        .iter()
        .filter(|(key, paths)| {
            matches(&config.scenes, key) || paths.iter().any(|path| held.contains(path.as_str()))
        })
        .map(|(key, _)| key)
        .cloned()
        .collect()
}

/// A document's paths, each with whether an `instance` key holds it.
struct Document {
    is_scene: bool,
    names: Vec<(String, bool)>,
}

/// Each scene a switch can go to, with every path building it reads.
fn built(pack: &Pack) -> BTreeMap<String, BTreeSet<String>> {
    let index = id_index(pack);
    let documents: BTreeMap<&str, Document> = pack
        .scenes
        .iter()
        .filter(|(key, _)| *key != INDEX_PATH)
        .filter_map(|(key, text)| {
            let doc = toml::from_str::<toml::Table>(text).ok()?;
            let is_scene = doc.contains_key(NODES);
            let mut names = Vec::new();
            strings(&toml::Value::Table(doc), false, &mut names);
            for (path, _) in &mut names {
                if let Some(named) = by_id(&index, path) {
                    path.clone_from(named);
                }
            }
            Some((key.as_str(), Document { is_scene, names }))
        })
        .collect();
    documents
        .iter()
        .filter(|(_, document)| document.is_scene)
        .map(|(key, _)| ((*key).to_string(), built_by(&documents, key)))
        .collect()
}

/// Every path building `scene` reads: its own, and those of the prefabs it
/// instances and the documents it names, however deep. A scene named any
/// other way is one it may switch to, which waits on its own.
fn built_by(documents: &BTreeMap<&str, Document>, scene: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut followed = BTreeSet::from([scene]);
    let mut next = vec![scene];
    while let Some(key) = next.pop() {
        for (path, instanced) in documents.get(key).iter().flat_map(|doc| &doc.names) {
            // copy: the answer outlives the documents.
            out.insert(path.clone());
            let builds = *instanced || documents.get(path.as_str()).is_some_and(|d| !d.is_scene);
            if builds && followed.insert(path) {
                next.push(path);
            }
        }
    }
    out
}

/// Every string in `value` as a path, and whether an `instance` key holds it.
fn strings(value: &toml::Value, instanced: bool, out: &mut Vec<(String, bool)>) {
    match value {
        toml::Value::String(text) => {
            let mut path = BTreeSet::new();
            insert_reference(&mut path, text);
            out.extend(path.into_iter().map(|path| (path, instanced)));
        }
        toml::Value::Array(items) => {
            for item in items {
                strings(item, instanced, out);
            }
        }
        toml::Value::Table(table) => {
            for (key, item) in table {
                strings(item, key == INSTANCE, out);
            }
        }
        _ => {}
    }
}

/// Fail on what the start reads and a pack brings after it.
fn there_at_the_start(
    pack: &Pack,
    claims: &BTreeMap<String, &str>,
    packs: &BTreeMap<String, PackConfig>,
    named: &[Named],
) -> Result<()> {
    let first = balaur_core::project::ProjectManifest::parse(&pack.manifest)
        .map(|manifest| manifest.main_scene)
        .unwrap_or_default();
    for cut in named.iter().filter(|cut| cut.listed.load != Load::Start) {
        let name = &cut.listed.name;
        ensure!(
            !cut.listed.scenes.contains(&first),
            "the first scene, {first}, needs [export.packs.{name}], whose `load` is not \
             \"start\": load it at the start, or keep out of it what the scene names"
        );
    }
    let mut manifest = BTreeSet::new();
    if let Ok(doc) = toml::from_str::<toml::Value>(&without_exports(&pack.manifest)) {
        super::collect_toml_strings(&doc, &mut manifest);
    }
    for (key, name) in claims
        .iter()
        .filter(|(_, name)| packs[**name].load != Load::Start)
    {
        ensure!(
            !manifest.contains(key) && !LOADED_WHOLE.iter().any(|dir| key.starts_with(dir)),
            "the start reads '{key}', which [export.packs.{name}] brings after it: load the \
             pack at the start, or keep the file out of it"
        );
    }
    Ok(())
}
