//! The row kinds: `list`, `tree` and `table`, their card layout, and the
//! single row they all build on screen.

use std::collections::BTreeSet;

use egui::{Color32, Rect, Sense, Stroke, pos2, vec2};

use crate::vocabulary::keys as k;
use crate::vocabulary::words as w;
use crate::widget::arrange::solved_of;
use crate::widget::layer::{Edit, Painting};
use crate::widget::node::Widget;
use crate::widget::paint::{self, Brush};
use crate::widget::properties::Item;
use crate::widget::theme::{Style, WidgetTheme};

const DRAG: &str = "drag";

// How far a tree row's caret reaches from its centre, as a share of the row.
const CARET_REACH: f32 = 0.16;

// A tree level's indent, as a share of the row's height, and the most of a
// row's width every level together may take, so a deep row keeps its name.
const INDENT_SHARE: f32 = 0.5;
const MAX_INDENT_SHARE: f32 = 0.4;

/// What a row view paints its parts with, past the ink and the face every
/// widget has: the theme's `[colors]` where it names them, and the built-in
/// look where it does not. A colour with no alpha draws nothing, which is how
/// a table loses its rules or its striping.
pub(super) struct Ink {
    /// A picked row's plate, and the ink on it.
    pub(super) on: Color32,
    pub(super) on_color: Color32,
    /// What a row takes under the pointer, and while it is held.
    hover: Color32,
    active: Color32,
    /// A `table`'s every other row, its header's plate, and the lines down
    /// its columns.
    pub(super) stripe: Color32,
    pub(super) head: Color32,
    pub(super) rule: Color32,
    /// The lines down a `tree`'s indent.
    pub(super) guide: Color32,
}

impl Ink {
    pub(super) fn of(ui: &egui::Ui, theme: &WidgetTheme) -> Self {
        let named = |key: &str, built_in: Color32| theme.token(key).unwrap_or(built_in);
        let weak = ui.visuals().weak_text_color();
        Self {
            on: named(k::ROW_SELECTED, ui.visuals().selection.bg_fill),
            on_color: named(k::ROW_SELECTED_TEXT, ui.visuals().selection.stroke.color),
            hover: named(k::ROW_HOVER, crate::widget::theme::wash(ui, false)),
            active: named(k::ROW_ACTIVE, crate::widget::theme::wash(ui, true)),
            stripe: named(k::ROW_STRIPE, ui.visuals().faint_bg_color),
            head: named(k::TABLE_HEADER, ui.visuals().faint_bg_color),
            rule: named(k::TABLE_RULE, weak.gamma_multiply(0.5)),
            guide: named(k::TREE_GUIDE, weak.gamma_multiply(0.55)),
        }
    }

    /// The wash over a row the pointer is on, held or not.
    pub(super) fn wash(&self, held: bool) -> Color32 {
        if held { self.active } else { self.hover }
    }
}

/// Whether a colour paints anything at all, so a part a theme hid costs no
/// shape rather than an invisible one.
pub(super) fn shows(color: Color32) -> bool {
    color.a() > 0
}

/// The frame a theme gives a row view: the picture it names, else its fill
/// and its outline. Nothing where it names neither, which is the look these
/// kinds have always had.
pub(super) fn backdrop(ui: &egui::Ui, at: &Painting<'_>, style: &Style, rect: Rect) {
    if let Some(path) = style.image.as_ref() {
        let plate = Brush::of(ui).slot();
        crate::widget::kinds::nine_patch_plate(ui, at.eng, plate, path, style.slice, rect);
        return;
    }
    if !style.paints() {
        return;
    }
    Brush::of(ui).add(crate::widget::frame::frame_shape(
        rect,
        egui::CornerRadius::same(style.radius.unwrap_or(0.0) as u8),
        style.fill.unwrap_or(Color32::TRANSPARENT),
        style,
    ));
}

/// The keys of the rows a widget holds picked: the set it carries when it
/// holds many, and `text` alone when it holds one.
pub(super) fn picked_set(widget: &Widget) -> BTreeSet<String> {
    if !widget.selection.is_empty() {
        return widget.selection.iter().map(ToString::to_string).collect();
    }
    // `text` alone where nothing has been picked yet: a scene that states the
    // row it opens on writes the one it knows, as a `dropdown` does.
    std::iter::once(widget.text.to_string())
        .filter(|row| !row.is_empty())
        .collect()
}

/// What a click on `items[hit]` leaves picked, in the order the rows are
/// written down. Empty where the widget holds one row, which `text` is.
///
/// The command key toggles the row it hits and shift takes the run between
/// the last row clicked and this one, along `walk` rather than along `items`:
/// a range over a tree is what the fold left on screen.
pub(super) fn after_click(at: &Clicked<'_>, mods: egui::Modifiers) -> Vec<String> {
    let row = at.items[at.hit].key().to_owned();
    if !at.multi {
        return vec![row];
    }
    let mut next = at.picked.clone();
    let span = mods
        .shift
        .then(|| run(at.items, at.walk, at.hit, at.anchor))
        .flatten();
    if let Some(span) = span {
        next.extend(span);
    } else if mods.command {
        if !next.remove(&row) {
            next.insert(row);
        }
    } else {
        next.clear();
        next.insert(row);
    }
    at.items
        .iter()
        .map(Item::key)
        .filter(|key| next.contains(*key))
        .map(ToOwned::to_owned)
        .collect()
}

