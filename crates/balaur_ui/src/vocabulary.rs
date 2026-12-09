//! The words and keys the `widget` component and the `ui.*` calls spell,
//! written once so a schema, its reader, the matchers and the script
//! constants cannot disagree about a word.

/// The closed word sets: what a `kind`, `anchor`, `align_items` or `font_style` may be.
#[allow(dead_code, reason = "a word's only reader may sit behind a feature")]
pub(crate) mod words {
    pub(crate) const LABEL: &str = "label";
    pub(crate) const BUTTON: &str = "button";
    pub(crate) const PANEL: &str = "panel";
    pub(crate) const ROW: &str = "row";
    pub(crate) const STACK: &str = "stack";
    pub(crate) const VIEWPORT: &str = "viewport";
    /// What a `camera2d` naming this widget as its `view` sees, drawn in the
    /// widget's box.
    pub(crate) const VIEW: &str = "view";
    /// Its children as boxes on a canvas that pans and zooms, joined by links
    /// a drag between two ports makes.
    pub(crate) const GRAPH: &str = "graph";
    pub(crate) const COLUMN: &str = "column";
    pub(crate) const SCROLL: &str = "scroll";
    pub(crate) const TEXT_AREA: &str = "text_area";
    pub(crate) const TABS: &str = "tabs";
    pub(crate) const IMAGE: &str = "image";
    pub(crate) const TEXT_FIELD: &str = "text_field";
    pub(crate) const CHECKBOX: &str = "checkbox";
    pub(crate) const SWITCH: &str = "switch";
    pub(crate) const COLOR_PICKER: &str = "color_picker";
    pub(crate) const DROPDOWN: &str = "dropdown";
    pub(crate) const MENU: &str = "menu";
    pub(crate) const LIST: &str = "list";
    pub(crate) const TREE: &str = "tree";
    pub(crate) const NUMBER_FIELD: &str = "number_field";
    pub(crate) const SLIDER: &str = "slider";
    pub(crate) const PROGRESS_BAR: &str = "progress_bar";
    pub(crate) const SPINNER: &str = "spinner";
    pub(crate) const GRID: &str = "grid";
    pub(crate) const FOLD: &str = "fold";
    pub(crate) const DIALOG: &str = "dialog";
    pub(crate) const WINDOW: &str = "window";
    pub(crate) const SEPARATOR: &str = "separator";
    pub(crate) const CODE: &str = "code";
    pub(crate) const TABLE: &str = "table";
    /// The widget kinds, in the order the picker offers them.
    pub(crate) const WIDGET_KINDS: &[&str] = &[
        LABEL,
        BUTTON,
        PANEL,
        ROW,
        COLUMN,
        SCROLL,
        TABS,
        IMAGE,
        TEXT_FIELD,
        TEXT_AREA,
        CHECKBOX,
        SWITCH,
        COLOR_PICKER,
        DROPDOWN,
        MENU,
        LIST,
        TREE,
        TABLE,
        SLIDER,
        NUMBER_FIELD,
        PROGRESS_BAR,
        SPINNER,
        GRID,
        FOLD,
        DIALOG,
        WINDOW,
        SEPARATOR,
        CODE,
        STACK,
        VIEWPORT,
        VIEW,
        GRAPH,
    ];

    pub(crate) const CONTAIN: &str = "contain";
    pub(crate) const COVER: &str = "cover";
    /// How a picture sits in the box it was given; empty is the picture's own
    /// size, which is what decides the box instead.
    pub(crate) const NONE_FIT: &str = "none";
    /// A colour token that paints nothing, and the word for nothing in a
    /// closed set: no alpha, no wrapping.
    pub(crate) const NONE: &str = "none";
    pub(crate) const FITS: &[&str] = &["", CONTAIN, COVER, FILL, NONE_FIT];
    /// The channel an `image` shows alone, as grey; empty draws its colour.
    pub(crate) mod channel {
        pub(crate) const RED: &str = "r";
        pub(crate) const GREEN: &str = "g";
        pub(crate) const BLUE: &str = "b";
        pub(crate) const ALPHA: &str = "a";
        pub(crate) const ALL: &[&str] = &["", RED, GREEN, BLUE, ALPHA];
    }

    pub(crate) const TOP_LEFT: &str = "top_left";
    pub(crate) const TOP_RIGHT: &str = "top_right";
    pub(crate) const BOTTOM_LEFT: &str = "bottom_left";
    pub(crate) const BOTTOM_RIGHT: &str = "bottom_right";
    pub(crate) const CENTER: &str = "center";
    pub(crate) const CENTER_LEFT: &str = "center_left";
    pub(crate) const CENTER_RIGHT: &str = "center_right";
    pub(crate) const CENTER_TOP: &str = "center_top";
    pub(crate) const CENTER_BOTTOM: &str = "center_bottom";
    pub(crate) const FILL: &str = "fill";
    pub(crate) const FILL_TOP: &str = "fill_top";
    pub(crate) const FILL_BOTTOM: &str = "fill_bottom";
    pub(crate) const FILL_LEFT: &str = "fill_left";
    pub(crate) const FILL_RIGHT: &str = "fill_right";
    pub(crate) const FILL_ACROSS: &str = "fill_across";
    pub(crate) const FILL_DOWN: &str = "fill_down";
    /// Screen anchors: the four corners, the four edge midpoints, the middle,
    /// the whole surface, and one axis of it along an edge or the middle.
    pub(crate) const ANCHORS: &[&str] = &[
        TOP_LEFT,
        TOP_RIGHT,
        BOTTOM_LEFT,
        BOTTOM_RIGHT,
        CENTER,
        CENTER_LEFT,
        CENTER_RIGHT,
        CENTER_TOP,
        CENTER_BOTTOM,
        FILL,
        FILL_TOP,
        FILL_BOTTOM,
        FILL_LEFT,
        FILL_RIGHT,
        FILL_ACROSS,
        FILL_DOWN,
    ];

