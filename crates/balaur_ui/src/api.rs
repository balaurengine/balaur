//! The `ui` script module: what a script asks of the UI and tells it. Where
//! a widget node drew, focus, the screen's classes, the scale, the theme, the
//! clipboard, pacing and the control tables a form writes. Nothing here draws: a UI is
//! `widget` nodes in a scene, and [`crate::widget`] draws them.

use balaur_core::Engine;
use balaur_script::{Effect, Module, Value};

use crate::bridge::with_ctx;
use crate::theme;
use crate::vocabulary::words as w;
use crate::{UiConfig, UiState};

const CHORD_TEXT: &str = "chord_text";
const CLEAR_FOCUS: &str = "clear_focus";
const COMPLETE_THEME: &str = "complete_theme";
const EDIT: &str = "edit";
const FOCUS_DOWN: &str = "focus_down";
const FOCUS_LEFT: &str = "focus_left";
const FOCUS_NEXT: &str = "focus_next";
const FOCUS_PREVIOUS: &str = "focus_previous";
const FOCUS_RIGHT: &str = "focus_right";
const FOCUS_UP: &str = "focus_up";
const FOCUSED_WIDGET: &str = "focused_widget";
const GLYPH: &str = "glyph";
const FONT_INFO: &str = "font_info";
const HEIGHT_CLASS: &str = "height_class";
const PASTED_TEXT: &str = "pasted_text";
const SAVE_PASTED_IMAGE: &str = "save_pasted_image";
const PIXELS_PER_DESIGN: &str = "pixels_per_design";
const SCALE: &str = "scale";
const SET_CLIPBOARD: &str = "set_clipboard";
const SET_FOCUS: &str = "set_focus";
const SET_ROWS: &str = "set_rows";
const ROW_OF: &str = "row_of";
const SET_SCALE: &str = "set_scale";
const SET_THEME: &str = "set_theme";
const THEME_COLOR: &str = "theme_color";
const TAB_RECT: &str = "tab_rect";
const TAKES_POINTER_AT: &str = "takes_pointer_at";
const WANTS_KEYBOARD: &str = "wants_keyboard";
const WANTS_POINTER: &str = "wants_pointer";
const WIDGET_RECT: &str = "widget_rect";
const NATURAL_SIZE: &str = "natural_size";
const WIDTH_CLASS: &str = "width_class";
const WINDOW_SIZE: &str = "window_size";

/// Screen anchors for the `widget` scene component, so a script says
/// `ui.ANCHOR_TOP_LEFT` rather than spelling the string.
pub const ANCHORS: &[(&str, &str)] = &[
    ("ANCHOR_TOP_LEFT", w::TOP_LEFT),
    ("ANCHOR_TOP_RIGHT", w::TOP_RIGHT),
    ("ANCHOR_BOTTOM_LEFT", w::BOTTOM_LEFT),
    ("ANCHOR_BOTTOM_RIGHT", w::BOTTOM_RIGHT),
    ("ANCHOR_CENTER", w::CENTER),
    ("ANCHOR_CENTER_LEFT", w::CENTER_LEFT),
    ("ANCHOR_CENTER_RIGHT", w::CENTER_RIGHT),
    ("ANCHOR_CENTER_TOP", w::CENTER_TOP),
    ("ANCHOR_CENTER_BOTTOM", w::CENTER_BOTTOM),
    ("ANCHOR_FILL", w::FILL),
    ("ANCHOR_FILL_TOP", w::FILL_TOP),
    ("ANCHOR_FILL_BOTTOM", w::FILL_BOTTOM),
    ("ANCHOR_FILL_LEFT", w::FILL_LEFT),
    ("ANCHOR_FILL_RIGHT", w::FILL_RIGHT),
    ("ANCHOR_FILL_ACROSS", w::FILL_ACROSS),
    ("ANCHOR_FILL_DOWN", w::FILL_DOWN),
];

