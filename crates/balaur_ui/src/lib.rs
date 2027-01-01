//! Game and editor UI as scene nodes, painted with egui.
//!
//! A UI is `widget` components on scene nodes: the widget layer lays each
//! subtree out with taffy, shapes its text with `balaur_text` and paints it
//! through egui once a pass. A script fills and answers nodes; it never
//! draws. The plugin's `ui` module is what a script asks of the UI
//! and tells it: where a node drew, focus, the scale, the theme, the
//! clipboard, when the next pass runs, and the control tables a form is built
//! from.
// clippy misreads `thread_local!`'s `const` form on Android's emulated TLS.
#![cfg_attr(target_os = "android", allow(clippy::missing_const_for_thread_local))]

mod access;
mod api;
mod bridge;
mod chord;
mod clipboard;
pub mod contrast;
mod fed;
mod fingers;
mod images;
mod keyboard;
mod loading;
mod pacing;
pub mod palette;
mod pictures;
mod routing;
mod splash;
mod theme;
mod touch;
mod vocabulary;
mod widget;
mod window_gesture;

use anyhow::Result;
use balaur_core::Engine;
use smol_str::SmolStr;
use std::collections::HashMap;

pub use access::{
    AccessTree, access_enabled, act, disable_access, enable_access, take_access_update,
};
pub use keyboard::{EnterKey, Input, Keyboard};
pub use loading::Loading;
pub use pacing::{NextFrame, Pacing, honour_lazy, next_frame, wants_pass};
pub use routing::{covered_by, pointer_is_ui, takes_point};
pub use splash::ground as splash_ground;
pub use theme::ThemeTokens;
pub use touch::draw_touch_controls;
pub use widget::focus::move_focus;
pub use widget::input::{
    ACTIVATED_EVENT, CARET_CHANGED_EVENT, CLOSE_REQUESTED_EVENT, CLOSED_EVENT, COMMITTED_EVENT,
    DOUBLE_CLICKED_EVENT, DROPPED_EVENT, ENTER_PRESSED_EVENT, FOCUS_ENTERED_EVENT,
    FOCUS_EXITED_EVENT, FOLDED_EVENT, GUTTER_CLICKED_EVENT, IMAGE_PASTED_EVENT, LINK_CLICKED_EVENT,
    MARKED_EVENT, MOVED_EVENT, OPENED_EVENT, OPTION_PICKED_EVENT, OPTION_WALKED_EVENT,
    PASTED_EVENT, RESIZED_EVENT, SCROLLED_EVENT, SUBMITTED_EVENT, VALUE_CHANGED_EVENT,
    VIEW_CLICKED_EVENT, VIEW_POINTER_EVENT, WidgetInputBuffer, WidgetInputSnapshot, click,
    click_at, edit, pick_option, submit,
};
pub use widget::node::{Move, UiFocus, Widget, WidgetFields, WidgetLayerConfig};
pub use widget::pin::WidgetPin;
pub use widget::theme::WidgetTheme;
pub use widget::theme::dropped_theme_values;
pub use window_gesture::{WindowGesture, take_window_gesture};

/// Hand a `view` widget the texture its camera renders into, or take it away
/// with `None`: the renderer's, each frame it renders the view.
pub fn set_view_texture(
    eng: &Engine,
    entity: balaur_core::hecs::Entity,
    texture: Option<egui::TextureId>,
) {
    if eng.try_resource::<widget::view::ViewTextures>().is_none() {
        eng.insert_resource(widget::view::ViewTextures::default());
    }
    let views = eng.resource::<widget::view::ViewTextures>();
    let mut views = views.borrow_mut();
    match texture {
        Some(texture) => {
            views.0.insert(entity, texture);
        }
        None => {
            views.0.remove(&entity);
        }
    }
}

/// Where the layer last drew a widget, in design pixels, or `None` for one
/// it did not draw last frame. What `ui.widget_rect` answers a script.
#[must_use]
pub fn widget_rect(entity: balaur_core::hecs::Entity) -> Option<egui::Rect> {
    widget::arrange::drawn_at(entity)
}