/// A click and what it lands on: every row, the ones the fold left on screen,
/// what is picked now, the row hit and the one picked before it.
pub(super) struct Clicked<'a> {
    pub(super) items: &'a [Item],
    pub(super) walk: &'a [usize],
    pub(super) picked: &'a BTreeSet<String>,
    pub(super) hit: usize,
    pub(super) anchor: &'a str,
    pub(super) multi: bool,
}

/// The rows between the last one clicked and this one, along the open walk.
/// `None` where the walk holds neither, which is a shift click with nothing
/// to measure from.
fn run(items: &[Item], walk: &[usize], hit: usize, anchor: &str) -> Option<Vec<String>> {
    let from = walk.iter().position(|&i| items[i].key() == anchor)?;
    let to = walk.iter().position(|&i| i == hit)?;
    let (first, last) = (from.min(to), from.max(to));
    Some(
        walk[first..=last]
            .iter()
            .map(|&i| items[i].key().to_owned())
            .collect(),
    )
}

/// A scrolling list of `items`, one row each: Godot's `ItemList`. `text` is
/// the key of the row picked, and `row_height` is the pitch.
///
/// Only the rows on screen are built, so a list of the whole document costs
/// its viewport rather than its length. A `tree` is this with each row's depth
/// drawn, so both go through here.
fn rows(
    ui: &mut egui::Ui,
    at: &mut Painting<'_>,
    index: usize,
    font: &egui::FontId,
    color: Color32,
    indent: bool,
) {
    let icon = at.look(index).icon.clone();
    let icons = crate::widget::icons::Icons::of(at.eng, &at.look(index));
    let nodes = at.arena;
    let placed = &nodes[index];
    let widget = &placed.widget;
    let entity = placed.entity;
    let want = solved_of(widget, &at.style(index), at.assigned);
    let row_h = pitch(ui, widget, &at.style(index), font);
    let ink = Ink::of(ui, &at.theme);
    backdrop(ui, at, &at.style(index), ui.max_rect());
    // The pitch is the row, with nothing between: `show_rows` places by the
    // one and the rows draw at the other, and a gap makes them two numbers.
    ui.spacing_mut().item_spacing.y = 0.0;
    let items = widget.items.as_slice();
    let picked_rows = picked_set(widget);
    let (anchor, multi) = (widget.text.as_str(), widget.multi);
    let id = egui::Id::unique(("balaur-list", entity));
    let depth_of = |item: &Item| if indent { item.depth as usize } else { 0 };
    // Folded branches are the tree's own business: a script hands over the
    // whole outline and only hears a caret as a `folded` event.
    let shut: BTreeSet<String> = ui.data(|d| d.get_temp(id).unwrap_or_default());
    let open_rows = open_walk(items, &shut, &depth_of);
    // Where each open row's branch still continues, so a guide is drawn only
    // down a level that has another row below this one.
    let trails = branches(items, &open_rows, &depth_of);
    let mut seen = Seen::default();
    // The row a drag has hold of; `seen` has where the pass found it would land.
    let held_row: Dragging = ui.data(|d| d.get_temp(id.with(DRAG)).unwrap_or_default());
    let area = crate::widget::scroll::dressed(ui, list_area(id, want), widget, entity);
    let shown = area.show_rows(ui, row_h, open_rows.len(), |ui, range| {
        for slot in range {
            let Some(&i) = open_rows.get(slot) else {
                continue;
            };
            let item = &items[i];
            let depth = depth_of(item);
            let parent = indent && items.get(i + 1).is_some_and(|next| depth_of(next) > depth);
            let hit = row(
                ui,
                &Row {
                    item,
                    slot,
                    depth,
                    parent,
                    indent,
                    row_h,
                    trail: trails.get(slot).map_or(&[][..], Vec::as_slice),
                    shut: shut.contains(item.key()),
                    chosen: picked_rows.contains(item.key()),
                    font,
                    icon: &icon,
                    icons: &icons,
                    color,
                    ink: &ink,
                    drag: widget.reorderable.then_some(held_row.row.as_str()),
                },
            );
            seen.absorb(i, item.key(), hit);
        }
    });
    crate::widget::scroll::report(ui, &mut at.edits, entity, shown.state.clamped_offset());
    if widget.reorderable {
        let drag = Drag {
            id,
            entity,
            items,
            held: &held_row,
            took: seen.took,
            landing: seen.landing,
        };
        settle_drag(ui, at, &drag);
    }
    if let Some((row, open)) = settle_folds(ui, id, shut, seen.toggled) {
        at.edits.push((entity, Edit::Folded(row, open)));
    }
    if let Some(row) = seen.activated {
        at.edits.push((entity, Edit::Activated(row)));
    }
    if let Some((row, mark)) = seen.marked {
        at.edits.push((entity, Edit::Marked(row, mark)));
    }
    // A row already picked keeps the set it is in: aiming at one of several
    // picked rows is how a menu is opened over all of them.
    let aimed = seen
        .aimed
        .filter(|&row| !picked_rows.contains(items[row].key()));
    settle_pick(
        at,
        entity,
        &Clicked {
            items,
            walk: &open_rows,
            picked: &picked_rows,
            hit: 0,
            anchor,
            multi,
        },
        landed(seen.picked, aimed, ui.input(|i| i.modifiers)),
    );
}