    pub(crate) const START: &str = "start";
    pub(crate) const END: &str = "end";
    pub(crate) const LEFT: &str = "left";
    /// A corner radius as round as the box is short: a pill.
    pub(crate) const FULL: &str = "full";
    pub(crate) const TOP: &str = "top";
    pub(crate) const RIGHT: &str = "right";
    pub(crate) const BOTTOM: &str = "bottom";
    /// The four edges a `safe_area` names, in the order an inset is spelled.
    pub(crate) const EDGES: &[&str] = &[LEFT, TOP, RIGHT, BOTTOM];
    /// Where text sits in its width.
    pub(crate) const ALIGNS: &[&str] = &[START, CENTER, END];
    /// Which way a theme lays a caption and its icon, as a tab's under it.
    pub(crate) const FLEX_DIRECTIONS: &[&str] = &[ROW, COLUMN];
    /// A child as wide (or tall) as its container across the container's
    /// direction.
    pub(crate) const STRETCH: &str = "stretch";
    /// Children lined up on their text's first baseline.
    pub(crate) const BASELINE: &str = "baseline";
    /// Where a container puts its children across its own direction.
    pub(crate) const ITEM_ALIGNS: &[&str] = &[START, CENTER, END, STRETCH, BASELINE];
    /// A setting left to what the kind, the parent or egui decides.
    pub(crate) const AUTO: &str = "auto";
    /// Where one child sits across its parent's direction; `auto` takes the
    /// parent's `align_items`.
    pub(crate) const SELF_ALIGNS: &[&str] = &[AUTO, START, CENTER, END, STRETCH, BASELINE];

    pub(crate) const BOTH: &str = "both";
    pub(crate) const HORIZONTAL: &str = "horizontal";
    pub(crate) const VERTICAL: &str = "vertical";
    /// Which way a scroll moves.
    pub(crate) const AXES: &[&str] = &[BOTH, HORIZONTAL, VERTICAL];

    pub(crate) const BETWEEN: &str = "between";
    pub(crate) const AROUND: &str = "around";
    pub(crate) const EVENLY: &str = "evenly";
    /// How a container spreads its children along its own direction.
    pub(crate) const JUSTIFYS: &[&str] = &[START, CENTER, END, STRETCH, BETWEEN, AROUND, EVENLY];
    /// How a container that wraps spreads its lines across its direction, and
    /// a grid its rows.
    pub(crate) const CONTENT_ALIGNS: &[&str] =
        &[START, CENTER, END, STRETCH, BETWEEN, AROUND, EVENLY];

    pub(crate) const ABOVE: &str = "above";
    pub(crate) const BELOW: &str = "below";
    pub(crate) const POINTER: &str = "pointer";
    /// A menu's rows along the foot of the screen, over a dim: daisyUI's
    /// `modal modal-bottom`, which a `[narrow]` table asks for on a phone.
    pub(crate) const SHEET: &str = "sheet";
    /// The side placements past the first of each side, which opens at its
    /// start: `below` is under the button from its left edge.
    pub(crate) const BELOW_CENTER: &str = "below_center";
    pub(crate) const BELOW_END: &str = "below_end";
    pub(crate) const ABOVE_CENTER: &str = "above_center";
    pub(crate) const ABOVE_END: &str = "above_end";
    pub(crate) const RIGHT_CENTER: &str = "right_center";
    pub(crate) const RIGHT_END: &str = "right_end";
    pub(crate) const LEFT_CENTER: &str = "left_center";
    pub(crate) const LEFT_END: &str = "left_end";
    /// Where a menu opens against the button that drops it.
    pub(crate) const PLACEMENTS: &[&str] = &[
        BELOW,
        BELOW_CENTER,
        BELOW_END,
        ABOVE,
        ABOVE_CENTER,
        ABOVE_END,
        RIGHT,
        RIGHT_CENTER,
        RIGHT_END,
        LEFT,
        LEFT_CENTER,
        LEFT_END,
        POINTER,
        CENTER,
        SHEET,
    ];
    /// The placements a menu falls back to, which are the side ones.
    pub(crate) const SIDE_PLACEMENTS: &[&str] = &[
        BELOW,
        BELOW_CENTER,
        BELOW_END,
        ABOVE,
        ABOVE_CENTER,
        ABOVE_END,
        RIGHT,
        RIGHT_CENTER,
        RIGHT_END,
        LEFT,
        LEFT_CENTER,
        LEFT_END,
    ];

    pub(crate) const CLICK: &str = "click";
    pub(crate) const CLICK_OUTSIDE: &str = "click_outside";
    pub(crate) const NEVER: &str = "never";
    /// What shuts a menu's popup besides a row.
    pub(crate) const CLOSE_ONS: &[&str] = &[CLICK_OUTSIDE, CLICK, NEVER];

    pub(crate) const DRAG: &str = "drag";
    pub(crate) const CLICK_AND_DRAG: &str = "click_and_drag";
    pub(crate) const HOVER: &str = "hover";
    /// What the pointer may do to a button or a label.
    pub(crate) const SENSES: &[&str] = &[CLICK, CLICK_AND_DRAG, DRAG, HOVER];

