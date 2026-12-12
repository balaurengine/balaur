//! The `texture` asset: an image and the settings it is read with, so one
//! scene can read a picture differently from the sidecar beside it.
//!
//! Every texture property takes the four forms any asset does. A plain image
//! path is the common one and resolves as `{ source = <path> }`, so nothing a
//! scene already writes changes. A `textures/*.toml` file, an `[[assets]]`
//! block and an inline table each carry a `source` and any import setting,
//! which wins over the image's sidecar and the project's `[import.texture]`.

use std::collections::HashMap;
use std::rc::Rc;

use anyhow::{Result, anyhow, bail};

use balaur_core::app::App;
use balaur_core::assets::TEXTURE_ASSET_TYPE;
use balaur_core::engine::Engine;
use balaur_core::import::{self, Resolved, kinds};

use crate::vocabulary::keys;
/// The key naming the image a texture reads.
pub use balaur_core::assets::SOURCE;

const TEXTURE_ASSET_DOC: &str = "An image and the import settings it is read with. A texture property takes a plain image path, which reads the image with its sidecar; this is for one use of a picture that reads it differently. Any key the image's sidecar takes may be written here, and wins over it.\n\n```toml\ntype = \"texture\"\nsource = \"art/hero.png\"\nfilter = \"nearest\"                # this use crisp, the sidecar's smooth\npixels_per_unit = 32\n```";

/// A `texture` definition: the image, and the settings written beside it.
#[derive(Debug, Clone, PartialEq)]
pub struct TextureAsset {
    pub source: String,
    pub settings: toml::Table,
}

pub fn register_texture_asset(app: &mut App) {
    app.register_asset_type(TEXTURE_ASSET_TYPE, "textures", TEXTURE_ASSET_DOC, |value| {
        Ok(Rc::new(parse(value)?) as Rc<dyn std::any::Any>)
    });
}

/// A definition table as a texture. The keys that name the asset rather
/// than set how the image is read are dropped.
///
/// # Errors
/// If `source` is missing or names no image a texture reads.
pub fn parse(value: &toml::Value) -> Result<TextureAsset> {
    let table = value
        .as_table()
        .ok_or_else(|| anyhow!("a texture is a table with a `source`"))?;
    let source = table
        .get(SOURCE)
        .and_then(toml::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("a texture names its image in `source`"))?;
    if import::kind_of(source) != Some(kinds::TEXTURE) {
        bail!("`{source}` is not an image a texture reads");
    }
    let mut settings = table.clone();
    for key in [keys::TYPE, keys::ID, SOURCE] {
        settings.remove(key);
    }
    Ok(TextureAsset {
        source: source.to_string(),
        settings,
    })
}

/// A texture property resolved: the image to read, and the settings it is
/// read with.
#[derive(Clone)]
pub struct TextureSource {
    pub path: Rc<str>,
    pub settings: Rc<Resolved>,
}

/// Resolutions already made, dropped when an asset is saved.
#[derive(Default)]
struct Sources {
    generation: u64,
    by_reference: HashMap<String, TextureSource>,
}

/// Whether a reference is an image path itself, which needs no asset load.
fn is_plain_image(reference: &str) -> bool {
    !reference.contains('#')
        && !reference.starts_with(balaur_core::assets::ID_PREFIX)
        && import::kind_of(reference) == Some(kinds::TEXTURE)
}

/// The image a texture property names and the settings it is read with: the
/// project's `[import.texture]`, then the image's sidecar, then whatever the
/// `texture` asset itself says. Resolved once per asset generation.
///
/// # Errors
/// If the reference names no texture.
pub fn source(eng: &Engine, reference: &str) -> Result<TextureSource> {
    let generation = balaur_core::assets::generation(eng);
    if eng.try_resource::<Sources>().is_none() {
        eng.insert_resource(Sources::default());
    }
    let cache = eng.resource::<Sources>();
    {
        let held = cache.borrow();
        if held.generation == generation
            && let Some(found) = held.by_reference.get(reference)
        {
            return Ok(found.clone());
        }
    }
    let found = resolve(eng, reference)?;
    let mut held = cache.borrow_mut();
    if held.generation != generation {
        held.by_reference.clear();
        held.generation = generation;
    }
    held.by_reference
        .insert(reference.to_string(), found.clone());
    Ok(found)
}

/// A reference resolved afresh; a plain image path needs no asset load.
fn resolve(eng: &Engine, reference: &str) -> Result<TextureSource> {
    if is_plain_image(reference) {
        return Ok(TextureSource {
            path: Rc::from(reference),
            settings: import::resolved(eng, reference),
        });
    }
    let asset = balaur_core::assets::load_typed::<TextureAsset>(eng, reference)?;
    let mut settings = import::resolved(eng, &asset.source).settings.clone();
    settings.extend(asset.settings.clone());
    Ok(TextureSource {
        path: Rc::from(asset.source.as_str()),
        settings: Rc::new(Resolved {
            stamp: import::stamp(&settings),
            settings,
        }),
    })
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::{is_plain_image, parse};

    #[test]
    fn a_texture_keeps_its_settings_and_drops_its_names() {
        let value: toml::Value = toml::from_str(
            "type = \"texture\"\nid = \"crisp\"\nsource = \"art/hero.png\"\nfilter = \"nearest\"",
        )
        .unwrap();
        let texture = parse(&value).unwrap();
        assert_eq!(texture.source, "art/hero.png");
        assert_eq!(texture.settings.len(), 1);
        assert_eq!(texture.settings["filter"].as_str(), Some("nearest"));
    }

    #[test]
    fn a_texture_needs_an_image_to_read() {
        let none: toml::Value = toml::from_str("filter = \"nearest\"").unwrap();
        assert!(parse(&none).is_err());
        let scene: toml::Value = toml::from_str("source = \"scenes/main.toml\"").unwrap();
        assert!(parse(&scene).is_err());
    }

    #[test]
    fn an_image_path_is_a_texture_of_itself() {
        let (type_name, value) = balaur_core::assets::file_definition("art/hero.png").unwrap();
        assert_eq!(type_name, super::TEXTURE_ASSET_TYPE);
        assert_eq!(parse(&value).unwrap().source, "art/hero.png");
        assert!(balaur_core::assets::file_definition("scenes/main.toml").is_none());
        assert_eq!(
            balaur_core::assets::file_definition("fonts/Inter.ttc").map(|(name, _)| name),
            Some(balaur_core::assets::FONT_ASSET_TYPE)
        );
        assert!(is_plain_image("art/hero.png"));
        assert!(!is_plain_image("#crisp") && !is_plain_image("textures/hero.toml"));
    }

    #[test]
    fn every_draw_of_an_image_shares_one_path_until_an_asset_is_saved() {
        let app = balaur_core::App::new(balaur_core::AppConfig::bare(".")).unwrap();
        let eng = &app.engine;
        let first = super::source(eng, "art/hero.png").unwrap();
        let again = super::source(eng, "art/hero.png").unwrap();
        assert_eq!(&*again.path, "art/hero.png");
        assert!(
            Rc::ptr_eq(&first.path, &again.path),
            "a draw built its own path"
        );
        balaur_core::assets::invalidate(eng);
        let after = super::source(eng, "art/hero.png").unwrap();
        assert_eq!(&*after.path, "art/hero.png");
        assert!(
            !Rc::ptr_eq(&first.path, &after.path),
            "a save kept the old resolve"
        );
    }
}