/// The point of a `view`'s box drawn at `at`, in the window's design pixels
/// as the pointer and [`widget_rect`] give them: `at` with the `offset`,
/// `scale` and `rotation` the view and every widget holding it were drawn
/// with last frame undone. `None` where one of them flattens what it holds
/// onto a line, a scale of 0.
#[must_use]
pub fn view_point_in(view: balaur_core::hecs::Entity, at: [f32; 2]) -> Option<[f32; 2]> {
    widget::arrange::view_point_in(view, egui::pos2(at[0], at[1])).map(|point| [point.x, point.y])
}

/// Where the point `at` of a `view`'s box is drawn, in the window's design
/// pixels: the inverse of [`view_point_in`], moved as the view and every
/// widget holding it were drawn last frame.
#[must_use]
pub fn view_point_drawn(view: balaur_core::hecs::Entity, at: [f32; 2]) -> [f32; 2] {
    let point = widget::arrange::view_point_drawn(view, egui::pos2(at[0], at[1]));
    [point.x, point.y]
}

/// Hand the layer where each `widget_pin`ned root's node is drawn this
/// frame, in the window's design pixels, with the `view` it is drawn in: the
/// renderer's, every frame. A pinned root left out is not drawn.
pub fn set_pins(
    eng: &Engine,
    pins: impl IntoIterator<
        Item = (
            balaur_core::hecs::Entity,
            [f32; 2],
            balaur_core::hecs::Entity,
        ),
    >,
) {
    let points = pins
        .into_iter()
        .map(|(root, at, view)| {
            let at = egui::pos2(at[0], at[1]);
            (root, widget::pin::Pinned { at, view })
        })
        .collect();
    widget::pin::set(eng, points);
}

/// The screen the played content draws on, `[x, y, width, height]` in design
/// pixels: the `viewport` at or above the content's root, zero while that
/// viewport is not drawn. `None` where no viewport holds it, so the window is.
#[must_use]
pub fn content_screen(eng: &Engine) -> Option<[f32; 4]> {
    let mut at = balaur_core::project::content_scope(eng)?;
    let world = eng.world();
    loop {
        let viewport = world
            .get::<&widget::node::Widget>(at)
            .ok()
            .filter(|widget| widget.kind == vocabulary::words::VIEWPORT)
            .map(|widget| widget.device);
        if let Some(device) = viewport {
            let drawn = widget::arrange::drawn_at(at).unwrap_or(egui::Rect::ZERO);
            let rect = widget::cover::screen_in(device, drawn).unwrap_or(drawn);
            return Some([rect.min.x, rect.min.y, rect.width(), rect.height()]);
        }
        at = world.get::<&balaur_core::scene::Parent>(at).ok()?.0;
    }
}

/// What a widget asks for before its container grows or shrinks it, in
/// design pixels: what its last layout found, or measured on the spot where
/// it has not been laid out or a widget in it was written since. `None`
/// before the first UI pass that draws, which binds the fonts text is
/// measured in, unless the widget or its role states both sides.
#[must_use]
pub fn natural_size(eng: &Engine, entity: balaur_core::hecs::Entity) -> Option<egui::Vec2> {
    widget::natural::natural_size(eng, entity)
}

/// What a widget took when the layer last drew it, in design pixels: the
/// box it was given, unless it drew past it. `None` for one it did not draw.
#[must_use]
pub fn widget_drawn_size(entity: balaur_core::hecs::Entity) -> Option<egui::Vec2> {
    widget::arrange::drawn_size(entity)
}

/// How many times a `stack` drawn on this thread measured a child rather than
/// take its last answer: a pass where nothing the measure reads moved adds none.
#[must_use]
pub fn stack_children_measured() -> u64 {
    widget::measured::measured()
}

/// The smallest a control may be where a finger is what reaches it, in the
/// points a platform measures its own guidance in. Apple asks for 44 and
/// Material for 48; 44 is the smaller promise both are met by.
///
/// Reached by the zoom rather than by a floor on each control. A floor grows
/// a control's box without growing its glyph or the bar holding it, so the
/// bar overflows and the icons stop matching; the zoom grows all three.
pub const TOUCH_TARGET: f32 = 44.0;

use crate::vocabulary::words;
pub use api::{ALIGNS, ANCHORS, CLASSES, FONT_STYLES, ITEM_ALIGNS, MODIFIERS, WIDGET_KINDS};

/// Where this project puts the lines between the screen classes, and whether
/// the reader's own text size counts. Read on the first ask once the project
/// has loaded, because the plugin is built before there is a project to read.
pub(crate) struct UiProject {
    read: bool,
    pub(crate) classes: balaur_core::facts::ClassLines,
    pub(crate) system_text_size: bool,
}