    pub(crate) const ALWAYS: &str = "always";
    /// When a scroll's bars show.
    pub(crate) const SCROLLBARS: &[&str] = &[AUTO, ALWAYS, NEVER];
    pub(crate) const TOUCH: &str = "touch";
    /// When dragging a scroll's contents scrolls it.
    pub(crate) const DRAG_SCROLLS: &[&str] = &[TOUCH, ALWAYS, NEVER];

    pub(crate) const EDITS: &str = "edits";
    /// When a slider holds its number inside `min` and `max`.
    pub(crate) const CLAMPS: &[&str] = &[ALWAYS, EDITS, NEVER];
    pub(crate) const CIRCLE: &str = "circle";
    pub(crate) const RECT: &str = "rect";
    /// A slider's handle.
    pub(crate) const HANDLES: &[&str] = &[CIRCLE, RECT];
    pub(crate) const DECIMAL: &str = "decimal";
    pub(crate) const BINARY: &str = "binary";
    pub(crate) const OCTAL: &str = "octal";
    pub(crate) const HEX: &str = "hex";
    /// The base a slider or a number field writes its number in.
    pub(crate) const NUMBER_FORMATS: &[&str] = &[DECIMAL, BINARY, OCTAL, HEX];

    pub(crate) const BLEND: &str = "blend";
    pub(crate) const ADDITIVE: &str = "additive";
    /// What a colour picker offers for alpha: none, normal blending, or
    /// blending and additive both.
    pub(crate) const ALPHAS: &[&str] = &[NONE, BLEND, ADDITIVE];

    /// The size and placement keywords a grid track list spells, and the
    /// counts a `repeat` takes besides a number.
    pub(crate) mod track {
        pub(crate) const FR: &str = "fr";
        pub(crate) const PERCENT: &str = "%";
        pub(crate) const MIN_CONTENT: &str = "min_content";
        pub(crate) const MAX_CONTENT: &str = "max_content";
        pub(crate) const FIT_CONTENT: &str = "fit_content";
        pub(crate) const MINMAX: &str = "minmax";
        pub(crate) const REPEAT: &str = "repeat";
        pub(crate) const AUTO_FILL: &str = "auto_fill";
        pub(crate) const AUTO_FIT: &str = "auto_fit";
        pub(crate) const SPAN: &str = "span";
        /// An empty cell in an `areas` row.
        pub(crate) const EMPTY: &str = ".";
    }

    /// How a container wraps its children onto more lines.
    pub(crate) mod wrapping {
        pub(crate) use super::NONE;
        pub(crate) const WRAP: &str = "wrap";
        pub(crate) const WRAP_REVERSE: &str = "wrap_reverse";
        pub(crate) const BALANCE: &str = "balance";
        pub(crate) const BALANCE_REVERSE: &str = "balance_reverse";
        pub(crate) const ALL: &[&str] = &[NONE, WRAP, WRAP_REVERSE, BALANCE, BALANCE_REVERSE];
    }

    /// What a field holds, as HTML's `type` and `autocomplete` say it.
    pub(crate) mod input {
        pub(crate) const TEXT: &str = "text";
        pub(crate) const EMAIL: &str = "email";
        pub(crate) const NUMBER: &str = "number";
        pub(crate) const PHONE: &str = "phone";
        pub(crate) const URL: &str = "url";
        pub(crate) const PASSWORD: &str = "password";
        pub(crate) const NEW_PASSWORD: &str = "new_password";
        pub(crate) const CODE: &str = "code";
        pub(crate) const ALL: &[&str] = &[
            TEXT,
            EMAIL,
            NUMBER,
            PHONE,
            URL,
            PASSWORD,
            NEW_PASSWORD,
            CODE,
        ];
    }

    /// The label on a phone keyboard's Return key, as HTML's `enterkeyhint`.
    pub(crate) mod enter_key {
        pub(crate) const ENTER: &str = "enter";
        pub(crate) const DONE: &str = "done";
        pub(crate) const GO: &str = "go";
        pub(crate) const NEXT: &str = "next";
        pub(crate) const SEARCH: &str = "search";
        pub(crate) const SEND: &str = "send";
        pub(crate) const ALL: &[&str] = &[ENTER, DONE, GO, NEXT, SEARCH, SEND];
    }

    /// The order a grid places children that name no cell.
    pub(crate) mod flow {
        pub(crate) use super::{COLUMN, ROW};
        pub(crate) const ROW_DENSE: &str = "row_dense";
        pub(crate) const COLUMN_DENSE: &str = "column_dense";
        pub(crate) const ALL: &[&str] = &[ROW, COLUMN, ROW_DENSE, COLUMN_DENSE];
    }

    /// What a box's content does past its edge, for its size.
    pub(crate) mod overflow {
        pub(crate) use super::SCROLL;
        pub(crate) const VISIBLE: &str = "visible";
        pub(crate) const CLIP: &str = "clip";
        pub(crate) const HIDDEN: &str = "hidden";
        pub(crate) const ALL: &[&str] = &[VISIBLE, CLIP, HIDDEN, SCROLL];
    }

    /// Which box `width` and `height` measure.
    pub(crate) mod sizing {
        pub(crate) const BORDER: &str = "border";
        pub(crate) const CONTENT: &str = "content";
        pub(crate) const ALL: &[&str] = &[BORDER, CONTENT];
    }

    /// The devices a `viewport` previews what sits in it as, and `none`.
    pub(crate) mod devices {
        use balaur_core::devices as d;
        use balaur_core::project::titlebars as t;
        pub(crate) const NONE: &str = "none";
        pub(crate) const ALL: &[&str] = &[NONE, d::IPHONE, d::ANDROID, d::IPAD, d::MAC];
        /// A previewed Mac's title bar: empty for the window's own `[window]
        /// titlebar`, else one of its words.
        pub(crate) const TITLEBARS: &[&str] = &["", t::SYSTEM, t::OVERLAY, t::UNIFIED];
    }