/// Widget kinds the layer draws.
pub const WIDGET_KINDS: &[(&str, &str)] = &[
    ("WIDGET_LABEL", w::LABEL),
    ("WIDGET_BUTTON", w::BUTTON),
    ("WIDGET_PANEL", w::PANEL),
    ("WIDGET_ROW", w::ROW),
    ("WIDGET_COLUMN", w::COLUMN),
    ("WIDGET_SCROLL", w::SCROLL),
    ("WIDGET_TABS", w::TABS),
    ("WIDGET_IMAGE", w::IMAGE),
    ("WIDGET_TEXT_FIELD", w::TEXT_FIELD),
    ("WIDGET_TEXT_AREA", w::TEXT_AREA),
    ("WIDGET_CHECKBOX", w::CHECKBOX),
    ("WIDGET_SWITCH", w::SWITCH),
    ("WIDGET_COLOR_PICKER", w::COLOR_PICKER),
    ("WIDGET_DROPDOWN", w::DROPDOWN),
    ("WIDGET_MENU", w::MENU),
    ("WIDGET_LIST", w::LIST),
    ("WIDGET_TREE", w::TREE),
    ("WIDGET_TABLE", w::TABLE),
    ("WIDGET_SLIDER", w::SLIDER),
    ("WIDGET_NUMBER_FIELD", w::NUMBER_FIELD),
    ("WIDGET_PROGRESS_BAR", w::PROGRESS_BAR),
    ("WIDGET_SPINNER", w::SPINNER),
    ("WIDGET_GRID", w::GRID),
    ("WIDGET_FOLD", w::FOLD),
    ("WIDGET_DIALOG", w::DIALOG),
    ("WIDGET_WINDOW", w::WINDOW),
    ("WIDGET_SEPARATOR", w::SEPARATOR),
    ("WIDGET_CODE", w::CODE),
    ("WIDGET_STACK", w::STACK),
    ("WIDGET_VIEWPORT", w::VIEWPORT),
    ("WIDGET_VIEW", w::VIEW),
    ("WIDGET_GRAPH", w::GRAPH),
];

/// Where a container puts its children, and where text sits in its width.
pub const ALIGNS: &[(&str, &str)] = &[
    ("ALIGN_START", w::START),
    ("ALIGN_CENTER", w::CENTER),
    ("ALIGN_END", w::END),
];

/// The `align_items` words text has no use for: children filling the
/// container's cross axis, and children on their first baseline.
pub const ITEM_ALIGNS: &[(&str, &str)] = &[
    ("ALIGN_STRETCH", w::STRETCH),
    ("ALIGN_BASELINE", w::BASELINE),
];

/// Slant, for `font_style`.
pub const FONT_STYLES: &[(&str, &str)] = &[
    ("FONT_STYLE_NORMAL", w::NORMAL),
    ("FONT_STYLE_ITALIC", w::ITALIC),
    ("FONT_STYLE_OBLIQUE", w::OBLIQUE),
];

/// The screen classes, as `ui.width_class` and `ui.height_class` answer them
/// and as a widget's own class table names them. The words are the engine's
/// and a project cannot add to them: a theme, a scene and an addon share
/// them, so one that meant something else somewhere would not be a word.
pub const CLASSES: &[(&str, &str)] = &[
    ("WIDTH_NARROW", balaur_core::facts::NARROW),
    ("WIDTH_MEDIUM", balaur_core::facts::MEDIUM),
    ("WIDTH_WIDE", balaur_core::facts::WIDE),
    ("HEIGHT_SHORT", balaur_core::facts::SHORT),
    ("HEIGHT_TALL", balaur_core::facts::TALL),
    ("INPUT_TOUCH", balaur_core::tags::TOUCH),
    ("INPUT_POINTER", balaur_core::tags::POINTER),
];

/// Keyboard modifiers accepted by shortcut bindings.
pub const MODIFIERS: &[(&str, &str)] = &[
    ("MODIFIER_CMD", w::CMD),
    ("MODIFIER_CTRL", w::CTRL),
    ("MODIFIER_ALT", w::ALT),
    ("MODIFIER_SHIFT", w::SHIFT),
];