impl Default for UiProject {
    fn default() -> Self {
        let fallback = balaur_core::project::UiSettings::default();
        Self {
            read: false,
            classes: fallback.classes,
            system_text_size: fallback.system_text_size,
        }
    }
}

/// One long press, not two. egui holds a still touch past its own click
/// length and calls it a secondary click, which is what opens a context menu;
/// the tick derives `input.long_press()` from `[input] long_press_seconds`.
/// Reading that one setting into egui is what keeps the two agreeing.
///
/// `on_button` is a press that nothing answers for being long: it has no
/// length, so a button held for a second and let go is pressed, as the
/// system's own is.
pub(crate) fn apply_long_press(eng: &balaur_core::Engine, ctx: &egui::Context, on_button: bool) {
    let seconds = if on_button {
        f64::INFINITY
    } else {
        balaur_core::settings::get(eng, "input/long_press_seconds")
            .as_ref()
            .and_then(toml::Value::as_float)
            .unwrap_or_else(|| egui::InputOptions::default().max_click_duration)
    };
    let kept = ctx.options(|options| options.input_options.max_click_duration);
    if kept.total_cmp(&seconds).is_ne() {
        ctx.options_mut(|options| options.input_options.max_click_duration = seconds);
    }
}

/// Whether this project lets the reader's own preferred text size grow its
/// UI. `[ui] system_text_size`, read once with the rest of the table.
#[must_use]
pub fn takes_system_text_size(eng: &balaur_core::Engine) -> bool {
    read_project_settings(eng);
    eng.try_resource::<UiProject>()
        .is_none_or(|held| held.borrow().system_text_size)
}

/// Where this project puts the lines between the screen classes.
pub(crate) fn class_lines(eng: &balaur_core::Engine) -> balaur_core::facts::ClassLines {
    read_project_settings(eng);
    eng.try_resource::<UiProject>()
        .map_or_else(Default::default, |held| held.borrow().classes)
}

/// The UI scale in force: what a script asked for, else `[ui] scale`.
#[must_use]
pub fn scale(eng: &balaur_core::Engine) -> f32 {
    read_project_settings(eng);
    eng.try_resource::<UiConfig>()
        .map_or(1.0, |config| config.borrow().scale)
}

/// Take `[ui]` on the first ask once there is a project to take it from: the
/// scale seeds the zoom, and the rest is held for whoever asks. Every reader
/// comes through here, so a script's `init` and the first frame see it.
fn read_project_settings(eng: &balaur_core::Engine) {
    let Some(held) = eng.try_resource::<UiProject>() else {
        return;
    };
    if held.borrow().read
        || eng
            .try_resource::<balaur_core::project::ProjectManifest>()
            .is_none()
    {
        return;
    }
    let settings = balaur_core::project::UiSettings::of(eng);
    {
        let mut held = held.borrow_mut();
        held.read = true;
        held.classes = settings.classes;
        held.system_text_size = settings.system_text_size;
    }
    // Seeded, not owned: `ui.set_scale` changes it afterwards, the way
    // `window.set_window_mode` changes what `[window] mode` opened with. And
    // a script that already asked in its `init` is not overwritten by it.
    let config = eng.resource::<UiConfig>();
    let mut config = config.borrow_mut();
    if !config.asked {
        config.scale = settings.scale.clamp(0.25, 3.0);
    }
}

/// What scripts ask the UI to look like: the theme `ui.set_theme` put in force,
/// and the UI scale, which is egui's own zoom factor. A design pixel is a
/// point, so nothing multiplies by the scale: the backend hands it to
/// [`egui::Context::set_zoom_factor`] and egui lays the whole pass out in it,
/// its own widgets included.
pub struct UiConfig {
    /// The theme `ui.set_theme` named, over the project's `[ui] theme`.
    pub(crate) asked_theme: Option<theme::AskedTheme>,
    /// The theme egui's own controls were last dressed in, so a pass derives
    /// the palette only when another one comes into force.
    pub(crate) worn_theme: SmolStr,
    pub scale: f32,
    /// Whether a script has set the scale. `[ui] scale` seeds it on the first
    /// tick, which is after a script's `init` has run, so a seed that did not
    /// ask would overwrite what the script just asked for.
    pub asked: bool,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            asked_theme: None,
            worn_theme: SmolStr::default(),
            scale: 1.0,
            asked: false,
        }
    }
}

