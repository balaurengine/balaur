//! The `widget` component as a struct: a property a field, in the schema's
//! order.
//!
//! [`WidgetProperties`] holds what a scene or a script asked of a widget and
//! nothing else. What the widget layer reads every frame is the
//! [`Widget`](crate::widget::node::Widget) built from it, which
//! [`crate::widget::schema`] keeps beside it.
//!
//! A word property takes its options from the crate's vocabulary, so a type
//! here is the list it offers rather than a Rust enum: the layer compares
//! words, and a vocabulary list is the one place each is spelled.

use balaur_core::components::derived::{
    Component, Given, Property, Record, Result, describe_enum, from_given, not_an_option, toml,
};
use balaur_text::vocabulary::words as tw;
use smol_str::SmolStr;

use crate::vocabulary::words as w;

/// A mark at the right of a `list` or `tree` row.
#[derive(Clone, Debug, PartialEq, Record)]
pub(crate) struct Mark {
    /// What the `marked` event names when it is clicked
    pub(crate) name: SmolStr,
    /// What it draws: the name of a glyph in the theme's icon font
    pub(crate) icon: SmolStr,
}

/// One row of a `list`, `tree` or `table`.
#[derive(Clone, Debug, PartialEq, Record)]
pub(crate) struct Item {
    /// What the row says, and on a card its caption
    pub(crate) label: SmolStr,
    /// The name of a glyph in the theme's icon font, drawn before the label, and on a card over it
    pub(crate) icon: SmolStr,
    /// On a card in a `list` that names a `sheet`, the part of that picture the card shows in place of its icon, as left, top, width and height in the picture's own pixels, as an `image`'s `region`; a zero width or height shows the icon
    #[property(default = [0.0, 0.0, 0.0, 0.0])]
    pub(crate) region: [f32; 4],
    /// On a card, an image file it shows whole in place of its icon, fitted to the card: an asset's picture
    pub(crate) picture: SmolStr,
    /// What the row trails at the right, and on a card its tooltip
    pub(crate) note: SmolStr,
    /// The row's own `#rrggbb`; empty takes the widget's ink
    pub(crate) tint: SmolStr,
    /// What `text`, `selection` and every row event know the row by, never drawn. Empty takes the label, or a `table` row's first cell, so two rows that say the same need one to stay two rows
    pub(crate) key: SmolStr,
    /// How many levels into a `tree` the row sits
    pub(crate) depth: u32,
    /// Drawn at the right, the last rightmost, and reported by the `marked` event
    pub(crate) marks: Vec<Mark>,
    /// A `table` row's text, one cell a column
    pub(crate) cells: Vec<SmolStr>,
}

impl Item {
    /// What the row is known by.
    pub(crate) fn key(&self) -> &str {
        if !self.key.is_empty() {
            return &self.key;
        }
        if self.label.is_empty() {
            return self.cells.first().map_or("", SmolStr::as_str);
        }
        &self.label
    }

    /// The row's own colour, where it names one.
    pub(crate) fn ink(&self) -> Option<egui::Color32> {
        crate::theme::parse_hex(&self.tint)
    }
}

/// The refusal of a value that is not text, where a word was expected.
fn not_text(value: &toml::Value) -> anyhow::Error {
    anyhow::anyhow!("is {}, where text was expected", value.type_str())
}