/// Declare `ui.*`. Takes the `Registry` rather than a module because it opens
/// the module itself: through the registry, so a scriptless app builds the
/// plugin instead of panicking.
pub(crate) fn install_ui_api(m: &mut Module<Engine>) {
    m.module_doc(
        "What a script asks of the UI and tells it: where a `widget` node drew, focus, the screen's classes, the scale, the theme, the clipboard, when a pass runs and the control tables a form writes. Nothing here draws; a UI is `widget` nodes in a scene.",
    );

    for (name, value) in ANCHORS
        .iter()
        .chain(WIDGET_KINDS)
        .chain(ALIGNS)
        .chain(ITEM_ALIGNS)
        .chain(FONT_STYLES)
        .chain(CLASSES)
        .chain(MODIFIERS)
    {
        m.constant(name, Value::Str((*value).to_string()));
    }
    install_theme(m);
    install_fonts(m);
    crate::contrast::install(m);
    crate::pictures::install(m);
    install_widget_layer(m);
    crate::widget::write::install(m);
    install_scale(m);
    install_classes(m);
    crate::pacing::install(m);
    crate::loading::install(m);
    install_queries(m);
}

/// `ui.*` bindings: theme.
fn install_theme(m: &mut Module<Engine>) {
    m.describe(&[
        (
            SET_THEME,
            &[],
            "(theme: str | table | nil)",
            "Put a theme in force over `[ui] theme` and `theme_dark`, for every widget and egui's own controls: a `widget_theme` file's path, or a theme document, with source colours under `colors` and sizes under `sizes`. What the document leaves out is derived from its sources. A root's own `theme` still dresses its subtree with that one, and nil goes back to the project's.",
        ),
        (
            COMPLETE_THEME,
            &[],
            "(theme: table) -> map",
            "The theme document with every colour and size it leaves out derived from its sources, and `dark` stated.",
        ),
        (
            THEME_COLOR,
            &[],
            "(name: str) -> Color?",
            "The colour the theme in force files under `name` in its `[colors]`, or a `#rrggbb` itself: for a script drawing in 2D in the theme's colours, read again when the system turns dark or light. Nil for a name the theme has no colour by.",
        ),
        (
            GLYPH,
            &[],
            "(name: str) -> str",
            "The character the icon font of the theme in force draws the glyph called `name` with, in the running project's own faces (the editor's, in the editor): for text that carries an icon among its words. Empty when the font has no glyph by that name. A widget's `icon`, a row's and a mark's take the name itself.",
        ),
    ]);
    // No reader by design (N8): the caller holds the document it passed.
    m.function(SET_THEME, |eng: &Engine, asked: Value| {
        let asked = match asked {
            Value::Nil => None,
            // Read now, so a path that names nothing is the caller's error.
            Value::Str(reference) => {
                balaur_core::assets::definition(eng, &reference)?;
                Some(reference)
            }
            // A table is keyed by its content, so the same one again is the
            // theme already in force.
            table => {
                let doc = balaur_core::node_api::to_toml(&table)?;
                let inline = balaur_core::assets::define_inline(
                    eng,
                    crate::widget::theme::ASSET_TYPE,
                    &doc,
                )?;
                Some(inline.to_string())
            }
        };
        eng.resource::<UiConfig>().borrow_mut().asked_theme =
            asked.map(|reference| theme::AskedTheme {
                reference: reference.into(),
                under: balaur_core::project::content_root(eng),
            });
        Ok(())
    })
    .effect(Effect::Draws);
    m.function(THEME_COLOR, |eng: &Engine, name: String| {
        let theme = crate::widget::theme::theme_of(
            eng,
            &theme::for_widgets(eng),
            &std::rc::Rc::new(crate::widget::theme::WidgetTheme::default()),
        );
        Ok(theme.token(&name).map_or(Value::Nil, |colour| {
            let [r, g, b, a] = colour.to_srgba_unmultiplied();
            Value::Color([r, g, b, a].map(|c| f32::from(c) / 255.0))
        }))
    })
    .effect(Effect::Reads);
    m.function(GLYPH, |eng: &Engine, name: String| {
        let theme = crate::widget::theme::theme_of(
            eng,
            &theme::for_widgets(eng),
            &std::rc::Rc::new(crate::widget::theme::WidgetTheme::default()),
        );
        let font = crate::widget::theme::icon_font(&theme);
        let names = balaur_text::glyph_names(eng, balaur_text::FontProject::Host, font);
        Ok(names.get(&name).map(String::from).unwrap_or_default())
    })
    .effect(Effect::Reads);
    m.function(COMPLETE_THEME, |_: &Engine, doc: Value| {
        let doc = balaur_core::node_api::to_toml(&doc)?;
        balaur_core::node_api::from_toml(&crate::palette::complete(&doc))
    })
    .effect(Effect::Reads);
}