/// What a click on a row left picked, written down for the next tick.
fn settle_pick(
    at: &mut Painting<'_>,
    entity: balaur_core::hecs::Entity,
    at_row: &Clicked<'_>,
    landed: Option<(usize, egui::Modifiers, bool)>,
) {
    let Some((hit, mods, click)) = landed else {
        return;
    };
    let next = after_click(&Clicked { hit, ..*at_row }, mods);
    if click {
        at.clicked.push(entity);
    }
    at.edits.push((
        entity,
        Edit::Picked(at_row.items[hit].key().to_owned(), next),
    ));
}

/// The pitch a row is placed at, which has to hold its own text: the two
/// drifting apart is a list that scrolls off its own bar.
///
/// `row_height` states it, the widget's or else its theme's, and the font's
/// own line decides it otherwise. `height` is the box, as it is on every
/// other kind.
fn pitch(
    ui: &mut egui::Ui,
    widget: &Widget,
    style: &crate::widget::theme::Style,
    font: &egui::FontId,
) -> f32 {
    let stated = stated_pitch(widget, style)
        .unwrap_or_else(|| ui.text_style_height(&egui::TextStyle::Body).max(1.0));
    stated.max(ui.fonts_mut(|f| f.row_height(font)))
}

/// A row's pitch as the widget states it, or else its theme.
pub(crate) fn stated_pitch(widget: &Widget, style: &crate::widget::theme::Style) -> Option<f32> {
    (widget.row_height > 0.0)
        .then_some(widget.row_height)
        .or(style.row_height)
}

/// The rows a fold left on screen, as indices into `items`: everything under
/// a shut row is skipped until the walk comes back up to its level.
fn open_walk(
    items: &[Item],
    shut: &BTreeSet<String>,
    depth_of: &impl Fn(&Item) -> usize,
) -> Vec<usize> {
    let mut open = Vec::new();
    let mut hidden_under: Option<usize> = None;
    for (i, item) in items.iter().enumerate() {
        let depth = depth_of(item);
        if hidden_under.is_some_and(|under| depth > under) {
            continue;
        }
        hidden_under = None;
        open.push(i);
        if shut.contains(item.key()) {
            hidden_under = Some(depth);
        }
    }
    open
}

/// The scroll area a list draws in, held to the box the layout gave it.
/// Both ways: a row wider than the list is a log line or a long node name,
/// and a bar to reach it beats the end painted over its neighbour.
fn list_area(id: egui::Id, want: egui::Vec2) -> egui::ScrollArea {
    held_to(egui::ScrollArea::both(), id, want)
}

/// A scroll area that keeps its size and holds to the box it was given.
fn held_to(area: egui::ScrollArea, id: egui::Id, want: egui::Vec2) -> egui::ScrollArea {
    let mut area = area.id_salt(id).auto_shrink([false, false]);
    // A width stated and not applied is a list drawn past what sits beside
    // it, and egui's least scrolled size of 64 points one drawn past its row.
    if want.x > 0.0 {
        area = area.max_width(want.x).min_scrolled_width(want.x);
    }
    if want.y > 0.0 {
        area = area.max_height(want.y).min_scrolled_height(want.y);
    }
    area
}

/// A fold a caret was clicked on, written down under the widget's own id: a
/// script hands over the whole outline and hears a `folded` event, never
/// keeping the set itself. Answers the row and whether it is open now.
fn settle_folds(
    ui: &egui::Ui,
    id: egui::Id,
    shut: BTreeSet<String>,
    toggled: Option<String>,
) -> Option<(String, bool)> {
    let item = toggled?;
    let mut next = shut;
    let open = next.remove(&item);
    if !open {
        next.insert(item.clone());
    }
    ui.data_mut(|d| d.insert_temp(id, next));
    Some((item, open))
}

/// Where a dragged row would land: on the row it is over, or in the gap
/// above or below it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Before,
    Into,
    After,
}

impl Side {
    /// The word the drop reports, which is the one a script matches on.
    fn word(self) -> &'static str {
        match self {
            Self::Before => w::BEFORE,
            Self::Into => w::INTO,
            Self::After => w::AFTER,
        }
    }

    /// Which part of a row the pointer is over: its top eighth is the gap
    /// above, its bottom eighth the gap below, and the rest of it is the row
    /// itself. A list that cannot nest has no middle.
    fn under(rect: Rect, y: f32, nests: bool) -> Self {
        let edge = if nests {
            rect.height() / 4.0
        } else {
            rect.height() / 2.0
        };
        if y < rect.top() + edge {
            Self::Before
        } else if y > rect.bottom() - edge {
            Self::After
        } else if nests {
            Self::Into
        } else {
            Self::After
        }
    }
}

/// The row a drag picked up, kept between passes under the widget's own id.
#[derive(Clone, Default)]
struct Dragging {
    row: String,
}

