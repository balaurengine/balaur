//! Reading an image file: its size from the header, and — in a windowed
//! build — the upload, which logs a file it cannot decode and draws the
//! default texture rather than taking the frame down with it.

use anyhow::{Result, anyhow};

/// An image's pixel size under its settings: a raster's header alone, or an
/// SVG at its `scale`.
///
/// Not a decode: a scene full of sprites would pay for every one at load.
pub(crate) fn image_size(bytes: &[u8], name: &str, settings: &toml::Table) -> Result<(u32, u32)> {
    balaur_asset::pixels::size(bytes, settings)
        .map_err(|why| anyhow!("reading the size of {name}: {why}"))
}

/// What [`size_of`] and [`shipped_size_of`] have already read, so a caller
/// asking every frame reads the file once.
#[derive(Default)]
pub(crate) struct Sizes {
    generation: u64,
    drawn: balaur_core::collections::DetHashMap<String, (u32, u32)>,
    shipped: balaur_core::collections::DetHashMap<String, (u32, u32)>,
}

/// The size cache, emptied when an asset reloads.
fn sizes(eng: &crate::Engine) -> std::rc::Rc<std::cell::RefCell<Sizes>> {
    let generation = balaur_core::assets::generation(eng);
    if eng.try_resource::<Sizes>().is_none() {
        eng.insert_resource(Sizes::default());
    }
    let cache = eng.resource::<Sizes>();
    {
        let mut held = cache.borrow_mut();
        if held.generation != generation {
            held.generation = generation;
            held.drawn.clear();
            held.shipped.clear();
        }
    }
    cache
}

/// An image's pixel size as the scene measures it, kept until the asset
/// reloads.
///
/// The header is cheap; reaching it is not, because the whole file is read to
/// get at it. Setting a sprite property re-sizes the quad, so this is asked
/// once a frame for every sprite an animation drives.
pub(crate) fn size_of(eng: &crate::Engine, reference: &str) -> Result<(u32, u32)> {
    if balaur_asset::pictures::is_picture(reference) {
        return picture_size(eng, reference);
    }
    let cache = sizes(eng);
    if let Some(size) = cache.borrow().drawn.get(reference) {
        return Ok(*size);
    }
    // A smaller copy shipped in the file's place still measures as the size
    // it was drawn at; only the upload needs the pixels actually there.
    let source = balaur_asset::texture_asset::source(eng, reference)?;
    let size = match balaur_core::import::drawn_size(eng, &source.path) {
        Some(drawn) => drawn,
        None => shipped_size_of(eng, reference)?,
    };
    cache.borrow_mut().drawn.insert(reference.to_string(), size);
    Ok(size)
}

/// A picture `image::decode` made, measured as it is held.
fn picture_size(eng: &crate::Engine, name: &str) -> Result<(u32, u32)> {
    balaur_asset::pictures::store(eng)
        .borrow_mut()
        .get(name)
        .map(|pixels| pixels.dimensions())
        .ok_or_else(|| anyhow!("no picture is named {name}: it was freed, or never made"))
}

/// How many of a texture's pixels make a world unit when the node says
/// nothing: its `pixels_per_unit` import setting, else the engine's 100.
pub(crate) fn pixels_per_unit(eng: &crate::Engine, reference: &str) -> f32 {
    let fallback = crate::DEFAULT_PIXELS_PER_UNIT;
    let Ok(source) = balaur_asset::texture_asset::source(eng, reference) else {
        return fallback;
    };
    let key = balaur_core::import::keys::PIXELS_PER_UNIT;
    let own = balaur_core::import::number(&source.settings.settings, key, f64::from(fallback));
    if own > 0.0 { own as f32 } else { fallback }
}

