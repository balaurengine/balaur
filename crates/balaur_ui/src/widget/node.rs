//! The `widget` component and the resources the layer reads: what a scene
//! file says about a widget, where the layer draws, and which widget has focus.

use std::sync::Arc;

use balaur_core::hecs::Entity;
use egui::Color32;
// A widget's words are short and cloned once a node a frame; inline they are
// a copy, and as `String` they were an allocation each.
use smol_str::SmolStr;

use crate::vocabulary::words as w;

/// A component colour (`[r, g, b, a]` in 0..=1) as egui's 8-bit one.
pub(crate) fn rgba_color(rgba: [f32; 4]) -> Color32 {
    let channel = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(
        channel(rgba[0]),
        channel(rgba[1]),
        channel(rgba[2]),
        channel(rgba[3]),
    )
}

/// What the widget layer reads of a `widget` component, built from its
/// `WidgetProperties` each time they are written: its [`WidgetFields`] behind
/// an `Arc`, so a node's archetype move and the arena's copy share them, and a
/// write copies them only while the arena still holds the ones before.
#[derive(Clone, Debug, Default)]
pub struct Widget(Arc<WidgetFields>);

// The derive's inline check, for a component no derive writes.
const _: () = assert!(
    std::mem::size_of::<Widget>() <= balaur_core::components::derived::INLINE_LIMIT,
    "`Widget` is over what it may take inline: every archetype move copies it"
);

impl std::ops::Deref for Widget {
    type Target = WidgetFields;
    fn deref(&self) -> &WidgetFields {
        &self.0
    }
}

impl std::ops::DerefMut for Widget {
    fn deref_mut(&mut self) -> &mut WidgetFields {
        Arc::make_mut(&mut self.0)
    }
}

impl WidgetFields {
    /// What the widget senses of the pointer, `wanted` unless it lets the
    /// pointer through, when it senses nothing and wears no pointer's look
    /// (`Painting::pointer`): a click on it is the widget's under it, as a
    /// card's picture is pressed as the card.
    pub(crate) fn sense(&self, wanted: egui::Sense) -> egui::Sense {
        if self.pointer_through {
            egui::Sense::hover()
        } else {
            wanted
        }
    }
}

impl From<WidgetFields> for Widget {
    fn from(fields: WidgetFields) -> Self {
        Self(Arc::new(fields))
    }
}