/// One row of a list or tree.
#[allow(
    clippy::struct_excessive_bools,
    reason = "one flag per thing a row draws: its caret, its indent, its fold and its pick"
)]
struct Row<'a> {
    item: &'a Item,
    /// Which row this is in the open walk, which keeps two rows with one key
    /// from answering as one.
    slot: usize,
    depth: usize,
    /// Whether a caret is drawn, because the next row is deeper than this one.
    parent: bool,
    indent: bool,
    row_h: f32,
    /// Where each level above this row still carries on, for the guides.
    trail: &'a [bool],
    shut: bool,
    /// Whether this row is one of the picked ones.
    chosen: bool,
    font: &'a egui::FontId,
    /// What its icon and marks draw in: the theme's icon font.
    icon: &'a egui::FontFamily,
    /// That font's glyph names, which its icon and marks name.
    icons: &'a crate::widget::icons::Icons,
    color: Color32,
    ink: &'a Ink,
    /// The row a drag has hold of, where this view reorders at all: `Some("")`
    /// is a view that reorders with nothing picked up yet.
    drag: Option<&'a str>,
}

/// What one pass over the rows found: the row each kind of press landed on.
#[derive(Default)]
struct Seen {
    picked: Option<usize>,
    aimed: Option<usize>,
    toggled: Option<String>,
    activated: Option<String>,
    /// The row a mark was clicked on, and the mark's name.
    marked: Option<(String, String)>,
    took: Option<String>,
    landing: Option<(usize, Side)>,
}

impl Seen {
    fn absorb(&mut self, i: usize, item: &str, hit: Hit) {
        if hit.folded {
            self.toggled = Some(item.to_owned());
        }
        if hit.activated {
            self.activated = Some(item.to_owned());
        }
        if let Some(mark) = hit.marked {
            self.marked = Some((item.to_owned(), mark));
        }
        if hit.picked {
            self.picked = Some(i);
        }
        if hit.aimed {
            self.aimed = Some(i);
        }
        if let Some(row) = hit.took {
            self.took = Some(row);
        }
        if let Some(side) = hit.landing {
            self.landing = Some((i, side));
        }
    }
}

/// What a click on a row meant. One flag a button and a part, which is what
/// the caller answers for separately.
#[allow(
    clippy::struct_excessive_bools,
    reason = "one flag per thing a press can mean: a pick, an aim, a fold, a caret"
)]
struct Hit {
    picked: bool,
    /// The row a press picked up to drag, and where the row in hand would
    /// land if it were let go over this one.
    took: Option<String>,
    landing: Option<Side>,
    /// Whether a secondary click landed on the row, which picks it without
    /// counting as a click: a `context` menu acts on what it opened over.
    aimed: bool,
    folded: bool,
    /// Whether the pointer is on the caret rather than the row, so the row
    /// still lights up while the branch is being aimed at.
    folded_hovered: bool,
    /// Whether the row was double-clicked, which activates it.
    activated: bool,
    /// The name of the mark a click landed on, which picks nothing.
    marked: Option<String>,
}

/// Draw one row: the guides down its indent, its caret, its icon field, its
/// label, and whatever it trails on the right.
///
/// The whole row is the hit area and paints its own background. Built out of
/// buttons it lit only under the name, so a row had a dead strip over its own
/// icon and its indent, and each part carried a margin the row's height moved
/// with.
fn row(ui: &mut egui::Ui, r: &Row<'_>) -> Hit {
    let mut hit = Hit {
        picked: false,
        took: None,
        landing: None,
        aimed: false,
        folded: false,
        folded_hovered: false,
        activated: false,
        marked: None,
    };
    let step = r.row_h;
    // A view that reorders senses a drag as well as a click; one that does
    // not keeps the click alone, so a drag over it still scrolls the list.
    let sense = if r.drag.is_some() {
        Sense::click_and_drag()
    } else {
        Sense::click()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), step), sense);
    let chosen = r.chosen;
    let radius = egui::CornerRadius::same((step * 0.2) as u8);
    // Reserved, painted once the caret has had its say: the caret is a hit of
    // its own, and a row that went dark under it would blink as it was aimed at.
    let plate = Brush::of(ui).slot();
    let mut at = rect.min.x;
    if r.depth > 0 {
        let indent = indent_step(step, r.depth, rect.width());
        guides(ui, rect.min, step, indent, r.trail, r.ink.guide);
        at += indent * r.depth as f32;
    }
    if r.parent {
        // Interacted after the row, so a click on the caret is the caret's:
        // egui gives a tie to the widget registered last.
        let box_ = Rect::from_min_size(pos2(at, rect.min.y), egui::Vec2::splat(step));
        let caret = ui.interact(box_, ui.scope_id().with(("caret", r.slot)), Sense::click());
        hit.folded = caret.clicked();
        hit.folded_hovered = caret.hovered();
        // Drawn to the row's height: a text triangle is a few pixels at the row's type size.
        Brush::of(ui).add(paint::polygon(
            caret_points(box_.center(), step * CARET_REACH, r.shut),
            r.color,
            Stroke::NONE,
        ));
    }
    if r.parent || r.indent {
        at += step;
    }
    let marks = crate::widget::marks::sense(ui, &r.item.marks, r.slot, rect);
    let mark_hovered = marks.iter().any(|(_, _, sensed)| sensed.hovered());
    let over = response.hovered() || hit.folded_hovered || mark_hovered;
    let held = response.is_pointer_button_down_on();
    let lit = if chosen {
        Some(r.ink.on)
    } else if over {
        Some(r.ink.wash(held))
    } else {
        None
    };
    if let Some(fill) = lit {
        Brush::of(ui).set(plate, paint::filled(rect, radius, fill));
    }
    // A picked row still answers the pointer: the wash goes over the fill that
    // says it is picked rather than instead of it.
    if chosen && over {
        Brush::of(ui).fill(rect, radius, r.ink.wash(held));
    }
    let ink = if chosen {
        r.ink.on_color
    } else {
        r.item.ink().unwrap_or(r.color)
    };
    if let Some(glyph) = r.icons.glyph(&r.item.icon) {
        // The icon names a glyph in the project's icon font, not a character
        // in the UI one.
        let mark = egui::FontId::new(r.font.size, r.icon.clone());
        let drawn = Brush::of(ui).text(
            pos2(at, rect.center().y),
            egui::Align2::LEFT_CENTER,
            glyph.as_str(),
            mark,
            ink,
        );
        at += drawn.width() + step * 0.25;
    }
    Brush::of(ui).text(
        pos2(at, rect.center().y),
        egui::Align2::LEFT_CENTER,
        r.item.label.as_str(),
        r.font.clone(),
        ink,
    );
    hit.marked = draw_right(ui, r, rect, &marks, (r.item.note.as_str(), ink));
    hit.picked = response.clicked();
    hit.aimed = response.secondary_clicked();
    hit.activated = response.double_clicked();
    if r.drag.is_some() {
        let (took, landing) = dragged(ui, r, rect, &response);
        hit.took = took;
        hit.landing = landing;
    }
    hit
}