/// One word from a vocabulary list, as an `enum` property offering that list.
macro_rules! words {
    ($($(#[$doc:meta])* $name:ident = $options:expr;)*) => {$(
        $(#[$doc])*
        #[derive(Clone, Debug, Default, PartialEq, Eq)]
        pub(crate) struct $name(pub(crate) SmolStr);

        impl $name {
            /// The word, which a default names from the vocabulary.
            pub(crate) fn new(word: &str) -> Self {
                Self(SmolStr::new(word))
            }
        }

        impl Property for $name {
            fn describe(spec: &mut toml::map::Map<String, toml::Value>) {
                describe_enum(spec, $options);
            }

            fn to_value(&self) -> toml::Value {
                toml::Value::String(self.0.to_string())
            }

            fn from_value(value: &toml::Value) -> Result<Self> {
                let word = value.as_str().ok_or_else(|| not_text(value))?;
                if !$options.contains(&word) {
                    return Err(not_an_option(value, $options));
                }
                Ok(Self::new(word))
            }

            fn from_given(given: Given<'_>) -> Result<Self> {
                match given {
                    Given::Text(word) if $options.contains(&word) => Ok(Self::new(word)),
                    other => from_given(other),
                }
            }

            fn given(&self) -> Option<Given<'_>> {
                Some(Given::Text(&self.0))
            }
        }
    )*};
}

words! {
    /// A widget kind.
    Kind = w::WIDGET_KINDS;
    /// Where a widget's offset is measured from.
    Anchor = w::ANCHORS;
    /// Where one child sits across its container's direction.
    SelfAlign = w::SELF_ALIGNS;
    /// Where a menu opens.
    Placement = w::PLACEMENTS;
    /// A placement against a side of the button, which a popup falls back to.
    SidePlacement = w::SIDE_PLACEMENTS;
    /// One edge of the surface.
    Edge = w::EDGES;
    /// Where a container puts its children across its direction.
    ItemAlign = w::ITEM_ALIGNS;
    /// How a container spreads its children along its direction.
    Justify = w::JUSTIFYS;
    /// How a wrapping container spreads its lines.
    ContentAlign = w::CONTENT_ALIGNS;
    /// Whether a container's children run onto more lines.
    Wrapping = w::wrapping::ALL;
    /// Which way a row runs.
    Direction = w::direction::ALL;
    /// What the layout keeps for content past the box.
    Overflow = w::overflow::ALL;
    /// What `width` and `height` measure.
    Sizing = w::sizing::ALL;
    /// The device a `viewport` previews.
    Device = w::devices::ALL;
    /// The title bar a previewed Mac draws.
    DeviceTitlebar = w::devices::TITLEBARS;
    /// One kind of containment.
    Containment = w::contain::ALL;
    /// Which way a scroll moves.
    Axis = w::AXES;
    /// The order a grid fills its cells in.
    Flow = w::flow::ALL;
    /// How an image sits in its box.
    Fit = w::FITS;
    /// The channel an image shows alone.
    Channel = w::channel::ALL;
    /// A slider's handle.
    Handle = w::HANDLES;
    /// Upright, italic or slanted.
    FontStyle = w::FONT_STYLES;
    /// Where text sits in its width.
    TextAlign = w::ALIGNS;
    /// Which part of a cut caption the ellipsis stands in for.
    TruncateAt = tw::TRUNCATE_ATS;
    /// Where a wrapped line may break.
    LineBreak = tw::LINE_BREAKS;
    /// What the pointer may do to a button.
    Sense = w::SENSES;
    /// The pointer's shape.
    Cursor = w::cursor::ALL;
    /// The state a widget is drawn in whatever the pointer does.
    Held = crate::vocabulary::states::HELD;
    /// What shuts a menu's popup.
    CloseOn = w::CLOSE_ONS;
    /// Whether a slider holds its number inside its range.
    Clamp = w::CLAMPS;
    /// The base a number is written in.
    NumberFormat = w::NUMBER_FORMATS;
    /// What a colour picker offers for alpha.
    Alpha = w::ALPHAS;
    /// When a scrolling box has its bars.
    Scrollbar = w::SCROLLBARS;
    /// When a drag scrolls a box.
    DragScroll = w::DRAG_SCROLLS;
}

/// A vocabulary held as its enum, a byte where the word would take a string:
/// what a field holds and its Return key's label.
macro_rules! word_enums {
    ($($name:ty = $options:expr;)*) => {$(
        impl Property for $name {
            fn describe(spec: &mut toml::map::Map<String, toml::Value>) {
                describe_enum(spec, $options);
            }

            fn to_value(&self) -> toml::Value {
                toml::Value::String(self.word().to_string())
            }

            fn from_value(value: &toml::Value) -> Result<Self> {
                let word = value.as_str().ok_or_else(|| not_text(value))?;
                if !$options.contains(&word) {
                    return Err(not_an_option(value, $options));
                }
                Ok(<$name>::from_word(word))
            }

            fn from_given(given: Given<'_>) -> Result<Self> {
                match given {
                    Given::Text(word) if $options.contains(&word) => Ok(<$name>::from_word(word)),
                    other => from_given(other),
                }
            }

            fn given(&self) -> Option<Given<'_>> {
                Some(Given::Text(self.word()))
            }
        }
    )*};
}