    /// Which way a subtree runs: `auto` takes its parent's, and the UI's at
    /// a root, which is mirrored in a locale written right to left.
    pub(crate) mod direction {
        pub(crate) const AUTO: &str = "auto";
        pub(crate) const LEFT_TO_RIGHT: &str = "left_to_right";
        pub(crate) const RIGHT_TO_LEFT: &str = "right_to_left";
        pub(crate) const ALL: &[&str] = &[AUTO, LEFT_TO_RIGHT, RIGHT_TO_LEFT];
    }

    /// The layout `contain` flags.
    pub(crate) mod contain {
        pub(crate) const LAYOUT: &str = "layout";
        pub(crate) const PAINT: &str = "paint";
        pub(crate) const ALL: &[&str] = &[LAYOUT, PAINT];
    }

    pub(crate) const NORMAL: &str = "normal";
    pub(crate) const ITALIC: &str = "italic";
    /// Slant.
    pub(crate) const OBLIQUE: &str = "oblique";
    pub(crate) const FONT_STYLES: &[&str] = &[NORMAL, ITALIC, OBLIQUE];

    /// Where a dragged row landed, as `moved` reports it.
    pub(crate) const BEFORE: &str = "before";
    pub(crate) const INTO: &str = "into";
    pub(crate) const AFTER: &str = "after";

    pub(crate) const CMD: &str = "cmd";
    pub(crate) const CTRL: &str = "ctrl";
    pub(crate) const ALT: &str = "alt";
    pub(crate) const SHIFT: &str = "shift";
    /// The pointer's shapes, as a widget's `cursor` names them: every shape
    /// egui carries, under Balaur's names, and `none`, which hides it while
    /// it is over the widget.
    pub(crate) mod cursor {
        pub(crate) const NONE: &str = "none";
        pub(crate) const ARROW: &str = "arrow";
        pub(crate) const HAND: &str = "hand";
        pub(crate) const TEXT: &str = "text";
        pub(crate) const VERTICAL_TEXT: &str = "vertical_text";
        pub(crate) const CROSS: &str = "cross";
        pub(crate) const CELL: &str = "cell";
        pub(crate) const WAIT: &str = "wait";
        pub(crate) const PROGRESS: &str = "progress";
        pub(crate) const HELP: &str = "help";
        pub(crate) const CONTEXT_MENU: &str = "context_menu";
        pub(crate) const MOVE: &str = "move";
        pub(crate) const GRAB: &str = "grab";
        pub(crate) const GRABBING: &str = "grabbing";
        pub(crate) const ALIAS: &str = "alias";
        pub(crate) const COPY: &str = "copy";
        pub(crate) const NO_DROP: &str = "no_drop";
        pub(crate) const FORBIDDEN: &str = "forbidden";
        pub(crate) const ALL_SCROLL: &str = "all_scroll";
        pub(crate) const RESIZE_X: &str = "resize_x";
        pub(crate) const RESIZE_Y: &str = "resize_y";
        pub(crate) const RESIZE_N: &str = "resize_n";
        pub(crate) const RESIZE_E: &str = "resize_e";
        pub(crate) const RESIZE_S: &str = "resize_s";
        pub(crate) const RESIZE_W: &str = "resize_w";
        pub(crate) const RESIZE_NE: &str = "resize_ne";
        pub(crate) const RESIZE_NW: &str = "resize_nw";
        pub(crate) const RESIZE_SE: &str = "resize_se";
        pub(crate) const RESIZE_SW: &str = "resize_sw";
        pub(crate) const RESIZE_NESW: &str = "resize_nesw";
        pub(crate) const RESIZE_NWSE: &str = "resize_nwse";
        pub(crate) const RESIZE_COL: &str = "resize_col";
        pub(crate) const RESIZE_ROW: &str = "resize_row";
        pub(crate) const ZOOM_IN: &str = "zoom_in";
        pub(crate) const ZOOM_OUT: &str = "zoom_out";
        /// Every shape, in the order the picker offers them.
        pub(crate) const ALL: &[&str] = &[
            ARROW,
            NONE,
            HAND,
            TEXT,
            VERTICAL_TEXT,
            CROSS,
            CELL,
            WAIT,
            PROGRESS,
            HELP,
            CONTEXT_MENU,
            MOVE,
            GRAB,
            GRABBING,
            ALIAS,
            COPY,
            NO_DROP,
            FORBIDDEN,
            ALL_SCROLL,
            RESIZE_X,
            RESIZE_Y,
            RESIZE_N,
            RESIZE_E,
            RESIZE_S,
            RESIZE_W,
            RESIZE_NE,
            RESIZE_NW,
            RESIZE_SE,
            RESIZE_SW,
            RESIZE_NESW,
            RESIZE_NWSE,
            RESIZE_COL,
            RESIZE_ROW,
            ZOOM_IN,
            ZOOM_OUT,
        ];
    }
    pub(crate) const HIDDEN: &str = "hidden";
    /// Where `ui::click` lands on a `view`.
    pub(crate) const AT: &str = "at";
    /// The option `ui::click` picks on a `text_field`, and what
    /// `option_picked` says of one: its words and its index.
    pub(crate) const OPTION: &str = "option";
    pub(crate) const INDEX: &str = "index";
    /// What `view_pointer` says: what the pointer did, the wheel's turn and
    /// what it is counted in, and where a drag began and how far it moved.
    pub(crate) mod view_pointer {
        pub(crate) const WHAT: &str = "what";
        pub(crate) const TURN: &str = "turn";
        pub(crate) const UNIT: &str = "unit";
        pub(crate) const MOVE: &str = "move";
        pub(crate) const WHEEL: &str = "wheel";
        pub(crate) const PINCH: &str = "pinch";
        pub(crate) const DRAG: &str = "drag";
        pub(crate) const START: &str = "start";
        pub(crate) const DELTA: &str = "delta";
        pub(crate) const PIXEL: &str = "pixel";
        pub(crate) const LINE: &str = "line";
        pub(crate) const PAGE: &str = "page";
    }