/// Paint what a row trails on the right: its marks, and its note left of
/// them. Answers the name of the mark clicked.
fn draw_right(
    ui: &egui::Ui,
    r: &Row<'_>,
    rect: Rect,
    marks: &[crate::widget::marks::Mark<'_>],
    (trailing, ink): (&str, Color32),
) -> Option<String> {
    if !trailing.is_empty() {
        Brush::of(ui).text(
            pos2(
                rect.max.x - r.row_h * (marks.len() as f32 + 0.3),
                rect.center().y,
            ),
            egui::Align2::RIGHT_CENTER,
            trailing,
            r.font.clone(),
            ink,
        );
    }
    // The widget's own ink rather than the row's tint: a mark is a control,
    // the same on every row, where the tint says what the row is.
    let mark_ink = if r.chosen { r.ink.on_color } else { r.color };
    crate::widget::marks::draw(ui, marks, (r.font.size, r.icon, r.icons), (mark_ink, r.ink))
}

/// What a drag over this row means: the row it picked up, and where the row
/// already in hand would land if it were let go here.
fn dragged(
    ui: &egui::Ui,
    r: &Row<'_>,
    rect: Rect,
    response: &egui::Response,
) -> (Option<String>, Option<Side>) {
    // A press that moved is a drag: the row it started on is the one in
    // hand, and the row under the pointer is where it would land.
    let took = response.drag_started().then(|| r.item.key().to_owned());
    let held = r.drag.unwrap_or_default();
    if held.is_empty() || held == r.item.key() || !response.contains_pointer() {
        return (took, None);
    }
    let pointer = ui.ctx().pointer_interact_pos().unwrap_or(rect.center());
    let side = Side::under(rect, pointer.y, r.indent);
    mark_landing(ui, rect, side, r.ink.on);
    (took, Some(side))
}

/// Where a dragged row would land: a line across the gap it would fall into,
/// or a frame around the row it would go inside.
fn mark_landing(ui: &egui::Ui, rect: Rect, side: Side, ink: Color32) {
    let stroke = Stroke::new(2.0, ink);
    match side {
        Side::Into => {
            Brush::of(ui).outline(
                rect,
                egui::CornerRadius::same(3),
                stroke,
                egui::StrokeKind::Inside,
            );
        }
        Side::Before => {
            Brush::of(ui).segment([rect.left_top(), rect.right_top()], stroke);
        }
        Side::After => {
            Brush::of(ui).segment([rect.left_bottom(), rect.right_bottom()], stroke);
        }
    }
}

/// A drag as one pass saw it: the view it is in, the rows it is over, what is
/// in hand, what was picked up this pass and where it would land.
struct Drag<'a> {
    id: egui::Id,
    entity: balaur_core::hecs::Entity,
    items: &'a [Item],
    held: &'a Dragging,
    took: Option<String>,
    landing: Option<(usize, Side)>,
}

/// Remember what a drag picked up, and report where it was let go.
///
/// The kind moves nothing itself: what a row stands for is the script's.
/// `moved` says what was dropped where, and the rows come back in the order
/// the script decided.
fn settle_drag(ui: &egui::Ui, at: &mut Painting<'_>, drag: &Drag<'_>) {
    let key = drag.id.with(DRAG);
    if let Some(row) = drag.took.clone() {
        ui.data_mut(|d| d.insert_temp(key, Dragging { row }));
        return;
    }
    if drag.held.row.is_empty() {
        return;
    }
    // A drag ends when the button comes up, wherever the pointer is: let go
    // over nothing and the row stays where it was.
    if ui.ctx().input(|i| i.pointer.any_down()) {
        return;
    }
    ui.data_mut(|d| d.insert_temp(key, Dragging::default()));
    if let Some((row, side)) = drag.landing {
        at.edits.push((
            drag.entity,
            Edit::Dropped(
                drag.held.row.clone(),
                drag.items[row].key().to_owned(),
                side.word().to_owned(),
            ),
        ));
    }
}

