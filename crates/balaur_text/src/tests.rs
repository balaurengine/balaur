use std::sync::Arc;

use super::*;

fn faces() -> Vec<crate::fonts::FontFace> {
    vec![crate::fonts::FontFace {
        name: "SourceSans3-Regular".into(),
        path: "fonts/SourceSans3-Regular.ttf".into(),
        system: false,
        bytes: Arc::new(include_bytes!("../../../editor/fonts/SourceSans3-Regular.ttf").to_vec()),
        tweak: crate::fonts::FaceTweak::default(),
    }]
}

/// A shaper over [`faces`] that may ask the operating system, as a project's does.
fn asking() -> TextState {
    TextState::over(ProjectFonts::new(&faces(), "en-US").with_system_fonts())
}

/// Whether a face on this machine covers `c`. Off CI a machine without one
/// skips the test. CI installs a face for every script these tests shape, so a
/// missing one there fails instead of passing having shaped nothing.
pub(crate) fn covered(state: &mut TextState, c: char) -> bool {
    let covered = state.covers(c);
    assert!(
        covered || std::env::var_os("CI").is_none(),
        "no face covers {c:?} on a CI runner"
    );
    if !covered {
        eprintln!("skipped: no face covers {c:?} on this machine");
    }
    covered
}

fn shape(text: &str, width: Option<f32>) -> (TextState, Shaped) {
    let mut state = asking();
    let mut request = Request::new(text, 20.0);
    request.width = width;
    request.markup = true;
    let shaped = state.layout(&request.as_ref(), 1.0);
    (state, shaped)
}

// A face the machine happens to have must not change a measurement, or
// two platforms answer differently and a width in state desyncs a replay.
#[test]
fn a_system_face_does_not_reach_a_measurement() {
    let request = Request::new("measure me", 24.0);
    // The project's face alone, and the same with a system face behind it.
    let own = vec![faces()[0].clone()];
    let mut with_system = own.clone();
    with_system.push(crate::fonts::FontFace {
        name: "system:pretend".into(),
        path: String::new(),
        system: true,
        bytes: std::sync::Arc::new(
            include_bytes!("../../../editor/fonts/JetBrainsMono-Regular.ttf").to_vec(),
        ),
        tweak: crate::fonts::FaceTweak::default(),
    });
    let strict = TextState::new(&own, "en-US").measure(&request);
    let loose = TextState::new(&with_system, "en-US").measure(&request);
    assert_eq!(strict, loose, "a system face changed a measurement");
}

// A script the project's faces lack draws in the face the system picks, and
// whoever holds faces of its own hears of it. Tofu is one box for every
// character, so two glyphs drawn alike say nothing was found.
#[test]
fn a_character_no_project_face_draws_takes_up_the_face_the_system_picks() {
    let text = Request::new("日本", 20.0);
    let tofu = TextState::new(&faces(), "en-US").shape(&text);
    assert_eq!(tofu.quads[0].uv, tofu.quads[1].uv);
    let mut state = asking();
    let before = state.generation();
    if !covered(&mut state, '日') {
        return;
    }
    assert_ne!(state.generation(), before, "egui never hears of the face");
    assert!(state.host.faces().iter().any(|face| face.system));
    let drawn = state.shape(&text);
    assert_ne!(drawn.quads[0].uv, drawn.quads[1].uv);
}

// A project's text in what its faces draw never reads the system's fonts,
// which is what keeps them off the way to the first frame.
#[test]
fn text_the_project_draws_takes_up_no_system_face() {
    let mut state = asking();
    state.shape(&Request::new("plain, café, Привет", 20.0));
    assert!(state.host.faces().iter().all(|face| !face.system));
}

#[test]
fn a_project_with_system_fonts_off_asks_for_no_face() {
    let mut state = TextState::new(&faces(), "en-US");
    state.shape(&Request::new("日本", 20.0));
    assert!(state.host.faces().iter().all(|face| !face.system));
}

#[test]
fn a_system_face_draws_only_what_the_project_lacks() {
    let mut state = asking();
    let own = state.shape(&Request::new("a", 20.0)).quads[0].uv;
    let beside = state.shape(&Request::new("a日", 20.0)).quads[0].uv;
    assert_eq!(own, beside);
}

// Measuring reads the project's faces alone, whatever drawing has taken up:
// a width that moved here would desync a replay on another machine.
#[test]
fn taking_up_a_system_face_does_not_move_a_measurement() {
    let mut state = asking();
    let request = Request::new("日本", 24.0);
    let before = state.measure(&request);
    state.shape(&request);
    assert_eq!(before, state.measure(&request));
}

// Two sizes a hair apart share a bucket, so the atlas holds one set of
// glyphs for both and a zooming camera re-shapes rarely.
#[test]
fn near_sizes_land_in_one_bucket() {
    assert!((bucket(24.0) - bucket(24.2)).abs() < f32::EPSILON);
    assert!(bucket(24.0) >= 24.0, "a bucket never shrinks the text");
    assert!(bucket(48.0) > bucket(24.0));
}