/// Every field of a [`Widget`]. `Default` is every field zeroed, which no
/// scene means.
#[derive(Clone, Debug, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one flag per scene property, and a scene sets them independently"
)]
pub struct WidgetFields {
    pub kind: SmolStr,
    pub text: SmolStr,
    /// Whether it draws and takes clicks this pass: its node's `visible`,
    /// folded in from the tree by the arena. Hidden widgets keep their state.
    pub visible: bool,
    pub anchor: SmolStr,
    pub x: f32,
    pub y: f32,
    /// Panel size in design pixels; 0 sizes to content. A minimum on buttons.
    pub width: f32,
    pub height: f32,
    /// Height of the widget's text, in design pixels.
    pub font_size: f32,
    /// The text's colour as `[r, g, b, a]` in 0..=1, the same representation
    /// the `color` component uses.
    pub text_color: [f32; 4],
    /// Whether anything hears this widget's `pointer_click`: a row on its
    /// node, its script, a listener or a waiter. Not a property: kept
    /// by `input::follow_hearers`. A kind that draws nothing clickable
    /// senses a click only where this is set.
    pub hears_click: bool,
    /// Whether anything hears a `view`'s `view_pointer`, kept as
    /// `hears_click` is.
    pub hears_pointer: bool,
    /// Name of a `menu` node whose rows open at the pointer on a secondary
    /// click or a long touch. Empty means none.
    pub context: SmolStr,
    /// Whether a drag over this label selects its text.
    pub selectable: bool,
    /// Units drawn after a `number_field`'s number, as `placeholder` is drawn
    /// before it.
    pub suffix: SmolStr,
    /// Whether a `number_field` draws a step up and a step down beside itself.
    pub arrows: bool,
    /// The 1-based lines a `code` widget dots in its gutter, and the ones a
    /// checker flagged: an error is underlined red, a warning amber.
    pub breakpoints: Vec<u32>,
    pub problems: Vec<u32>,
    pub warnings: Vec<u32>,
    /// The line a `code` widget highlights across its width, 1-based; 0 is
    /// none, which is where a debugger is not stopped.
    pub current_line: u32,
    /// How wide a `code` widget's gutter is, in design pixels; 0 takes the
    /// built-in width.
    pub gutter_width: f32,
    pub clicked: bool,
    /// True for the one frame a `text_field` was submitted, as `clicked` is for the
    /// frame a button was pressed.
    pub submitted: bool,
    /// Space inside the widget's edge: left, top, right and bottom, in
    /// design pixels. A side below zero takes the theme's.
    pub padding: [f32; 4],
    /// Space between a container's children, across and down: a row puts
    /// the first between its children and the second between wrapped lines.
    /// Below zero on an axis takes the theme's.
    pub gap: [f32; 2],
    /// The space between a button's picture, icon and caption; below zero
    /// takes the theme's.
    pub face_gap: f32,
    /// Cross-axis placement of a container's children.
    pub align: SmolStr,
    /// Which way a `scroll` moves: `horizontal`, `vertical`, or both where it
    /// says nothing. The other way, its contents fill the box it was given.
    pub axis: SmolStr,
    /// Whether focus may land here, for a widget that could take it.
    pub focusable: bool,
    /// The widgets focus goes to pointing up, down, left and right, by node
    /// name; an empty one leaves it to where the widgets were drawn.
    pub neighbours: [SmolStr; 4],
    /// A `widget_theme` reference, or empty to take the one above.
    pub theme: SmolStr,
    /// A localization key drawn instead of `text` when it is set.
    pub text_key: SmolStr,
    /// Share of a container's leftover space along its axis; 0 takes only
    /// what `width`/`height` or the content asks for.
    pub grow: f32,
    /// The author's floor, whatever the content measures.
    /// The surface widths and height, in design pixels, this widget is not
    /// drawn at: a number where the class words are not fine enough, and the
    /// room a game's HUD has rather than the room a container gave. Zero is
    /// no line.
    pub hide_narrower: f32,
    pub hide_wider: f32,
    pub hide_shorter: f32,
    pub hide_taller: f32,
    /// Neither laid out nor drawn: what a class table says where a word
    /// takes the widget away (a `fit` step giving it up).
    pub hidden: bool,
    pub min_width: f32,
    pub min_height: f32,
    /// How wide a grab the seams between this container's children get, in
    /// design pixels; 0 leaves them fixed.
    pub handle: f32,
    /// Which child a `tabs` shows, by node name; empty shows the first.
    pub active: SmolStr,
    /// Whether text breaks to the width it was given rather than running past
    /// it on one line.
    pub wrap: bool,
    /// Cut a caption too long for its box and end it with an ellipsis. A
    /// box it has: `width`, or the one a `grow` child was given.
    pub truncate: bool,
    /// A menu row that leaves the menu open when clicked, as a toggle does.
    pub keep_open: bool,
    /// Text against a button's far edge: a shortcut, or a menu's caret.
    pub trailing: SmolStr,
    /// A glyph after a button's caption, in its icon's ink: a picker's chevron.
    pub trailing_icon: SmolStr,
    /// A role the button's trailing glyph and text wear together as a chip:
    /// a count on a Buy button.
    pub trailing_role: SmolStr,
    /// A chord that clicks this widget from anywhere, as `cmd+shift+KeyS`.
    pub shortcut: SmolStr,
    /// Whether that chord fires while a text field holds the keyboard.
    pub while_typing: bool,
    /// Whether it takes its key ahead of the field, a plain key included.
    pub takes_typing: bool,
    /// A menu held open by the scene rather than by a click.
    pub showing: bool,
    /// Where a menu opens: under its button, above it, at the pointer, or
    /// centred on the screen.
    pub placement: SmolStr,