/// `ui.*` bindings: rects, focus and driving.
fn install_widget_layer(m: &mut Module<Engine>) {
    install_rects(m);
    install_focus(m);
    install_driving(m);
}

/// A `Vec2` argument's two floats, or an error naming what came instead.
fn vec2_of(what: &str, value: &Value) -> anyhow::Result<[f32; 2]> {
    match value {
        Value::Vec2(pair) => Ok(*pair),
        other => anyhow::bail!("{what} is a Vec2, not a {}", other.type_name()),
    }
}

/// `ui.*` bindings: which widget the keyboard and the pad are pointing at.
///
/// The keyboard drives focus on its own, through egui. These exist for the
/// pad: `standard_app` maps a project's `ui_next`, `ui_previous` and `ui_accept`
/// actions onto them.
fn install_focus(m: &mut Module<Engine>) {
    use crate::widget::node::Move;
    m.describe(&[
        (
            FOCUSED_WIDGET,
            &[],
            "() -> node?",
            "The widget node focus is on, or nil.",
        ),
        (
            SET_FOCUS,
            &[],
            "(node: node)",
            "Put focus on a widget node. A node focus cannot activate is refused at the next draw.",
        ),
        (
            FOCUS_NEXT,
            &[],
            "()",
            "Move focus to the next widget in scene order, wrapping past the last.",
        ),
        (
            FOCUS_PREVIOUS,
            &[],
            "()",
            "Move focus to the previous widget in scene order, wrapping past the first.",
        ),
        (
            FOCUS_UP,
            &[],
            "()",
            "Move focus to the nearest widget above, as the up arrow does: the one the focused widget names in `neighbour_up`, else by where the widgets were drawn, round to the bottom past the top. What a stick or a d-pad's action calls.",
        ),
        (
            FOCUS_DOWN,
            &[],
            "()",
            "The same downwards, by `neighbour_down`.",
        ),
        (
            FOCUS_LEFT,
            &[],
            "()",
            "The same to the left, by `neighbour_left`.",
        ),
        (
            FOCUS_RIGHT,
            &[],
            "()",
            "The same to the right, by `neighbour_right`.",
        ),
        (
            CLEAR_FOCUS,
            &[],
            "()",
            "Focus nothing, as a pad's back button leaves a menu; the widget focus leaves hears `focus_exited`, and a field being typed into lets the keyboard go. A focused widget hidden or freed gives its focus up on its own, a field its keyboard too.",
        ),
    ]);
    m.function(FOCUSED_WIDGET, |eng: &Engine, ()| {
        let focus = eng.resource::<crate::UiFocus>();
        let focused = focus.borrow().focused;
        Ok(focused.map_or(balaur_script::Value::Nil, |e| {
            balaur_script::Value::Node(balaur_core::node_id_of(e).0)
        }))
    })
    .effect(Effect::Reads);
    m.function(SET_FOCUS, |eng: &Engine, node: balaur_script::NodeId| {
        let entity = balaur_core::entity_of(node)?;
        let focus = eng.resource::<crate::UiFocus>();
        let mut focus = focus.borrow_mut();
        focus.focused = Some(entity);
        // Taken, not merely resting there: the next draw puts the caret in a
        // field and tells the node focus arrived.
        focus.taking = true;
        Ok(())
    })
    .effect(Effect::Draws);
    for (name, asked) in [
        (FOCUS_NEXT, Move::Next),
        (FOCUS_PREVIOUS, Move::Previous),
        (FOCUS_UP, Move::Up),
        (FOCUS_DOWN, Move::Down),
        (FOCUS_LEFT, Move::Left),
        (FOCUS_RIGHT, Move::Right),
        (CLEAR_FOCUS, Move::Leave),
    ] {
        m.function(name, move |eng: &Engine, ()| {
            eng.resource::<crate::UiFocus>().borrow_mut().pending = Some(asked);
            Ok(())
        })
        .effect(Effect::Draws);
    }
}