// The world reads the same pixels the widgets do, so the atlas has to
// hold them rather than hand them straight to egui.
#[test]
fn a_shaped_glyph_lands_in_the_atlas_and_moves_its_revision() {
    let (state, shaped) = shape("A", None);
    assert_eq!(shaped.quads.len(), 1);
    let atlas = state.atlas();
    assert!(atlas.revision() > 0, "rasterising bumps the revision");
    let side = atlas.side();
    assert_eq!(atlas.rgba().len(), side * side * 4);
    // The quad's UV names the box the glyph was written into; something
    // in it has to be opaque, or the upload carries nothing.
    let uv = shaped.quads[0].uv;
    let x0 = (uv.min.x * side as f32) as usize;
    let y0 = (uv.min.y * side as f32) as usize;
    let x1 = (uv.max.x * side as f32).ceil() as usize;
    let y1 = (uv.max.y * side as f32).ceil() as usize;
    let inked =
        (y0..y1).any(|row| (x0..x1).any(|column| atlas.rgba()[(row * side + column) * 4 + 3] > 0));
    assert!(inked, "the glyph's box in the atlas is blank");
}

// Filling the page doubles it rather than starting over, so a glyph
// already rasterised keeps its pixels and is never drawn again.
#[test]
fn an_atlas_that_fills_up_doubles_instead_of_starting_over() {
    let mut state = asking();
    let ask = |state: &mut TextState, text: String| state.shape(&Request::new(&text, 64.0));
    let opened = state.atlas().side();
    // Enough distinct glyphs at a size that fills a small page.
    for c in 'a'..='z' {
        ask(&mut state, c.to_string());
    }
    for c in 'A'..='Z' {
        ask(&mut state, c.to_string());
    }
    let grown = state.atlas().side();
    assert!(
        grown > opened,
        "the atlas stayed at {opened} and wiped instead"
    );
    assert_eq!(state.atlas().rgba().len(), grown * grown * 4);
    // The first glyph still has ink where its UV says, which a reset
    // would have taken away.
    let shaped = ask(&mut state, "a".to_owned());
    let uv = shaped.quads[0].uv;
    let rgba = state.atlas().rgba();
    let x0 = (uv.min.x * grown as f32) as usize;
    let y0 = (uv.min.y * grown as f32) as usize;
    let x1 = (uv.max.x * grown as f32).ceil() as usize;
    let y1 = (uv.max.y * grown as f32).ceil() as usize;
    let inked = (y0..y1).any(|row| (x0..x1).any(|column| rgba[(row * grown + column) * 4 + 3] > 0));
    assert!(inked, "the glyph's box in the grown atlas is blank");
}

/// [`bitmap::SAMPLE`]'s page, every pixel telling where it sits, so a quad
/// reading the wrong box reads the wrong values.
fn sample_page() -> (image::RgbaImage, Vec<u8>) {
    let page = image::RgbaImage::from_fn(128, 128, |x, y| {
        image::Rgba([(x * 2) as u8, (y * 2) as u8, 77, 255])
    });
    let mut png = Vec::new();
    page.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("the page encodes");
    (page, png)
}

/// `AB` laid out in [`bitmap::SAMPLE`], filed as `pixel`.
fn shape_pixel(state: &mut TextState) -> Rc<Shaped> {
    let mut request = Request::new("AB", 16.0);
    request.font = "pixel".into();
    state.shape(&request)
}

/// Each quad's box in the atlas holds the page's pixels for its glyph: `A`
/// at the page's origin, `B` eight pixels right of it.
fn assert_quads_read_the_page(state: &TextState, shaped: &Shaped, page: &image::RgbaImage) {
    assert_eq!(shaped.quads.len(), 2, "both glyphs are drawn");
    let side = state.atlas().side();
    let rgba = state.atlas().rgba();
    for (quad, glyph_x) in shaped.quads.iter().zip([0u32, 8]) {
        let x0 = (quad.uv.min.x * side as f32).round() as usize;
        let y0 = (quad.uv.min.y * side as f32).round() as usize;
        let x1 = (quad.uv.max.x * side as f32).round() as usize;
        let y1 = (quad.uv.max.y * side as f32).round() as usize;
        assert_eq!((x1 - x0, y1 - y0), (8, 10), "a glyph quotes {:?}", quad.uv);
        for row in 0..10 {
            for column in 0..8 {
                let at = ((y0 + row) * side + x0 + column) * 4;
                let want = page.get_pixel(glyph_x + column as u32, row as u32).0;
                assert_eq!(
                    rgba[at..at + 4],
                    want,
                    "pixel ({column}, {row}) of the glyph at {glyph_x} in an atlas of {side}"
                );
            }
        }
    }
}

// A page's box is a fraction of the side like a glyph's UV, so after the
// atlas doubles a bitmap face has to quote the grown side or it reads a
// box twice as large.
#[test]
fn a_bitmap_face_reads_its_own_page_after_the_atlas_doubles() {
    let mut state = asking();
    let (page, png) = sample_page();
    state
        .add_bitmap_font("fonts/pixel.fnt", bitmap::SAMPLE, &png)
        .expect("the sample loads");
    state.host.define_bitmap("pixel", "fonts/pixel.fnt");
    let before = shape_pixel(&mut state);
    assert_quads_read_the_page(&state, &before, &page);
    let opened = state.atlas().side();
    for c in ('a'..='z').chain('A'..='Z') {
        state.shape(&Request::new(&c.to_string(), 64.0));
    }
    assert!(state.atlas().side() > opened, "the atlas never doubled");
    let after = shape_pixel(&mut state);
    assert_quads_read_the_page(&state, &after, &page);
}