/// Which row an edit reports, read with which modifiers, and whether it is a
/// click at all.
///
/// A secondary click picks the row it lands on so a `context` menu acts on
/// what it opened over. It takes the row alone whatever is held down, and it
/// is not a click: the widget's own `pointer_click` stays quiet, which is
/// what the menu's own rows are for.
pub(super) fn landed(
    clicked: Option<usize>,
    aimed: Option<usize>,
    mods: egui::Modifiers,
) -> Option<(usize, egui::Modifiers, bool)> {
    match (clicked, aimed) {
        (Some(hit), _) => Some((hit, mods, true)),
        (None, Some(hit)) => Some((hit, egui::Modifiers::NONE, false)),
        (None, None) => None,
    }
}

/// Whether each level above a row still has a row below it, and whether the
/// row itself has a later sibling. One entry a level, plus the row's own.
fn branches(items: &[Item], open: &[usize], depth_of: &impl Fn(&Item) -> usize) -> Vec<Vec<bool>> {
    let depths: Vec<usize> = open.iter().map(|&i| depth_of(&items[i])).collect();
    depths
        .iter()
        .enumerate()
        .map(|(n, &own)| {
            (0..=own)
                .map(|level| {
                    depths[n + 1..]
                        .iter()
                        .find(|later| **later <= level)
                        .is_some_and(|later| *later == level)
                })
                .collect()
        })
        .collect()
}

/// The lines down an outline: a vertical while a branch still has rows below
/// it, and a dash into the row itself. The last child of a branch gets the
/// dash alone, so a run of corners does not read as a ladder.
/// One tree level's indent for a row `depth` deep in a row `width` wide:
/// half a row, squeezed once every level together would pass the share of
/// the width a deep row may give up.
pub(crate) fn indent_step(step: f32, depth: usize, width: f32) -> f32 {
    let share = step * INDENT_SHARE;
    if depth == 0 {
        return share;
    }
    share.min(width * MAX_INDENT_SHARE / depth as f32)
}

fn guides(ui: &egui::Ui, head: egui::Pos2, step: f32, indent: f32, trail: &[bool], ink: Color32) {
    let Some(own) = trail.len().checked_sub(1) else {
        return;
    };
    if !shows(ink) {
        return;
    }
    let stroke = Stroke::new(1.0, ink);
    let middle = head.y + step / 2.0;
    // One vertical at most: the shallowest level whose branch carries on.
    // Everything inside it is a dash, so a deep row reads `| - -` rather than
    // a wall of pipes.
    let pipe = trail.iter().position(|carries| *carries);
    for level in 0..own {
        let x = head.x + (level as f32 + 0.5) * indent;
        if pipe == Some(level) {
            Brush::of(ui).segment([pos2(x, head.y), pos2(x, head.y + step)], stroke);
        }
        // The dash leads in: from the pipe, or from where one would be.
        Brush::of(ui).segment([pos2(x, middle), pos2(x + indent * 0.42, middle)], stroke);
    }
}

/// Godot's `ItemList`, in its line mode and its icon mode: given
/// `grid_columns` the rows flow into a grid of cards instead of a column of
/// lines.
pub(crate) fn list(
    ui: &mut egui::Ui,
    at: &mut Painting<'_>,
    index: usize,
    font: &egui::FontId,
    color: Color32,
) {
    if crate::widget::grid::track_count(&at.arena[index].widget.layout.grid_columns) > 0 {
        cards(ui, at, index, font, color);
        return;
    }
    rows(ui, at, index, font, color, false);
}

/// One card and how it is drawn: the box the caller sized, the face, the
/// palette, whether it is picked, and the sheet its face is cut from.
struct Card<'a> {
    size: egui::Vec2,
    font: &'a egui::FontId,
    /// What a card's icon draws in: the theme's icon font.
    icon: &'a egui::FontFamily,
    /// That font's glyph names, which a card's icon names.
    icons: &'a crate::widget::icons::Icons,
    color: Color32,
    ink: &'a Ink,
    on: bool,
    /// The sheet and the pixels its regions are counted in.
    sheet: Option<(&'a egui::TextureHandle, egui::Vec2)>,
    /// The card's own picture, as its item's `picture` names it.
    picture: Option<&'a egui::TextureHandle>,
    /// Whether a drag picks the card up, as `draggable` asks.
    carried: bool,
}

/// What a pass saw of one card: a click, a secondary click, a drag starting.
#[derive(Default)]
struct CardHit {
    clicked: bool,
    aimed: bool,
    took: bool,
}

