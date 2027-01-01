//! Inline marks in a string: the small tag set a localized string carries.
//!
//! `[b]`, `[i]`, `[u]`, `[u=#rrggbb]`, `[s]`, `[o]`, `[color=#rrggbb]`,
//! `[background=#rrggbb]`, `[size=24]`, `[font=fonts/Mono.ttf]`,
//! `[wave amp=8 freq=4]`, `[url=target]` and `[hint=text]` wrap text; `[center]`, `[left]` and `[right]` set the block's alignment;
//! `[img=path width=32 height=32]` stands alone. Anything else in brackets is
//! text, so a string that was never markup still reads as it was written.

use crate::vocabulary::words as vocab;
use egui::Color32;

const COLOR: &str = "color";
const BACKGROUND: &str = "background";
const HINT: &str = "hint";
const UNDERLINE: &str = "u";
const URL: &str = "url";
const WAVE: &str = "wave";

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Span {
    pub(crate) text: String,
    pub(crate) bold: bool,
    pub(crate) italic: bool,
    pub(crate) lines: Lines,
    pub(crate) color: Option<Color32>,
    /// What is filled behind the run, line by line.
    pub(crate) background: Option<Color32>,
    /// A size in the request's pixels, over the block's.
    pub(crate) size: Option<SpanSize>,
    /// A font, as a text's `font` row names one, over the block's.
    pub(crate) font: Option<String>,
    /// Amplitude in pixels and frequency in cycles per second.
    pub(crate) wave: Option<(f32, f32)>,
    /// An inline picture the span stands in for, with its box.
    pub(crate) image: Option<Inline>,
    /// Which of the block's link targets this span reports when clicked.
    pub(crate) link: Option<u16>,
    /// Which of the block's hints this span shows on hover.
    pub(crate) hint: Option<u16>,
}

/// The lines a span draws with its glyphs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Lines {
    pub(crate) underline: bool,
    /// The underline's colour; `None` takes the block's, else the text's.
    pub(crate) underline_color: Option<Color32>,
    pub(crate) strikethrough: bool,
    pub(crate) overline: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Inline {
    pub(crate) path: String,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

/// Where lines sit in their block: start and end follow the text's
/// direction, left and right do not, and justify stretches every wrapped
/// line but the last to the width.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Align {
    Start,
    Center,
    End,
    Left,
    Right,
    Justify,
}

impl Align {
    /// The alignment a word names; anything else starts.
    #[must_use]
    pub fn of(word: &str) -> Self {
        use crate::vocabulary::words as w;
        match word {
            w::CENTER => Self::Center,
            w::END => Self::End,
            w::LEFT => Self::Left,
            w::RIGHT => Self::Right,
            w::JUSTIFY => Self::Justify,
            _ => Self::Start,
        }
    }

    #[must_use]
    pub fn word(self) -> &'static str {
        use crate::vocabulary::words as w;
        match self {
            Self::Start => w::START,
            Self::Center => w::CENTER,
            Self::End => w::END,
            Self::Left => w::LEFT,
            Self::Right => w::RIGHT,
            Self::Justify => w::JUSTIFY,
        }
    }
}

/// What a `[size]` asks: design pixels (`[size=30]`), or a share of the
/// text's own size (`[size=75%]`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SpanSize {
    Px(f32),
    Share(f32),
}

impl SpanSize {
    fn of(word: &str) -> Option<Self> {
        let (number, percent) = match word.strip_suffix('%') {
            Some(number) => (number, true),
            None => (word, false),
        };
        let size = number.parse::<f32>().ok().filter(|size| *size > 0.0)?;
        Some(if percent {
            Self::Share(size / 100.0)
        } else {
            Self::Px(size)
        })
    }