// A reset blanks the atlas; a page nothing would draw again is written
// back, wherever the fresh packing puts it.
#[test]
fn a_bitmap_face_reads_its_own_page_after_the_atlas_starts_over() {
    let mut state = asking();
    // A glyph first, so the page does not sit where a reset would put it.
    state.shape(&Request::new("W", 64.0));
    let (page, png) = sample_page();
    state
        .add_bitmap_font("fonts/pixel.fnt", bitmap::SAMPLE, &png)
        .expect("the sample loads");
    state.host.define_bitmap("pixel", "fonts/pixel.fnt");
    let before = shape_pixel(&mut state);
    assert_quads_read_the_page(&state, &before, &page);
    state.forget_shaped();
    let after = shape_pixel(&mut state);
    assert_ne!(
        before.quads[0].uv, after.quads[0].uv,
        "the page did not move"
    );
    assert_quads_read_the_page(&state, &after, &page);
}

// A UV is a fraction of the side, so a quad placed before the glyph that
// doubled the atlas reads another glyph's cell unless it is placed again.
#[test]
fn a_block_that_grows_the_atlas_quotes_the_grown_side_in_every_quad() {
    let mut state = TextState::new(&faces(), "en-US");
    let opened = state.atlas().side();
    let shaped = state.shape(&Request::new("Sphinx of black quartz, judge my vow", 96.0));
    let side = state.atlas().side();
    assert!(side > opened, "the block fitted a page of {opened}");
    for quad in &shaped.quads {
        let quoted = quad.uv.size() * side as f32;
        assert!(
            (quoted - quad.rect.size()).abs().max_elem() < 0.01,
            "a glyph of {:?} pixels quotes {quoted:?} of the atlas",
            quad.rect.size()
        );
    }
    // Filed under the atlas it left, so asking again is the same block.
    let again = state.shape(&Request::new("Sphinx of black quartz, judge my vow", 96.0));
    assert!(Rc::ptr_eq(&shaped, &again));
}

// A second consumer must see a stable atlas: shaping the same run twice
// comes from the cache and writes nothing new.
#[test]
fn shaping_the_same_run_twice_writes_the_atlas_once() {
    let mut state = asking();
    let request = Request::new("steady", 20.0);
    state.shape(&request);
    let after_first = state.atlas().revision();
    state.shape(&request);
    assert_eq!(after_first, state.atlas().revision());
}

// The cache is bounded, but a block met again as it fills is kept: only one
// unseen for two fillings is laid out anew.
#[test]
fn a_block_met_again_as_the_cache_fills_is_not_laid_out_again() {
    let mut state = TextState::over(ProjectFonts::new(&faces(), "en-US"));
    let kept = Request::new("kept", 20.0);
    let mut others = (0..).map(|i| Request::new(&format!("{i}"), 20.0));
    let first = state.shape(&kept);
    for other in others.by_ref().take(Layouts::MOST) {
        state.shape(&other);
    }
    assert!(Rc::ptr_eq(&first, &state.shape(&kept)), "laid out again");
    for other in others.take(Layouts::MOST * 2) {
        state.shape(&other);
    }
    assert!(
        !Rc::ptr_eq(&first, &state.shape(&kept)),
        "control: a block unseen that long is let go"
    );
}

#[test]
fn latin_text_shapes_to_one_quad_per_letter_left_to_right() {
    let (_, shaped) = shape("abc", None);
    assert_eq!(shaped.quads.len(), 3);
    assert!(shaped.quads[0].rect.min.x < shaped.quads[1].rect.min.x);
    assert!(shaped.quads[1].rect.min.x < shaped.quads[2].rect.min.x);
    assert!(shaped.size.x > 0.0 && shaped.size.y > 0.0);
}

#[test]
fn a_marked_up_colour_lands_on_its_own_glyphs_only() {
    let (_, shaped) = shape("a[color=#ff0000]b[/color]c", None);
    let colours: Vec<Option<Color32>> = shaped.quads.iter().map(|q| q.color).collect();
    assert_eq!(colours, [None, Some(Color32::from_rgb(255, 0, 0)), None]);
}

#[test]
fn a_width_breaks_a_long_line_into_more_than_one() {
    let (_, one) = shape("one two three four five six", None);
    let (_, wrapped) = shape("one two three four five six", Some(80.0));
    assert!(wrapped.size.y > one.size.y, "wrapping adds rows");
    assert!(wrapped.size.x <= 80.0 + f32::EPSILON);
}

#[test]
fn hebrew_runs_right_to_left_when_a_face_covers_it() {
    let (mut state, shaped) = shape("שלום", None);
    if !covered(&mut state, 'ש') {
        return;
    }
    assert_eq!(shaped.quads.len(), 4);
    // The first letter of the word is drawn at the right edge.
    assert!(shaped.quads[0].rect.min.x > shaped.quads[3].rect.min.x);
}

#[test]
fn arabic_letters_join_into_contextual_forms_when_a_face_covers_it() {
    let (mut state, joined) = shape("سلام", None);
    if !covered(&mut state, 'س') {
        return;
    }
    let (_, isolated) = shape("س ل ا م", None);
    // Joined forms are narrower than the same letters set apart.
    assert!(joined.size.x < isolated.size.x);
    assert_eq!(isolated.quads.len(), 4);
    // Lam and alef fuse into one glyph, which only a shaper produces —
    // and only on a face that carries the ligature, which the one Windows
    // picks does not. Ask this face before asserting it.
    let (_, ligature) = shape("\u{644}\u{627}", None);
    if ligature.quads.len() == 1 {
        assert_eq!(joined.quads.len(), 3);
    }
}

fn tweaked(tweak: crate::fonts::FaceTweak) -> Vec<crate::fonts::FontFace> {
    let mut faces = vec![faces()[0].clone()];
    faces[0].tweak = tweak;
    faces
}