    pub(crate) mod general {
        pub(crate) const UI: &str = "ui";
    }
}

/// Every property key of the `widget` component and every option a `ui.*` call reads.
#[allow(dead_code, reason = "a word's only reader may sit behind a feature")]
pub(crate) mod keys {
    /// What `font_info` answers about a face file.
    pub(crate) mod font_info {
        pub(crate) const FAMILY: &str = "family";
        pub(crate) const STYLE: &str = "style";
        pub(crate) const WEIGHT: &str = "weight";
        pub(crate) const ITALIC: &str = "italic";
        pub(crate) const MONOSPACE: &str = "monospace";
        pub(crate) const ASCENT: &str = "ascent";
        pub(crate) const DESCENT: &str = "descent";
        pub(crate) const LINE_GAP: &str = "line_gap";
        pub(crate) const GLYPHS: &str = "glyphs";
        pub(crate) const FEATURES: &str = "features";
        pub(crate) const CHARACTERS: &str = "characters";
    }
    /// The rows a `graph` and its children hold, and what its events carry.
    pub(crate) mod graph {
        pub(crate) const LINKS: &str = "links";
        pub(crate) const PAN: &str = "pan";
        pub(crate) const ZOOM: &str = "zoom";
        pub(crate) const PICKED_LINK: &str = "picked_link";
        pub(crate) const GRAPH_POSITION: &str = "graph_position";
        pub(crate) const FROM: &str = "from";
        pub(crate) const TO: &str = "to";
        pub(crate) const OUTPUT: &str = "output";
        pub(crate) const INPUT: &str = "input";
        pub(crate) const NODE: &str = "node";
        pub(crate) const AT: &str = "at";
    }
    /// Which page a `tabs` widget shows.
    pub(crate) const CURRENT_PAGE: &str = "current_page";
    /// A `fold`'s theme: the picture its header draws for the arrow, and the
    /// frame around what it shows while open.
    pub(crate) const ARROW: &str = "arrow";
    pub(crate) const BODY: &str = "body";
    pub(crate) const COLORS: &str = "colors";
    pub(crate) const HUES: &str = "hues";
    pub(crate) const MIXES: &str = "mixes";
    /// The theme document's asset type, the theme it is written over, its
    /// mode flag, and its table of named sizes.
    pub(crate) const TYPE: &str = "type";
    pub(crate) const BASE: &str = "base";
    pub(crate) const DARK: &str = "dark";
    pub(crate) const SIZES: &str = "sizes";
    pub(crate) const ANCHOR: &str = "anchor";
    pub(crate) const BREAKPOINT_COLOR: &str = "breakpoint_color";
    pub(crate) const CHECKED: &str = "checked";
    pub(crate) const PICKED_COLOR: &str = "picked_color";
    pub(crate) const CONTEXT: &str = "context";
    pub(crate) const CURRENT_FILL: &str = "current_fill";
    pub(crate) const DASHED: &str = "dashed";
    pub(crate) const FILL: &str = "fill";
    pub(crate) const FILL_OVER: &str = "fill_over";
    pub(crate) const STROKE_OVER: &str = "stroke_over";
    pub(crate) const TEXT_OVER: &str = "text_over";
    pub(crate) const SHADOW: &str = "shadow";
    pub(crate) const SHADOW_COLOR: &str = "shadow_color";
    pub(crate) const NEIGHBOUR_UP: &str = "neighbour_up";
    pub(crate) const NEIGHBOUR_DOWN: &str = "neighbour_down";
    pub(crate) const NEIGHBOUR_LEFT: &str = "neighbour_left";
    pub(crate) const NEIGHBOUR_RIGHT: &str = "neighbour_right";
    pub(crate) const FOCUSABLE: &str = "focusable";
    pub(crate) const FONT: &str = "font";
    /// A theme's table of fonts by name, as `[colors]` is of colours: the
    /// shaper reads its default from it too.
    pub(crate) const FONTS: &str = balaur_text::fonts::THEME_FONTS;
    pub(crate) const FONT_SIZE: &str = "font_size";
    pub(crate) const FONT_STYLE: &str = "font_style";
    pub(crate) const FONT_WEIGHT: &str = "font_weight";
    pub(crate) const GAP: &str = "gap";
    pub(crate) const GROW: &str = "grow";
    pub(crate) const GUTTER_COLOR: &str = "gutter_color";
    pub(crate) const HEIGHT: &str = "height";
    pub(crate) const ICON_COLOR: &str = "icon_color";
    /// A theme's table of what its icon font's glyphs mean: `mirrored` names
    /// the ones that point a way, turned round in a mirrored UI.
    pub(crate) const ICONS: &str = "icons";
    pub(crate) const MIRRORED: &str = "mirrored";
    pub(crate) const IMAGE: &str = "image";
    pub(crate) const INSET: &str = "inset";
    pub(crate) const SYNTAX_COMMENT: &str = "syntax_comment";
    pub(crate) const SYNTAX_IDENTIFIER: &str = "syntax_identifier";
    pub(crate) const SYNTAX_KEYWORD: &str = "syntax_keyword";
    pub(crate) const SYNTAX_NUMBER: &str = "syntax_number";
    pub(crate) const SYNTAX_PUNCTUATION: &str = "syntax_punctuation";
    pub(crate) const SYNTAX_STRING: &str = "syntax_string";
    pub(crate) const SYNTAX_TYPE: &str = "syntax_type";
    pub(crate) const KIND: &str = "kind";
    pub(crate) const TEXT_STYLE: &str = "text_style";
    pub(crate) const MAX_HEIGHT: &str = "max_height";
    pub(crate) const MAX_WIDTH: &str = "max_width";
    pub(crate) const HIDE_NARROWER: &str = "hide_narrower";
    pub(crate) const HIDE_WIDER: &str = "hide_wider";
    pub(crate) const HIDE_SHORTER: &str = "hide_shorter";
    pub(crate) const HIDE_TALLER: &str = "hide_taller";
    pub(crate) const HIDDEN: &str = "hidden";
    pub(crate) const MIN_HEIGHT: &str = "min_height";
    pub(crate) const MIN_WIDTH: &str = "min_width";
    pub(crate) const OPEN: &str = "open";
    pub(crate) const SHOWING: &str = "showing";
    pub(crate) const PADDING: &str = "padding";
    pub(crate) const PADDING_X: &str = "padding_x";
    pub(crate) const PADDING_Y: &str = "padding_y";
    pub(crate) const PROBLEM_COLOR: &str = "problem_color";
    pub(crate) const CORNER_RADIUS: &str = "corner_radius";
    /// Whether an overlay answers the pointer. Off for one that is read over
    /// what is behind it, which must keep its clicks.
    pub(crate) const INTERACTIVE: &str = "interactive";
    pub(crate) const ON_TOP: &str = "on_top";
    /// Whether a view leaves the wheel to what it scrolls in.
    pub(crate) const WHEEL_THROUGH: &str = "wheel_through";
    pub(crate) const ANNOUNCE: &str = "announce";
    pub(crate) const ENABLED: &str = "enabled";
    pub(crate) const ROLE: &str = "role";
    /// The row a `folded` event names.
    pub(crate) const ROW: &str = "row";
    pub(crate) const REVERSE: &str = "reverse";
    /// The mark a `marked` event names, beside its `row`.
    pub(crate) const MARK: &str = "mark";
    /// The `[colors]` a `list`, `tree` or `table` paints its parts with.
    pub(crate) const ROW_SELECTED: &str = "row_selected";
    pub(crate) const ROW_SELECTED_TEXT: &str = "row_selected_text";
    pub(crate) const ROW_HOVER: &str = "row_hover";
    pub(crate) const ROW_ACTIVE: &str = "row_active";
    pub(crate) const ROW_STRIPE: &str = "row_stripe";
    pub(crate) const TABLE_HEADER: &str = "table_header";
    pub(crate) const TABLE_RULE: &str = "table_rule";
    pub(crate) const TREE_GUIDE: &str = "tree_guide";
    pub(crate) const ROLES: &str = "roles";
    /// What `ui::contrast_pairs` answers per pair.
    pub(crate) const INK: &str = "ink";
    pub(crate) const RATIO: &str = "ratio";
    pub(crate) const NEED: &str = "need";
    /// What `ui::colors_apart` answers per pair.
    pub(crate) const FIRST: &str = "first";
    pub(crate) const SECOND: &str = "second";
    pub(crate) const DISTANCE: &str = "distance";
    pub(crate) const VISION: &str = "vision";
    pub(crate) const SELECTION: &str = "selection";
    pub(crate) const SLICE: &str = "slice";
    pub(crate) const STROKE: &str = "stroke";
    pub(crate) const STROKE_WIDTH: &str = "stroke_width";
    pub(crate) const TEXT: &str = "text";
    pub(crate) const TEXT_ALIGN: &str = "text_align";
    /// How a control lays its picture, icon and caption out: a `row`, or a
    /// `column` with the caption under the icon, as CSS's `flex-direction`.
    pub(crate) const FLEX_DIRECTION: &str = "flex_direction";
    /// A control's icon's size, apart from its caption's.
    pub(crate) const ICON_SIZE: &str = "icon_size";
    /// Extra space between a text's glyphs, as CSS's `letter-spacing`.
    pub(crate) const LETTER_SPACING: &str = "letter_spacing";
    /// How a text's letters are cased, as CSS's `text-transform`.
    pub(crate) const TEXT_TRANSFORM: &str = "text_transform";
    pub(crate) const TEXT_COLOR: &str = "text_color";
    pub(crate) const TEXT_KEY: &str = "text_key";
    pub(crate) const TOOLTIP_KEY: &str = "tooltip_key";
    /// The class words a widget puts in force for itself and what it lays
    /// out, and the ones a container takes in order until what it holds fits.
    pub(crate) const CLASSES: &str = "classes";
    pub(crate) const FIT: &str = "fit";
    /// A theme's say over a control's parts: its caption, its icon, and
    /// whether a caption past its room is cut with an ellipsis.
    pub(crate) const SHOW_TEXT: &str = "show_text";
    pub(crate) const SHOW_ICON: &str = "show_icon";
    pub(crate) const TRUNCATE: &str = "truncate";
    pub(crate) const THEME: &str = "theme";
    pub(crate) const THEME_DARK: &str = "theme_dark";
    pub(crate) const TOOLTIP: &str = "tooltip";
    pub(crate) const CURSOR: &str = "cursor";
    pub(crate) const STATE: &str = "state";
    /// Seconds a theme table eases a change of state over.
    pub(crate) const TRANSITION: &str = "transition";
    /// How far a theme table draws a widget from its place, `[x, y]`.
    pub(crate) const OFFSET: &str = "offset";
    pub(crate) const SCALE: &str = "scale";
    pub(crate) const ROTATION: &str = "rotation";
    pub(crate) const ROTATION_Y: &str = "rotation_y";
    /// The colour of the ring a focused control draws outside its edge, as
    /// CSS's `outline`.
    pub(crate) const OUTLINE: &str = "outline";
    pub(crate) const BACKDROP: &str = "backdrop";
    /// The focus ring's width, and its gap from the edge, as CSS's
    /// `outline-width` and `outline-offset`.
    pub(crate) const OUTLINE_WIDTH: &str = "outline_width";
    pub(crate) const OUTLINE_OFFSET: &str = "outline_offset";
    /// Seconds a spinner takes to turn once.
    pub(crate) const DURATION: &str = "duration";
    pub(crate) const ROW_HEIGHT: &str = "row_height";
    pub(crate) const ICON_FILL: &str = "icon_fill";
    pub(crate) const ICON_CORNER_RADIUS: &str = "icon_corner_radius";
    pub(crate) const VALUE: &str = "value";
    pub(crate) const SCROLL_OFFSET: &str = "scroll_offset";
    pub(crate) const WIDTHS: &str = "widths";
    pub(crate) const SORT: &str = "sort";
    pub(crate) const SAFE_AREA: &str = "safe_area";
    pub(crate) const SAFE_PADDING: &str = "safe_padding";
    pub(crate) const DEVICE: &str = "device";
    pub(crate) const DEVICE_TITLEBAR: &str = "device_titlebar";
    pub(crate) const WARNING_COLOR: &str = "warning_color";
    pub(crate) const WIDTH: &str = "width";
    pub(crate) const X: &str = "x";
    pub(crate) const Y: &str = "y";