/// The plugin's own cache, all of it derived from what it has already drawn:
/// whether fonts are bound to the egui context yet, what each field holds
/// while it is typed into, and the textures `ui.image` has uploaded.
///
/// Split from [`UiConfig`] by ownership: nothing outside this crate writes
/// any of it, whereas every field of `UiConfig` comes from a script.
#[derive(Default)]
pub struct UiState {
    pub fonts_installed: bool,
    /// The shaper's fonts generation egui's faces were taken under: a face
    /// file written since is read again into both.
    fonts_taken_at: u64,
    /// The asset generation the widgets' text styles were last read under.
    text_styles_read_at: u64,
    /// Each `text_field`, `text_area`, `code` node and number being typed:
    /// its text, caret, undo and layout, by an egui id: a node's own for the
    /// first three, whatever layer draws it.
    pub(crate) fields: HashMap<egui::Id, widget::typing::Field>,
    /// Text `ui::set_clipboard` asked for, handed to the platform by the next
    /// pass: a script runs between passes, and only a pass holds the context.
    pub clipboard: Option<String>,
    /// The text the last pass saw pasted, empty when it saw none.
    pub pasted: String,
    /// The image the last pass saw pasted where no field took it, until a
    /// script writes it out with `ui::save_pasted_image`.
    pub pasted_image: Option<clipboard::Image>,
    /// Whether a widget held the keyboard when the last pass ended.
    pub wants_keyboard: bool,
    /// The keyboard a field being typed into asked for when the last pass
    /// ended: one focused and drawn asks for an input method. A button holds
    /// the keyboard's focus too, and the on-screen keyboard is for typing.
    pub typing: Option<Keyboard>,
    /// A finger down on a `scroll` with a deadzone, until it lifts.
    pub scroll_drags: HashMap<u64, ScrollDrag>,
    pub textures: HashMap<String, egui::TextureHandle>,
    /// The pictures whose sampler repeats, by path: a region past their edge tiles.
    pub repeating: std::collections::HashSet<String>,
    /// Pictures a preloaded scene names, decoding on a worker thread: each
    /// one's answer and the sampler it is uploaded with.
    pub(crate) decoding: HashMap<String, images::Decoding>,
    /// Pictures a preloaded scene names, waiting for their turn to decode.
    pub(crate) to_decode: std::collections::VecDeque<String>,
    /// What the pictures warmed so far came to.
    pub(crate) warmed_bytes: usize,
    /// The asset generation `textures` was filled at: an image reloaded on
    /// disk is a new picture under the same path, so the cache goes with it.
    pub texture_generation: u64,
    /// The tree's shape when what freed nodes left was last let go.
    swept_at: u64,
}

/// A finger on a `scroll`.
pub struct ScrollDrag {
    /// Where the finger was when the content last followed it: where it
    /// landed, until it has travelled past the deadzone.
    pub last: egui::Pos2,
    /// Whether it has travelled past the deadzone.
    pub scrolling: bool,
}

/// Put a message on screen that stacks in the corner and leaves on its own.
///
#[derive(Default)]
pub struct UiPlugin;

/// What the UI says from no node, for `events::declare`: each one's payload,
/// and when it is said.
#[rustfmt::skip]
const SAID: &[balaur_core::events::Said] = &[
    (PASTED_EVENT, "the text", "Text was pasted where no field took it."),
    (IMAGE_PASTED_EVENT, "`{ width, height }`; `ui::save_pasted_image` writes it out", "An image was pasted where no field took it."),
];

