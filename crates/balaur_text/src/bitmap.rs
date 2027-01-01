//! AngelCode bitmap fonts: a pixel font drawn as the artist drew it.
//!
//! A `.fnt` descriptor names a page image and gives every glyph's box on it,
//! its bearings and its advance. Nothing here is shaped — a bitmap font has
//! one glyph per character and no contextual forms — so this lays out by
//! advance and kerning, and hands back the same [`super::Shaped`] the vector
//! path does. The page is copied into the atlas once, so a bitmap glyph and a
//! rasterised one come from the same texture.

use std::collections::HashMap;

use crate::vocabulary::words;
use egui::{Rect, Vec2, pos2, vec2};

/// One character's box on the page, in page pixels.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Glyph {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
    /// Where the box sits relative to the pen, down being positive.
    pub(crate) offset: Vec2,
    /// How far the pen moves after it.
    pub(crate) advance: f32,
}

/// A parsed `.fnt` and the page it draws from.
#[derive(Clone, Debug, Default)]
pub struct BitmapFont {
    /// Project-relative path to the page image.
    pub page: String,
    /// The size the font was authored at, in pixels.
    pub size: f32,
    /// Distance between baselines, in page pixels.
    pub line_height: f32,
    /// From a line's top down to its baseline, in page pixels.
    pub base: f32,
    pub(crate) glyphs: HashMap<char, Glyph>,
    pub(crate) kerning: HashMap<(char, char), f32>,
}

/// One `key=value` pair off a `.fnt` line.
fn field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    for part in line.split_whitespace() {
        if let Some(value) = part.strip_prefix(key)
            && value.starts_with('=')
        {
            return Some(value[1..].trim_matches('"'));
        }
    }
    None
}

fn number(line: &str, key: &str) -> Option<f32> {
    field(line, key)?.parse().ok()
}

/// Parse the text form of a `.fnt`. The binary form is not read: every tool
/// that writes one writes this too, and it is the form a person can diff.
///
/// # Errors
/// If the descriptor names no page or declares no glyph.
pub fn parse(source: &str) -> anyhow::Result<BitmapFont> {
    let mut font = BitmapFont {
        size: 16.0,
        ..BitmapFont::default()
    };
    for line in source.lines() {
        let line = line.trim();
        let Some(kind) = line.split_whitespace().next() else {
            continue;
        };
        match kind {
            words::INFO => {
                if let Some(size) = number(line, words::markup::SIZE) {
                    font.size = size.abs().max(1.0);
                }
            }
            words::COMMON => {
                font.line_height = number(line, "lineHeight").unwrap_or(font.size);
                font.base = number(line, "base").unwrap_or(0.0);
            }
            // Only the first page: a font spread over several is a font whose
            // glyphs cannot share one atlas region, and none of ours are.
            words::PAGE => {
                if font.page.is_empty()
                    && let Some(file) = field(line, "file")
                {
                    font.page = file.to_string();
                }
            }
            words::CHAR => {
                let Some(id) = number(line, "id") else {
                    continue;
                };
                let Some(character) = u32::try_from(id as i64).ok().and_then(char::from_u32) else {
                    continue;
                };
                font.glyphs.insert(
                    character,
                    Glyph {
                        x: number(line, "x").unwrap_or(0.0),
                        y: number(line, "y").unwrap_or(0.0),
                        width: number(line, "width").unwrap_or(0.0),
                        height: number(line, "height").unwrap_or(0.0),
                        offset: vec2(
                            number(line, "xoffset").unwrap_or(0.0),
                            number(line, "yoffset").unwrap_or(0.0),
                        ),
                        advance: number(line, "xadvance").unwrap_or(0.0),
                    },
                );
            }
            words::KERNING => {
                let first = number(line, "first")
                    .and_then(|v| u32::try_from(v as i64).ok())
                    .and_then(char::from_u32);
                let second = number(line, "second")
                    .and_then(|v| u32::try_from(v as i64).ok())
                    .and_then(char::from_u32);
                if let (Some(first), Some(second)) = (first, second) {
                    font.kerning
                        .insert((first, second), number(line, "amount").unwrap_or(0.0));
                }
            }
            _ => {}
        }
    }
    if font.page.is_empty() {
        anyhow::bail!("a bitmap font needs a `page` line naming its image");
    }
    if font.glyphs.is_empty() {
        anyhow::bail!("a bitmap font declares no `char` lines");
    }
    if font.line_height <= 0.0 {
        font.line_height = font.size;
    }
    if font.base <= 0.0 {
        font.base = font.line_height;
    }
    Ok(font)
}

/// The project path of the page a `.fnt` at `path` draws from: beside the
/// descriptor, as the tool that wrote it left it. `None` for one that does
/// not parse.
#[must_use]
pub fn page_of(path: &str, source: &str) -> Option<String> {
    let page = parse(source).ok()?.page;
    Some(match path.rsplit_once('/') {
        Some((directory, _)) => format!("{directory}/{page}"),
        None => page,
    })
}

