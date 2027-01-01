//! What a widget needs before anything draws it.
//!
//! egui measures while drawing, which is a frame too late for a container
//! deciding where its children go. This walks the same tree the draw will and
//! asks the font atlas instead, so a row sizes itself to a label that changed
//! this frame rather than to the one it showed last.

use crate::vocabulary::words as w;
use crate::widget::arena::Placed;
use crate::widget::arrange::padding_of;
use crate::widget::node::{Widget, lays_out};
use crate::widget::paint::Brush;
use crate::widget::text::caption;
use crate::widget::theme::{WidgetTheme, theme_of};
use balaur_core::Engine;
use egui::vec2;
use rustc_hash::FxHashMap;
use std::cell::RefCell;
use std::rc::Rc;

thread_local! {
    /// What each capped scroll measured this pass, by entity: a stack's draw
    /// asks again every frame, and the walk is every row it holds. Only the
    /// pass's own: the next one starts it again.
    static CAPPED: RefCell<(u64, FxHashMap<u64, egui::Vec2>)> = RefCell::new((u64::MAX, FxHashMap::default()));
}

/// A measure over one tree, memoised within itself: a container asks each
/// child for a whole subtree, and its own parent will ask again. egui caches
/// galleys by text and font, so the repeat is a hash lookup rather than a
/// re-layout.
pub(crate) struct Measure<'a> {
    pub(super) eng: &'a Engine,
    arena: &'a [Placed],
    /// The painter is how text is measured without drawing it, and the
    /// padding is what egui will put around a button's own text.
    painter: Brush,
    padding: egui::Vec2,
    seen: FxHashMap<usize, egui::Vec2>,
    /// What `leaf` answered, which is not what `of` answers: no stated size
    /// and no floor applied. Asked twice a leaf a pass — once to see whether
    /// the content moved, once by taffy solving the node.
    leaves: FxHashMap<usize, egui::Vec2>,
    /// What a wrapping leaf answered at one width, keyed by both: taffy asks
    /// the same block at several widths while it settles a row.
    wraps: FxHashMap<(usize, u32), egui::Vec2>,
    /// Each widget's theme, by the base it was resolved over.
    themes: FxHashMap<usize, (Rc<WidgetTheme>, Rc<WidgetTheme>)>,
}

/// Text as it was shaped: its box, and how far under its top the letters of
/// its first line stand.
#[derive(Clone, Copy, Default)]
struct Block {
    size: egui::Vec2,
    baseline: f32,
}

/// A button's whole box, and the face in the middle of it: how tall the face
/// is, its caption, and how far under the face's top the caption starts.
struct ButtonBox {
    size: egui::Vec2,
    face: f32,
    caption: Block,
    caption_top: f32,
}

impl<'a> Measure<'a> {
    pub(crate) fn new(eng: &'a Engine, arena: &'a [Placed], ui: &egui::Ui) -> Self {
        Self::with(eng, arena, Brush::of(ui), ui.spacing().button_padding * 2.0)
    }

    /// A measure with no `Ui`, between passes: text is laid out through
    /// `painter`, and `padding` is what egui puts round a button's text.
    pub(crate) fn with(
        eng: &'a Engine,
        arena: &'a [Placed],
        painter: Brush,
        padding: egui::Vec2,
    ) -> Self {
        Self {
            eng,
            arena,
            painter,
            padding,
            seen: FxHashMap::default(),
            leaves: FxHashMap::default(),
            wraps: FxHashMap::default(),
            themes: FxHashMap::default(),
        }
    }

    /// [`crate::widget::arena::theme_at`], each ancestor resolved once a measure.
    fn theme_at(&mut self, index: usize, base: &Rc<WidgetTheme>) -> Rc<WidgetTheme> {
        if let Some((from, theme)) = self.themes.get(&index)
            && Rc::ptr_eq(from, base)
        {
            return Rc::clone(theme);
        }
        let inherited = match self.arena[index].parent {
            Some(parent) => self.theme_at(parent, base),
            None => Rc::clone(base),
        };
        let above = crate::widget::arena::theme_above(self.eng, self.arena, index, &inherited);
        let theme = theme_of(self.eng, &self.arena[index].widget.theme, &above);
        self.themes
            .insert(index, (Rc::clone(base), Rc::clone(&theme)));
        theme
    }

    /// What one leaf's content asks for, with no recursion into children:
    /// what the layout tree calls back for, since it owns every container
    /// itself. Its box less what taffy keeps inside its edge, which taffy adds
    /// back, so the padding is counted once.
    pub(crate) fn leaf(&mut self, index: usize, theme: &Rc<WidgetTheme>) -> egui::Vec2 {
        if let Some(size) = self.leaves.get(&index) {
            return *size;
        }
        if !self.arena[index].visible {
            return egui::Vec2::ZERO;
        }
        // The whole chain, not this widget's own `theme`: a measure caches the
        // look it resolves, and a solve that starts below the node carrying
        // the theme would cache one dressed by no theme at all.
        let theme = self.theme_at(index, theme);
        let whole = self.natural(index, &theme);
        let size = (whole - self.inset(index, &theme)).max(egui::Vec2::ZERO);
        self.leaves.insert(index, size);
        size
    }

    /// What taffy keeps clear inside a node's edge, across and down: its
    /// padding, its `border`, and a scroll's bar.
    fn inset(&self, index: usize, theme: &Rc<WidgetTheme>) -> egui::Vec2 {
        let widget = &self.arena[index].widget;
        let bar = if widget.layout.overflow == crate::vocabulary::words::overflow::SCROLL {
            widget.layout.scrollbar_width.get()
        } else {
            0.0
        };
        self.pad(index, theme).taken() + egui::Vec2::splat(bar)
    }