impl balaur_plugin::Plugin for UiPlugin {
    fn name(&self) -> &'static str {
        words::general::UI
    }

    fn declare(&mut self, reg: &mut balaur_plugin::Registry<'_>) -> Result<()> {
        reg.insert_resource(UiConfig::default());
        reg.insert_resource(UiProject::default());
        reg.insert_resource(UiState::default());
        reg.insert_resource(pictures::PictureTextures::default());
        reg.insert_resource(Pacing::default());
        balaur_core::scene::count_appearance_of(widget::arena::holds);
        reg.insert_resource(WidgetLayerConfig::default());
        reg.insert_resource(UiFocus::default());
        reg.insert_resource(AccessTree::default());
        reg.insert_resource(routing::UiHits::default());
        reg.insert_resource(routing::PointerRoute::default());
        reg.insert_resource(fed::FedQueue::default());
        // After every `First` system, so the frame has begun and delivered what
        // scripts fed, and before any pass: the headless one is a `Render`
        // system, the window's runs after the tick.
        reg.add_system(balaur_core::Stage::PreUpdate, fed::queue_system);
        balaur_text::glyph::install(reg);
        balaur_text::fonts::read_system_fonts_ahead(reg);
        balaur_text::font::register_font_asset(reg);
        balaur_text::text_style::register_text_style_asset(reg);
        reg.register_asset_type(
            widget::theme::ASSET_TYPE,
            "themes",
            widget::theme::ASSET_DOC,
            |value| {
                Ok(std::rc::Rc::new(widget::theme::parse(value)) as std::rc::Rc<dyn std::any::Any>)
            },
        );
        api::install_ui_api(&mut reg.script_module(words::general::UI)?);
        balaur_core::events::declare(reg.engine(), SAID);
        widget::input::register(reg);
        // Before `widget`, so a scene gives a node these first and builds
        // its widget once, with their rows.
        widget::beside::register_all(reg);
        reg.add_component::<widget::pin::WidgetPin>();
        widget::shortcuts::register(reg);
        widget::schema::register_widget_component(reg);
        // The two components holding a picture a widget draws.
        for component in [
            <widget::beside::WidgetImage as balaur_core::components::derived::Component>::NAME,
            <widget::beside_controls::WidgetButton as balaur_core::components::derived::Component>::NAME,
        ] {
            balaur_core::preload::on_component(
                reg.engine(),
                component,
                balaur_core::preload::Warming {
                    preload: images::preload_picture,
                    unload: images::unload_picture,
                },
            );
        }
        Ok(())
    }
}

/// The passes a frame may take before it draws. A root's first only
/// measures, and every step a fit container climbs (`widget::class_words`)
/// asks for one more, so a heading draws its first frame on the step it
/// fits rather than climbing over the frames after: room for two
/// ladders of ten words, one inside the other.
const FRAME_PASSES: usize = 24;

/// Run one UI pass: apply pending theme changes, then let scripts draw.
/// Called by a windowed backend once per frame with the frame's egui
/// context. Does nothing when the `UiPlugin` is not installed.
pub fn run_pass(eng: &Engine, ctx: &egui::Context) {
    // What a pass cost, for `pacing` to decide the next one by. Presentation,
    // outside the simulation, so it reads a clock the digest never sees.
    #[allow(clippy::disallowed_methods)]
    let started = balaur_core::time::Instant::now();
    fed::hand_to(eng, ctx);
    pass(eng, ctx);
    pacing::note_pass(eng, started.elapsed());
}

/// Where every frame is one set step (a test, a picture), egui's own fades,
/// a popup's and a modal's, are let go: they run on the pass's clock, which
/// the step does not set, so a picture caught one mid-fade by chance. The
/// widgets' own easing already runs on the engine's clock.
fn hold_fades_to_the_step(eng: &Engine, ctx: &egui::Context) {
    if eng.steps_fixed() && ctx.global_style().animation_time > 0.0 {
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
    }
}

/// The keyboard the field being typed into when the last UI pass ended asks
/// for, which is when a phone's on-screen keyboard is up; `None` while
/// nothing is typed into.
pub fn typing(eng: &Engine) -> Option<Keyboard> {
    eng.try_resource::<UiState>()
        .and_then(|state| state.borrow().typing)
}

/// The UI pass with no window: the one a windowed backend makes, at its
/// pace, on a screen `width` by `height` points that nothing paints. What
/// lets a headless editor run the checks that read its own shell.
pub fn pass_without_window(app: &mut balaur_core::App, width: f32, height: f32) {
    honour_lazy(&app.engine);
    let ctx = egui::Context::default();
    app.add_system(balaur_core::Stage::Render, move |eng, _| {
        // The screen a pass lays out on is the one a tick asks about too.
        let scale = scale(eng);
        balaur_core::facts::update_device(eng, |facts| {
            facts.screen_size = [width * scale, height * scale];
            facts.ui_scale = scale;
        });
        if !wants_pass(eng, &ctx, false) {
            return;
        }
        ctx.set_zoom_factor(scale);
        ctx.begin_pass(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, height),
            )),
            ..Default::default()
        });
        run_pass(eng, &ctx);
        // A renderer uploads these; unapplied, the next pass panics.
        ctx.end_pass().textures_delta.clear();
    });
}