    /// In the unit `text`, the size of the text round it, is in; `scale` is
    /// a design pixel in that unit.
    pub(crate) fn in_text(self, text: f32, scale: f32) -> f32 {
        match self {
            Self::Px(size) => size * scale,
            Self::Share(share) => text * share,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Markup {
    pub(crate) spans: Vec<Span>,
    pub(crate) align: Option<Align>,
    /// What each `[url]` points at, in the order they opened.
    pub(crate) links: Vec<String>,
    /// What each `[hint]` says, in the order they opened.
    pub(crate) hints: Vec<String>,
}

/// What an underline is drawn in: the text's own colour or one its mark names.
#[derive(Clone, Copy)]
enum LineInk {
    Text,
    Named(Color32),
}

#[derive(Clone, Default)]
struct Style {
    bold: u32,
    italic: u32,
    strikethrough: u32,
    overline: u32,
    colors: Vec<Color32>,
    backgrounds: Vec<Color32>,
    underlines: Vec<LineInk>,
    sizes: Vec<SpanSize>,
    fonts: Vec<String>,
    waves: Vec<(f32, f32)>,
    links: Vec<u16>,
    hints: Vec<u16>,
}

impl Style {
    fn span(&self, text: String) -> Span {
        Span {
            text,
            bold: self.bold > 0,
            italic: self.italic > 0,
            lines: Lines {
                underline: !self.underlines.is_empty(),
                underline_color: match self.underlines.last() {
                    Some(LineInk::Named(color)) => Some(*color),
                    _ => None,
                },
                strikethrough: self.strikethrough > 0,
                overline: self.overline > 0,
            },
            color: self.colors.last().copied(),
            background: self.backgrounds.last().copied(),
            size: self.sizes.last().copied(),
            font: self.fonts.last().cloned(),
            wave: self.waves.last().copied(),
            image: None,
            link: self.links.last().copied(),
            hint: self.hints.last().copied(),
        }
    }
}

impl Style {
    /// Open or close a tag that styles the text after it. The block keeps a
    /// link's target and a hint's text once, and the spans carry the index,
    /// the way a colour rides on a span.
    fn apply(&mut self, tag: Tag, links: &mut Vec<String>, hints: &mut Vec<String>) {
        match tag {
            Tag::Toggle(mark, on) => {
                let count = match mark {
                    Mark::Bold => &mut self.bold,
                    Mark::Italic => &mut self.italic,
                    Mark::Strikethrough => &mut self.strikethrough,
                    Mark::Overline => &mut self.overline,
                };
                *count = if on {
                    *count + 1
                } else {
                    count.saturating_sub(1)
                };
            }
            Tag::Size(size) => push_or_pop(&mut self.sizes, size),
            Tag::Font(font) => push_or_pop(&mut self.fonts, font),
            Tag::Color(color) => push_or_pop(&mut self.colors, color),
            Tag::Background(color) => push_or_pop(&mut self.backgrounds, color),
            Tag::Underline(line) => push_or_pop(&mut self.underlines, line),
            Tag::Wave(wave) => push_or_pop(&mut self.waves, wave),
            Tag::Link(target) => scoped(links, &mut self.links, target),
            Tag::Hint(said) => scoped(hints, &mut self.hints, said),
            Tag::Align(_) | Tag::Image(_) => {}
        }
    }
}

/// Open or close one of the values the block keeps once and the spans point
/// at: a link's target, a hint's text.
fn scoped(pool: &mut Vec<String>, open: &mut Vec<u16>, value: Option<String>) {
    match value {
        Some(value) => {
            pool.push(value);
            open.push(u16::try_from(pool.len() - 1).unwrap_or(0));
        }
        None => {
            open.pop();
        }
    }
}

/// Split a string into styled runs. Adjacent text under one style is one
/// span, so a plain string is a single span.
pub(crate) fn parse(source: &str) -> Markup {
    let mut spans: Vec<Span> = Vec::new();
    let mut align = None;
    let mut links: Vec<String> = Vec::new();
    let mut hints: Vec<String> = Vec::new();
    let mut style = Style::default();
    let mut text = String::new();
    let mut rest = source;

    let flush = |text: &mut String, spans: &mut Vec<Span>, style: &Style| {
        if !text.is_empty() {
            spans.push(style.span(std::mem::take(text)));
        }
    };

    while let Some(open) = rest.find('[') {
        let Some(close) = rest[open..].find(']') else {
            break;
        };
        let tag = &rest[open + 1..open + close];
        let before = &rest[..open];
        let after = &rest[open + close + 1..];
        match tag_of(tag) {
            Some(Tag::Align(set)) => {
                text.push_str(before);
                if let Some(set) = set {
                    align = Some(set);
                }
            }
            Some(Tag::Image(inline)) => {
                text.push_str(before);
                flush(&mut text, &mut spans, &style);
                let mut span = style.span(String::from('\u{a0}'));
                span.image = Some(inline);
                spans.push(span);
            }
            None => {
                text.push_str(before);
                text.push('[');
                text.push_str(tag);
                text.push(']');
            }
            Some(styled) => {
                text.push_str(before);
                flush(&mut text, &mut spans, &style);
                style.apply(styled, &mut links, &mut hints);
            }
        }
        rest = after;
    }
    text.push_str(rest);
    flush(&mut text, &mut spans, &style);
    Markup {
        spans,
        align,
        links,
        hints,
    }
}

/// A mark that is on or off for the text it wraps, and nests.
#[derive(Clone, Copy)]
enum Mark {
    Bold,
    Italic,
    Strikethrough,
    Overline,
}

/// Open a scoped value, or close the innermost one.
fn push_or_pop<T>(stack: &mut Vec<T>, value: Option<T>) {
    match value {
        Some(value) => stack.push(value),
        None => {
            stack.pop();
        }
    }
}

enum Tag {
    /// A mark, and whether this tag opens it.
    Toggle(Mark, bool),
    Color(Option<Color32>),
    /// A colour behind the text; `None` closes.
    Background(Option<Color32>),
    /// A line under the text; `None` closes.
    Underline(Option<LineInk>),
    /// A size in the request's pixels; `None` closes.
    Size(Option<SpanSize>),
    /// A font, by the reference a `font` row takes; `None` closes.
    Font(Option<String>),
    Wave(Option<(f32, f32)>),
    /// `None` closes; the alignment stays what the opener set.
    Align(Option<Align>),
    Image(Inline),
    /// What a span reports when clicked; `None` closes.
    Link(Option<String>),
    /// What a span says on hover; `None` closes.
    Hint(Option<String>),
}

fn tag_of(tag: &str) -> Option<Tag> {
    let (closing, body) = match tag.strip_prefix('/') {
        Some(body) => (true, body.trim()),
        None => (false, tag.trim()),
    };
    let (name, args) = body.split_once(['=', ' ']).unwrap_or((body, ""));
    match (name, closing) {
        ("b", on) => Some(Tag::Toggle(Mark::Bold, !on)),
        ("i", on) => Some(Tag::Toggle(Mark::Italic, !on)),
        (UNDERLINE, true) => Some(Tag::Underline(None)),
        (UNDERLINE, false) if args.is_empty() => Some(Tag::Underline(Some(LineInk::Text))),
        (UNDERLINE, false) => {
            color_of(args.trim()).map(|c| Tag::Underline(Some(LineInk::Named(c))))
        }
        ("s", on) => Some(Tag::Toggle(Mark::Strikethrough, !on)),
        ("o", on) => Some(Tag::Toggle(Mark::Overline, !on)),
        (vocab::markup::SIZE, true) => Some(Tag::Size(None)),
        (vocab::markup::SIZE, false) => SpanSize::of(args.trim()).map(|size| Tag::Size(Some(size))),
        (vocab::markup::FONT, true) => Some(Tag::Font(None)),
        (vocab::markup::FONT, false) => {
            let font = args.trim();
            (!font.is_empty()).then(|| Tag::Font(Some(font.to_string())))
        }
        (COLOR, true) => Some(Tag::Color(None)),
        (COLOR, false) => color_of(args.trim()).map(|c| Tag::Color(Some(c))),
        (BACKGROUND, true) => Some(Tag::Background(None)),
        (BACKGROUND, false) => color_of(args.trim()).map(|c| Tag::Background(Some(c))),
        (WAVE, true) => Some(Tag::Wave(None)),
        (WAVE, false) => {
            let amp = number_arg(args, "amp").unwrap_or(4.0);
            let freq = number_arg(args, "freq").unwrap_or(2.0);
            Some(Tag::Wave(Some((amp, freq))))
        }
        (vocab::CENTER | vocab::RIGHT | vocab::LEFT, true) => Some(Tag::Align(None)),
        (vocab::CENTER, false) => Some(Tag::Align(Some(Align::Center))),
        (vocab::RIGHT, false) => Some(Tag::Align(Some(Align::Right))),
        (vocab::LEFT, false) => Some(Tag::Align(Some(Align::Left))),
        (URL, true) => Some(Tag::Link(None)),
        (URL, false) => {
            let target = args.trim();
            (!target.is_empty()).then(|| Tag::Link(Some(target.to_string())))
        }
        (HINT, true) => Some(Tag::Hint(None)),
        (HINT, false) => {
            let said = args.trim();
            (!said.is_empty()).then(|| Tag::Hint(Some(said.to_string())))
        }
        ("img", false) => {
            let (path, extra) = args.split_once(' ').unwrap_or((args, ""));
            let path = path.trim();
            if path.is_empty() {
                return None;
            }
            let width = number_arg(extra, "width").unwrap_or(0.0);
            let height = number_arg(extra, "height").unwrap_or(width);
            Some(Tag::Image(Inline {
                path: path.to_string(),
                width: if width > 0.0 { width } else { height },
                height,
            }))
        }
        _ => None,
    }
}

fn number_arg(args: &str, name: &str) -> Option<f32> {
    args.split_whitespace()
        .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
        .and_then(|v| v.parse().ok())
}

/// `#rgb`, `#rrggbb` or `#rrggbbaa`.
fn color_of(text: &str) -> Option<Color32> {
    // Cut by bytes below, so every character has to be one.
    let hex = text.strip_prefix('#').filter(|hex| hex.is_ascii())?;
    let channel = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    match hex.len() {
        3 => {
            let short = |i: usize| u8::from_str_radix(&hex[i..=i], 16).ok().map(|v| v * 17);
            Some(Color32::from_rgb(short(0)?, short(1)?, short(2)?))
        }
        6 => Some(Color32::from_rgb(channel(0)?, channel(2)?, channel(4)?)),
        8 => Some(Color32::from_rgba_unmultiplied(
            channel(0)?,
            channel(2)?,
            channel(4)?,
            channel(6)?,
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(markup: &Markup) -> Vec<&str> {
        markup.spans.iter().map(|s| s.text.as_str()).collect()
    }

    #[test]
    fn a_plain_string_is_one_span() {
        let parsed = parse("hello world");
        assert_eq!(texts(&parsed), ["hello world"]);
        assert!(!parsed.spans[0].bold);
        assert_eq!(parsed.align, None);
    }

    #[test]
    fn emphasis_splits_the_string_into_runs() {
        let parsed = parse("a [b]bold[/b] and [i]slanted[/i] word");
        assert_eq!(texts(&parsed), ["a ", "bold", " and ", "slanted", " word"]);
        assert!(parsed.spans[1].bold && !parsed.spans[1].italic);
        assert!(parsed.spans[3].italic && !parsed.spans[3].bold);
        assert!(!parsed.spans[4].italic);
    }

    #[test]
    fn a_colour_nests_and_pops_back_to_the_one_outside() {
        let parsed = parse("[color=#ff0000]red [color=#00ff00]green[/color] red[/color] plain");
        assert_eq!(texts(&parsed), ["red ", "green", " red", " plain"]);
        assert_eq!(parsed.spans[0].color, Some(Color32::from_rgb(255, 0, 0)));
        assert_eq!(parsed.spans[1].color, Some(Color32::from_rgb(0, 255, 0)));
        assert_eq!(parsed.spans[2].color, Some(Color32::from_rgb(255, 0, 0)));
        assert_eq!(parsed.spans[3].color, None);
    }

    #[test]
    fn a_background_and_an_underline_colour_ride_on_their_run() {
        let parsed = parse("a [background=#ff0000][u=#0000ff]b[/u] c[/background] [u]d[/u]");
        assert_eq!(texts(&parsed), ["a ", "b", " c", " ", "d"]);
        let red = Some(Color32::from_rgb(255, 0, 0));
        let [plain, both, filled, _, lined] = parsed.spans.as_slice() else {
            panic!("five runs, not {}", parsed.spans.len());
        };
        assert_eq!((plain.background, plain.lines.underline), (None, false));
        assert_eq!(both.background, red);
        assert!(both.lines.underline);
        assert_eq!(
            both.lines.underline_color,
            Some(Color32::from_rgb(0, 0, 255))
        );
        assert_eq!((filled.background, filled.lines.underline), (red, false));
        assert!(lined.lines.underline);
        assert_eq!(lined.lines.underline_color, None);
        assert_eq!(texts(&parse("[u=nobody]x")), ["[u=nobody]x"]);
    }

    #[test]
    fn a_wave_carries_its_amplitude_and_frequency() {
        let parsed = parse("[wave amp=8 freq=3]hi[/wave]");
        assert_eq!(parsed.spans[0].wave, Some((8.0, 3.0)));
        assert_eq!(parse("[wave]hi[/wave]").spans[0].wave, Some((4.0, 2.0)));
    }

    #[test]
    fn alignment_is_a_block_property_not_a_span() {
        let parsed = parse("[center]title[/center]");
        assert_eq!(texts(&parsed), ["title"]);
        assert_eq!(parsed.align, Some(Align::Center));
        assert_eq!(parse("[right]x").align, Some(Align::Right));
    }

    #[test]
    fn an_image_is_a_span_of_its_own_with_a_box() {
        let parsed = parse("coin [img=icons/coin.png width=24] each");
        assert_eq!(parsed.spans.len(), 3);
        let image = parsed.spans[1].image.as_ref().unwrap();
        assert_eq!(image.path, "icons/coin.png");
        assert_eq!((image.width, image.height), (24.0, 24.0));
    }

    #[test]
    fn underline_strike_and_overline_each_mark_their_own_run() {
        let parsed = parse("a[u]b[s]c[/s][/u][o]d[/o]e");
        assert_eq!(texts(&parsed), ["a", "b", "c", "d", "e"]);
        let marks: Vec<(bool, bool, bool)> = parsed
            .spans
            .iter()
            .map(|s| (s.lines.underline, s.lines.strikethrough, s.lines.overline))
            .collect();
        assert_eq!(
            marks,
            [
                (false, false, false),
                (true, false, false),
                (true, true, false),
                (false, false, true),
                (false, false, false)
            ]
        );
    }

    #[test]
    fn a_size_and_a_font_nest_and_pop_back() {
        let parsed = parse("[size=30]big [font=mono]code[/font][/size] [size=x]plain");
        assert_eq!(texts(&parsed), ["big ", "code", " [size=x]plain"]);
        assert_eq!(parsed.spans[0].size, Some(SpanSize::Px(30.0)));
        assert_eq!(parsed.spans[1].font.as_deref(), Some("mono"));
        assert_eq!(parsed.spans[1].size, Some(SpanSize::Px(30.0)));
        assert_eq!(parsed.spans[2].size, None);
        assert_eq!(parsed.spans[2].font, None);
    }

    #[test]
    fn a_size_in_percent_is_a_share_of_the_text_s_own() {
        let parsed = parse("[size=75%]el[/size] [b]vaso[/b]");
        assert_eq!(parsed.spans[0].size, Some(SpanSize::Share(0.75)));
        assert!((SpanSize::Share(0.75).in_text(20.0, 2.0) - 15.0).abs() < 1e-6);
        assert!((SpanSize::Px(30.0).in_text(20.0, 2.0) - 60.0).abs() < 1e-6);
        assert_eq!(texts(&parse("[size=0%]x")), ["[size=0%]x"]);
    }

    #[test]
    fn brackets_that_are_not_a_tag_stay_in_the_text() {
        assert_eq!(
            texts(&parse("press [Space] to jump")),
            ["press [Space] to jump"]
        );
        assert_eq!(texts(&parse("a [ b")), ["a [ b"]);
    }

    #[test]
    fn short_and_long_hex_colours_both_parse() {
        assert_eq!(color_of("#fff"), Some(Color32::from_rgb(255, 255, 255)));
        assert_eq!(
            color_of("#10203040"),
            Some(Color32::from_rgba_unmultiplied(16, 32, 48, 64))
        );
        assert_eq!(color_of("red"), None);
    }

    #[test]
    fn a_colour_with_a_wide_letter_in_it_is_no_colour() {
        for hex in ["#\u{e9}1", "#a\u{e9}123", "#a\u{e9}12345"] {
            for mark in ["color", "background", "u"] {
                let text = format!("[{mark}={hex}]x");
                assert_eq!(texts(&parse(&text)), [text.as_str()]);
            }
        }
    }
}