    /// The padding and border the widget at `index` keeps inside its edge.
    fn pad(&self, index: usize, theme: &Rc<WidgetTheme>) -> crate::widget::arrange::Pad {
        let look = crate::widget::arena::look_of(self.arena, index, theme);
        padding_of(&self.arena[index].widget, &look.style)
    }

    /// The smallest box `index` can be drawn in, in design pixels.
    ///
    /// Zero on an axis nothing can answer for: a `draw` node is a script's to
    /// fill, and a `scroll` exists to be smaller than what is in it. Zero
    /// for a hidden widget, whatever it or its role states, as taffy gives
    /// it no box.
    pub(crate) fn of(&mut self, index: usize, theme: &Rc<WidgetTheme>) -> egui::Vec2 {
        if let Some(size) = self.seen.get(&index) {
            return *size;
        }
        // Guard against a cycle before recursing: a scene is a tree, but the
        // arena is built from one and a bad one should not hang the frame.
        self.seen.insert(index, egui::Vec2::ZERO);
        let widget = &self.arena[index].widget;
        if !self.arena[index].visible {
            return egui::Vec2::ZERO;
        }
        let theme = self.theme_at(index, theme);
        let size = self.natural(index, &theme);
        // What the node states, else its role: the size taffy gives it, so a
        // kind that measures its children (a stack) agrees with the layout.
        let look = crate::widget::arena::look_of(self.arena, index, &theme);
        let stated = crate::widget::arrange::size_of(widget, &look.style);
        let bounds = crate::widget::arrange::bounds_of(widget, &look.style);
        let size = crate::widget::arrange::held_within(
            vec2(
                if stated.x > 0.0 { stated.x } else { size.x },
                if stated.y > 0.0 { stated.y } else { size.y },
            ),
            bounds,
        );
        self.seen.insert(index, size);
        size
    }

    /// The greatest box the widget at `index` takes: its own, else its role's,
    /// under `theme`, the one in force at it.
    fn most(&self, index: usize, theme: &Rc<WidgetTheme>) -> egui::Vec2 {
        let look = crate::widget::arena::look_of(self.arena, index, theme);
        crate::widget::arrange::bounds_of(&self.arena[index].widget, &look.style).1
    }

    /// The widget's whole box: its content, and the padding round it.
    fn natural(&mut self, index: usize, theme: &Rc<WidgetTheme>) -> egui::Vec2 {
        let widget = &self.arena[index].widget;
        let bare = self.arena[index].children.is_empty();
        match widget.kind.as_str() {
            // These measure their own padding: a caption's floor, a title bar
            // or a header sits inside it.
            w::BUTTON => self.button(index, widget, theme),
            w::MENU if !bare => self.button(index, widget, theme),
            w::TEXT_FIELD | w::TEXT_AREA => self.field(index, theme),
            w::CODE => self.code(index, theme),
            w::SLIDER => crate::widget::numbers::slider_size(self.painter.ctx(), widget),
            w::CHECKBOX | w::DROPDOWN | w::SWITCH | w::COLOR_PICKER | w::MENU => {
                self.control(index, theme)
            }
            w::NUMBER_FIELD => {
                let look = crate::widget::arena::look_of(self.arena, index, theme);
                crate::widget::numbers::number_size(self.painter.ctx(), widget, &look.font)
            }
            w::FOLD => self.fold(index, theme),
            w::STACK => self.stack(index, theme),
            // A canvas: the box it is given, whatever it holds.
            w::GRAPH => self.pad(index, theme).taken(),
            w::GRID => self.grid(index, theme),
            w::ROW if widget.layout.wrap_children == w::wrapping::WRAP => self.flow(index, theme),
            w::WINDOW => self.window(index, theme),
            kind if lays_out(kind) && !matches!(kind, w::SCROLL | w::TABS | w::MENU) => {
                self.container(index, theme)
            }
            _ => self.content(index, theme) + self.pad(index, theme).taken(),
        }
    }

    /// What a kind that draws inside its padding needs, without it.
    fn content(&mut self, index: usize, theme: &Rc<WidgetTheme>) -> egui::Vec2 {
        let widget = &self.arena[index].widget;
        match widget.kind.as_str() {
            // A scroll clips: what it holds up to a cap, across the one way
            // it scrolls, else nothing (CSS's `overflow: auto`).
            w::SCROLL => self.capped(index, theme),
            // A picture with a `fit` is sized by the box it is given, so it
            // measures only what it states: Godot's expand modes.
            w::IMAGE if !widget.fit.is_empty() => vec2(widget.width, widget.height),
            // A picture knows its own size, so a row can divide by it.
            // A picture that will not load is the `alt_text` drawn instead.
            w::IMAGE => crate::images::texture_of(self.eng, self.painter.ctx(), &widget.source)
                .map_or_else(
                    |_| self.alt_text(index, widget, theme),
                    |texture| {
                        let native = crate::images::native_size(self.eng, &widget.source, &texture);
                        let (_, drawn) = crate::images::region_uv(native, widget.egui.region);
                        crate::widget::picture::image_size(vec2(widget.width, widget.height), drawn)
                    },
                ),
            w::TABS => {
                let strip = self.strip(index, theme);
                let pages = self.widest_child(index, theme);
                let gap = self.gap(index, theme).y;
                vec2(strip.x.max(pages.x), strip.y + gap + pages.y)
            }
            // As tall as a line of the face it draws in, so a caption on the
            // bar is not cut: the theme's size where the widget states none.
            w::PROGRESS_BAR => {
                let line = self.line(index, theme);
                let caption = self.text(index, widget, theme).x + self.padding.x;
                vec2(caption.max(160.0), line + self.padding.y)
            }
            w::SPINNER => {
                let look = crate::widget::arena::look_of(self.arena, index, theme);
                egui::Vec2::splat(crate::widget::sizing::spinner_side(&look.style, widget))
            }
            w::SEPARATOR => {
                let spacing = widget.egui.spacing;
                egui::Vec2::splat(if spacing >= 0.0 { spacing } else { 6.0 })
            }
            // A menu of strings is egui's own button, measured by its caption;
            // one whose rows are nodes is drawn as a button, and measured as one.
            _ => self.text(index, widget, theme),
        }
    }