fn plain(text: &str, size: f32) -> Request {
    Request::new(text, size)
}

// The import's `scale` sizes the face the way egui's `FontTweak` does:
// its glyphs, their advances and, for the chain's first face, the line.
#[test]
fn a_face_scale_draws_and_measures_its_glyphs_larger() {
    let request = plain("abc", 20.0);
    let mut plain_state = TextState::new(&tweaked(crate::fonts::FaceTweak::default()), "en-US");
    let mut doubled = TextState::new(
        &tweaked(crate::fonts::FaceTweak {
            scale: 2.0,
            ..Default::default()
        }),
        "en-US",
    );
    let (one, two) = (plain_state.measure(&request), doubled.measure(&request));
    assert!((two.x - one.x * 2.0).abs() < 1.0, "{one:?} against {two:?}");
    assert!((two.y - one.y * 2.0).abs() < 1.0, "{one:?} against {two:?}");
    let (small, large) = (plain_state.shape(&request), doubled.shape(&request));
    let tall = |shaped: &Shaped| shaped.quads[0].rect.height();
    assert!(
        (tall(&large) - tall(&small) * 2.0).abs() < 2.0,
        "{} against {}",
        tall(&small),
        tall(&large)
    );
    assert_eq!(large.size, two, "drawing and measuring disagree");
}

#[test]
fn a_fallback_face_scales_only_its_own_glyphs() {
    let icon = |scale: f32| crate::fonts::FontFace {
        name: "Phosphor".into(),
        path: "fonts/Phosphor.ttf".into(),
        system: false,
        bytes: Arc::new(include_bytes!("../../../editor/fonts/Phosphor.ttf").to_vec()),
        tweak: crate::fonts::FaceTweak {
            scale,
            ..Default::default()
        },
    };
    let request = plain("a\u{e3ee}", 20.0);
    let mut quads = Vec::new();
    let mut sizes = Vec::new();
    for scale in [1.0, 2.0] {
        let faces = vec![faces()[0].clone(), icon(scale)];
        let mut state = TextState::new(&faces, "en-US");
        let shaped = state.shape(&request);
        assert_eq!(shaped.quads.len(), 2, "the letter and the icon both drew");
        quads.push((shaped.quads[0].rect, shaped.quads[1].rect));
        sizes.push((state.measure(&request), shaped.size));
    }
    let ((letter, mark), (letter_scaled, mark_scaled)) = (quads[0], quads[1]);
    assert_eq!(
        letter.size(),
        letter_scaled.size(),
        "the letter's face did not scale"
    );
    assert!(
        (mark_scaled.height() - mark.height() * 2.0).abs() < 2.0,
        "{mark:?} against {mark_scaled:?}"
    );
    assert!(
        sizes[1].0.x > sizes[0].0.x + 10.0,
        "the measure kept the icon's width"
    );
    assert!(
        (sizes[1].0.y - sizes[0].0.y).abs() < 0.5,
        "a fallback moved the line"
    );
    assert_eq!(sizes[1].0, sizes[1].1, "drawing and measuring disagree");
}

// `y_offset` lowers the face's glyphs by a fraction of its size and
// leaves the box where it was.
#[test]
fn a_face_y_offset_lowers_its_glyphs_and_keeps_the_layout() {
    let request = plain("abc", 20.0);
    let mut level = TextState::new(&tweaked(crate::fonts::FaceTweak::default()), "en-US");
    let mut lowered = TextState::new(
        &tweaked(crate::fonts::FaceTweak {
            y_offset: 0.5,
            ..Default::default()
        }),
        "en-US",
    );
    let (high, low) = (level.shape(&request), lowered.shape(&request));
    assert_eq!(high.size, low.size);
    let drop = low.quads[0].rect.min.y - high.quads[0].rect.min.y;
    assert!((drop - 10.0).abs() <= 1.0, "dropped {drop} for half of 20");
    assert_eq!(level.measure(&request), lowered.measure(&request));
}

// `hinting = false` rasterises the face's glyphs with swash's hinter off.
#[test]
fn a_face_with_hinting_off_rasterises_unhinted() {
    let hinted = |hinting: Option<bool>| {
        let mut state = TextState::new(
            &tweaked(crate::fonts::FaceTweak {
                hinting,
                ..Default::default()
            }),
            "en-US",
        );
        state.shape(&plain("ab", 20.0));
        let flags: Vec<bool> = state
            .atlas
            .keys()
            .map(|key| !key.flags.contains(CacheKeyFlags::DISABLE_HINTING))
            .collect();
        assert!(!flags.is_empty(), "nothing was rasterised");
        flags
    };
    assert!(hinted(None).iter().all(|on| *on));
    assert!(hinted(Some(true)).iter().all(|on| *on));
    assert!(hinted(Some(false)).iter().all(|on| !*on));
}

#[test]
fn a_picture_reserves_its_box_on_the_line() {
    let (_, shaped) = shape("x[img=icon.png width=40]y", None);
    assert_eq!(shaped.pictures.len(), 1);
    let picture = &shaped.pictures[0];
    assert!((picture.rect.width() - 40.0).abs() < f32::EPSILON);
    let after = shaped
        .quads
        .iter()
        .map(|q| q.rect.min.x)
        .fold(0.0, f32::max);
    assert!(
        after >= picture.rect.min.x + 30.0,
        "the next glyph clears the picture"
    );
}