/// One card: the icon over the label, in a box the caller sized.
///
/// The same `Item` a row draws, so a view moves between the two modes by
/// setting `grid_columns` and changing nothing else.
fn card(ui: &mut egui::Ui, item: &Item, c: &Card<'_>) -> CardHit {
    let (size, font) = (c.size, c.font);
    let icon = item.icon.as_str();
    let color = item.ink().unwrap_or(c.color);
    let sense = if c.carried {
        Sense::click_and_drag()
    } else {
        Sense::click()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    let fill = if c.on {
        c.ink.on
    } else if response.hovered() {
        c.ink.wash(response.is_pointer_button_down_on())
    } else {
        Color32::TRANSPARENT
    };
    let sheet = c.sheet;
    Brush::of(ui).fill(rect, egui::CornerRadius::same(5), fill);
    let mut head = rect.top() + 6.0;
    // A list that names a `sheet` shows a card's `region` of it, which is
    // how an atlas picker shows its tiles.
    let [.., width, height] = item.region;
    let region = sheet
        .filter(|_| width > 0.0 && height > 0.0)
        .map(|(_, native)| crate::images::region_uv(native, item.region).0);
    if let Some(picture) = c.picture {
        // As tall as an icon's line, so the caption under it stays on the card.
        let edge = (size.y * 0.5).min(size.x * 0.48).max(1.0);
        let [w, h] = picture.size().map(|side| side.max(1) as f32);
        let fit = edge / w.max(h);
        let face = egui::Rect::from_center_size(
            pos2(rect.center().x, head + edge / 2.0),
            egui::vec2(w * fit, h * fit),
        );
        let whole = egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        Brush::of(ui).picture(picture.id(), face, whole, Color32::WHITE);
        head += edge + 4.0;
    } else if let (Some((sheet, _)), Some(uv)) = (sheet, region) {
        let edge = (size.y * 0.6).min(size.x * 0.6).max(1.0);
        let face = egui::Rect::from_center_size(
            pos2(rect.center().x, head + edge / 2.0),
            egui::Vec2::splat(edge),
        );
        Brush::of(ui).picture(sheet.id(), face, uv, Color32::WHITE);
        head += edge + 4.0;
    } else if let Some(glyph) = c.icons.glyph(icon) {
        // The project's icon face, at the card's own size rather than the
        // label's: an icon mode that drew the glyph at line height is a list.
        let mark = egui::FontId::new((size.y * 0.44).min(size.x * 0.42), c.icon.clone());
        let galley = Brush::of(ui).line_of(glyph, mark, color);
        Brush::of(ui).galley(
            pos2(rect.center().x - galley.size().x / 2.0, head),
            galley.clone(),
            color,
        );
        head += galley.size().y + 4.0;
    }
    let text = Brush::of(ui).wrapped(
        item.label.to_string(),
        font.clone(),
        color,
        (size.x - 8.0).max(8.0),
    );
    Brush::of(ui).galley(
        pos2(rect.center().x - text.size().x / 2.0, head),
        text,
        color,
    );
    crate::widget::popups::tip(&response, item.note.as_str());
    CardHit {
        clicked: response.clicked(),
        aimed: response.secondary_clicked(),
        took: response.drag_started(),
    }
}

/// A card a drag carried out of its list: drawn under the pointer while the
/// button is down, and reported where it is let go outside the list. The
/// list moves nothing itself; what a drop means is the script's.
fn carry(ui: &egui::Ui, at: &mut Painting<'_>, drag: &Carry<'_>) {
    let key = drag.id.with("carry");
    if let Some(card) = drag.took.clone() {
        ui.data_mut(|d| d.insert_temp(key, Dragging { row: card }));
        return;
    }
    let held: Dragging = ui.data(|d| d.get_temp(key).unwrap_or_default());
    if held.row.is_empty() {
        return;
    }
    let pointer = ui.ctx().pointer_latest_pos();
    if ui.ctx().input(|i| i.pointer.any_down()) {
        let item = drag.items.iter().find(|item| item.key() == held.row);
        if let (Some(item), Some(pos)) = (item, pointer) {
            ghost(ui, item, pos, drag, &Ink::of(ui, &at.theme));
        }
        return;
    }
    ui.data_mut(|d| d.insert_temp(key, Dragging::default()));
    if pointer.is_some_and(|pos| !drag.view.contains(pos)) {
        at.edits.push((drag.entity, Edit::Carried(held.row)));
    }
}

/// A drag out of a list as one pass saw it: the list, the card a drag picked
/// up this pass, the box the list drew in, and the face its label is set in.
struct Carry<'a> {
    id: egui::Id,
    entity: balaur_core::hecs::Entity,
    items: &'a [Item],
    took: Option<String>,
    view: Rect,
    font: &'a egui::FontId,
    color: Color32,
}

/// The carried card's label, beside the pointer and over everything.
fn ghost(ui: &egui::Ui, item: &Item, pointer: egui::Pos2, drag: &Carry<'_>, ink: &Ink) {
    let color = item.ink().unwrap_or(drag.color);
    let layer = egui::LayerId::new(egui::Order::Tooltip, drag.id.with("ghost"));
    let over = Brush::layer(ui.ctx(), layer);
    let text = over.line_of(item.label.to_string(), drag.font.clone(), color);
    let rect = Rect::from_min_size(pointer + egui::vec2(14.0, 10.0), text.size()).expand(5.0);
    over.fill(rect, egui::CornerRadius::same(5), ink.on);
    over.galley(rect.min + egui::vec2(5.0, 5.0), text, color);
    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
}

/// One card's box: an equal share of the room across the columns, and as tall
/// as `row_height`, which is the pitch of a row. Without one a card is a
/// little shorter than it is wide, the icon taking the square and the label
/// sitting under it.
fn card_size(widget: &Widget, room: f32, gap: f32, columns: usize) -> egui::Vec2 {
    let side = ((room - gap * (columns as f32 - 1.0)) / columns as f32).max(24.0);
    let tall = if widget.row_height > 0.0 {
        widget.row_height
    } else {
        side * 0.86
    };
    egui::vec2(side, tall)
}