/// Let go of what the widget layer keeps by node, once its node is freed.
fn sweep_freed(eng: &Engine, state: &std::rc::Rc<std::cell::RefCell<UiState>>) {
    let revision = balaur_core::scene::shape_revision();
    let mut state = state.borrow_mut();
    if state.swept_at == revision {
        return;
    }
    state.swept_at = revision;
    let world = eng.world();
    state
        .fields
        .retain(|_, field| field.owner.is_none_or(|node| world.contains(node)));
    widget::window::forget_freed(&world);
    widget::code::forget_freed(&world);
    widget::rows::forget_freed(&world);
    widget::table::forget_freed(&world);
}

fn pass(eng: &Engine, ctx: &egui::Context) {
    let Some(state) = eng.try_resource::<UiState>() else {
        return;
    };
    sweep_freed(eng, &state);
    hold_fades_to_the_step(eng, ctx);
    // Pictures a preload decoded since the last pass, up before anything draws.
    images::settle(eng, ctx);
    {
        let mut state = state.borrow_mut();
        // Once a pass: egui takes the families given last pass, the shaper
        // reads the fonts a widget asked egui for and follows the files under
        // `fonts/`, and egui is given families again whenever it read any.
        theme::take_fonts(eng, ctx);
        widget::schema::reread_text_styles(eng, &mut state.text_styles_read_at);
        let shaper = balaur_text::shaper(eng);
        let generation = shaper.borrow().fonts_generation;
        if state.fonts_installed && state.fonts_taken_at != generation {
            theme::load_fonts(ctx, &shaper.borrow());
            state.fonts_taken_at = generation;
        }
        if !state.fonts_installed {
            // Fonts registered mid-pass only take effect next pass; skip one
            // frame of drawing so widgets never see unbound families.
            theme::load_fonts(ctx, &shaper.borrow());
            state.fonts_installed = true;
            state.fonts_taken_at = generation;
            // A host that reruns the pass draws this frame with the fonts
            // bound, and every frame after settles before it draws.
            ctx.options_mut(|options| {
                options.max_passes =
                    std::num::NonZeroUsize::new(FRAME_PASSES).unwrap_or(options.max_passes);
            });
            ctx.request_discard("fonts installed");
            drop(state);
            // The one thing this frame can still show: a splash is a picture
            // and a bar, and neither needs a font bound to paint. On the
            // theme's ground, so the theme is worn for it.
            if eng.try_resource::<UiConfig>().is_some() {
                theme::wear(eng, ctx);
            }
            splash::draw(eng, ctx);
            return;
        }
    }
    if eng.try_resource::<UiConfig>().is_none() {
        return;
    }
    theme::wear(eng, ctx);
    // Before the classes are read by anything: the theme answers by them, and
    // so does the floor egui's own controls take.
    widget::theme::set_pass_classes(&widget::arena::begin_classes(eng));
    // Which way the locale runs the UI, before anything is laid out by it.
    widget::direction::begin_pass(eng);
    widget::scroll::begin_pass(eng, ctx);
    bridge::enter_pass(ctx);
    routing::pass_begins(eng);
    clipboard::read_paste(ctx);
    widget::layer::draw(eng, ctx);
    // Over everything, for as long as it lasts.
    splash::draw(eng, ctx);
    {
        let mut state = state.borrow_mut();
        if let Some(text) = state.clipboard.take() {
            ctx.copy_text(text);
        }
        clipboard::write_copies(ctx);
        state.pasted = ctx.input(|i| {
            i.events
                .iter()
                .rev()
                .find_map(|e| match e {
                    egui::Event::Paste(text) => Some(text.clone()),
                    _ => None,
                })
                .unwrap_or_default()
        });
        state.wants_keyboard = ctx.egui_wants_keyboard_input();
        let asked = ctx.data_mut(|data| data.remove_temp::<Keyboard>(keyboard::asked_id()));
        state.typing = ctx
            .output(|o| o.ime.is_some())
            .then(|| asked.unwrap_or_default());
    }
    widget::input::hear_pasted_image(eng, ctx);
    routing::pass_drew(eng, ctx);
    bridge::leave_pass();
}