/// `ui.*` bindings: a widget driven from a script as a reader would drive it.
fn install_driving(m: &mut Module<Engine>) {
    m.describe(&[
        (
            w::CLICK,
            &[],
            "(node: node, opts: ClickOptions?) -> bool",
            "Click a widget node as the pointer would, at the next tick and with no window needed: what a test harness drives the game with. False for a node a pointer could not click, hidden, disabled or not a widget; `{ hidden: true }` clicks a hidden one anyway, as a test emitting its signal would, `{ at: Vec2 }` lands on a `view` there, in the window's design pixels, which it says as `view_clicked`, and `{ option: int }` picks the `text_field` option at that index, which it says as `option_picked`; false for an index past its options.",
        ),
        (
            SET_ROWS,
            &[],
            "(node: node, items: [any]) -> bool",
            "Hand a `scroll`'s `scene_rows` their items: each row built is bound to the item at its place again, its script hearing it through `show(data)`, and the rows past the last are let go of. False for a node with no `scene_rows`.",
        ),
        (
            ROW_OF,
            &[],
            "(node: node, index: int) -> node?",
            "The row a `scroll`'s `scene_rows` built for its item at `index`, while it is built: nil for one out of view or not built yet.",
        ),
        (
            EDIT,
            &[],
            "(node: node, value: any) -> bool",
            "Change a widget's value as the reader would, at the next tick, so it announces `value_changed`: a number for a slider or a number field, text for a text field, a dropdown's pick, a list's row or a tab, a colour for a swatch, a boolean for a fold. False for a disabled widget or a value its kind does not take.",
        ),
    ]);
    m.records(&[(
        "ClickOptions",
        "{ hidden: bool?, at: Vec2?, option: int? }",
        "How `click` clicks: `hidden` clicks a hidden widget too, as a test emitting its signal would, `at` is where on a `view` it lands, and `option` the index of the `text_field` option it picks.",
    )]);
    m.function(
        SET_ROWS,
        |eng: &Engine, (node, items): (balaur_script::NodeId, balaur_script::Value)| {
            let items = match items {
                balaur_script::Value::List(items) => items,
                other => anyhow::bail!("the rows' items are a list, not a {}", other.type_name()),
            };
            Ok(crate::set_rows(eng, balaur_core::entity_of(node)?, items))
        },
    )
    .effect(Effect::Changes);
    m.function(
        ROW_OF,
        |eng: &Engine, (node, index): (balaur_script::NodeId, i64)| {
            let row = usize::try_from(index)
                .ok()
                .and_then(|index| crate::row_of(eng, balaur_core::entity_of(node).ok()?, index));
            Ok(row.map_or(balaur_script::Value::Nil, |row| {
                balaur_script::Value::Node(balaur_core::node_id_of(row).0)
            }))
        },
    )
    .effect(Effect::Reads);
    m.function(
        EDIT,
        |eng: &Engine, (node, value): (balaur_script::NodeId, balaur_script::Value)| {
            Ok(crate::edit(eng, balaur_core::entity_of(node)?, &value))
        },
    )
    .effect(Effect::Changes);
    m.function(
        w::CLICK,
        |eng: &Engine, (node, opts): (balaur_script::NodeId, Option<balaur_script::Value>)| {
            let fields = match &opts {
                Some(balaur_script::Value::Map(fields)) => fields.as_slice(),
                _ => &[],
            };
            let hidden = fields
                .iter()
                .any(|(k, v)| k == w::HIDDEN && matches!(v, balaur_script::Value::Bool(true)));
            let at = match fields.iter().find(|(k, _)| k == w::AT).map(|(_, v)| v) {
                None | Some(balaur_script::Value::Nil) => None,
                Some(balaur_script::Value::Vec2(point)) => Some(*point),
                Some(other) => anyhow::bail!("`at` is a Vec2, not a {}", other.type_name()),
            };
            let entity = balaur_core::entity_of(node)?;
            if let Some(option) = fields.iter().find(|(k, _)| k == w::OPTION).map(|(_, v)| v) {
                return pick_named(eng, entity, option);
            }
            let on_view = eng
                .world()
                .get::<&crate::Widget>(entity)
                .is_ok_and(|widget| widget.kind == w::VIEW);
            if at.is_some() && !on_view {
                anyhow::bail!("`at` is where a click lands on a `view`, and this widget is none");
            }
            Ok(crate::click_at(eng, entity, at, hidden))
        },
    )
    .effect(Effect::Changes);
}