/// The pixels a texture actually holds, which is what the GPU is handed: a
/// folded or capped copy's own size rather than the one it was drawn at.
/// `reference` is anything a texture property takes: an image path, a
/// `texture` asset or an inline one.
pub(crate) fn shipped_size_of(eng: &crate::Engine, reference: &str) -> Result<(u32, u32)> {
    if balaur_asset::pictures::is_picture(reference) {
        return picture_size(eng, reference);
    }
    let cache = sizes(eng);
    if let Some(size) = cache.borrow().shipped.get(reference) {
        return Ok(*size);
    }
    let source = balaur_asset::texture_asset::source(eng, reference)?;
    let bytes = eng
        .resource::<balaur_core::project::ProjectFiles>()
        .borrow()
        .read(&source.path)?;
    let size = image_size(&bytes, &source.path, &source.settings.settings)?;
    cache
        .borrow_mut()
        .shipped
        .insert(reference.to_string(), size);
    Ok(size)
}

/// The name an image is uploaded under: its path, when the file was last
/// written, and the import settings it was read with.
///
/// kiss3d's `TextureManager` caches by name and never invalidates, so without
/// the stamp an edited PNG keeps drawing the old pixels for the session. The
/// file's own time rather than the asset generation, which is global: saving
/// one image would otherwise re-decode and re-upload every other one. A
/// packed game has no times to read, and its textures are uploaded once.
/// The settings ride in the name too, so changing one image's filter
/// re-uploads that image and leaves every other one alone.
#[cfg(any(feature = "window", test))]
pub(crate) fn upload_name(path: &str, stamp: Option<f64>, settings: &str) -> String {
    let mut name = match stamp {
        Some(seconds) => format!("{path}#{:x}", seconds.to_bits()),
        None => path.to_string(),
    };
    if !settings.is_empty() {
        name.push('@');
        name.push_str(settings);
    }
    name
}

/// The settings half of an upload name, once this call site has said whether
/// it can blend a premultiplied texture.
///
/// The same image straight is a different upload, so a mesh and a sprite
/// naming one premultiplied file each get their own rather than sharing
/// whichever was drawn first.
#[cfg(any(feature = "window", test))]
pub(crate) fn upload_stamp(settings: &str, premultiply: bool, mips: bool) -> String {
    let straight = if premultiply { "" } else { "s" };
    let surface = if mips { "m" } else { "" };
    format!("{settings}{straight}{surface}")
}

#[cfg(feature = "window")]
mod windowed {
    use std::sync::Arc;

    use balaur_core::Engine;
    use kiss3d::resource::{Texture, TextureManager, TextureSampling, TextureWrapping};
    use kiss3d::scene::{Blend2d, SceneNode2d, SceneNode3d};
    use kiss3d::wgpu;

    /// Give a freshly built 2D node its image; a path that is empty or does
    /// not decode leaves kiss3d's default white texture, which is what a
    /// sprite with no image chosen yet already draws.
    pub(crate) fn attach_texture_2d(eng: &Engine, node: &mut SceneNode2d, path: &str) {
        if let Some(texture) = upload(eng, path, PREMULTIPLY_HONOURED) {
            // A premultiplied texture blended the ordinary way is multiplied
            // by its alpha a second time and comes out dark, so the blend
            // follows the upload rather than the other way round.
            node.set_blend(if texture.premultiplied {
                Blend2d::PremultipliedAlpha
            } else {
                Blend2d::Alpha
            });
            node.set_texture(texture);
        }
    }

    /// The same for a 3D mesh's `texture`.
    pub(crate) fn attach_texture_3d(eng: &Engine, node: &mut SceneNode3d, path: &str) {
        if let Some(texture) = upload_for_surface(eng, path) {
            node.set_texture(texture);
        }
    }

    /// Whether a `premultiply = true` reaches the upload.
    ///
    /// A 3D node has no blend mode to match it — kiss3d blends every mesh
    /// straight — so the setting is dropped there rather than drawing the
    /// mesh dark. Named so the two call sites read as the choice they are.
    pub(crate) const PREMULTIPLY_HONOURED: bool = true;
    pub(crate) const PREMULTIPLY_DROPPED: bool = false;