    /// Where text sits in the width the widget was given.
    pub text_align: SmolStr,
    /// A project-relative image for an `image` widget.
    pub source: SmolStr,
    /// How the picture sits in the box it was given: `contain`, `cover`,
    /// `fill` or `none`. Empty is the picture's own size, which then decides
    /// the box rather than the other way round.
    pub fit: SmolStr,
    /// Whether the text carries inline marks: `[b]`, `[i]`, `[color=#hex]`,
    /// `[center]`, `[wave]`, `[img=path width=N]`.
    pub markup: bool,
    /// Weight on the CSS scale, 100 to 900; 400 is regular, 700 bold.
    pub font_weight: f32,
    /// `normal` or `italic`.
    pub font_style: SmolStr,
    /// What a `text_field` shows while empty.
    pub placeholder: SmolStr,
    /// A localization key shown in place of `placeholder`.
    pub placeholder_key: SmolStr,
    /// The most characters a `text_field` takes; 0 is no limit.
    pub max_length: f32,
    /// What a `text_field` holds, and so the keyboard it raises.
    pub input: crate::keyboard::Input,
    /// The label on a phone keyboard's Return key while it is typed into.
    pub enter_key: crate::keyboard::EnterKey,
    /// What a `color_picker` holds, as `[r, g, b, a]` in 0..=1. Separate from
    /// `text_color`, which is the ink a widget draws its caption in.
    pub color: [f32; 4],
    /// The pitch of a `list` or `tree` row, in design pixels; 0 takes the
    /// font's own line height. Separate from `height`, which is the widget's.
    pub row_height: f32,
    /// The font its text draws in: a face file, a `font` asset, or the key an
    /// inline definition was filed under. Empty takes the role's, the kind's,
    /// then the theme's default.
    pub font: SmolStr,
    /// Whether a `checkbox` is ticked, or a `toggle` button held down.
    pub checked: bool,
    /// A `button` a click holds down and the next releases, as a check ticks.
    pub toggle: bool,
    /// The name a `checkbox` shares with the checks it is exclusive with: ticking
    /// one unticks the rest, and a ticked one clicked again stays ticked.
    /// Empty leaves the check on its own, flipping with every click.
    pub radio_group: SmolStr,
    /// Where a `slider` or `progress_bar` stands, between `min` and `max`.
    pub value: f32,
    pub min: f32,
    pub max: f32,
    /// The grid a `slider` snaps to; 0 is continuous.
    pub step: f32,
    /// What a `dropdown` offers; `text` is the one chosen.
    pub options: Vec<SmolStr>,
    /// The rows a `list`, `tree` or `table` holds.
    pub(crate) items: std::sync::Arc<[crate::widget::properties::Item]>,
    /// The keys of the rows a `list`, `tree` or `table` holding many has
    /// picked. `text` is the key of the last row clicked, which is where a
    /// shift range measures from.
    pub selection: Vec<SmolStr>,
    /// Whether more than one row of a `list`, `tree` or `table` may be picked.
    pub multi: bool,
    /// A `table`'s column names, in order; a name ending in `>` draws its
    /// column against the right edge. None takes the first row as the names.
    pub titles: Vec<SmolStr>,
    /// Each `table` column's share of the width, in the order `titles` names
    /// them; empty divides it evenly. A drag on a seam writes it back.
    pub widths: Vec<f32>,
    /// Whether a `table` draws the strip that names its columns.
    pub header: bool,
    /// The column a `table`'s rows are ordered by, by name; empty leaves them
    /// in the order they were given.
    pub sort: SmolStr,
    /// Whether a click on a `table`'s header sorts by that column.
    pub sortable: bool,
    /// The other way round: the sort descending, or the rows given bottom to
    /// top where none is named.
    pub reverse: bool,
    /// Whether a drag moves a row of a `list` or a `tree`.
    pub reorderable: bool,
    /// Whether a drag carries a card of a `list` out of it.
    pub draggable: bool,
    /// Whether a `window`'s close button shuts it, or only asks.
    pub hide_on_close: bool,
    /// Whether a `fold` shows its children.
    pub open: bool,
    /// A `fold`'s child drawn in the fold's header after its arrow and
    /// caption, rather than under it.
    pub title_bar: bool,
    /// Left, top, right and bottom margins a `fill` root keeps from its
    /// surface, in design pixels.
    pub inset: [f32; 4],
    /// Drawn this far from its place, `[x, y]`, added to its role's `offset`.
    pub offset: [f32; 2],
    /// Drawn this many times its width and its height, `[x, y]`, about its
    /// middle, times its role's `scale` axis by axis; an axis of 0 draws
    /// nothing.
    pub scale: [f32; 2],
    /// Drawn turned this many degrees clockwise about its middle.
    pub rotation: f32,
    /// Drawn turned this many degrees about its upright axis.
    pub rotation_y: f32,
    /// The nine-patch borders of an `image`, in the picture's own pixels.
    pub slice: [f32; 4],
    /// How far a finger drags a `scroll` before it scrolls, in design pixels.
    pub deadzone: f32,
    /// A `[roles.<name>]` entry of the theme, taken over the kind's own style.
    pub role: SmolStr,
    /// The class words its `classes` names, in force for it and what it
    /// lays out.
    pub(crate) named_classes: Vec<SmolStr>,
    /// Text shown after the pointer rests on the widget.
    pub tooltip: SmolStr,
    /// A localization key shown in place of `tooltip`.
    pub tooltip_key: SmolStr,
    /// The pointer's shape while it is over the widget; `arrow` is the
    /// platform's own.
    pub cursor: SmolStr,
    /// The state table it is drawn in whatever the pointer does: `hover`,
    /// `active` or `focus`; `none` leaves it to the pointer and the keyboard.
    pub state: SmolStr,
    /// Whether the pointer passes through this widget to the scene: it is
    /// drawn, and `ui.wants_pointer()` stays false over it.
    pub pointer_through: bool,
    /// Whether a `view` leaves the wheel over it to what it scrolls in as
    /// well as saying the turn.
    pub wheel_through: bool,
    /// A root drawn above every root that is not.
    pub on_top: bool,
    /// Read out by a screen reader as it arrives and as it changes.
    pub announce: bool,
    /// The name of a glyph in the theme's icon font (`plus`), drawn before
    /// `text`.
    pub icon: SmolStr,
    /// The ink that glyph is tinted with, as `#rrggbb` or a name from the
    /// theme's `[colors]`; empty takes the role's own.
    pub icon_color: SmolStr,
    /// That glyph's size in design pixels; below zero takes the caption's.
    pub icon_size: f32,
    /// A spinner before `text` in place of the icon, at the icon's size.
    pub loading: bool,
    /// Greyed out, and deaf to clicks.
    pub disabled: bool,
    /// A fill and an outline this one widget states, as `#rrggbb` or a name
    /// from the theme's `[colors]`; empty takes the theme's own.
    pub fill: SmolStr,
    pub stroke: SmolStr,
    /// A colour laid over the fill at its alpha, and over the edge and over
    /// the words' ink.
    pub fill_over: [f32; 4],
    pub stroke_over: [f32; 4],
    pub text_over: [f32; 4],
    /// How strongly the words glow in their own ink, 0 to 1.
    pub text_glow: f32,
    /// A shadow of its own, `[x, y, blur, spread]`, in `shadow_color`.
    pub shadow: [f32; 4],
    pub shadow_color: [f32; 4],
    /// Whether that outline is drawn in dashes rather than whole.
    pub dashed: bool,
    /// Corner radius in design pixels; below zero takes the theme's own.
    pub radius: f32,
    /// How a container spreads its children along its own direction.
    pub justify: SmolStr,
    /// Which edges this root keeps clear of the display's insets, left, top,
    /// right then bottom, the order an `inset` is spelled in.
    pub safe_area: [bool; 4],
    /// Which edges it pads clear of what covers the display where its box
    /// reaches under it; see `safe_padding`.
    pub safe_padding: [bool; 4],
    /// The device a `viewport` previews, or `None`.
    pub device: Option<&'static balaur_core::devices::Device>,
    /// The title bar a previewed Mac draws, or `None` for the window's own.
    pub device_titlebar: Option<balaur_core::project::Titlebar>,
    /// A drag on its box moves the OS window; see [`crate::WindowGesture`].
    pub drags_window: bool,
    /// The class tables it was written with, each over the properties while
    /// the screen answers to its word, so a rotation can resolve it again.
    /// `None` is the common case and costs nothing.
    pub(crate) classes: Option<crate::widget::schema::ClassTables>,
    /// What taffy reads besides the sizes above.
    pub(crate) layout: Layout,
    /// What the egui widget behind each kind takes. Shared: almost every
    /// widget leaves all of it at the defaults, and a widget is cloned a node
    /// a frame.
    pub(crate) egui: std::sync::Arc<EguiOptions>,
    /// What its text is shaped and dressed with past its face and size.
    /// Shared for the same reason `egui` is.
    pub(crate) text_look: std::sync::Arc<crate::widget::text_look::TextLook>,
}