    // What taffy reads of a widget besides its size.
    pub(crate) const ABSOLUTE: &str = "absolute";
    pub(crate) const ASPECT_RATIO: &str = "aspect_ratio";
    pub(crate) const MARGIN: &str = "margin";
    pub(crate) const BORDER: &str = "border";
    pub(crate) const ALIGN_SELF: &str = "align_self";
    pub(crate) const WIDTH_PERCENT: &str = "width_percent";
    pub(crate) const HEIGHT_PERCENT: &str = "height_percent";
    pub(crate) const BASIS: &str = "basis";
    pub(crate) const SHRINK: &str = "shrink";
    pub(crate) const GRID_COLUMNS: &str = "grid_columns";
    pub(crate) const GRID_ROWS: &str = "grid_rows";
    pub(crate) const AUTO_COLUMNS: &str = "auto_columns";
    pub(crate) const AUTO_ROWS: &str = "auto_rows";
    pub(crate) const AREAS: &str = "areas";
    /// A grid child's column placement, beside its `row`.
    pub(crate) const COLUMN: &str = "column";

    // What the egui widget behind a kind takes.
    /// What a `window` root takes.
    pub(crate) const MOVABLE: &str = "movable";
    pub(crate) const CONSTRAIN: &str = "constrain";
    pub(crate) const DRAGS_WINDOW: &str = "drags_window";
    pub(crate) const FADE_IN: &str = "fade_in";
}

