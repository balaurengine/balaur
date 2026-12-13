//! `image.*`: a picture's bytes decoded and turned upright, cropped, resized
//! and written again as PNG, JPEG or WebP, each its own call. A decoded
//! picture is held by name in `balaur_asset::pictures`, where a widget, a
//! sprite and `render::draw_texture_2d` draw it from.

use std::sync::Arc;

use anyhow::{Result, anyhow, bail};
use balaur_asset::pictures;
use balaur_asset::pixels::MAX_SIDE;
use balaur_core::Engine;
use balaur_core::handler::{into_bytes, opt};
use balaur_script::{Effect, Module, Value};
use image::RgbaImage;

/// The script module.
pub(crate) const IMAGE: &str = "image";

const DECODE: &str = "decode";
const DECODE_ASYNC: &str = "decode_async";
const CROP: &str = "crop";
const RESIZE: &str = "resize";
const RESIZE_ASYNC: &str = "resize_async";
const ENCODE: &str = "encode";
const ENCODE_ASYNC: &str = "encode_async";
const FREE: &str = "free";
const FORMAT: &str = "format";
const QUALITY: &str = "quality";
const NAME: &str = "name";
const WIDTH: &str = "width";
const HEIGHT: &str = "height";

/// The formats `encode` writes, as the `FORMAT_*` constants hold them.
const PNG: &str = "png";
const JPEG: &str = "jpeg";
const WEBP: &str = "webp";
const FORMATS: [(&str, Format); 3] = [
    (PNG, Format::Png),
    (JPEG, Format::Jpeg),
    (WEBP, Format::Webp),
];

/// What a call left out: a JPEG at nine tenths, as a browser's canvas writes one.
const DEFAULT_QUALITY: f64 = 0.9;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Format {
    Png,
    Jpeg,
    Webp,
}

/// One `encode`'s options, read before any work starts.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Asked {
    format: Format,
    /// JPEG's quality, 1 to 100.
    quality: u8,
}

fn asked(opts: Option<&Value>) -> Result<Asked> {
    let format = match opt(opts, FORMAT) {
        None | Some(Value::Nil) => Format::Jpeg,
        Some(Value::Str(word)) => FORMATS
            .iter()
            .find(|(name, _)| name == word)
            .map(|(_, format)| *format)
            .ok_or_else(|| anyhow!("`format` is an image::FORMAT_* constant, got {word:?}"))?,
        Some(other) => bail!("`format` is an image::FORMAT_* constant, got {other:?}"),
    };
    let quality = match opt(opts, QUALITY) {
        None | Some(Value::Nil) => DEFAULT_QUALITY,
        Some(Value::Num(quality)) => *quality,
        #[allow(clippy::cast_precision_loss, reason = "0 or 1")]
        Some(Value::Int(quality)) => *quality as f64,
        Some(other) => bail!("`quality` is 0 to 1, got {other:?}"),
    };
    if !(0.0..=1.0).contains(&quality) {
        bail!("`quality` is 0 to 1, got {quality}");
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "0 to 1 scaled to 1 to 100"
    )]
    let quality = (quality * 100.0).round().clamp(1.0, 100.0) as u8;
    Ok(Asked { format, quality })
}

/// The pixels `bytes` hold, turned as their EXIF orientation says, or `None`
/// for bytes that are no picture this reads.
fn decoded(bytes: &[u8]) -> Option<RgbaImage> {
    Some(
        balaur_asset::pixels::upright(bytes, None)
            .ok()?
            .into_rgba8(),
    )
}

fn encoded(picture: &RgbaImage, asked: Asked) -> image::ImageResult<Vec<u8>> {
    let mut out = Vec::new();
    match asked.format {
        Format::Png => picture.write_with_encoder(image::codecs::png::PngEncoder::new(&mut out))?,
        // JPEG has no alpha: a transparent pixel is written as its colour.
        Format::Jpeg => image::DynamicImage::ImageRgba8(picture.clone())
            .into_rgb8()
            .write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(
                &mut out,
                asked.quality,
            ))?,
        Format::Webp => {
            picture.write_with_encoder(image::codecs::webp::WebPEncoder::new_lossless(&mut out))?;
        }
    }
    Ok(out)
}

fn resized(picture: &RgbaImage, width: u32, height: u32) -> RgbaImage {
    image::imageops::resize(
        picture,
        width,
        height,
        image::imageops::FilterType::CatmullRom,
    )
}

/// What a script holds of a picture: its name and its size.
fn record(name: String, pixels: &RgbaImage) -> Value {
    Value::Map(vec![
        (NAME.into(), Value::Str(name)),
        (WIDTH.into(), Value::Int(i64::from(pixels.width()))),
        (HEIGHT.into(), Value::Int(i64::from(pixels.height()))),
    ])
}