/// The picture a list's `sheet` names, which its cards' icons are cut from,
/// with the pixels its regions are counted in.
fn card_sheet(
    ui: &egui::Ui,
    at: &Painting<'_>,
    widget: &Widget,
) -> Option<(egui::TextureHandle, egui::Vec2)> {
    (!widget.source.is_empty())
        .then(|| crate::images::texture_of(at.eng, &ui.ctx().clone(), &widget.source).ok())
        .flatten()
        .map(|texture| {
            let native = crate::images::native_size(at.eng, &widget.source, &texture);
            (texture, native)
        })
}

/// The cards, wrapped into rows of `grid_columns` and scrolled a row at a time.
fn cards(
    ui: &mut egui::Ui,
    at: &mut Painting<'_>,
    index: usize,
    font: &egui::FontId,
    color: Color32,
) {
    let nodes = at.arena;
    let placed = &nodes[index];
    let (entity, widget) = (placed.entity, &placed.widget);
    let icon = at.look(index).icon.clone();
    let icons = crate::widget::icons::Icons::of(at.eng, &at.look(index));
    let want = solved_of(widget, &at.style(index), at.assigned);
    let items = widget.items.as_slice();
    let picked_rows = picked_set(widget);
    let ink = Ink::of(ui, &at.theme);
    let style = at.style(index);
    backdrop(ui, at, &style, ui.max_rect());
    // The air between cards, which the theme spells as it does a container's.
    let gap = style.gap.unwrap_or(6.0).max(0.0);
    let room = if want.x > 0.0 {
        want.x
    } else {
        ui.available_width()
    };
    let columns =
        crate::widget::grid::columns_across(&widget.layout.grid_columns, room, gap).max(1);
    let cell = card_size(widget, room, gap, columns);
    let lines = items.len().div_ceil(columns);
    let sheet = card_sheet(ui, at, widget);
    let mut picked = None;
    let mut aimed = None;
    let mut took = None;
    let eng = at.eng;
    let id = egui::Id::unique(("balaur-cards", entity));
    let area = held_to(egui::ScrollArea::vertical(), id, want);
    let area = crate::widget::scroll::dressed(ui, area, widget, entity);
    let shown = area.show_rows(ui, cell.y + gap, lines, |ui, range| {
        for line in range {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
                for slot in 0..columns {
                    let at = line * columns + slot;
                    let Some(item) = items.get(at) else {
                        break;
                    };
                    let on = picked_rows.contains(item.key());
                    let picture = card_picture(eng, ui, item);
                    let face = Card {
                        size: cell,
                        font,
                        icon: &icon,
                        icons: &icons,
                        color,
                        ink: &ink,
                        on,
                        sheet: sheet.as_ref().map(|(texture, native)| (texture, *native)),
                        picture: picture.as_ref(),
                        carried: widget.draggable,
                    };
                    let hit = card(ui, item, &face);
                    if hit.clicked {
                        picked = Some(at);
                    }
                    if hit.aimed {
                        aimed = Some(at);
                    }
                    if hit.took {
                        took = Some(item.key().to_owned());
                    }
                }
            });
        }
    });
    crate::widget::scroll::report(ui, &mut at.edits, entity, shown.state.clamped_offset());
    if widget.draggable {
        let drag = Carry {
            id,
            entity,
            items,
            took,
            view: shown.inner_rect,
            font,
            color,
        };
        carry(ui, at, &drag);
    }
    let aimed = aimed.filter(|&card| !picked_rows.contains(items[card].key()));
    let held = ui.input(|i| i.modifiers);
    if let Some((hit, mods, click)) = landed(picked, aimed, held) {
        let walk: Vec<usize> = (0..items.len()).collect();
        let next = after_click(
            &Clicked {
                items,
                walk: &walk,
                picked: &picked_rows,
                hit,
                anchor: widget.text.as_str(),
                multi: widget.multi,
            },
            mods,
        );
        if click {
            at.clicked.push(entity);
        }
        at.edits
            .push((entity, Edit::Picked(items[hit].key().to_owned(), next)));
    }
}

/// Godot's `Tree`, as an outline: a row's `depth` is how far in it sits.
pub(crate) fn tree(
    ui: &mut egui::Ui,
    at: &mut Painting<'_>,
    index: usize,
    font: &egui::FontId,
    color: Color32,
) {
    rows(ui, at, index, font, color, true);
}

/// A row's caret: pointing right while its children are shut, down while open.
fn caret_points(center: egui::Pos2, reach: f32, shut: bool) -> Vec<egui::Pos2> {
    let (x, y) = (center.x, center.y);
    let near = reach * 0.6;
    if shut {
        vec![
            pos2(x - near, y - reach),
            pos2(x + reach, y),
            pos2(x - near, y + reach),
        ]
    } else {
        vec![
            pos2(x - reach, y - near),
            pos2(x + reach, y - near),
            pos2(x, y + reach),
        ]
    }
}

/// The picture a card's item names, loaded; none for an item naming none.
fn card_picture(
    eng: &balaur_core::Engine,
    ui: &egui::Ui,
    item: &Item,
) -> Option<egui::TextureHandle> {
    (!item.picture.is_empty())
        .then(|| crate::images::texture_of(eng, ui.ctx(), &item.picture).ok())
        .flatten()
}