/// What a control table names beside the `widget` properties it carries,
/// which `ui::write` reads.
pub(crate) mod control {
    /// The component every control node carries.
    pub(crate) const WIDGET: &str = "widget";
    /// A control's `visible`, written to its node rather than its widget.
    pub(crate) const VISIBLE: &str = "visible";
    /// What a control's handlers are handed first, before the edit.
    pub(crate) const DATA: &str = "data";
    /// A control's children: the control is a group, one node holding them.
    pub(crate) const CONTROLS: &str = "controls";
    /// The method a control calls when it is clicked, changed and submitted:
    /// the hearer's, never written to the widget.
    pub(crate) const ON_CLICK: &str = "on_click";
    pub(crate) const ON_CHANGE: &str = "on_change";
    pub(crate) const ON_SUBMIT: &str = "on_submit";
    /// The node those methods are called on.
    pub(crate) const TARGET: &str = "target";
}

/// The state tables a theme entry holds, by CSS's words. `checked` answers
/// to the property of that name, `disabled` to `enabled = false`.
pub(crate) mod states {
    pub(crate) const DISABLED: &str = "disabled";
    pub(crate) const HOVER: &str = "hover";
    pub(crate) const ACTIVE: &str = "active";
    pub(crate) const FOCUS: &str = "focus";
    /// A widget's `state` that leaves its look to the pointer and the keyboard.
    pub(crate) const NONE: &str = "none";
    /// What a widget's `state` may hold it in: the pointer's two, and focus.
    pub(crate) const HELD: &[&str] = &[NONE, HOVER, ACTIVE, FOCUS];
}

/// The theme's tokens by name: the sources a theme states, and what Rust
/// reads of what is derived from them.
pub(crate) mod tokens {
    pub(crate) use super::keys::{
        FONT_SIZE, STROKE_WIDTH, SYNTAX_COMMENT, SYNTAX_IDENTIFIER, SYNTAX_KEYWORD, SYNTAX_NUMBER,
        SYNTAX_PUNCTUATION, SYNTAX_STRING, SYNTAX_TYPE,
    };

