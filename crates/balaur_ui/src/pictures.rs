//! The egui textures of pictures a script made from bytes (`image::decode`),
//! which an `image`'s `image` and a button's `image` draw by name as they
//! draw a file. The pixels are held in `balaur_asset::pictures`.

use std::collections::HashMap;

use anyhow::{Result, anyhow};
use balaur_core::Engine;

/// Each picture's texture, uploaded the first time it is drawn.
#[derive(Default)]
pub(crate) struct PictureTextures {
    up: HashMap<String, egui::TextureHandle>,
}

/// Whether `source` names a picture made from bytes rather than a file.
pub(crate) fn is_picture(source: &str) -> bool {
    balaur_asset::pictures::is_picture(source)
}

/// How many pictures were freed, so a size kept from a freed one is measured again.
pub(crate) fn freed(eng: &Engine) -> u64 {
    eng.try_resource::<balaur_asset::pictures::Pictures>()
        .map_or(0, |store| store.borrow().freed)
}

/// The texture of the picture `name`, uploaded the first time it is drawn.
///
/// # Errors
/// For a name no picture has: never made, or freed.
pub(crate) fn texture(
    eng: &Engine,
    ctx: &egui::Context,
    name: &str,
) -> Result<egui::TextureHandle> {
    let textures = eng.resource::<PictureTextures>();
    let mut textures = textures.borrow_mut();
    let Some(pixels) = balaur_asset::pictures::store(eng).borrow_mut().get(name) else {
        textures.up.remove(name);
        return Err(anyhow!(
            "no picture is named {name}: it was freed, or never made"
        ));
    };
    if let Some(texture) = textures.up.get(name) {
        return Ok(texture.clone());
    }
    let size = [pixels.width() as usize, pixels.height() as usize];
    let image = egui::ColorImage::from_rgba_unmultiplied(size, pixels.as_raw());
    let texture = ctx.load_texture(name, image, egui::TextureOptions::LINEAR);
    textures.up.insert(name.to_string(), texture.clone());
    Ok(texture)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_drawn_by_its_name_until_it_is_freed() {
        let eng = Engine::default();
        eng.insert_resource(PictureTextures::default());
        let ctx = egui::Context::default();
        let store = balaur_asset::pictures::store(&eng);
        let name = store.borrow_mut().next_name();
        let pixels = image::RgbaImage::from_pixel(8, 4, image::Rgba([20, 120, 220, 255]));
        store
            .borrow_mut()
            .hold(name.clone(), std::sync::Arc::new(pixels));
        assert!(is_picture(&name), "{name}");
        assert_eq!(texture(&eng, &ctx, &name).unwrap().size(), [8, 4]);
        assert!(store.borrow_mut().free(&name));
        assert!(texture(&eng, &ctx, &name).is_err());
        assert_eq!(freed(&eng), 1);
    }
}