    /// A field's box as its draw sizes it: its text's room, its affixes and
    /// its margin, from [`crate::widget::field::Face::natural`].
    fn field(&self, index: usize, theme: &Rc<WidgetTheme>) -> egui::Vec2 {
        let placed = &self.arena[index];
        let look = crate::widget::arena::look_of(self.arena, index, theme);
        let ctx = self.painter.ctx().clone();
        crate::widget::field::Face {
            eng: self.eng,
            ctx: &ctx,
            widget: &placed.widget,
            project: placed.project,
            font: &look.font,
            style: &look.style,
        }
        .natural(placed.widget.kind == w::TEXT_AREA)
    }

    /// A control egui lays out the way its draw does, padding and all: a
    /// checkbox, a switch, a dropdown, a menu of strings, a colour picker.
    fn control(&self, index: usize, theme: &Rc<WidgetTheme>) -> egui::Vec2 {
        let placed = &self.arena[index];
        let widget = &placed.widget;
        let ctx = self.painter.ctx().clone();
        let style = ctx.global_style();
        let look = crate::widget::arena::look_of(self.arena, index, theme);
        let slant = crate::widget::theme::slanted(&look.style, (widget, look.project));
        let face = (&look.font, look.ink, slant);
        let caption = crate::widget::text::shown_caption(self.eng, widget, &look.style, theme);
        match widget.kind.as_str() {
            w::CHECKBOX | w::SWITCH => {
                let text = (!caption.is_empty()).then(|| {
                    let label = crate::widget::theme::rich(
                        &caption,
                        face.0,
                        face.1,
                        slant,
                        &widget.text_look,
                    );
                    crate::widget::sizing::control_galley(&ctx, &style, label).size()
                });
                let metrics = crate::widget::sizing::Metrics::boxed(&look.style, &style.spacing);
                if widget.kind == w::SWITCH {
                    crate::widget::sizing::switch_size(&look.style, metrics.gap, text)
                } else {
                    crate::widget::sizing::tick_box_size(&metrics, text)
                }
            }
            w::DROPDOWN => {
                let metrics = crate::widget::sizing::Metrics::of(&look.style, &style.spacing);
                crate::widget::sizing::dropdown_size(&ctx, &style, widget, face, &metrics)
            }
            w::MENU => crate::widget::sizing::menu_size(&ctx, &style, widget, &caption, face),
            _ if !widget.egui.inline => style.spacing.interact_size,
            _ => {
                // egui's open picker, laid out in a pass that paints and
                // senses nothing.
                let mut ui = egui::Ui::new(
                    ctx.clone(),
                    egui::Id::unique(("balaur-measure", placed.entity)),
                    egui::UiBuilder::new()
                        .layer_id(egui::LayerId::background())
                        .max_rect(ctx.viewport_rect())
                        .sizing_pass()
                        .invisible(),
                );
                let mut color = crate::widget::node::rgba_color(widget.color);
                let alpha = crate::widget::sizing::alpha_of(widget);
                egui::color_picker::color_picker_color32(&mut ui, &mut color, alpha);
                ui.min_rect().size()
            }
        }
    }

    /// A `code` node's box: its gutter and its lines, laid out as the draw
    /// lays them out.
    fn code(&self, index: usize, theme: &Rc<WidgetTheme>) -> egui::Vec2 {
        let placed = &self.arena[index];
        let look = crate::widget::code::CodeLook {
            widget: &placed.widget,
            theme,
            project: placed.project,
        };
        crate::widget::code::natural(self.eng, self.painter.ctx(), placed.entity, &look)
    }

    /// A window: its title bar over its children, or the bar alone while it
    /// is folded or holds none, inside its padding; nothing while it is shut.
    fn window(&mut self, index: usize, theme: &Rc<WidgetTheme>) -> egui::Vec2 {
        let widget = &self.arena[index].widget;
        if !widget.open {
            return egui::Vec2::ZERO;
        }
        let bar = self.title_bar(index, theme);
        let folded = crate::widget::window::folded(self.arena[index].entity, widget);
        if folded || self.arena[index].children.is_empty() {
            return bar + self.pad(index, theme).taken();
        }
        let body = self.container(index, theme);
        vec2(body.x.max(bar.x), body.y)
    }

    /// A fold: its header, the arrow a square as tall as the caption's line
    /// and the title bar children beside it, then what it shows while open.
    fn fold(&mut self, index: usize, theme: &Rc<WidgetTheme>) -> egui::Vec2 {
        let arena = self.arena;
        let widget = &arena[index].widget;
        let look = crate::widget::arena::look_of(arena, index, theme);
        // The header's arithmetic: the arrow a square of the face's size, the
        // caption in egui's layout of it, each part a gap after the last.
        let spacing = self.painter.ctx().global_style().spacing.item_spacing;
        let gap = spacing.x;
        let mark = look.font.size;
        let title = caption(self.eng, widget);
        let (words, line) = if title.is_empty() {
            (0.0, mark)
        } else {
            let slant = crate::widget::theme::slanted(&look.style, (widget, look.project));
            let galley = crate::widget::theme::galley(&self.painter, &title, &look.font, slant);
            (galley.size().x + gap, galley.size().y.max(mark))
        };
        let mut head = vec2(mark + gap + words, line);
        for child in &arena[index].children {
            if crate::widget::kinds::in_title_bar(arena, index, *child) {
                let size = self.of(*child, theme);
                head = vec2(head.x + size.x + gap, head.y.max(size.y));
            }
        }
        let head = head + padding_of(widget, &look.style).taken();
        if !widget.open {
            return head;
        }
        let frame = look.style.body.as_deref().map_or(egui::Vec2::ZERO, |body| {
            crate::widget::arrange::style_padding(body, egui::Vec2::ZERO).taken()
        });
        // The fold's own padding is its header's; what it shows sits in the
        // body's frame alone.
        let body = self.inner(index, theme) + frame;
        vec2(head.x.max(body.x), head.y + spacing.y + body.y)
    }

