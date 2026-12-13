//! The textures a sprite and `render::draw_texture_2d` draw a picture
//! `image::decode` made with, kept here rather than in kiss3d's manager,
//! which never lets a texture go.

use std::collections::HashMap;
use std::sync::Arc;

use balaur_core::Engine;
use kiss3d::resource::{Texture, TextureSampling};

/// Each picture's texture, flat and with its smaller copies, and the free
/// count they were last checked against.
#[derive(Default)]
struct PictureTextures {
    flat: HashMap<String, Arc<Texture>>,
    surface: HashMap<String, Arc<Texture>>,
    freed: u64,
}

/// The texture of the picture `name`, uploaded the first time it is drawn;
/// `None`, said once a frame it is named, for one that was freed.
pub(crate) fn uploaded(eng: &Engine, name: &str, on_surface: bool) -> Option<Arc<Texture>> {
    if eng.try_resource::<PictureTextures>().is_none() {
        eng.insert_resource(PictureTextures::default());
    }
    let textures = eng.resource::<PictureTextures>();
    let mut textures = textures.borrow_mut();
    let kept = if on_surface {
        &mut textures.surface
    } else {
        &mut textures.flat
    };
    if let Some(texture) = kept.get(name) {
        return Some(Arc::clone(texture));
    }
    let Some(pixels) = balaur_asset::pictures::store(eng).borrow_mut().get(name) else {
        tracing::error!("no picture is named {name}: it was freed, or never made");
        return None;
    };
    let sampling = TextureSampling {
        mipmaps: on_surface,
        ..TextureSampling::default()
    };
    let texture = Texture::sampled(pixels.width(), pixels.height(), pixels.as_raw(), sampling);
    kept.insert(name.to_string(), Arc::clone(&texture));
    Some(texture)
}

/// Once a frame: the textures of pictures freed since the last let go.
pub(crate) fn sweep(eng: &Engine) {
    let (Some(textures), Some(store)) = (
        eng.try_resource::<PictureTextures>(),
        eng.try_resource::<balaur_asset::pictures::Pictures>(),
    ) else {
        return;
    };
    let mut textures = textures.borrow_mut();
    let mut store = store.borrow_mut();
    if textures.freed == store.freed {
        return;
    }
    textures.freed = store.freed;
    textures.flat.retain(|name, _| store.holds(name));
    textures.surface.retain(|name, _| store.holds(name));
}