/// `pixels` held under a new name, answered as the script's record.
fn held(eng: &Engine, pixels: RgbaImage) -> Value {
    let store = pictures::store(eng);
    let mut store = store.borrow_mut();
    let name = store.next_name();
    let answer = record(name.clone(), &pixels);
    store.hold(name, Arc::new(pixels));
    answer
}

/// Work on a worker whose pixels are held under a name taken now, once done.
fn held_off_frame(
    eng: &Engine,
    work: impl FnOnce() -> Option<RgbaImage> + Send + 'static,
) -> Value {
    let (name, arriving) = {
        let store = pictures::store(eng);
        let mut store = store.borrow_mut();
        (store.next_name(), store.arriving())
    };
    balaur_core::task::off_frame(eng, move || {
        let Some(pixels) = work() else {
            return Value::Nil;
        };
        let answer = record(name.clone(), &pixels);
        arriving
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((name, Arc::new(pixels)));
        answer
    })
}

/// The pixels of the picture a script names.
fn pixels_of(eng: &Engine, name: &str) -> Result<Arc<RgbaImage>> {
    pictures::store(eng)
        .borrow_mut()
        .get(name)
        .ok_or_else(|| anyhow!("no picture is named {name}: it was freed, or never made"))
}

/// A side a script asks for, 1 to the largest texture.
fn side(what: &str, asked: i64) -> Result<u32> {
    u32::try_from(asked)
        .ok()
        .filter(|side| (1..=MAX_SIDE).contains(side))
        .ok_or_else(|| anyhow!("`{what}` is 1 to {MAX_SIDE}, got {asked}"))
}

fn cropped(picture: &RgbaImage, (x, y, width, height): (i64, i64, i64, i64)) -> Result<RgbaImage> {
    let (width, height) = (side(WIDTH, width)?, side(HEIGHT, height)?);
    let inside = |at: i64, span: u32, whole: u32| {
        u32::try_from(at)
            .ok()
            .filter(|at| at.checked_add(span).is_some_and(|end| end <= whole))
    };
    let (Some(x), Some(y)) = (
        inside(x, width, picture.width()),
        inside(y, height, picture.height()),
    ) else {
        bail!(
            "the crop {x}, {y}, {width} by {height} is not inside a picture of {} by {}",
            picture.width(),
            picture.height()
        );
    };
    Ok(image::imageops::crop_imm(picture, x, y, width, height).to_image())
}