fn bundled(name: &str, bytes: &'static [u8]) -> crate::fonts::FontFace {
    crate::fonts::FontFace {
        name: name.into(),
        path: format!("fonts/{name}.ttf"),
        system: false,
        bytes: Arc::new(bytes.to_vec()),
        tweak: crate::fonts::FaceTweak::default(),
    }
}

/// The editor's own three text faces, with no system face behind them: the
/// regular first, which is the default font.
fn editor_faces() -> Vec<crate::fonts::FontFace> {
    vec![
        bundled(
            "SourceSans3-Regular",
            include_bytes!("../../../editor/fonts/SourceSans3-Regular.ttf"),
        ),
        bundled(
            "SourceSans3-Semibold",
            include_bytes!("../../../editor/fonts/SourceSans3-Semibold.ttf"),
        ),
        bundled(
            "JetBrainsMono-Regular",
            include_bytes!("../../../editor/fonts/JetBrainsMono-Regular.ttf"),
        ),
    ]
}

/// Which of [`editor_faces`] a test's font draws in.
const SEMIBOLD: usize = 1;
const MONO: usize = 2;

/// `text` at 20 pixels over the editor's faces, as `edit` changes it.
fn shaped_with(text: &str, edit: impl FnOnce(&mut Request)) -> (TextState, Rc<Shaped>) {
    shaped_in(text, 0, FontSettings::default(), edit)
}

/// The same in a font of face `face` of them, shaped with `settings`.
fn shaped_in(
    text: &str,
    face: usize,
    settings: FontSettings,
    edit: impl FnOnce(&mut Request),
) -> (TextState, Rc<Shaped>) {
    let mut state = TextState::new(&editor_faces(), "en-US");
    state.define_font("fonts/test.font", face, settings);
    let mut request = Request::new(text, 20.0);
    request.font = "fonts/test.font".into();
    edit(&mut request);
    let shaped = state.shape(&request);
    (state, shaped)
}

#[test]
fn an_underline_draws_one_bar_under_the_glyphs_and_double_draws_two() {
    let (_, plain) = shaped_with("under", |_| {});
    assert!(plain.lines.is_empty());
    let (_, single) = shaped_with("under", |r| {
        r.options.decoration.underline = Underline::Single;
    });
    assert_eq!(single.lines.len(), 1);
    let bar = single.lines[0].rect;
    let glyphs = single
        .quads
        .iter()
        .fold(Rect::NOTHING, |all, quad| all.union(quad.rect));
    assert!(bar.min.y > glyphs.center().y, "the bar sits low: {bar:?}");
    assert!(
        bar.width() >= glyphs.width() * 0.9,
        "it runs under the word"
    );
    let (_, double) = shaped_with("under", |r| {
        r.options.decoration.underline = Underline::Double;
    });
    assert_eq!(double.lines.len(), 2);
    assert!(double.lines[1].rect.min.y > double.lines[0].rect.max.y);
}

#[test]
fn strikethrough_crosses_the_middle_and_overline_sits_on_top() {
    let (_, shaped) = shaped_with("xx", |r| {
        r.options.decoration.strikethrough = true;
        r.options.decoration.overline = true;
        r.options.decoration.overline_color = Some(Color32::RED);
    });
    assert_eq!(shaped.lines.len(), 2);
    let (strike, over) = (shaped.lines[0], shaped.lines[1]);
    assert!(
        over.rect.max.y < strike.rect.min.y,
        "{over:?} above {strike:?}",
        over = over.rect,
        strike = strike.rect
    );
    assert_eq!(over.color, Some(Color32::RED));
    assert_eq!(strike.color, None, "an unnamed colour is the label's");
}

#[test]
fn a_background_is_one_box_behind_its_own_words() {
    let (_, plain) = shaped_with("ab", |r| r.markup = true);
    assert!(plain.behind.is_empty());
    let marked = "a[background=#ff0000][u=#0000ff]b[/u][b]c[/b][/background]";
    let (_, shaped) = shaped_with(marked, |r| r.markup = true);
    assert_eq!(shaped.behind.len(), 1, "one box over two weights");
    let fill = shaped.behind[0];
    assert_eq!(fill.color, Some(Color32::from_rgb(255, 0, 0)));
    assert!(fill.rect.min.x >= shaped.quads[0].rect.max.x - 2.0);
    assert!(fill.rect.contains(shaped.quads[2].rect.center()));
    assert_eq!(shaped.lines[0].color, Some(Color32::from_rgb(0, 0, 255)));
    let first = shaped.pieces().next().unwrap();
    assert_eq!(first.rect, fill.rect, "drawn under the glyphs");
}

#[test]
fn a_marked_underline_runs_under_its_own_words_only() {
    let (_, shaped) = shaped_with("plain [u]marked[/u] plain", |r| r.markup = true);
    assert_eq!(shaped.lines.len(), 1);
    let bar = shaped.lines[0].rect;
    assert!(
        bar.min.x > 20.0 && bar.width() < shaped.size.x / 2.0,
        "{bar:?}"
    );
}

#[test]
fn a_marked_colour_tints_the_line_under_it() {
    let (_, shaped) = shaped_with("[u][color=#00ff00]green[/color][/u]", |r| r.markup = true);
    assert_eq!(shaped.lines[0].color, Some(Color32::from_rgb(0, 255, 0)));
}