    pub(crate) const BACKGROUND: &str = "background";
    pub(crate) const FOREGROUND: &str = "foreground";
    /// How far apart the surfaces step, in OKLab lightness; a number in `[colors]`.
    pub(crate) const CONTRAST: &str = "contrast";
    pub(crate) const PRIMARY: &str = "primary";
    pub(crate) const SECONDARY: &str = "secondary";
    pub(crate) const SUCCESS: &str = "success";
    pub(crate) const WARNING: &str = "warning";
    pub(crate) const DANGER: &str = "danger";

    /// What a family's token paints, after its name: `primary_fill`.
    pub(crate) const FILL: &str = "fill";
    pub(crate) const FILL_HOVER: &str = "fill_hover";
    pub(crate) const TEXT: &str = "text";
    pub(crate) const BG: &str = "bg";

    /// A family's token for one job: `of(PRIMARY, FILL)` is `primary_fill`.
    pub(crate) fn of(family: &str, part: &str) -> String {
        format!("{family}_{part}")
    }

    /// The ink drawn on a family's fill: `text_on_primary`.
    pub(crate) fn on(family: &str) -> String {
        format!("text_on_{family}")
    }

    pub(crate) const BG_APP: &str = "bg_app";
    pub(crate) const BG_PANEL: &str = "bg_panel";
    pub(crate) const BG_CONTROL: &str = "bg_control";
    pub(crate) const BG_CONTROL_HOVER: &str = "bg_control_hover";
    pub(crate) const BORDER_DEFAULT: &str = "border_default";
    pub(crate) const TEXT_DEFAULT: &str = "text_default";
    pub(crate) const TEXT_MUTED: &str = "text_muted";
    pub(crate) const TEXT_SUBTLE: &str = "text_subtle";
    pub(crate) const PRIMARY_TEXT: &str = "primary_text";
    pub(crate) const PRIMARY_BG: &str = "primary_bg";
    /// The band behind selected text, as CSS's `::selection`.
    pub(crate) const SELECTION: &str = "selection";
    pub(crate) const SECONDARY_TEXT: &str = "secondary_text";
    pub(crate) const WARNING_TEXT: &str = "warning_text";
    pub(crate) const DANGER_TEXT: &str = "danger_text";

    /// The fonts a theme's `[fonts]` names that egui's own text draws in:
    /// the default every text without one takes, the one its headings and
    /// code take, and the icons'.
    pub(crate) const FONT_DEFAULT: &str = balaur_text::fonts::DEFAULT_FONT;
    pub(crate) const FONT_HEADING: &str = "heading";
    pub(crate) const FONT_MONO: &str = "mono";
    pub(crate) const FONT_ICON: &str = "icon";

    pub(crate) const FONT_SIZE_SMALL: &str = "font_size_small";
    pub(crate) const FONT_SIZE_LARGE: &str = "font_size_large";
    pub(crate) const FONT_SIZE_TITLE: &str = "font_size_title";
    pub(crate) const RADIUS: &str = "radius";
    pub(crate) const RADIUS_SMALL: &str = "radius_small";
    pub(crate) const RADIUS_LARGE: &str = "radius_large";
    pub(crate) const CONTROL_HEIGHT: &str = "control_height";
    pub(crate) const CONTROL_HEIGHT_SMALL: &str = "control_height_small";
    pub(crate) const CONTROL_HEIGHT_LARGE: &str = "control_height_large";
    pub(crate) const CONTROL_HEIGHT_TOUCH: &str = "control_height_touch";

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_spelled_family_token_is_the_one_the_palette_builds() {
            assert_eq!(of(PRIMARY, TEXT), PRIMARY_TEXT);
            assert_eq!(of(PRIMARY, FILL), "primary_fill");
            assert_eq!(of(PRIMARY, BG), PRIMARY_BG);
            assert_eq!(on(PRIMARY), "text_on_primary");
            assert_eq!(of(SECONDARY, TEXT), SECONDARY_TEXT);
            assert_eq!(of(WARNING, TEXT), WARNING_TEXT);
            assert_eq!(of(DANGER, TEXT), DANGER_TEXT);
        }
    }
}

/// Font weights on the CSS scale: the regular one, and where bold starts.
pub(crate) mod weights {
    pub(crate) const REGULAR: f32 = 400.0;
    /// From here a weight draws in the bold face, and counts as bold for
    /// WCAG's large-text rule.
    pub(crate) const BOLD_FROM: f32 = 600.0;
}

/// A theme table's gradient and shadow, and the keys of each.
pub(crate) mod looks {
    pub(crate) const GRADIENT: &str = "gradient";
    pub(crate) const SHADOWS: &str = "shadows";
    /// `linear`, the default, or `radial`.
    pub(crate) const KIND: &str = "kind";
    pub(crate) const LINEAR: &str = "linear";
    pub(crate) const RADIAL: &str = "radial";
    /// The colours, first to last.
    pub(crate) const STOPS: &str = "stops";
    /// Where each stop sits, 0 to 1; evenly spaced when left out.
    pub(crate) const AT: &str = "at";
    /// Degrees: 0 runs left to right, 90 top to bottom.
    pub(crate) const ANGLE: &str = "angle";
    /// A radial gradient's middle, as a share of the box: `[0.5, 0.5]`.
    pub(crate) const CENTER: &str = "center";
    /// How far a radial gradient reaches, as a share of the box's longer side.
    pub(crate) const RADIUS: &str = "radius";
    pub(crate) const X: &str = "x";
    pub(crate) const Y: &str = "y";
    pub(crate) const BLUR: &str = "blur";
    pub(crate) const SPREAD: &str = "spread";
    pub(crate) const COLOR: &str = "color";
    /// A shadow drawn inside the box, over its fill, as CSS's `inset`.
    pub(crate) const INSET: &str = "inset";
}