    /// A row or column: its children end to end along its axis, the widest
    /// across, plus the gaps between them and its own padding.
    /// A scroll's content under its `max_width` and `max_height`: what it
    /// holds, up to the cap less its padding (the cap is its whole box's, as
    /// CSS's on a border box), and on an axis it does not cap all it holds;
    /// nothing with no cap at all. Kept for the pass ([`CAPPED`]).
    fn capped(&mut self, index: usize, theme: &Rc<WidgetTheme>) -> egui::Vec2 {
        let widget = &self.arena[index].widget;
        let cap = self.most(index, theme);
        if cap.x <= 0.0 && cap.y <= 0.0 {
            // Uncapped, nothing along the way it scrolls and what it holds
            // across the other: a row that slides sideways is as tall as its
            // content, as CSS's `overflow-x: auto` box is.
            let (sideways, downwards) = crate::widget::taffy::scroll_axes(&widget.axis);
            if sideways == downwards {
                return egui::Vec2::ZERO;
            }
            let held = self.inner(index, theme);
            return vec2(
                if sideways { 0.0 } else { held.x },
                if downwards { 0.0 } else { held.y },
            );
        }
        let pass = self.painter.ctx().cumulative_pass_nr();
        let key = self.arena[index].entity.to_bits().get();
        let kept = CAPPED.with(|held| {
            let held = held.borrow();
            if held.0 == pass {
                held.1.get(&key).copied()
            } else {
                None
            }
        });
        if let Some(size) = kept {
            return size;
        }
        let held = self.inner(index, theme);
        let room = (cap - self.pad(index, theme).taken()).max(egui::Vec2::ZERO);
        let size = vec2(
            if cap.x > 0.0 {
                held.x.min(room.x)
            } else {
                held.x
            },
            if cap.y > 0.0 {
                held.y.min(room.y)
            } else {
                held.y
            },
        );
        CAPPED.with(|held| {
            let mut held = held.borrow_mut();
            if held.0 != pass {
                *held = (pass, FxHashMap::default());
            }
            held.1.insert(key, size);
        });
        size
    }

    /// A scroll capped down, at the width the layout settled on: its rows'
    /// wrapping text broken to that width, as the column it lays them in
    /// does, up to the cap. Its content box, as [`Measure::wrapped`] answers.
    fn capped_at(&mut self, index: usize, width: f32, theme: &Rc<WidgetTheme>) -> egui::Vec2 {
        let arena = self.arena;
        let theme = self.theme_at(index, theme);
        let inset = self.inset(index, &theme);
        let room = (width - inset.x).max(1.0);
        let mut down = 0.0f32;
        let mut drawn = 0usize;
        for &child in &arena[index].children {
            let whole = self.of(child, &theme);
            if whole == egui::Vec2::ZERO {
                continue;
            }
            let tall = self
                .wrapped(child, room, &theme)
                .map_or(whole.y, |size| size.y + self.inset(child, &theme).y);
            down += tall;
            drawn += 1;
        }
        down += self.gap(index, &theme).y * (drawn.saturating_sub(1) as f32);
        let most = self.most(index, &theme).y - self.pad(index, &theme).taken().y;
        vec2(room, down.min(most.max(0.0)))
    }

    fn container(&mut self, index: usize, theme: &Rc<WidgetTheme>) -> egui::Vec2 {
        self.inner(index, theme) + self.pad(index, theme).taken()
    }

    /// The same without the padding.
    fn inner(&mut self, index: usize, theme: &Rc<WidgetTheme>) -> egui::Vec2 {
        let placed = &self.arena[index];
        let widget = &placed.widget;
        let row = widget.kind == w::ROW;
        let children = &placed.children;
        let caption = if widget.kind == w::PANEL {
            let text = self.text(index, widget, theme);
            vec2(text.x, self.band(index, theme))
        } else if widget.kind == w::WINDOW {
            vec2(0.0, self.band(index, theme))
        } else {
            egui::Vec2::ZERO
        };
        let gap = self.gap(index, theme);
        let gap = if row { gap.x } else { gap.y };
        let mut along = 0.0f32;
        let mut across: f32 = 0.0;
        let mut drawn = 0usize;
        for child in children {
            if crate::widget::kinds::in_title_bar(self.arena, index, *child) {
                continue;
            }
            let size = self.of(*child, theme);
            if size == egui::Vec2::ZERO {
                continue;
            }
            let (a, c) = if row {
                (size.x, size.y)
            } else {
                (size.y, size.x)
            };
            along += a;
            across = across.max(c);
            drawn += 1;
        }
        along += gap * (drawn.saturating_sub(1) as f32);
        if row {
            vec2(along + caption.x, across.max(caption.y))
        } else {
            // A panel's caption sits above its children, so it adds a row.
            vec2(across.max(caption.x), along + caption.y)
        }
    }