#[test]
fn truncating_cuts_the_line_and_ends_it_with_an_ellipsis() {
    let text = "a sentence far too long for its box";
    let (_, whole) = shaped_with(text, |_| {});
    let (_, cut) = shaped_with(text, |r| {
        r.width = Some(80.0);
        r.truncate = true;
    });
    assert!(!whole.elided);
    assert!(cut.elided, "nothing said it was cut");
    assert!(cut.quads.len() < whole.quads.len());
    let right = cut.quads.iter().map(|q| q.rect.max.x).fold(0.0, f32::max);
    assert!(right <= 80.5, "the cut line runs to {right}");
    assert!(cut.size.y < whole.size.y * 1.5, "it stayed on one line");
}

#[test]
fn truncating_at_the_start_keeps_the_end_of_the_text() {
    let text = "first middle last";
    let end = |at: TruncateAt| {
        shaped_with(text, |r| {
            r.width = Some(60.0);
            r.truncate = true;
            r.options.truncate_at = at;
        })
        .1
    };
    let kept = |shaped: &Shaped| -> Vec<u32> { shaped.quads.iter().map(|q| q.start).collect() };
    let (from_end, from_start) = (end(TruncateAt::End), end(TruncateAt::Start));
    assert!(
        kept(&from_end).contains(&0),
        "an end cut keeps the first letter"
    );
    let last = u32::try_from(text.len() - 1).unwrap();
    assert!(
        kept(&from_start).contains(&last),
        "a start cut keeps the last letter"
    );
    assert!(!kept(&from_start).contains(&0));
    assert!(end(TruncateAt::Middle).elided);
}

#[test]
fn max_lines_wraps_that_far_and_truncate_ends_the_last_with_an_ellipsis() {
    let text = "one two three four five six seven eight nine ten";
    let (_, all) = shaped_with(text, |r| r.width = Some(60.0));
    let (_, two) = shaped_with(text, |r| {
        r.width = Some(60.0);
        r.options.max_lines = 2;
    });
    let (_, cut) = shaped_with(text, |r| {
        r.width = Some(60.0);
        r.truncate = true;
        r.options.max_lines = 2;
    });
    assert!(two.size.y < all.size.y, "the lines past two were kept");
    assert!(!two.elided);
    assert!((cut.size.y - two.size.y).abs() < 1.0);
    assert!(cut.elided);
}

#[test]
fn max_height_drops_the_lines_that_start_below_it() {
    let text = "one two three four five six seven eight nine ten";
    let (_, all) = shaped_with(text, |r| r.width = Some(60.0));
    let (_, short) = shaped_with(text, |r| {
        r.width = Some(60.0);
        r.options.max_height = Some(30.0);
    });
    assert!(short.size.y < all.size.y);
    assert!(short.size.y <= 30.0 + 25.0, "one line past the top at most");
}

#[test]
fn justify_stretches_a_wrapped_line_to_the_width() {
    let text = "one two three four five six seven eight";
    let widest = |align: Align| {
        let (_, shaped) = shaped_with(text, |r| {
            r.width = Some(120.0);
            r.align = align;
        });
        // The first line's rightmost glyph.
        let top = shaped.quads[0].rect.min.y;
        shaped
            .quads
            .iter()
            .filter(|q| (q.rect.min.y - top).abs() < 8.0)
            .map(|q| q.rect.max.x)
            .fold(0.0, f32::max)
    };
    assert!(widest(Align::Justify) > widest(Align::Left) + 2.0);
    assert!(widest(Align::Justify) <= 120.5);
}

#[test]
fn right_sits_on_the_right_for_left_to_right_text_and_left_on_the_left() {
    let edge = |align: Align| {
        let (_, shaped) = shaped_with("hi", |r| {
            r.width = Some(200.0);
            r.align = align;
        });
        shaped.quads[0].rect.min.x
    };
    assert!(edge(Align::Right) > 150.0);
    assert!(edge(Align::Left) < 10.0);
    assert!((edge(Align::End) - edge(Align::Right)).abs() < 0.5);
}

#[test]
fn oblique_slants_the_upright_face_when_no_italic_ships() {
    let (state, _) = shaped_with("o", |r| r.slant = Slant::Oblique);
    assert!(
        state
            .atlas
            .keys()
            .all(|key| key.flags.contains(CacheKeyFlags::FAKE_ITALIC))
    );
}

#[test]
fn a_feature_changes_the_glyphs_it_names() {
    let (_, ligature) = shaped_with("office", |_| {});
    let features = vec![Feature::parse("liga=0").unwrap()];
    let (_, apart) = shaped_in(
        "office",
        0,
        FontSettings {
            features,
            ..FontSettings::default()
        },
        |_| {},
    );
    assert!(
        apart.quads.len() > ligature.quads.len(),
        "liga=0 kept the ligature: {} against {}",
        apart.quads.len(),
        ligature.quads.len()
    );
}

#[test]
fn a_texts_own_feature_overrides_the_fonts() {
    let off = || vec![Feature::parse("liga=0").unwrap()];
    let (_, ligature) = shaped_with("office", |_| {});
    let (_, apart) = shaped_with("office", |r| r.options.features = off());
    assert!(apart.quads.len() > ligature.quads.len());
    let (_, back_on) = shaped_in(
        "office",
        0,
        FontSettings {
            features: off(),
            ..FontSettings::default()
        },
        |r| r.options.features = vec![Feature::parse("liga").unwrap()],
    );
    assert_eq!(back_on.quads.len(), ligature.quads.len());
}