/// `ui::click(field, { option })`: the option at that index.
fn pick_named(
    eng: &Engine,
    entity: balaur_core::hecs::Entity,
    option: &balaur_script::Value,
) -> anyhow::Result<bool> {
    let is_field = eng
        .world()
        .get::<&crate::Widget>(entity)
        .is_ok_and(|widget| widget.kind == w::TEXT_FIELD);
    if !is_field {
        anyhow::bail!("`option` picks a `text_field`'s option, and this node is none");
    }
    let balaur_script::Value::Int(index) = option else {
        anyhow::bail!("`option` is an index, not a {}", option.type_name());
    };
    Ok(usize::try_from(*index).is_ok_and(|index| crate::pick_option(eng, entity, index)))
}

/// `ui.*` bindings: the screen classes.
fn install_classes(m: &mut Module<Engine>) {
    m.describe(&[
        (
            WIDTH_CLASS,
            &[],
            "",
            "How much width this screen has, as `ui::NARROW`, `ui::MEDIUM` or `ui::WIDE`. Read every frame: a rotation changes it. A run with no window answers `ui::WIDE`.",
        ),
        (
            HEIGHT_CLASS,
            &[],
            "",
            "How much height this screen has, as `ui::SHORT` or `ui::TALL`.",
        ),
    ]);
    m.function(WIDTH_CLASS, |eng: &Engine, ()| {
        let facts = balaur_core::facts::device(eng);
        Ok(balaur_core::facts::width_class(
            facts.design_size()[0],
            crate::class_lines(eng),
        ))
    })
    .effect(Effect::Reads);
    m.function(HEIGHT_CLASS, |eng: &Engine, ()| {
        let facts = balaur_core::facts::device(eng);
        Ok(balaur_core::facts::height_class(
            facts.design_size()[1],
            crate::class_lines(eng),
        ))
    })
    .effect(Effect::Reads);
}

/// `ui.*` bindings: scale.
fn install_scale(m: &mut Module<Engine>) {
    m.describe(&[
        (
            SCALE,
            &[],
            "",
            "The global UI scale: how many screen pixels a design pixel is drawn at, on top of the display's own.",
        ),
        (
            PIXELS_PER_DESIGN,
            &[],
            "() -> float",
            "How many of the window's own pixels a design pixel covers this frame: the UI scale, the display's scale and the reader's text size together. Divide `input::mouse_position()` by it for design pixels.",
        ),
        (
            SET_SCALE,
            &[],
            "",
            "Set the global UI scale, clamped to between 0.25 and 3.0. It is egui's zoom factor, so it grows every control and every font; `screen_size` already answers in the design pixels it leaves.",
        ),
    ]);
    m.function(SCALE, |eng: &Engine, ()| Ok(crate::scale(eng)))
        .effect(Effect::Reads);
    m.function(PIXELS_PER_DESIGN, |eng: &Engine, ()| {
        Ok(balaur_core::facts::device(eng).ui_scale)
    })
    .effect(Effect::Reads);
    m.function(SET_SCALE, |eng: &Engine, f: f32| {
        {
            let config = eng.resource::<UiConfig>();
            let mut config = config.borrow_mut();
            config.scale = f.clamp(0.25, 3.0);
            config.asked = true;
        }
        // The new zoom is drawn by a pass, which a lazy loop runs only when asked.
        crate::pacing::ask(eng);
        Ok(())
    })
    .effect(Effect::Draws);
}