word_enums! {
    crate::keyboard::Input = w::input::ALL;
    crate::keyboard::EnterKey = w::enter_key::ALL;
}

/// Four sides, left, top, right and bottom: a `vec4` that one number also
/// fills, every side alike, as `padding = 8.0` is written.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Sides(pub(crate) [f32; 4]);

impl Property for Sides {
    fn describe(spec: &mut toml::map::Map<String, toml::Value>) {
        <[f32; 4]>::describe(spec);
    }

    fn to_value(&self) -> toml::Value {
        self.0.to_value()
    }

    fn from_value(value: &toml::Value) -> Result<Self> {
        match balaur_core::components::as_f64(value) {
            Some(every) => Ok(Self([every as f32; 4])),
            None => <[f32; 4]>::from_value(value).map(Self),
        }
    }
}

/// A number held as its text, in a list of `string`s: a scene writes
/// `["12", "40"]` and a script handed numbers writes those, which read as the
/// same text.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Numeral(pub(crate) SmolStr);

impl Numeral {
    /// A number's text, as a drag on a table's seam writes a share back.
    pub(crate) fn of(number: f32) -> Self {
        Self(smol_str::format_smolstr!("{number}"))
    }

    /// The line it names, counting from 1, where it is a whole number.
    pub(crate) fn line(&self) -> Option<u32> {
        self.0.trim().parse().ok()
    }

    /// The share of a width it names, where it is a number above zero.
    pub(crate) fn share(&self) -> Option<f32> {
        self.0
            .trim()
            .parse()
            .ok()
            .filter(|share: &f32| *share > 0.0)
    }
}

impl Property for Numeral {
    fn describe(spec: &mut toml::map::Map<String, toml::Value>) {
        SmolStr::describe(spec);
    }

    fn to_value(&self) -> toml::Value {
        toml::Value::String(self.0.to_string())
    }

    fn from_value(value: &toml::Value) -> Result<Self> {
        match value {
            toml::Value::String(text) => Ok(Self(SmolStr::new(text))),
            toml::Value::Integer(number) => Ok(Self(smol_str::format_smolstr!("{number}"))),
            toml::Value::Float(number) => Ok(Self(smol_str::format_smolstr!("{number}"))),
            other => Err(anyhow::anyhow!(
                "is {}, where a number or its text was expected",
                other.type_str()
            )),
        }
    }
}