    /// A stack: its biggest child on each axis, plus its own padding, since
    /// every child is laid over the same box.
    fn stack(&mut self, index: usize, theme: &Rc<WidgetTheme>) -> egui::Vec2 {
        let arena = self.arena;
        let placed = &arena[index];
        let widget = &placed.widget;
        let children = &placed.children;
        let mut want = egui::Vec2::ZERO;
        for child in children {
            want = want.max(self.of(*child, theme));
        }
        let pad = padding_of(
            widget,
            &crate::widget::arena::look_of(arena, index, theme).style,
        );
        want + pad.taken()
    }

    /// A grid, estimated for a kind that measures it rather than solving it:
    /// the biggest child's cell, tiled as many wide as `grid_columns` names.
    /// Tracks stated in pixels (`repeat(15, 24)`) are what it is across
    /// them, whatever it holds: squares with no size of their own.
    fn grid(&mut self, index: usize, theme: &Rc<WidgetTheme>) -> egui::Vec2 {
        let arena = self.arena;
        let placed = &arena[index];
        let widget = &placed.widget;
        let children = &placed.children;
        let columns = match crate::widget::grid::track_count(&widget.layout.grid_columns) {
            0 => 2,
            named => named,
        };
        let gap = self.gap(index, theme);
        let run = |tracks: Vec<f32>, gap: f32| {
            tracks.iter().sum::<f32>() + gap * (tracks.len() as f32 - 1.0)
        };
        let stated = (
            crate::widget::grid::fixed_tracks(&widget.layout.grid_columns).map(|t| run(t, gap.x)),
            crate::widget::grid::fixed_tracks(&widget.layout.grid_rows).map(|t| run(t, gap.y)),
        );
        let mut cell = egui::Vec2::ZERO;
        let mut count = 0usize;
        for child in children {
            let size = self.of(*child, theme);
            if size == egui::Vec2::ZERO {
                continue;
            }
            cell = cell.max(size);
            count += 1;
        }
        if count == 0 && (stated.0.is_none() || stated.1.is_none()) {
            return egui::Vec2::ZERO;
        }
        let rows = count.div_ceil(columns);
        let across = columns.min(count);
        let inner = vec2(
            stated
                .0
                .unwrap_or(across as f32 * cell.x + gap.x * (across as f32 - 1.0)),
            stated
                .1
                .unwrap_or(rows as f32 * cell.y + gap.y * (rows as f32 - 1.0)),
        );
        let pad = padding_of(
            widget,
            &crate::widget::arena::look_of(arena, index, theme).style,
        );
        inner + pad.taken()
    }

    /// A row that wraps: its children on one line, or wrapped to a stated width.
    fn flow(&mut self, index: usize, theme: &Rc<WidgetTheme>) -> egui::Vec2 {
        let arena = self.arena;
        let placed = &arena[index];
        let widget = &placed.widget;
        let children = &placed.children;
        let gap = self.gap(index, theme);
        let pad = padding_of(
            widget,
            &crate::widget::arena::look_of(arena, index, theme).style,
        );
        let limit = if widget.width > 0.0 {
            widget.width - pad.taken().x
        } else {
            f32::INFINITY
        };
        let mut cursor = egui::Vec2::ZERO;
        let mut line = 0.0f32;
        let mut extent = egui::Vec2::ZERO;
        for child in children {
            let size = self.of(*child, theme);
            if size == egui::Vec2::ZERO {
                continue;
            }
            if cursor.x > 0.0 && cursor.x + size.x > limit {
                cursor = vec2(0.0, cursor.y + line + gap.y);
                line = 0.0;
            }
            extent = extent.max(cursor + size);
            cursor.x += size.x + gap.x;
            line = line.max(size.y);
        }
        if extent == egui::Vec2::ZERO {
            return extent;
        }
        extent + pad.taken()
    }

    /// A tab's strip: every page's label side by side, as buttons.
    fn strip(&mut self, index: usize, theme: &Rc<WidgetTheme>) -> egui::Vec2 {
        let arena = self.arena;
        let placed = &arena[index];
        let widget = &placed.widget;
        let gap = self.gap(index, theme).x.max(4.0);
        let padding = self.padding;
        let mut width = 0.0f32;
        let mut height: f32 = 0.0;
        for (slot, child) in placed.children.iter().enumerate() {
            let page = &self.arena[*child];
            let label = if page.widget.text.is_empty() {
                page.name.as_str()
            } else {
                page.widget.text.as_str()
            };
            let size = self.galley(*child, label, widget, theme) + padding;
            width += size.x + if slot > 0 { gap } else { 0.0 };
            height = height.max(size.y);
        }
        vec2(width, height)
    }

    /// The biggest page, so a tab does not resize as it is clicked through.
    fn widest_child(&mut self, index: usize, theme: &Rc<WidgetTheme>) -> egui::Vec2 {
        let arena = self.arena;
        let mut size = egui::Vec2::ZERO;
        for child in &arena[index].children {
            size = size.max(self.of(*child, theme));
        }
        size
    }

    /// A button's box: the icon, the caption, its padding, and the floor its
    /// role carries. The same arithmetic the draw does, or a strip of buttons
    /// is handed less room than it paints into.
    fn button(&self, index: usize, widget: &Widget, theme: &Rc<WidgetTheme>) -> egui::Vec2 {
        self.button_in(index, widget, theme, 0.0).size
    }

