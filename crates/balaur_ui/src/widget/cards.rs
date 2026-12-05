//! A list in its icon mode: given `grid_columns`, the rows flow into a grid
//! of cards instead of a column of lines.

use egui::{Color32, Rect, Sense, pos2};

use crate::widget::arrange::solved_of;
use crate::widget::layer::{Edit, Painting};
use crate::widget::node::Widget;
use crate::widget::paint::Brush;
use crate::widget::properties::Item;
use crate::widget::rows::{
    Clicked, Dragging, Ink, after_click, backdrop, held_to, landed, picked_set,
};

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
        .then(|| crate::images::texture_of(at.eng, ui.ctx(), &widget.source).ok())
        .flatten()
        .map(|texture| {
            let native = crate::images::native_size(at.eng, &widget.source, &texture);
            (texture, native)
        })
}

/// The cards, wrapped into rows of `grid_columns` and scrolled a row at a time.
pub(super) fn cards(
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