    /// The sampler these settings ask for, in kiss3d's own words, with what
    /// this call site cannot honour taken back out.
    ///
    /// Reported here rather than in `balaur_core`, which resolves the same
    /// settings for a headless run that samples nothing.
    fn sampling(path: &str, resolved: &toml::Table, premultiply_allowed: bool) -> TextureSampling {
        use balaur_core::import::texture::{self, Filter, Wrap};
        let asked = texture::sampling(resolved);
        if texture::anisotropy_refused(&asked) {
            tracing::warn!(
                "{path} asks for anisotropy with a nearest filter, which no GPU samples; \
                 drawing it without"
            );
        }
        if asked.premultiply && !premultiply_allowed {
            tracing::warn!(
                "{path} is premultiplied, which a 3D mesh does not blend; drawing it straight"
            );
        }
        let filter = |which| match which {
            Filter::Nearest => wgpu::FilterMode::Nearest,
            Filter::Linear => wgpu::FilterMode::Linear,
        };
        let wrap = |which| match which {
            Wrap::Repeat => TextureWrapping::Repeat,
            Wrap::Mirror => TextureWrapping::MirroredRepeat,
            Wrap::Clamp => TextureWrapping::ClampToEdge,
        };
        TextureSampling {
            wrap_u: wrap(asked.wrap_u),
            wrap_v: wrap(asked.wrap_v),
            mag_filter: filter(asked.mag),
            min_filter: filter(asked.min),
            mipmap_filter: match asked.mipmap {
                Filter::Nearest => wgpu::MipmapFilterMode::Nearest,
                Filter::Linear => wgpu::MipmapFilterMode::Linear,
            },
            mipmaps: asked.mipmaps,
            anisotropy: asked.anisotropy,
            srgb: asked.srgb,
            premultiply: asked.premultiply && premultiply_allowed,
        }
        // `sane` inside kiss3d lowers an anisotropy the filters refuse; the
        // warning above is what says so.
        .sane()
    }

    /// A picture for a 3D surface: seen at every distance, so it takes the
    /// smaller copies that stop it shimmering unless its settings say or its
    /// filter is the nearest texel.
    pub(crate) fn upload_for_surface(eng: &Engine, reference: &str) -> Option<Arc<Texture>> {
        uploaded(eng, reference, PREMULTIPLY_DROPPED, true)
    }

    /// The uploaded texture, or `None` to leave the node's default one.
    pub(crate) fn upload(eng: &Engine, reference: &str, premultiply: bool) -> Option<Arc<Texture>> {
        uploaded(eng, reference, premultiply, false)
    }

    /// Decoded here rather than through kiss3d's `add_image_from_memory`,
    /// which is an `expect` on content a scene file names.
    fn uploaded(
        eng: &Engine,
        reference: &str,
        premultiply: bool,
        on_surface: bool,
    ) -> Option<Arc<Texture>> {
        if balaur_asset::pictures::is_picture(reference) {
            return crate::picture_texture::uploaded(eng, reference, on_surface);
        }
        let plan = planned(eng, reference, premultiply, on_surface, SAY)?;
        if let Some(cached) = TextureManager::get_global_manager(|tm| tm.get(&plan.name)) {
            return Some(cached);
        }
        let files = eng.resource::<balaur_core::project::ProjectFiles>();
        // Bytes rather than a path: a packed game carries its textures inside
        // the pack, with nothing beside it on disk.
        let bytes = match files.borrow().read(&plan.path) {
            Ok(bytes) => bytes,
            // A frame is not the place to abort: say which asset is missing
            // and keep drawing the rest of the scene. One still loading is
            // built again when it arrives and moves the asset generation.
            Err(err) => {
                if !balaur_core::files::is_not_yet(&err) {
                    tracing::error!("{err:#}");
                }
                return None;
            }
        };
        // Built on the miss rather than on every attach, which is also what
        // keeps the two warnings in `sampling` to one a texture.
        let (asked, alpha) = plan.sampling();
        match balaur_asset::pixels::decode(&bytes, &plan.settings.settings, alpha) {
            Ok(pixels) => Some(plan.upload(pixels, asked)),
            Err(why) => {
                tracing::error!("decoding the image {}: {why}", plan.path);
                None
            }
        }
    }