/// A HUD element drawn every frame: `kind` picks `label`, `button`, `panel` and more, `anchor` places it in design pixels. A click on one is its node's `pointer_click`, which a `bindings` row or its script's `on_pointer_click` answers; a `label`, a `panel` or an `image` senses a click only where one is heard.
#[derive(Clone, Component)]
#[component(name = "widget", shared)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one flag per scene property, and a scene sets them independently"
)]
pub(crate) struct WidgetProperties {
    /// The HUD element the widget layer draws
    #[property(default = Kind::new(w::LABEL))]
    pub(crate) kind: Kind,
    /// Label or button caption
    pub(crate) text: SmolStr,
    /// Off, the widget is greyed out and swallows its clicks
    #[property(default = true)]
    pub(crate) enabled: bool,
    /// Corner, edge or middle the offset is measured from: of the screen for a root (the window, or the `viewport` it sits in), of the parent's box inside a `stack`; `fill` takes the whole of it less `inset`
    #[property(default = Anchor::new(w::TOP_LEFT), group = "placement")]
    pub(crate) anchor: Anchor,
    /// A root drawn above every root that is not, as a message read over whatever is on screen
    #[property(group = "placement")]
    pub(crate) on_top: bool,
    /// Horizontal offset from the anchor, in design pixels
    #[property(default = 16.0, group = "placement")]
    pub(crate) x: f32,
    /// Vertical offset from the anchor, in design pixels
    #[property(default = 16.0, group = "placement")]
    pub(crate) y: f32,
    /// Panel width in design pixels; 0 sizes to content
    #[property(min = 0.0, group = "placement")]
    pub(crate) width: f32,
    /// Panel height in design pixels; 0 sizes to content
    #[property(min = 0.0, group = "placement")]
    pub(crate) height: f32,
    /// Width as a percentage of the container's box inside its padding; 0 leaves it to `width`, which a stated percentage wins over
    #[property(min = 0.0, group = "placement")]
    pub(crate) width_percent: f32,
    /// Height as a percentage of the container's box inside its padding; 0 leaves it to `height`, which a stated percentage wins over
    #[property(min = 0.0, group = "placement")]
    pub(crate) height_percent: f32,
    /// Smallest width a container may give this widget, and a `resizable` window be dragged to, in design pixels
    #[property(min = 0.0, group = "placement")]
    pub(crate) min_width: f32,
    /// Smallest height a container may give this widget, and a `resizable` window be dragged to, in design pixels
    #[property(min = 0.0, group = "placement")]
    pub(crate) min_height: f32,
    /// Largest width a container may give this widget, and a `resizable` window be dragged to, in design pixels; 0 is no limit
    #[property(min = 0.0, group = "placement")]
    pub(crate) max_width: f32,
    /// Largest height a container may give this widget, and a `resizable` window be dragged to, in design pixels; 0 is no limit
    #[property(min = 0.0, group = "placement")]
    pub(crate) max_height: f32,
    /// Width over height, kept where the layout decides only one of them; 0 keeps none
    #[property(min = 0.0, group = "placement")]
    pub(crate) aspect_ratio: f32,
    /// Space outside this widget's edge that its container keeps clear, left, top, right and bottom, in design pixels; below zero lets a neighbour over it
    #[property(default = [0.0, 0.0, 0.0, 0.0], group = "placement")]
    pub(crate) margin: [f32; 4],
    /// Share of the leftover space a container hands out along its own direction; 0 takes only what this widget asks for
    #[property(min = 0.0, group = "placement")]
    pub(crate) grow: f32,
    /// Share of the shortfall this child gives up when its container is too small along its direction; below zero is 1 for one that grows and 0 otherwise
    #[property(default = -1.0, group = "placement")]
    pub(crate) shrink: f32,
    /// The size this child starts from along its container's direction, before `grow` and `shrink`, in design pixels; below zero is 0 for one that grows and its own size otherwise
    #[property(default = -1.0, group = "placement")]
    pub(crate) basis: f32,
    /// Where this child sits across its container's direction, and in a `grid` down its cell; `auto` takes the container's `align_items`
    #[property(default = SelfAlign::new(w::AUTO), group = "placement")]
    pub(crate) align_self: SelfAlign,
    /// Take this child out of its container's run and place it by `inset` against the container's box inside its border, drawn in its turn among its siblings; a root ignores it
    #[property(group = "placement")]
    pub(crate) absolute: bool,
    /// Left, top, right and bottom margins a root with `anchor = "fill"` keeps from its surface, and how far an `absolute` child sits in from each edge of its container inside its border, where a side below zero is left free; in design pixels
    #[property(default = [0.0, 0.0, 0.0, 0.0], group = "placement")]
    pub(crate) inset: [f32; 4],
    /// How far the widget and what it holds are drawn from where the layout put them, `[x, y]` in design pixels, as CSS's `translate`: what sits beside it never moves. Added to its role's own, in whatever state it is in; a tween moves it, as a bar sliding away
    #[property(default = [0.0, 0.0], group = "placement")]
    pub(crate) offset: [f32; 2],
    /// How many times its width and its height the widget and what it holds are drawn, `[x, y]` about its middle, as CSS's `scale: x y`: the layout and what sits beside it stay. Times its role's own, axis by axis, in whatever state it is in; a tween pops a count with it, and `[0, 1]` draws nothing wide, a card turned to its edge
    #[property(default = [1.0, 1.0], min = 0.0, group = "placement")]
    pub(crate) scale: [f32; 2],
    /// How far the widget and what it holds are drawn turned about its middle, clockwise in degrees, as CSS's `rotate`: the layout and what the pointer reaches stay; a tween turns it, as a shake does
    #[property(group = "placement")]
    pub(crate) rotation: f32,
    /// How far the widget and what it holds are drawn turned about their upright axis, in degrees, as CSS's `rotateY` with no perspective: the width narrows to an edge at 90 and shows mirrored past it, as a card turned over
    #[property(group = "placement")]
    pub(crate) rotation_y: f32,
    /// The edges this root keeps clear of what a notch, a status bar or a home bar covers. A `fill` root's own colour still reaches the edge, and one with no children is a backdrop and reaches it whole
    #[property(flags, default = vec![Edge::new(w::LEFT), Edge::new(w::TOP), Edge::new(w::RIGHT), Edge::new(w::BOTTOM)], group = "placement")]
    pub(crate) safe_area: Vec<Edge>,
    /// The edges where this widget's box reaches under what a notch, a status bar, a home bar or a Mac window's buttons cover, and its content is padded clear of it, as CSS's `padding: env(safe-area-inset-top)`: a bar's colour runs to the edge of the display with its buttons in the safe area. The padding is only what covers the box where it stands, so a bar beside a sidebar keeps none on the sidebar's side, and a stated size grows by it. Under a Mac's see-through title bar a box as tall as the bar keeps its content beside the window's buttons where it fits, a `fit` container in it giving way first, down to its last step, and below the bar where it does not. Under a root that keeps clear itself (`safe_area`) nothing is covered, and a scroll or a stack pads what it holds, which scrolls under the inset and comes to rest clear of it
    #[property(flags, group = "placement")]
    pub(crate) safe_padding: Vec<Edge>,
    /// On a `viewport`, the device what sits in it is previewed as: what sits in it keeps clear of that device's notch, bars or window buttons as it would there, held the way the viewport is, and the device's shape is drawn over it
    #[property(default = Device::new(w::devices::NONE), group = "placement")]
    pub(crate) device: Device,
    /// On a `viewport` previewing a Mac, the title bar the game in it asks for, as its `[window] titlebar` says: empty for the running window's own
    #[property(group = "placement")]
    pub(crate) device_titlebar: DeviceTitlebar,
    /// Let a drag move this root and write its `x` and `y`: a `window` by its title bar, any other root by its whole box where no child takes the press
    #[property(group = "placement")]
    pub(crate) movable: bool,
    /// Keep a `movable` root inside its surface while it is dragged, and a `widget_pin`ned one inside its camera's `view`
    #[property(group = "placement")]
    pub(crate) constrain: bool,
    /// Let a drag on this widget's box, where no child takes the press, move the OS window, and a double-click zoom it as the system's title bar does: a bar drawn under a see-through `[window] titlebar`. Only a Mac moves its window this way today
    #[property(group = "placement")]
    pub(crate) drags_window: bool,
    /// Not drawn while the room is narrower than this many design pixels. The room is the nearest container that states a size or grows, and the screen for a root: a minimum in numbers, where the class words are not fine enough. Zero is no line
    #[property(min = 0.0, group = "placement")]
    pub(crate) hide_narrower: f32,
    /// Not drawn while the room is this wide or wider, in design pixels: a control only a small space wants. Zero is no line
    #[property(min = 0.0, group = "placement")]
    pub(crate) hide_wider: f32,
    /// Not drawn while the room is shorter than this many design pixels. Zero is no line
    #[property(min = 0.0, group = "placement")]
    pub(crate) hide_shorter: f32,
    /// Not drawn while the room is this tall or taller, in design pixels. Zero is no line
    #[property(min = 0.0, group = "placement")]
    pub(crate) hide_taller: f32,
    /// Neither laid out nor drawn, as HTML's `hidden`: what a class table says where a word takes the widget away, such as the step of a container's `fit` that gives it up (`[nodes.widget.<word>] hidden = true`)
    #[property(group = "placement")]
    pub(crate) hidden: bool,
    /// Space inside the widget's edge, in design pixels: one number for every side, or left, top, right and bottom. A container keeps it round its children, a `button` and a `label` round their text, and every other kind in its box. A side below zero takes the theme's (`padding_x` across and `padding_y` down, else `padding`), else 8 round a `panel`, 12 either side of a `button`'s or `menu`'s caption and 0 elsewhere; a stated zero is no space at all. On a `text_field`, `text_area` or `code` it is the margin round the text, where below zero takes egui's
    #[property(default = Sides([-1.0; 4]), group = "layout")]
    pub(crate) padding: Sides,
    /// The width of this widget's outline on each side, left, top, right and bottom, in design pixels: the layout keeps it clear inside the edge as it keeps `padding`, and the `stroke` is painted in exactly that band. All zero leaves the stroke at the theme's `stroke_width`, over the padding
    #[property(default = [0.0, 0.0, 0.0, 0.0], group = "layout")]
    pub(crate) border: [f32; 4],
    /// How this widget and everything under it is drawn; inherited from the nearest ancestor that names one
    #[property(asset = "widget_theme", group = "paint")]
    pub(crate) theme: SmolStr,
    /// A `[roles.<name>]` entry of the widget's theme, taken over its kind's own style; the one place a look is named rather than spelled
    #[property(group = "paint")]
    pub(crate) role: SmolStr,
    /// Class words this widget puts in force for itself and everything it lays out, beside the screen's: the project's own, which `[ui] classes` declares. A theme's role answers one with a table of its name, as it answers `narrow`, and so does a widget's own
    #[property(group = "paint")]
    pub(crate) classes: Vec<SmolStr>,
    /// What is painted behind this widget, an `image`'s picture included, as `#rrggbb` or a name from the theme's `[colors]`; empty takes the theme's own
    #[property(group = "paint")]
    pub(crate) fill: SmolStr,
    /// A colour laid over the fill or the gradient at its own alpha, in every state, as `#rrggbbaa` or channels: what a tween fades in or out, a row's flash or a wrong answer's red; fully transparent lays nothing
    #[property(color, default = [0.0, 0.0, 0.0, 0.0], group = "paint")]
    pub(crate) fill_over: [f32; 4],
    /// A colour laid over the edge at its own alpha, in every state, as `fill_over` over the fill: an edge held in red, then eased out by a tween; fully transparent lays nothing
    #[property(color, default = [0.0, 0.0, 0.0, 0.0], group = "paint")]
    pub(crate) stroke_over: [f32; 4],
    /// A colour laid over the words' ink at its own alpha, in every state, as `fill_over` over the fill; fully transparent lays nothing
    #[property(color, default = [0.0, 0.0, 0.0, 0.0], group = "paint")]
    pub(crate) text_over: [f32; 4],
    /// How strongly the words glow in their own ink, a soft light reaching half their size out: CSS's `text-shadow: 0 0 0.5em currentColor` at this alpha, what a tween lights and lets go. Zero is none
    #[property(default = 0.0, min = 0.0, max = 1.0, group = "paint")]
    pub(crate) text_glow: f32,
    /// A shadow this one widget casts beside its role's, in every state, `[x, y, blur, spread]` in design pixels, in `shadow_color`: what a tween grows, a ring opening out of an edge
    #[property(default = [0.0, 0.0, 0.0, 0.0], group = "paint")]
    pub(crate) shadow: [f32; 4],
    /// The colour of the widget's own `shadow`; fully transparent casts none
    #[property(color, default = [0.0, 0.0, 0.0, 0.0], group = "paint")]
    pub(crate) shadow_color: [f32; 4],
    /// The outline around this widget, as `#rrggbb` or a name from the theme's `[colors]`; empty takes the theme's own
    #[property(group = "paint")]
    pub(crate) stroke: SmolStr,
    /// Text color; fully transparent takes the theme's colour for this widget's role or kind, and failing that a near-white
    #[property(color, default = [0.0, 0.0, 0.0, 0.0], group = "paint")]
    pub(crate) text_color: [f32; 4],
    /// Corner radius in design pixels, a `progress_bar`'s, an `image`'s and a `view`'s included; below zero takes the theme's own, which for a button is as round as its text is tall
    #[property(default = -1.0, group = "paint")]
    pub(crate) corner_radius: f32,
    /// Draw the outline in dashes, as a guide over a picture is drawn, rather than whole; it follows the corners
    #[property(group = "paint")]
    pub(crate) dashed: bool,
    /// Fade a root in as it appears, over egui's fade time
    #[property(group = "paint")]
    pub(crate) fade_in: bool,
    /// Drawn in its theme's `hover`, `active` or `focus` table whatever the pointer and the keyboard do, as the web's `btn-active` class: a UI page showing each state, a picture of one. `none` follows them. `enabled = false` still wins
    #[property(default = Held::new(crate::vocabulary::states::NONE), group = "paint")]
    pub(crate) state: Held,
    /// The face it draws in, and how: a face file such as `fonts/Inter.ttf`, or a `font` asset. Empty takes the theme's default font
    #[property(asset = "font", group = "font")]
    pub(crate) font: SmolStr,
    /// Text size in design pixels; 0 takes the size the role or the kind carries
    #[property(min = 0.0, group = "font")]
    pub(crate) font_size: f32,
    /// Weight on the CSS scale, resolved against the faces the project ships: 400 regular, 700 bold
    #[property(default = 400, min = 100, max = 900, group = "font")]
    pub(crate) font_weight: i64,
    /// Upright, the family's italic face, or the upright face slanted; a family with no italic is slanted either way
    #[property(default = FontStyle::new(w::NORMAL), group = "font")]
    pub(crate) font_style: FontStyle,
    /// How it is dressed past its font: line height and spacing, the lines drawn with the glyphs, an outline and a shadow. Empty draws it plain
    #[property(asset = "text_style", group = "font")]
    pub(crate) text_style: SmolStr,
    /// A localization key drawn in place of `text`, re-read every frame so a locale switch shows at once
    #[property(group = "text")]
    pub(crate) text_key: SmolStr,
    /// Text shown after the pointer rests on the widget; still shown while `enabled` is off, which is where it says why
    #[property(group = "text")]
    pub(crate) tooltip: SmolStr,
    /// A localization key shown in place of `tooltip`, re-read every frame as `text_key` is, so a locale switch shows at once
    #[property(group = "text")]
    pub(crate) tooltip_key: SmolStr,
    /// A screen reader reads its text out as it arrives and as it changes, as a status line
    #[property(group = "text")]
    pub(crate) announce: bool,
    /// Off, the pointer passes through to the scene: the widget is drawn, never hovered or clicked, and `ui.wants_pointer()` stays false over it. A button, picture, label, checkbox or switch senses no click of its own and is no focus stop, so a click on it is the widget's under it: a card's picture is pressed as the card. A full-screen container over the world wants this
    #[property(default = true, group = "events")]
    pub(crate) interactive: bool,
    /// On a `view`, the wheel over it also scrolls the page it sits in: its `view_pointer` still says the turn. Off, the view takes the wheel and the page holds still; a map not yet zooming turns it on
    #[property(group = "events")]
    pub(crate) wheel_through: bool,
    /// Let focus land here. A widget nothing can activate is never focused whatever this says; set it false to skip one that could be
    #[property(default = true, group = "events")]
    pub(crate) focusable: bool,
    /// The widget focus goes to when an arrow, a stick or a d-pad points up from this one, by node name; empty leaves it to where the widgets were drawn
    #[property(group = "events")]
    pub(crate) neighbour_up: SmolStr,
    /// The same pointing down
    #[property(group = "events")]
    pub(crate) neighbour_down: SmolStr,
    /// The same pointing left
    #[property(group = "events")]
    pub(crate) neighbour_left: SmolStr,
    /// The same pointing right
    #[property(group = "events")]
    pub(crate) neighbour_right: SmolStr,
    /// The pointer's shape while it is over the widget: `hand` over anything that opens on a click, `none` to hide it; `arrow` is the platform's own
    #[property(default = Cursor::new(w::cursor::ARROW), group = "events")]
    pub(crate) cursor: Cursor,
    /// Name of a `menu` node whose rows open at the pointer on a right click or a long press; give that menu `visible = false` to show no button of its own
    #[property(group = "events")]
    pub(crate) context: SmolStr,
}

/// What a node holds of its `widget` component: the properties behind an
/// `Arc`, which its archetype moves and the arena share.
pub(crate) type SharedProperties = balaur_core::components::derived::Shared<WidgetProperties>;