/// `ui.*` bindings: queries.
fn install_queries(m: &mut Module<Engine>) {
    m.describe(&[
        (WINDOW_SIZE, &[], "", "The window's width and height, in design pixels; a headless run, and a script's `init` before the window opens, answer the `[window]` size the project states at the UI scale."),
        (SET_CLIPBOARD, &[], "", "Copy text to the system clipboard. The next UI pass hands it over, and asks for itself."),
        (PASTED_TEXT, &[], "", "The text the last UI pass saw pasted, empty when it saw none: the platform clipboard is not readable on demand. The `pasted` event carries text no field took as it arrives."),
        (SAVE_PASTED_IMAGE, &[], "(path: string) -> bool", "Write the image last pasted where no field took it, which the `image_pasted` event announced with its `{ width, height }`, to `path` as a PNG. Answers false when there is none, or it was written already."),
        (WANTS_KEYBOARD, &[], "", "Whether a UI widget held keyboard focus when the last pass ended, so the game should leave key presses alone."),
        (WANTS_POINTER, &[], "", "Whether the UI has the pointer or finger, so the game should leave it alone: what stops a tap on a HUD button also firing the shot behind it. A press is routed once, from the top: an open dialog, then a popup or window, then a widget that is not `interactive = false` or a seam between boxes, and the world last; it keeps that answer until the button comes up. False without a window."),
        (TAKES_POINTER_AT, &[], "(point: Vec2) -> bool", "Whether the UI would take a press at this point, in design pixels, by the same layers as `wants_pointer`: what an editor asks of a point it is about to act on."),
        (CHORD_TEXT, &[], "(chord: string) -> string", "A chord as a widget's `shortcut` and `[input.actions]` spell it, `cmd+shift+KeyS`, in the spelling the platform shows: `⇧⌘S` on a Mac, `Ctrl+Shift+S` elsewhere. What a row naming a command writes beside it. A chord no key reads is an error."),
    ]);
    m.function(CHORD_TEXT, |_eng: &Engine, chord: String| {
        crate::chord::chord_text(&chord)
            .ok_or_else(|| anyhow::anyhow!("no key reads the chord `{chord}`"))
    })
    .effect(Effect::Reads);
    m.function(WINDOW_SIZE, |eng: &Engine, ()| {
        // The backend publishes the screen before the tick, and the tick runs
        // before the first pass: until then egui's viewport is a placeholder.
        let [w, h] = balaur_core::facts::device(eng).design_size();
        if w > 0.0 && h > 0.0 {
            return Ok((w, h));
        }
        // No screen and no pass is a headless run, which answers the window
        // the project states: what it would open, the same on every machine.
        with_ctx(|ctx| {
            let rect = ctx.viewport_rect();
            Ok((rect.width(), rect.height()))
        })
        .or_else(|_| {
            // Logical pixels as `[window]` states them, in the design pixels a
            // window would leave at this scale.
            let window = balaur_core::project::WindowSettings::of(eng);
            let scale = crate::scale(eng).max(f32::EPSILON);
            #[allow(clippy::cast_precision_loss, reason = "a window's size in pixels")]
            Ok((window.width as f32 / scale, window.height as f32 / scale))
        })
    })
    .effect(Effect::Reads);
    install_clipboard(m);
}

/// The clipboard pair and who holds the pointer and the keyboard: queries
/// that answer about the frame.
fn install_clipboard(m: &mut Module<Engine>) {
    m.function(SET_CLIPBOARD, |eng: &Engine, text: String| {
        eng.resource::<UiState>().borrow_mut().clipboard = Some(text);
        crate::pacing::ask(eng);
        Ok(())
    })
    .effect(Effect::External);
    m.function(PASTED_TEXT, |eng: &Engine, ()| {
        Ok(eng.resource::<UiState>().borrow().pasted.clone())
    })
    .effect(Effect::Reads);
    m.function(SAVE_PASTED_IMAGE, |eng: &Engine, path: String| {
        let Some(image) = eng.resource::<UiState>().borrow_mut().pasted_image.take() else {
            return Ok(false);
        };
        let to = balaur_core::file_api::resolve(eng, &path)?;
        balaur_core::files::backend(eng).write(&to, &crate::clipboard::png_of(&image)?)?;
        Ok(true)
    })
    .effect(Effect::External);
    m.function(WANTS_KEYBOARD, |eng: &Engine, ()| {
        Ok(eng.resource::<UiState>().borrow().wants_keyboard)
    })
    .effect(Effect::Reads);
    m.function(WANTS_POINTER, |eng: &Engine, ()| {
        Ok(crate::routing::pointer_is_ui(eng))
    })
    .effect(Effect::Reads);
    m.function(TAKES_POINTER_AT, |eng: &Engine, point: Value| {
        let [x, y] = vec2_of("a point", &point)?;
        Ok(crate::routing::takes_point(eng, egui::pos2(x, y)))
    })
    .effect(Effect::Reads);
}

/// A drawn box as the script sees it, or nil for one that has not drawn.
fn rect_value(rect: Option<egui::Rect>) -> Value {
    rect.map_or(Value::Nil, crate::widget::arrange::rect_value)
}