impl BitmapFont {
    /// Lay `text` out at `size` pixels, over a page already placed in the
    /// atlas at `region` and `page_size` pixels across.
    ///
    /// One glyph per character, advanced and kerned: a bitmap font has no
    /// contextual forms, so there is nothing to shape.
    pub(crate) fn layout(
        &self,
        text: &str,
        size: f32,
        region: Rect,
        page_size: Vec2,
    ) -> super::Shaped {
        // Authored at `self.size`; asked for at `size`.
        let scale = size / self.size;
        let mut quads = Vec::new();
        let mut pen = 0.0f32;
        let mut widest = 0.0f32;
        let mut top = 0.0f32;
        let mut previous: Option<char> = None;
        for (offset, character) in text.char_indices() {
            if character == '\n' {
                widest = widest.max(pen);
                pen = 0.0;
                top += self.line_height * scale;
                previous = None;
                continue;
            }
            let Some(glyph) = self.glyphs.get(&character) else {
                previous = Some(character);
                continue;
            };
            if let Some(before) = previous
                && let Some(amount) = self.kerning.get(&(before, character))
            {
                pen += amount * scale;
            }
            if glyph.width > 0.0 && glyph.height > 0.0 {
                let at = pos2(pen + glyph.offset.x * scale, top + glyph.offset.y * scale);
                // The page's own pixels, as a fraction of the atlas.
                let uv_min = pos2(
                    region.min.x + glyph.x / page_size.x * region.width(),
                    region.min.y + glyph.y / page_size.y * region.height(),
                );
                let uv_max = pos2(
                    region.min.x + (glyph.x + glyph.width) / page_size.x * region.width(),
                    region.min.y + (glyph.y + glyph.height) / page_size.y * region.height(),
                );
                quads.push(super::Quad {
                    rect: Rect::from_min_size(at, vec2(glyph.width * scale, glyph.height * scale)),
                    uv: Rect::from_min_max(uv_min, uv_max),
                    color: None,
                    link: None,
                    hint: None,
                    start: u32::try_from(offset).unwrap_or(u32::MAX),
                    // The page carries its own colour, as an emoji does: the
                    // label's tint would otherwise wash the art out.
                    colored: true,
                    wave: None,
                });
            }
            pen += glyph.advance * scale;
            previous = Some(character);
        }
        widest = widest.max(pen);
        super::Shaped {
            size: vec2(widest, top + self.line_height * scale),
            baseline: self.base * scale,
            quads,
            behind: Vec::new(),
            lines: Vec::new(),
            elided: false,
            pictures: Vec::new(),
            links: Vec::new(),
            hints: Vec::new(),
            text: text.to_string(),
        }
    }
}

/// A two-glyph face over a 128-pixel page, for the tests here and the
/// shaper's.
#[cfg(test)]
pub(crate) const SAMPLE: &str = r#"
info face="Pixel" size=16
common lineHeight=18 base=14 scaleW=128 scaleH=128 pages=1
page id=0 file="pixel_0.png"
chars count=2
char id=65 x=0 y=0 width=8 height=10 xoffset=0 yoffset=2 xadvance=9
char id=66 x=8 y=0 width=8 height=10 xoffset=0 yoffset=2 xadvance=9
kernings count=1
kerning first=65 second=66 amount=-1
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_descriptor_reads_its_page_glyphs_and_kerning() {
        let font = parse(SAMPLE).expect("the sample parses");
        assert_eq!(font.page, "pixel_0.png");
        assert!((font.size - 16.0).abs() < f32::EPSILON);
        assert!((font.line_height - 18.0).abs() < f32::EPSILON);
        assert_eq!(font.glyphs.len(), 2);
        assert!(
            font.kerning
                .get(&('A', 'B'))
                .is_some_and(|v| (v + 1.0).abs() < f32::EPSILON)
        );
    }

    #[test]
    fn a_descriptor_with_no_page_is_an_error() {
        assert!(parse("info face=\"x\" size=16\nchar id=65 x=0 y=0").is_err());
    }

    // Kerning pulls the pair together, so `AB` is narrower than twice `A`.
    #[test]
    fn kerning_narrows_the_pair() {
        let font = parse(SAMPLE).expect("the sample parses");
        let region = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let page = vec2(128.0, 128.0);
        let one = font.layout("A", 16.0, region, page);
        let pair = font.layout("AB", 16.0, region, page);
        assert!(pair.size.x < one.size.x * 2.0);
        assert_eq!(pair.quads.len(), 2);
    }

    #[test]
    fn a_bigger_size_scales_the_boxes() {
        let font = parse(SAMPLE).expect("the sample parses");
        let region = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let page = vec2(128.0, 128.0);
        let small = font.layout("A", 16.0, region, page);
        let large = font.layout("A", 32.0, region, page);
        assert!((large.size.x - small.size.x * 2.0).abs() < 0.01);
        assert!((large.baseline - 28.0).abs() < 0.01, "its `base`, twice");
    }
}