#[test]
fn a_font_shapes_in_its_own_face() {
    let mono = |text: &str| {
        shaped_in(text, MONO, FontSettings::default(), |_| {})
            .1
            .size
            .x
    };
    let (_, default) = shaped_with("iiii", |_| {});
    assert!(
        (mono("iiii") - mono("MMMM")).abs() < 1.0,
        "a monospace face draws i as wide as M"
    );
    assert!(default.size.x < mono("MMMM") * 0.6);
}

// A font the shaper has not read yet draws in the default, and is asked
// for by name on the next look at the files.
#[test]
fn a_font_not_read_yet_draws_in_the_default_and_is_wanted() {
    let mut state = TextState::new(&editor_faces(), "en-US");
    let default = state.shape(&Request::new("iiii", 20.0)).size;
    let mut request = Request::new("iiii", 20.0);
    request.font = "fonts/unread.ttf".into();
    assert_eq!(state.shape(&request).size, default);
    assert_eq!(
        state.host.take_wanted(),
        vec!["fonts/unread.ttf".to_string()]
    );
}

#[test]
fn an_arbitrary_line_break_fills_the_line_where_by_word_leaves_a_gap() {
    let rows = |mode: LineBreak| {
        let (_, shaped) = shaped_with("aaa bbbbbbbbbb", |r| {
            r.width = Some(70.0);
            r.options.line_break = mode;
        });
        shaped.quads.iter().filter(|q| q.rect.min.y < 10.0).count()
    };
    assert!(rows(LineBreak::Arbitrary) > rows(LineBreak::Word));
}

#[test]
fn snapping_advances_puts_every_glyph_on_a_whole_pixel() {
    let snapping = FontSettings {
        snap_advances: true,
        ..FontSettings::default()
    };
    let (_, shaped) = shaped_in("abcdefgh", 0, snapping, |r| r.letter_spacing = 0.37);
    let mut pens: Vec<f32> = shaped.quads.iter().map(|q| q.rect.min.x).collect();
    pens.dedup();
    assert!(pens.len() > 4);
}

#[test]
fn a_font_s_hinting_overrides_the_face_and_pixel_snap_marks_the_raster() {
    let flags = |hinting: Hinting, pixel_snap: bool| {
        let settings = FontSettings {
            hinting,
            pixel_snap,
            ..FontSettings::default()
        };
        let (state, _) = shaped_in("ab", 0, settings, |_| {});
        state.atlas.keys().map(|key| key.flags).collect::<Vec<_>>()
    };
    assert!(
        flags(Hinting::Off, false)
            .iter()
            .all(|f| f.contains(CacheKeyFlags::DISABLE_HINTING))
    );
    assert!(
        flags(Hinting::Auto, false)
            .iter()
            .all(|f| !f.contains(CacheKeyFlags::DISABLE_HINTING))
    );
    assert!(
        flags(Hinting::Auto, true)
            .iter()
            .all(|f| f.contains(CacheKeyFlags::PIXEL_FONT))
    );
}

#[test]
fn monospace_width_resizes_a_monospace_face_to_the_advance_asked() {
    let (_, plain) = shaped_in("mmmm", MONO, FontSettings::default(), |_| {});
    let resized = FontSettings {
        monospace_width: Some(24.0),
        ..FontSettings::default()
    };
    let (_, wider) = shaped_in("mmmm", MONO, resized, |_| {});
    let last = |shaped: &Shaped| shaped.quads[3].rect.min.x;
    assert!(
        last(&wider) > last(&plain) + 10.0,
        "{} against {}",
        last(&wider),
        last(&plain)
    );
}

#[test]
fn a_wider_tab_pushes_the_text_after_it_further() {
    let after = |tab: u16| {
        let (_, shaped) = shaped_with("a\tb", |r| r.options.tab_size = tab);
        shaped.quads.last().unwrap().rect.min.x
    };
    assert!(after(8) > after(2) + 10.0);
}

#[test]
fn simple_shaping_lays_latin_out_as_complex_does() {
    let (_, complex) = shaped_with("plain text", |_| {});
    let basic = FontSettings {
        shaping: Shaping::Simple,
        ..FontSettings::default()
    };
    let (_, simple) = shaped_in("plain text", 0, basic, |_| {});
    assert_eq!(complex.quads.len(), simple.quads.len());
    assert!((complex.size.x - simple.size.x).abs() < 2.0);
}

#[test]
fn a_marked_size_draws_its_run_larger() {
    let (_, shaped) = shaped_with("a[size=40]a[/size]", |r| r.markup = true);
    assert_eq!(shaped.quads.len(), 2);
    let (small, big) = (shaped.quads[0].rect, shaped.quads[1].rect);
    assert!(
        big.height() > small.height() * 1.6,
        "{small:?} against {big:?}"
    );
}

#[test]
fn a_marked_font_shapes_its_run_in_that_font() {
    let mut state = TextState::new(&editor_faces(), "en-US");
    state.define_font("fonts/mono.font", MONO, FontSettings::default());
    let mut request = Request::new("ii[font=fonts/mono.font]ii[/font]", 20.0);
    request.markup = true;
    let shaped = state.shape(&request);
    let width = |q: &[Quad]| q[1].rect.min.x - q[0].rect.min.x;
    let (ui, mono) = (width(&shaped.quads[0..2]), width(&shaped.quads[2..4]));
    assert!(mono > ui * 1.5, "mono {mono} against ui {ui}");
}