fn install_rects(m: &mut Module<Engine>) {
    m.describe(&[
        (
            WIDGET_RECT,
            &[],
            "-> Rect?",
            "Where a `widget` node was last drawn, as `{ x, y, width, height }` in design pixels; empty until it has drawn once.",
        ),
        (
            NATURAL_SIZE,
            &[],
            "-> Vec2",
            "The width and height a `widget` node asks for before its container grows or shrinks it, as CSS's max-content, in design pixels: its content and padding, or what it or its role states, a container's from its children's. What a row of words weighs against its room. Read at once after a write: a widget not laid out yet, or with a widget in it written since its last layout, is measured on the spot. A hidden one keeps what it asked for when last shown, and one never shown is measured as if shown. Before the first UI pass that draws, which binds the fonts text is measured in, only a size the node or its role states on both sides is known, and anything else is zero.",
        ),
        (
            TAB_RECT,
            &[],
            "-> Rect?",
            "Where a `tabs` page's own button in the strip was last drawn, as `{ x, y, width, height }` in design pixels; empty before the strip has drawn. `widget_rect` on the same node answers with the page body.",
        ),
    ]);
    m.records(&[(
        "Rect",
        "{ x: float, y: float, width: float, height: float }",
        "A drawn box: its top left corner and its size, in design pixels.",
    )]);
    m.function(WIDGET_RECT, |_eng: &Engine, node: balaur_script::NodeId| {
        Ok(rect_value(crate::widget::arrange::drawn_at(
            balaur_core::entity_of(node)?,
        )))
    })
    .effect(Effect::Reads);
    m.function(NATURAL_SIZE, |eng: &Engine, node: balaur_script::NodeId| {
        let size = crate::widget::natural::natural_size(eng, balaur_core::entity_of(node)?)
            .unwrap_or(egui::Vec2::ZERO);
        Ok((size.x, size.y))
    })
    .effect(Effect::Reads);
    m.function(TAB_RECT, |_eng: &Engine, node: balaur_script::NodeId| {
        Ok(rect_value(crate::widget::arrange::tab_head_at(
            balaur_core::entity_of(node)?,
        )))
    })
    .effect(Effect::Reads);
}

/// `ui.font_info`: what a face file is, for a font viewer.
fn install_fonts(m: &mut Module<Engine>) {
    m.describe(&[
        (
            FONT_INFO,
            &[],
            "(path: str) -> FontInfo?",
            "What a face file is, read from the file: its family and style, its weight, its ascent, descent and line gap as fractions of the em, how many glyphs it holds, the OpenType features its layout names, and the characters it maps in code point order. Nil for a file that is no face.",
        ),
    ]);
    m.records(&[(
        "FontInfo",
        "{ family: str, style: str, weight: float, italic: bool, monospace: bool, ascent: float, descent: float, line_gap: float, glyphs: int, features: [str], characters: str }",
        "A face file's family and style, weight, vertical metrics in ems, glyph count, OpenType features and the characters it maps.",
    )]);
    m.function(FONT_INFO, |eng: &Engine, path: String| {
        use crate::vocabulary::keys::font_info as fi;
        let Ok(bytes) = eng
            .resource::<balaur_core::project::ProjectFiles>()
            .borrow()
            .read(&path)
        else {
            return Ok(Value::Nil);
        };
        let Some(facts) = balaur_text::FaceFacts::of(&bytes) else {
            return Ok(Value::Nil);
        };
        let num = |n: f32| Value::Num(f64::from(n));
        Ok(Value::Map(vec![
            (fi::FAMILY.into(), Value::Str(facts.family)),
            (fi::STYLE.into(), Value::Str(facts.style)),
            (fi::WEIGHT.into(), num(facts.weight)),
            (fi::ITALIC.into(), Value::Bool(facts.italic)),
            (fi::MONOSPACE.into(), Value::Bool(facts.monospace)),
            (fi::ASCENT.into(), num(facts.ascent)),
            (fi::DESCENT.into(), num(facts.descent)),
            (fi::LINE_GAP.into(), num(facts.line_gap)),
            (fi::GLYPHS.into(), Value::Int(i64::from(facts.glyphs))),
            (
                fi::FEATURES.into(),
                Value::List(facts.features.into_iter().map(Value::Str).collect()),
            ),
            (
                fi::CHARACTERS.into(),
                Value::Str(facts.characters.into_iter().collect()),
            ),
        ]))
    })
    .effect(Effect::Reads);
}