    /// The same box at a `width` the layout settled on, padding included,
    /// where a `wrap` caption breaks into more lines; zero is no width, the
    /// caption on one line.
    fn button_in(
        &self,
        index: usize,
        widget: &Widget,
        theme: &Rc<WidgetTheme>,
        width: f32,
    ) -> ButtonBox {
        let look = crate::widget::arena::look_of(self.arena, index, theme);
        let (style, font) = (&look.style, look.font.clone());
        let pad = padding_of(widget, style).taken();
        // The width inside the padding, which an icon's share is of: none
        // where no width settled.
        let inside = (width - pad.x).max(0.0);
        let icon = crate::widget::text::icon_px(widget, style, font.size, inside);
        let mut block = self.block(index, widget, theme);
        let spinner = widget.loading.then(|| egui::Vec2::splat(icon));
        let icons = crate::widget::icons::Icons::of(self.eng, &look);
        let mark =
            (!widget.loading && !widget.icon.is_empty() && crate::widget::text::shows_icon(style))
                .then(|| icons.glyph(&widget.icon))
                .flatten()
                .map_or(spinner.unwrap_or(egui::Vec2::ZERO), |glyph| {
                    let face = egui::FontId::new(icon, look.icon.clone());
                    self.painter
                        .line_of(glyph, face, egui::Color32::WHITE)
                        .size()
                });
        let pic = self.picture(widget, style, icon);
        // The trailing part worn as a chip, else a glyph in the icon font,
        // else trailing text.
        let chip = crate::widget::button::chip_of(&self.painter, &icons, theme, &look, widget);
        let tail_glyph = (chip.is_none() && !widget.trailing_icon.is_empty())
            .then(|| icons.glyph(&widget.trailing_icon))
            .flatten();
        let tail_mark = tail_glyph.is_some() || chip.is_some();
        let tail = if let Some(chip) = &chip {
            chip.size
        } else if let Some(glyph) = tail_glyph {
            let face = egui::FontId::new(icon, look.icon.clone());
            self.painter
                .line_of(glyph, face, egui::Color32::WHITE)
                .size()
        } else if widget.trailing.is_empty() {
            egui::Vec2::ZERO
        } else {
            self.painter
                .line_of(
                    widget.trailing.to_string(),
                    font.clone(),
                    egui::Color32::WHITE,
                )
                .size()
        };
        // The draw's arithmetic: a gap between each pair of parts that are
        // there, and before the trailing part its own.
        let gap = crate::widget::button::gap_of(widget, style, font.size);
        let tail_gap = crate::widget::button::tail_gap_of(tail.x, tail_mark, gap, font.size);
        if block.size.x > 0.0 {
            let before = [pic.x, mark.x].iter().filter(|w| **w > 0.0).count() as f32;
            // Stacked, the caption has the whole width under the icon.
            let taken = if style.stacked() {
                0.0
            } else {
                pic.x + mark.x + gap * before + tail_gap + tail.x
            };
            if let Some(room) =
                crate::widget::text::caption_room((widget, style), block.size.x, inside, taken)
            {
                let caption = crate::widget::text::shown_caption(self.eng, widget, style, theme);
                block = self.caption_in(index, &caption, widget, theme, room);
            }
        }
        let text = block.size;
        let parts = [pic.x, mark.x, text.x].iter().filter(|w| **w > 0.0).count();
        let between = gap * parts.saturating_sub(1) as f32;
        let lead = if parts == 0 { 0.0 } else { tail_gap };
        let floor = vec2(style.width.unwrap_or(0.0), style.height.unwrap_or(0.0));
        let face = if style.stacked() {
            let under = chip.as_ref().map_or(egui::Vec2::ZERO, |chip| chip.size);
            crate::widget::button::stacked_size(&[pic, mark, text, under], gap)
        } else {
            vec2(
                pic.x + mark.x + text.x + between + lead + tail.x,
                pic.y.max(mark.y).max(text.y).max(tail.y),
            )
        };
        let caption_top = if style.stacked() {
            let over = [pic, mark].into_iter().filter(|part| part.x > 0.0);
            over.map(|part| part.y + gap).sum()
        } else {
            (face.y - text.y) / 2.0
        };
        let boxed = |size| ButtonBox {
            size,
            face: face.y,
            caption: block,
            caption_top,
        };
        let sized = (face + pad).max(floor);
        // One glyph and nothing else is square, as a toolbar's buttons are:
        // the side padding is a caption's air, so the box is as wide as it is
        // tall, unless the role states a width or the glyph is wider still.
        let one_glyph = mark.x > 0.0 && text.x <= 0.0 && pic.x <= 0.0 && tail.x <= 0.0;
        if one_glyph && style.width.is_none() {
            return boxed(egui::Vec2::splat(sized.y.max(mark.x)));
        }
        boxed(sized)
    }

    /// A button's picture at its icon's size (`icon_size` or its share,
    /// else the caption's height), with the disc a role may put under it.
    fn picture(
        &self,
        widget: &Widget,
        style: &crate::widget::theme::Style,
        line: f32,
    ) -> egui::Vec2 {
        if widget.source.is_empty() {
            return egui::Vec2::ZERO;
        }
        let Ok(texture) = crate::images::texture_of(self.eng, self.painter.ctx(), &widget.source)
        else {
            return egui::Vec2::ZERO;
        };
        let native = crate::images::native_size(self.eng, &widget.source, &texture);
        let aspect = if native.y > 0.0 {
            native.x / native.y
        } else {
            1.0
        };
        let plate = if style.plate.is_some() { 4.0 } else { 0.0 };
        vec2(line * aspect + plate, line + plate)
    }

    /// An image's `alt_text`, in the face its draw puts it in.
    fn alt_text(&self, index: usize, widget: &Widget, theme: &Rc<WidgetTheme>) -> egui::Vec2 {
        if widget.egui.alt_text.is_empty() {
            return egui::Vec2::ZERO;
        }
        let look = crate::widget::arena::look_of(self.arena, index, theme);
        self.painter
            .line_of(
                widget.egui.alt_text.to_string(),
                look.font.clone(),
                egui::Color32::WHITE,
            )
            .size()
    }

    /// A container's gap, across and down, as its theme resolves it.
    fn gap(&self, index: usize, theme: &Rc<WidgetTheme>) -> egui::Vec2 {
        let look = crate::widget::arena::look_of(self.arena, index, theme);
        crate::widget::arrange::gap_of(&self.arena[index].widget, &look.style)
    }