    /// What an upload of one reference is named and read with.
    struct Planned {
        /// The upload's name in kiss3d's cache ([`super::upload_name`]).
        name: String,
        path: std::rc::Rc<str>,
        settings: std::rc::Rc<balaur_core::import::Resolved>,
        premultiply: bool,
        mips: bool,
    }

    impl Planned {
        fn sampling(&self) -> (TextureSampling, balaur_asset::pixels::Alpha) {
            let mut asked = sampling(&self.path, &self.settings.settings, self.premultiply);
            asked.mipmaps |= self.mips;
            let alpha = if asked.premultiply {
                balaur_asset::pixels::Alpha::Premultiplied
            } else {
                balaur_asset::pixels::Alpha::Straight
            };
            (asked, alpha)
        }

        fn upload(&self, pixels: image::RgbaImage, asked: TextureSampling) -> Arc<Texture> {
            let image = image::DynamicImage::ImageRgba8(pixels);
            TextureManager::get_global_manager(|tm| {
                tm.add_image_sampled(image.clone(), &self.name, asked)
            })
        }
    }

    /// Whether `planned` says a reference that does not resolve: the draw
    /// does, once a frame it names it; a readiness check asked as often
    /// leaves it to the draw.
    const SAY: bool = true;
    const QUIET: bool = false;

    /// The name `reference` uploads under, and what it is read with; `None`
    /// for an empty one, or one that does not resolve, which `say` says.
    fn planned(
        eng: &Engine,
        reference: &str,
        premultiply: bool,
        on_surface: bool,
        say: bool,
    ) -> Option<Planned> {
        if reference.is_empty() || balaur_asset::pictures::is_picture(reference) {
            return None;
        }
        let files = eng.resource::<balaur_core::project::ProjectFiles>();
        // Resolved rather than read: this runs on every attach, and a sprite
        // is attached on every frame that draws it.
        let source = match balaur_asset::texture_asset::source(eng, reference) {
            Ok(source) => source,
            Err(err) => {
                if say {
                    tracing::error!("texture '{reference}': {err:#}");
                }
                return None;
            }
        };
        let settings = &source.settings.settings;
        let mips = on_surface && balaur_core::import::texture::mips_on_a_surface(settings);
        let stamp = super::upload_stamp(&source.settings.stamp, premultiply, mips);
        let name = super::upload_name(&source.path, files.borrow().mtime(&source.path), &stamp);
        Some(Planned {
            name,
            path: source.path,
            settings: source.settings,
            premultiply,
            mips,
        })
    }

    /// The 2D components whose `texture` a preloaded scene readies: each
    /// draws through [`attach_texture_2d`].
    const TEXTURED_2D: [&str; 4] = ["sprite", "polygon", "shape2d", "particles2d"];
    const TEXTURE: &str = "texture";
    /// The files read and the pictures uploaded a frame: each a millisecond
    /// or two for a strip's art, so a frame keeps its budget.
    const READS_A_FRAME: usize = 8;
    const UPLOADS_A_FRAME: usize = 4;
    /// What `balaur_core::rest` calls the decodes and uploads on their way.
    const PRELOADING: &str = "textures";

    /// Pictures a preloaded scene names, on their way to the GPU before a
    /// frame draws them (`balaur_core::preload`): read on the frame, decoded
    /// on a worker, uploaded under the name a draw looks for, so the first
    /// frame that draws one finds it there.
    #[derive(Default)]
    pub(crate) struct Preloads {
        queued: std::collections::VecDeque<String>,
        decoding: Vec<Decoding>,
    }

    struct Decoding {
        plan: Planned,
        asked: TextureSampling,
        answer: std::sync::mpsc::Receiver<Result<image::RgbaImage, String>>,
    }