/// The taffy fields a widget states beyond its size, padding and gap.
/// Words stay words here; [`crate::widget::taffy`] reads them into taffy's.
#[derive(Clone, Debug, Default, PartialEq, Hash)]
pub(crate) struct Layout {
    pub(crate) absolute: bool,
    /// Zero is no limit.
    pub(crate) max_width: Bits,
    pub(crate) max_height: Bits,
    /// Width over height; zero is none.
    pub(crate) aspect_ratio: Bits,
    /// Left, top, right and bottom.
    pub(crate) margin: [Bits; 4],
    pub(crate) border: [Bits; 4],
    pub(crate) box_sizing: SmolStr,
    pub(crate) direction: SmolStr,
    pub(crate) overflow: SmolStr,
    pub(crate) scrollbar_width: Bits,
    /// Layout containment, then paint containment.
    pub(crate) contain: [bool; 2],
    pub(crate) align_self: SmolStr,
    pub(crate) justify_self: SmolStr,
    pub(crate) align_content: SmolStr,
    pub(crate) safe_align: bool,
    /// A share of the parent's box, in percent; zero leaves `width` and
    /// `height` to say.
    pub(crate) width_percent: Bits,
    pub(crate) height_percent: Bits,
    pub(crate) wrap_children: SmolStr,
    pub(crate) min_lines: u16,
    /// Below zero is the share `grow` derives.
    pub(crate) basis: Bits,
    pub(crate) shrink: Bits,
    pub(crate) grid_columns: SmolStr,
    pub(crate) grid_rows: SmolStr,
    pub(crate) auto_columns: SmolStr,
    pub(crate) auto_rows: SmolStr,
    pub(crate) auto_flow: SmolStr,
    pub(crate) areas: Vec<SmolStr>,
    pub(crate) row: SmolStr,
    pub(crate) column: SmolStr,
    /// The class words a container takes in order until what it holds fits
    /// on one line; empty takes its theme's.
    pub(crate) fit: Vec<SmolStr>,
}