    /// How tall a line of the widget's face is.
    fn line(&self, index: usize, theme: &Rc<WidgetTheme>) -> f32 {
        let look = crate::widget::arena::look_of(self.arena, index, theme);
        self.painter
            .ctx()
            .fonts_mut(|fonts| fonts.row_height(&look.font))
    }

    /// A window's title bar: its arrow where it folds, its title, and its
    /// cross, one line of its face tall with a button's air above and below.
    /// The draw lays the bar out from this, so the two cannot disagree.
    pub(crate) fn title_bar(&self, index: usize, theme: &Rc<WidgetTheme>) -> egui::Vec2 {
        let widget = &self.arena[index].widget;
        if !widget.header {
            return egui::Vec2::ZERO;
        }
        let look = crate::widget::arena::look_of(self.arena, index, theme);
        let line = self
            .painter
            .ctx()
            .fonts_mut(|fonts| fonts.row_height(&look.font));
        let title = caption(self.eng, widget);
        let slant = crate::widget::theme::slanted(&look.style, (widget, look.project));
        let words = crate::widget::theme::galley(&self.painter, &title, &look.font, slant).size();
        let marks = [widget.egui.collapsible, widget.egui.closable]
            .iter()
            .filter(|on| **on)
            .count() as f32;
        // The arrow and the cross each take a square as tall as the bar.
        let tall = line.max(words.y) + self.padding.y;
        vec2(words.x + marks * tall, tall)
    }

    /// How wide what a container draws above its children is, edges
    /// included: a panel's caption in its padding, a window's title bar
    /// across it. Its children may be narrower; it is not.
    pub(crate) fn heading(&mut self, index: usize, theme: &Rc<WidgetTheme>) -> f32 {
        let widget = &self.arena[index].widget;
        match widget.kind.as_str() {
            w::PANEL => {
                let title = caption(self.eng, widget);
                if title.is_empty() {
                    return 0.0;
                }
                let look = crate::widget::arena::look_of(self.arena, index, theme);
                let slant = crate::widget::theme::slanted(&look.style, (widget, look.project));
                let words = crate::widget::theme::galley(&self.painter, &title, &look.font, slant);
                words.size().x + self.pad(index, theme).taken().x
            }
            w::WINDOW if widget.header => self.title_bar(index, theme).x,
            _ => 0.0,
        }
    }

    /// What a container keeps clear above its children for what it draws
    /// there itself, gap included: a panel's caption, a window's title bar.
    pub(crate) fn band(&mut self, index: usize, theme: &Rc<WidgetTheme>) -> f32 {
        let widget = &self.arena[index].widget;
        let gap = self.gap(index, theme).y;
        match widget.kind.as_str() {
            w::PANEL => {
                let title = caption(self.eng, widget);
                if title.is_empty() {
                    return 0.0;
                }
                let look = crate::widget::arena::look_of(self.arena, index, theme);
                let slant = crate::widget::theme::slanted(&look.style, (widget, look.project));
                crate::widget::theme::galley(&self.painter, &title, &look.font, slant)
                    .size()
                    .y
                    + gap
            }
            w::WINDOW if widget.header => self.title_bar(index, theme).y + gap,
            _ => 0.0,
        }
    }

    /// How much narrower the row at `index` can get by cutting the captions
    /// that `truncate` in it and in the rows it holds, each left some three
    /// letters and its ellipsis: twice its line's height.
    pub(crate) fn cuttable(&mut self, index: usize, theme: &Rc<WidgetTheme>) -> f32 {
        let arena = self.arena;
        if arena[index].widget.kind != w::ROW {
            return 0.0;
        }
        let mut total = 0.0;
        for &child in &arena[index].children {
            let widget = &arena[child].widget;
            let at = self.theme_at(child, theme);
            let look = crate::widget::arena::look_of(arena, child, &at);
            if !arena[child].visible {
                continue;
            }
            if widget.kind == w::ROW {
                total += self.cuttable(child, &at);
            } else if crate::widget::text::cuts(widget, &look.style) {
                let caption = self.text(child, widget, &at);
                total += (caption.x - 2.0 * caption.y).max(0.0);
            }
        }
        total
    }

    /// How far under the top of its box, `size` large, the letters of the
    /// first line of the widget at `index` stand, where its draw puts them:
    /// `None` for one that draws no text of its own.
    pub(crate) fn baseline(
        &mut self,
        index: usize,
        size: egui::Vec2,
        theme: &Rc<WidgetTheme>,
    ) -> Option<f32> {
        let placed = &self.arena[index];
        let widget = &placed.widget;
        let in_button = match widget.kind.as_str() {
            w::LABEL => false,
            w::BUTTON => true,
            w::MENU if !placed.children.is_empty() => true,
            _ => return None,
        };
        if !placed.visible {
            return None;
        }
        let theme = self.theme_at(index, theme);
        let pad = self.pad(index, &theme);
        if in_button {
            let boxed = self.button_in(index, widget, &theme, size.x);
            let middle = pad.top + (size.y - pad.taken().y) / 2.0;
            let top = middle - boxed.face / 2.0 + boxed.caption_top;
            return (boxed.caption.size.x > 0.0).then_some(top + boxed.caption.baseline);
        }
        let look = crate::widget::arena::look_of(self.arena, index, &theme);
        let caption = crate::widget::text::shown_caption(self.eng, widget, &look.style, &theme);
        let room = (size.x - pad.taken().x).max(1.0) + crate::widget::text::SLACK;
        let room = widget.wrap.then_some(room);
        (!caption.is_empty()).then(|| {
            pad.top
                + self
                    .galley_in(index, &caption, widget, &theme, room)
                    .baseline
        })
    }