    /// Each 2D picture a preloaded scene names, readied ahead of its scene,
    /// and asked after by `scene::preloaded`.
    pub(crate) fn warm_2d_textures(reg: &mut balaur_plugin::Registry<'_>) {
        reg.insert_resource(Preloads::default());
        let eng = reg.engine();
        for component in TEXTURED_2D {
            balaur_core::preload::on_component(
                eng,
                component,
                balaur_core::preload::Warming {
                    preload: preload_2d,
                    unload: unload_2d,
                },
            );
            balaur_core::preload::on_ready(eng, component, ready_2d);
        }
        balaur_core::rest::add_probe(eng, PRELOADING, preloading);
    }

    fn texture_of(value: &toml::Value) -> Option<&str> {
        value
            .get(TEXTURE)
            .and_then(toml::Value::as_str)
            .filter(|reference| !reference.is_empty())
    }

    fn preload_2d(eng: &Engine, value: &toml::Value) {
        if let Some(reference) = texture_of(value)
            && let Some(preloads) = eng.try_resource::<Preloads>()
        {
            preloads
                .borrow_mut()
                .queued
                .push_back(reference.to_string());
        }
    }

    /// A picture not started yet is not started; one on its GPU stays, as
    /// every uploaded picture does (kiss3d's cache never lets go).
    fn unload_2d(eng: &Engine, value: &toml::Value) {
        if let Some(reference) = texture_of(value)
            && let Some(preloads) = eng.try_resource::<Preloads>()
        {
            preloads
                .borrow_mut()
                .queued
                .retain(|queued| queued != reference);
        }
    }

    /// Whether the picture a value names is on the GPU: one naming none, or
    /// one that does not resolve, has nothing to wait for, and neither has a
    /// run with no window, which uploads none.
    fn ready_2d(eng: &Engine, value: &toml::Value) -> bool {
        if eng.try_resource::<crate::WindowedBackend>().is_none() {
            return true;
        }
        let Some(reference) = texture_of(value) else {
            return true;
        };
        let Some(plan) = planned(eng, reference, PREMULTIPLY_HONOURED, false, QUIET) else {
            return true;
        };
        TextureManager::get_global_manager(|tm| tm.get(&plan.name)).is_some()
    }

    fn preloading(eng: &Engine) -> bool {
        eng.try_resource::<Preloads>().is_some_and(|preloads| {
            let preloads = preloads.borrow();
            !preloads.queued.is_empty() || !preloads.decoding.is_empty()
        })
    }

    /// Once a frame: a few queued pictures read and started on a worker, and
    /// a few decoded ones uploaded, so a scene's pictures spread over frames
    /// rather than make one long. A picture that does not read or decode is
    /// left for the draw that names it to report.
    pub(crate) fn settle_preloads(eng: &Engine) {
        crate::picture_texture::sweep(eng);
        let Some(preloads) = eng.try_resource::<Preloads>() else {
            return;
        };
        let queued: Vec<String> = {
            let mut preloads = preloads.borrow_mut();
            let take = preloads.queued.len().min(READS_A_FRAME);
            preloads.queued.drain(..take).collect()
        };
        for reference in queued {
            let Some(plan) = planned(eng, &reference, PREMULTIPLY_HONOURED, false, QUIET) else {
                continue;
            };
            let known = TextureManager::get_global_manager(|tm| tm.get(&plan.name)).is_some()
                || preloads
                    .borrow()
                    .decoding
                    .iter()
                    .any(|decoding| decoding.plan.name == plan.name);
            if known {
                continue;
            }
            let files = eng.resource::<balaur_core::project::ProjectFiles>();
            let Ok(bytes) = files.borrow().read(&plan.path) else {
                continue;
            };
            let (asked, alpha) = plan.sampling();
            // copy: the decode runs on a worker thread, which an `Rc` cannot reach.
            let settings = plan.settings.settings.clone();
            let answer = balaur_core::task::compute(move || {
                balaur_asset::pixels::decode(&bytes, &settings, alpha)
                    .map_err(|why| why.to_string())
            });
            preloads.borrow_mut().decoding.push(Decoding {
                plan,
                asked,
                answer,
            });
        }
        let decoding = std::mem::take(&mut preloads.borrow_mut().decoding);
        let mut waiting = Vec::with_capacity(decoding.len());
        let mut uploads = 0;
        for decoding in decoding {
            if uploads == UPLOADS_A_FRAME {
                waiting.push(decoding);
                continue;
            }
            match decoding.answer.try_recv() {
                Ok(Ok(pixels)) => {
                    decoding.plan.upload(pixels, decoding.asked);
                    uploads += 1;
                }
                Ok(Err(_)) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
                Err(std::sync::mpsc::TryRecvError::Empty) => waiting.push(decoding),
            }
        }
        preloads.borrow_mut().decoding.extend(waiting);
    }
}