pub(crate) fn install(m: &mut Module<Engine>) {
    m.module_doc(
        "Pictures from bytes, PNG, JPEG, WebP, GIF or BMP: decoded and turned upright as their EXIF orientation says, cropped, resized and written again as bytes, each its own call. A decoded picture is held by its `name`, which a widget's `image`, a sprite's `texture` and `render::draw_texture_2d` draw, until `free` lets it go. Decoding, resizing and encoding a photo take tens of milliseconds each: their `_async` twins do the work off the frame.",
    );
    for (name, word) in [
        ("FORMAT_PNG", PNG),
        ("FORMAT_JPEG", JPEG),
        ("FORMAT_WEBP", WEBP),
    ] {
        m.constant(name, Value::Str(word.into()));
    }
    m.records(&[
        (
            "Picture",
            "{ name: string, width: int, height: int }",
            "A picture held decoded: the name it is drawn by, `picture:<n>`, and its size in pixels.",
        ),
        (
            "EncodeOptions",
            "{ format: string?, quality: float? }",
            "What `encode` writes: a `FORMAT_*` constant (JPEG unless named), and JPEG's `quality`, 0 to 1 (0.9 unless named). WebP is written lossless.",
        ),
    ]);
    m.describe(&[
        (DECODE, &[], "(data: bytes) -> Picture?", "The picture bytes hold, turned upright and held until `free`; nil for bytes that are no picture."),
        (DECODE_ASYNC, &[], "(data: bytes) -> int", "`decode` on a worker: the id `task::wait` answers the `Picture`, or nil, on once it is done. The picture is held from then on, waited on or not."),
        (CROP, &[], "(picture: string, x: int, y: int, width: int, height: int) -> Picture", "The part of a picture from the pixel `x`, `y` across `width` by `height`, held as a picture of its own. A part not wholly inside the picture is an error."),
        (RESIZE, &[], "(picture: string, width: int, height: int) -> Picture", "A picture drawn again at `width` by `height` pixels, 1 to 16384 each, held as a picture of its own."),
        (RESIZE_ASYNC, &[], "(picture: string, width: int, height: int) -> int", "`resize` on a worker: the id `task::wait` answers the `Picture` on once it is done."),
        (ENCODE, &[], "(picture: string, opts: EncodeOptions?) -> bytes", "A picture written as `opts` asks."),
        (ENCODE_ASYNC, &[], "(picture: string, opts: EncodeOptions?) -> int", "`encode` on a worker: the id `task::wait` answers the bytes on once it is done."),
        (FREE, &[], "(picture: string) -> bool", "Let a picture go, and the textures drawn from it; a widget still naming it draws its `alt_text`. False for a name no picture has."),
    ]);
    m.function(DECODE, |eng: &Engine, data: Value| {
        Ok(decoded(&into_bytes(data)?).map_or(Value::Nil, |pixels| held(eng, pixels)))
    })
    .effect(Effect::External);
    m.function(DECODE_ASYNC, |eng: &Engine, data: Value| {
        let bytes = into_bytes(data)?;
        Ok(held_off_frame(eng, move || decoded(&bytes)))
    })
    .effect(Effect::External);
    m.function(
        CROP,
        |eng: &Engine, (name, x, y, width, height): (&str, i64, i64, i64, i64)| {
            let part = cropped(&*pixels_of(eng, name)?, (x, y, width, height))?;
            Ok(held(eng, part))
        },
    )
    .effect(Effect::External);
    m.function(
        RESIZE,
        |eng: &Engine, (name, width, height): (&str, i64, i64)| {
            let (width, height) = (side(WIDTH, width)?, side(HEIGHT, height)?);
            Ok(held(eng, resized(&*pixels_of(eng, name)?, width, height)))
        },
    )
    .effect(Effect::External);
    m.function(
        RESIZE_ASYNC,
        |eng: &Engine, (name, width, height): (&str, i64, i64)| {
            let (width, height) = (side(WIDTH, width)?, side(HEIGHT, height)?);
            let pixels = pixels_of(eng, name)?;
            Ok(held_off_frame(eng, move || {
                Some(resized(&pixels, width, height))
            }))
        },
    )
    .effect(Effect::External);
    m.function(
        ENCODE,
        |eng: &Engine, (name, opts): (&str, Option<Value>)| {
            let asked = asked(opts.as_ref())?;
            Ok(Value::Bytes(encoded(&*pixels_of(eng, name)?, asked)?))
        },
    )
    .effect(Effect::Reads);
    m.function(
        ENCODE_ASYNC,
        |eng: &Engine, (name, opts): (&str, Option<Value>)| {
            let asked = asked(opts.as_ref())?;
            let pixels = pixels_of(eng, name)?;
            Ok(balaur_core::task::off_frame(eng, move || {
                encoded(&pixels, asked).map_or_else(
                    |why| balaur_core::handler::failed(why.to_string()),
                    Value::Bytes,
                )
            }))
        },
    )
    .effect(Effect::External);
    m.function(FREE, |eng: &Engine, name: &str| {
        Ok(pictures::store(eng).borrow_mut().free(name))
    })
    .effect(Effect::External);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(width: u32, height: u32) -> Vec<u8> {
        let mut out = Vec::new();
        image::DynamicImage::ImageRgba8(RgbaImage::from_pixel(
            width,
            height,
            image::Rgba([200, 40, 40, 255]),
        ))
        .write_with_encoder(image::codecs::png::PngEncoder::new(&mut out))
        .unwrap();
        out
    }

    fn format_of(bytes: &[u8]) -> image::ImageFormat {
        image::ImageReader::new(std::io::Cursor::new(bytes))
            .with_guessed_format()
            .unwrap()
            .format()
            .unwrap()
    }

    fn options(pairs: &[(&str, Value)]) -> Value {
        Value::Map(
            pairs
                .iter()
                .map(|(key, value)| ((*key).to_string(), value.clone()))
                .collect(),
        )
    }

    #[test]
    fn a_picture_is_written_in_each_format_at_its_own_size() {
        let pixels = decoded(&picture(64, 32)).unwrap();
        for (word, format) in [
            (PNG, image::ImageFormat::Png),
            (WEBP, image::ImageFormat::WebP),
            (JPEG, image::ImageFormat::Jpeg),
        ] {
            let asked = asked(Some(&options(&[(FORMAT, Value::text(word))]))).unwrap();
            let bytes = encoded(&pixels, asked).unwrap();
            assert_eq!(format_of(&bytes), format);
            assert_eq!(decoded(&bytes).unwrap().dimensions(), (64, 32));
        }
    }

    #[test]
    fn bytes_that_are_no_picture_decode_to_nothing() {
        assert!(decoded(&[1, 2, 3]).is_none());
    }

    #[test]
    fn a_crop_takes_the_part_asked_and_refuses_one_past_the_edge() {
        let pixels = decoded(&picture(10, 8)).unwrap();
        assert_eq!(cropped(&pixels, (2, 3, 4, 5)).unwrap().dimensions(), (4, 5));
        for bad in [(8, 0, 4, 2), (0, 0, 0, 2), (-1, 0, 2, 2), (0, 7, 2, 2)] {
            assert!(cropped(&pixels, bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn options_out_of_range_are_refused() {
        for bad in [
            options(&[(QUALITY, Value::Num(1.5))]),
            options(&[(FORMAT, Value::text("heic"))]),
        ] {
            assert!(asked(Some(&bad)).is_err(), "{bad:?}");
        }
    }
}