/// A float that hashes and compares by its bits, so a layout's fields can
/// stamp the taffy style they build.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct Bits(u32);

impl Bits {
    pub(crate) fn of(value: f32) -> Self {
        Self(value.to_bits())
    }

    pub(crate) fn get(self) -> f32 {
        f32::from_bits(self.0)
    }
}

/// The options the egui widget behind each kind takes: one struct for every
/// kind, since a widget changes kind with one property.
#[derive(Clone, Debug, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one flag per scene property, and a scene sets them independently"
)]
pub(crate) struct EguiOptions {
    pub(crate) sense: SmolStr,
    pub(crate) show_tooltip_when_elided: bool,
    pub(crate) indeterminate: bool,
    pub(crate) show_value: bool,
    pub(crate) prefix: SmolStr,
    pub(crate) logarithmic: bool,
    pub(crate) smallest_positive: f32,
    pub(crate) largest_finite: f32,
    pub(crate) clamp: SmolStr,
    pub(crate) clamp_existing: bool,
    pub(crate) smart_aim: bool,
    pub(crate) drag_speed: f32,
    pub(crate) decimals: i32,
    pub(crate) trailing_fill: bool,
    pub(crate) handle: SmolStr,
    pub(crate) handle_aspect: f32,
    pub(crate) number_format: SmolStr,
    pub(crate) update_while_editing: bool,
    pub(crate) show_percentage: bool,
    pub(crate) animate: bool,
    pub(crate) spacing: f32,
    pub(crate) overhang: f32,
    pub(crate) list_height: f32,
    pub(crate) option_notes: Vec<SmolStr>,
    pub(crate) empty_note: SmolStr,
    pub(crate) lit_option: Option<usize>,
    pub(crate) alpha: SmolStr,
    pub(crate) inline: bool,
    pub(crate) editable: bool,
    pub(crate) tab_inserts: bool,
    pub(crate) caret_at_end: bool,
    pub(crate) clip_text: bool,
    pub(crate) submit_key: SmolStr,
    pub(crate) scrollbar: SmolStr,
    pub(crate) stick_to_end: bool,
    /// Below zero on an axis leaves it where the reader scrolled it.
    pub(crate) scroll_offset: [f32; 2],
    pub(crate) min_scrolled_width: f32,
    pub(crate) min_scrolled_height: f32,
    pub(crate) animated: bool,
    pub(crate) wheel_speed: [f32; 2],
    pub(crate) drag_scroll: SmolStr,
    pub(crate) wheel_scroll: bool,
    pub(crate) drag_cursor: SmolStr,
    pub(crate) tint: [f32; 4],
    /// Left, top, width and height in the picture's own pixels; a zero size
    /// is the whole picture.
    pub(crate) region: [f32; 4],
    pub(crate) angle_degrees: f32,
    pub(crate) angle_origin: [f32; 2],
    pub(crate) alt_text: SmolStr,
    pub(crate) pixelated: bool,
    pub(crate) channels: SmolStr,
    pub(crate) mip_level: u32,
    pub(crate) popup_gap: f32,
    pub(crate) popup_width: f32,
    pub(crate) placement_fallbacks: Vec<SmolStr>,
    pub(crate) close_on: SmolStr,
    pub(crate) backdrop_color: [f32; 4],
    pub(crate) dismissable: bool,
    pub(crate) resizable: bool,
    pub(crate) collapsible: bool,
    pub(crate) closable: bool,
    pub(crate) movable: bool,
    pub(crate) constrain: bool,
    pub(crate) default_open: bool,
    pub(crate) fade_in: bool,
    pub(crate) links: Vec<crate::widget::graph::GraphLink>,
    pub(crate) pan: [f32; 2],
    pub(crate) zoom: f32,
    pub(crate) picked_link: i64,
    /// Where a `graph`'s child sits on its canvas, and how many ports it has.
    pub(crate) graph_position: [f32; 2],
    pub(crate) inputs: usize,
    pub(crate) outputs: usize,
}