// A font naming the Semibold face draws Semibold when nothing asks for
// another weight, as egui draws it.
#[test]
fn a_font_at_the_regular_weight_draws_in_its_own_face() {
    let width = |face: usize, weight: u16| {
        let (_, shaped) = shaped_in("Heading", face, FontSettings::default(), |r| {
            r.weight = weight;
        });
        shaped.size.x
    };
    let (regular, semibold) = (width(0, 400), width(0, 600));
    assert!(semibold > regular, "the two faces measure alike");
    assert!((width(SEMIBOLD, 400) - semibold).abs() < 0.5);
}

// The shaper takes no face of another weight, so a weight between two of a
// family's faces, or past them all, is asked for as one the family has.
#[test]
fn a_weight_no_face_has_draws_in_the_nearest_heavier() {
    let width = |text: &str, weight: u16| {
        shaped_in(text, 0, FontSettings::default(), |r| {
            r.weight = weight;
            r.markup = true;
        })
        .1
        .size
        .x
    };
    let semibold = width("Heading", 600);
    assert!(
        semibold > width("Heading", 400),
        "the two faces measure alike"
    );
    assert!((width("Heading", 800) - semibold).abs() < 0.5);
    assert!((width("[b]Heading[/b]", 400) - semibold).abs() < 0.5);
}

#[test]
fn a_case_names_its_words_and_cases_letters_as_css_does() {
    use crate::Case;
    assert_eq!(Case::of("uppercase"), Some(Case::Upper));
    assert_eq!(Case::of("none"), Some(Case::AsWritten));
    assert_eq!(Case::of("loud"), None);
    assert_eq!(Case::Upper.apply("straße"), "STRASSE");
    assert_eq!(Case::Lower.apply("ÉCOLE"), "école");
    assert_eq!(Case::Capitalize.apply("the (big) ship"), "The (Big) Ship");
    assert_eq!(Case::AsWritten.apply("as is"), "as is");
}

// A case is shaped, not stored: `abc` uppercased measures as `ABC` does,
// and a markup tag keeps its own spelling.
#[test]
fn a_request_s_case_shapes_its_letters_and_keeps_its_tags() {
    let width = |text: &str, case: crate::Case, markup: bool| {
        shaped_in(text, 0, FontSettings::default(), |r| {
            r.case = case;
            r.markup = markup;
        })
        .1
        .size
        .x
    };
    let upper = width("ABC", crate::Case::AsWritten, false);
    assert!((width("abc", crate::Case::Upper, false) - upper).abs() < 0.01);
    assert!(upper > width("abc", crate::Case::AsWritten, false));
    assert!(
        (width("[b]abc[/b]", crate::Case::Upper, true)
            - width("[b]ABC[/b]", crate::Case::AsWritten, true))
        .abs()
            < 0.01
    );
}

// A face's glyph names are read from its `post` table: the editor's Phosphor
// is named as Phosphor names its icons, and bytes that are no face name none.
#[test]
fn a_face_s_glyphs_are_found_by_their_names() {
    let phosphor = crate::GlyphNames::of(include_bytes!("../../../editor/fonts/Phosphor.ttf"));
    let code = |name: &str| phosphor.get(name).map(u32::from);
    // Phosphor's private-use code points, in decimal.
    assert_eq!(code("plus"), Some(58_324));
    assert_eq!(code("arrows-out-cardinal"), Some(57_508));
    assert_eq!(
        code("x"),
        Some(58_614),
        "the icon keeps the name, the letter is uni0078"
    );
    // The Bold weight beside the Fill one, past the Basic Plane.
    assert_eq!(code("x-bold"), Some(984_310));
    assert_eq!(code("no-such-icon"), None);
    assert_eq!(crate::GlyphNames::of(b"not a face").get("plus"), None);
}

// Arabic's letters join, and CSS lets a cursive script admit no gap between
// them: a spaced label in Arabic keeps its words whole, where a Latin one
// opens up.
#[test]
fn letter_spacing_leaves_joined_letters_together() {
    let mut state = asking();
    if !covered(&mut state, 'ع') {
        return;
    }
    let mut width = |text: &str, spacing: f32| {
        let mut request = Request::new(text, 20.0);
        request.letter_spacing = spacing;
        state.measure(&request).x
    };
    assert!((width("العربية", 3.0) - width("العربية", 0.0)).abs() < 0.01);
    assert!(width("Arabic", 3.0) > width("Arabic", 0.0));
}

#[test]
fn a_texture_the_atlas_outgrew_outlives_the_pass_that_painted_with_it() {
    let ctx = egui::Context::default();
    let mut state = asking();
    let freed = |state: &mut TextState, text: &str, sizes: std::ops::Range<u16>| {
        ctx.begin_pass(egui::RawInput::default());
        let first = state.shape_for_egui(&ctx, &Request::new(text, 20.0).as_ref());
        assert!(!first.quads.is_empty());
        let painted = state.texture().unwrap();
        for size in sizes {
            state.shape_for_egui(&ctx, &Request::new("Wide Glyphs", f32::from(size)).as_ref());
        }
        let mut out = ctx.end_pass();
        let gone = out.textures_delta.free.contains(&painted);
        let any = !out.textures_delta.free.is_empty();
        out.textures_delta.clear();
        (painted, state.texture().unwrap(), gone, any)
    };
    let (old, new, gone, _) = freed(&mut state, "a", 60..90);
    assert_ne!(old, new, "the atlas grew within the pass");
    assert!(!gone, "this pass's shapes still sample it");
    let (_, _, _, any) = freed(&mut state, "a", 0..0);
    assert!(any, "the next pass draws in its place, and frees it");
}