#[cfg(feature = "window")]
pub(crate) use windowed::{
    PREMULTIPLY_DROPPED, attach_texture_2d, attach_texture_3d, settle_preloads, upload,
    upload_for_surface, warm_2d_textures,
};

#[cfg(test)]
mod tests {
    use super::{image_size, upload_name, upload_stamp};

    /// The two ways a call site answers `premultiply`, named as they are in
    /// the windowed build, which a headless test does not compile.
    const PREMULTIPLY_HONOURED: bool = true;
    const PREMULTIPLY_DROPPED: bool = false;

    /// A 1x1 PNG, so the header the size comes from is a real one.
    fn png() -> Vec<u8> {
        const PIXEL: &[u8] = &[
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
            0x00, 0x1F, 0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9C, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00,
            0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ];
        PIXEL.to_vec()
    }

    #[test]
    fn an_images_size_comes_off_its_header() {
        let none = toml::Table::new();
        assert_eq!(image_size(&png(), "pixel.png", &none).unwrap(), (1, 1));
    }

    #[test]
    fn an_undecodable_image_is_an_error_naming_the_file() {
        let why = image_size(b"not a png at all", "broken.png", &toml::Table::new()).unwrap_err();
        assert!(
            format!("{why:#}").contains("broken.png"),
            "the error does not name the file: {why:#}"
        );
    }

    #[test]
    fn a_held_picture_measures_as_its_pixels_until_it_is_freed() {
        let eng = crate::Engine::default();
        let store = balaur_asset::pictures::store(&eng);
        let name = store.borrow_mut().next_name();
        let pixels = image::RgbaImage::new(6, 3);
        store
            .borrow_mut()
            .hold(name.clone(), std::sync::Arc::new(pixels));
        assert_eq!(super::size_of(&eng, &name).unwrap(), (6, 3));
        assert_eq!(super::shipped_size_of(&eng, &name).unwrap(), (6, 3));
        store.borrow_mut().free(&name);
        assert!(super::size_of(&eng, &name).is_err());
    }

    #[test]
    fn an_edited_image_is_uploaded_under_a_new_name() {
        assert_ne!(
            upload_name("art/hero.png", Some(1.0), ""),
            upload_name("art/hero.png", Some(2.0), "")
        );
    }

    #[test]
    fn a_file_nobody_touched_keeps_its_name() {
        assert_eq!(
            upload_name("art/hero.png", Some(1.0), ""),
            upload_name("art/hero.png", Some(1.0), ""),
        );
    }

    // A packed game has no modification times, so every texture is uploaded
    // once and none of them is ever renamed.
    #[test]
    fn a_packed_texture_is_named_by_its_path_alone() {
        assert_eq!(upload_name("art/hero.png", None, ""), "art/hero.png");
    }

    #[test]
    fn a_texture_read_with_other_settings_is_uploaded_under_another_name() {
        assert_ne!(
            upload_name("art/hero.png", None, ""),
            upload_name("art/hero.png", None, "a1b2")
        );
    }

    // A 3D mesh has no premultiplied blend to draw with, so it uploads the
    // same file straight — and under its own name, or whichever node was
    // built first would decide what the other one draws.
    #[test]
    fn the_same_image_straight_is_a_second_upload() {
        assert_ne!(
            upload_stamp("a1b2", PREMULTIPLY_HONOURED, false),
            upload_stamp("a1b2", PREMULTIPLY_DROPPED, false)
        );
        assert_eq!(upload_stamp("a1b2", PREMULTIPLY_HONOURED, false), "a1b2");
    }
}