/// Whether this kind is a box that may scroll what runs past it, by its
/// `overflow`: the containers the layout solves with what is around them.
pub(crate) fn may_scroll(kind: &str) -> bool {
    matches!(kind, w::ROW | w::COLUMN | w::GRID | w::PANEL)
}

/// Whether this widget is a box that scrolls what runs past it: a `row`, a
/// `column`, a `grid` or a `panel` whose `overflow` is `scroll`, as CSS's
/// `overflow: auto`.
pub(crate) fn scrolls_within(widget: &Widget) -> bool {
    widget.layout.overflow == w::overflow::SCROLL && may_scroll(&widget.kind)
}

/// Whether a box cuts what it holds at its edge: its `overflow` is `clip` or
/// `hidden`.
pub(crate) fn clips_within(widget: &Widget) -> bool {
    matches!(
        widget.layout.overflow.as_str(),
        w::overflow::CLIP | w::overflow::HIDDEN
    ) && may_scroll(&widget.kind)
}

/// Whether this kind lays its widget children out rather than ignoring them.
///
/// A `panel` counts: it already draws a frame, and a frame with things in it
/// is what a menu is made of. One with no children behaves exactly as before.
pub(crate) fn lays_out(kind: &str) -> bool {
    matches!(
        kind,
        w::ROW
            | w::COLUMN
            | w::STACK
            | w::PANEL
            | w::SCROLL
            | w::TABS
            | w::GRID
            | w::FOLD
            | w::DIALOG
            | w::WINDOW
            | w::MENU
            | w::GRAPH
    )
}

/// How the keyboard reaches the widgets.
pub struct WidgetLayerConfig {
    /// Whether arrows, Tab, Enter and Space move and activate the focus.
    ///
    /// `standard_app` takes it away while the game has those keys: an action
    /// binding one, or a script reading one, so a game that moves with the
    /// arrows and jumps with Space does not click its own HUD button.
    pub keyboard: bool,
}

impl Default for WidgetLayerConfig {
    fn default() -> Self {
        Self { keyboard: true }
    }
}

/// Which widget the keyboard and the pad are pointing at.
///
/// One per screen, because that is what focus means: the thing an `accept`
/// would activate. Held as a resource rather than on the widget so that
/// moving it is one write, and so a script can ask without walking the tree.
#[derive(Default)]
pub struct UiFocus {
    /// The focused widget, or `None` before anything has taken focus.
    pub focused: Option<Entity>,
    /// Set by `focus_next` and friends and consumed by the next draw, so a
    /// script can move focus outside the pass that will act on it.
    pub pending: Option<Move>,
    /// Whether focus was just put somewhere rather than merely resting there.
    /// The draw consumes it to put the caret in a field, which is what a
    /// command palette opening needs and what no property can say.
    pub taking: bool,
    /// Whether focus moved to where it rests by a key, a pad or a script
    /// this pass, which scrolls it into view; a click lands where the reader
    /// can already see.
    pub arrived: bool,
}

/// What a script, the keyboard or a pad asked focus to do.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Next,
    Previous,
    /// Activate what is focused, as a click would.
    Accept,
    /// To the nearest stop that way, as an arrow, a stick or a d-pad does.
    Up,
    Down,
    Left,
    Right,
    /// Focus nothing, as a pad's back button leaves a menu.
    Leave,
}