    fn text(&self, index: usize, widget: &Widget, theme: &Rc<WidgetTheme>) -> egui::Vec2 {
        self.block(index, widget, theme).size
    }

    /// The widget's caption on one line; nothing for one with none.
    fn block(&self, index: usize, widget: &Widget, theme: &Rc<WidgetTheme>) -> Block {
        let look = crate::widget::arena::look_of(self.arena, index, theme);
        let caption = crate::widget::text::shown_caption(self.eng, widget, &look.style, theme);
        if caption.is_empty() {
            return Block::default();
        }
        self.galley_in(index, &caption, widget, theme, None)
    }

    /// One line of text, unwrapped: what the widget needs to show it whole.
    /// Shaped once the fonts are up; egui's own layout stands in before.
    ///
    /// The face comes from the theme the same way the draw resolves it, or a
    /// row under a role would be measured at a size it never draws at.
    fn galley(
        &self,
        index: usize,
        text: &str,
        widget: &Widget,
        theme: &Rc<WidgetTheme>,
    ) -> egui::Vec2 {
        self.galley_in(index, text, widget, theme, None).size
    }

    /// The same line inside a box: `None` is no box, which is what everything
    /// but a wrapping block asks for.
    fn galley_in(
        &self,
        index: usize,
        text: &str,
        widget: &Widget,
        theme: &Rc<WidgetTheme>,
        width: Option<f32>,
    ) -> Block {
        let look = crate::widget::arena::look_of(self.arena, index, theme);
        let (style, font) = (&look.style, look.font.clone());
        if let Some(state) = balaur_text::state(self.eng) {
            let request = crate::widget::text::text_request(
                (widget, self.arena[index].project),
                text,
                width,
                &font,
                style,
            );
            return block_of(
                &state
                    .borrow_mut()
                    .shape_for_egui(self.painter.ctx(), &request),
            );
        }
        let size = match width {
            Some(width) => self
                .painter
                .wrapped(text.to_owned(), font, egui::Color32::WHITE, width)
                .size(),
            None => self
                .painter
                .line_of(text.to_owned(), font, egui::Color32::WHITE)
                .size(),
        };
        Block {
            size,
            baseline: size.y,
        }
    }

    /// A button's caption shaped in `room`, the way the draw shapes it.
    fn caption_in(
        &self,
        index: usize,
        text: &str,
        widget: &Widget,
        theme: &Rc<WidgetTheme>,
        room: f32,
    ) -> Block {
        let look = crate::widget::arena::look_of(self.arena, index, theme);
        let Some(state) = balaur_text::state(self.eng) else {
            return self.galley_in(index, text, widget, theme, Some(room));
        };
        let request = crate::widget::text::caption_request(
            (widget, self.arena[index].project),
            text,
            Some(room),
            &look.font,
            &look.style,
        );
        block_of(
            &state
                .borrow_mut()
                .shape_for_egui(self.painter.ctx(), &request),
        )
    }

    /// What a wrapping block's content needs in a box of `width`, padding
    /// included in the box and left out of the answer as [`Self::leaf`]
    /// leaves it out: `None` for anything that does not wrap. A scroll
    /// capped down wraps, as its rows do.
    pub(crate) fn wrapped(
        &mut self,
        index: usize,
        width: f32,
        theme: &Rc<WidgetTheme>,
    ) -> Option<egui::Vec2> {
        // Lifted off `self` so the cache below may be written: the arena
        // outlives the measure that borrows it.
        let arena = self.arena;
        let widget = &arena[index].widget;
        let kind = widget.kind.as_str();
        // A button may hold a part a share of its width sizes.
        let parted = !widget.icon.is_empty()
            || !widget.trailing_icon.is_empty()
            || !widget.source.is_empty()
            || widget.loading;
        let may = match kind {
            w::SCROLL => true,
            w::BUTTON => widget.wrap || (parted && widget.icon_size < 0.0),
            w::LABEL => widget.wrap,
            _ => false,
        };
        if !may || !arena[index].visible || width <= 0.0 {
            return None;
        }
        let key = (index, width.to_bits());
        if let Some(size) = self.wraps.get(&key) {
            return Some(*size);
        }
        let at = self.theme_at(index, theme);
        if kind == w::SCROLL && self.most(index, &at).y > 0.0 {
            let size = self.capped_at(index, width, theme);
            self.wraps.insert(key, size);
            return Some(size);
        }
        // A button whose icon is a share of its width is as tall as that.
        let shares = kind == w::BUTTON
            && parted
            && crate::widget::text::icon_shared(
                widget,
                &crate::widget::arena::look_of(arena, index, &at).style,
            );
        if !(shares || (widget.wrap && matches!(kind, w::LABEL | w::BUTTON))) {
            return None;
        }
        let inset = self.inset(index, &at);
        let size = if kind == w::BUTTON {
            let boxed = self.button_in(index, widget, &at, width);
            vec2(width, boxed.size.y) - inset
        } else {
            let look = crate::widget::arena::look_of(arena, index, &at);
            let caption = crate::widget::text::shown_caption(self.eng, widget, &look.style, &at);
            if caption.is_empty() {
                return None;
            }
            // Broken only past the draw's `SLACK`, so the lines measured
            // are the lines drawn.
            self.galley_in(
                index,
                &caption,
                widget,
                &at,
                Some((width - inset.x).max(1.0) + crate::widget::text::SLACK),
            )
            .size
        };
        let size = size.max(egui::Vec2::ZERO);
        self.wraps.insert(key, size);
        Some(size)
    }
}

fn block_of(shaped: &balaur_text::Shaped) -> Block {
    Block {
        size: shaped.size,
        baseline: shaped.baseline,
    }
}
