//! What covers the edges of the surface a root draws on: a notch, a status
//! bar, a home bar, a Mac window's buttons over a see-through title bar. A
//! root keeps clear of it by its `safe_area`, a widget under a root that
//! does not by its `safe_padding`, and a `viewport` previewing a `device`
//! answers for that device rather than for the display.

use balaur_core::Engine;
use balaur_core::devices::{Chrome, Device};
use balaur_core::facts::DeviceFacts;
use egui::{Color32, CornerRadius, Rect, pos2, vec2};

use crate::widget::arena::Placed;
use crate::widget::arrange::Pad;
use crate::widget::node::Widget;
use crate::widget::paint;

/// What covers one surface's edges, in design pixels.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Cover {
    /// The surface the insets are measured in from: the display, or the
    /// `viewport` previewing a device.
    pub(crate) screen: Rect,
    /// Left, top, right and bottom covered by the device itself, the title
    /// bar apart.
    pub(crate) insets: [f32; 4],
    /// The see-through title bar: its height, then how far the window's
    /// buttons reach in from the left and from the right.
    pub(crate) titlebar: [f32; 3],
}

impl Cover {
    /// The display's, as the device facts say it.
    pub(crate) fn window(facts: &DeviceFacts) -> Self {
        let per_point = facts.ui_scale.max(f32::EPSILON);
        let [width, height] = facts.design_size();
        let mut insets = facts.safe_area.map(|edge| edge / per_point);
        let titlebar = facts.titlebar.map(|length| length / per_point);
        // The title bar's height is in the display's top inset too, for a
        // script reading one number; kept apart here, since a box can sit
        // beside its buttons rather than under them.
        if titlebar[0] > 0.0 && insets[1] <= titlebar[0] {
            insets[1] = 0.0;
        }
        Self {
            screen: Rect::from_min_size(egui::Pos2::ZERO, vec2(width, height)),
            insets,
            titlebar,
        }
    }

    /// `device`'s, on a `viewport` whose screen is `screen`: its lengths
    /// scaled as the screen is to the device's own, and its title bar the one
    /// the viewport names, else the window's.
    fn previewed(eng: &Engine, viewport: &Widget, device: &Device, screen: Rect) -> Self {
        let style = viewport
            .device_titlebar
            .unwrap_or_else(|| balaur_core::project::WindowSettings::of(eng).titlebar);
        let scale = scale_of(device, screen);
        Self {
            screen,
            insets: device
                .insets([screen.width(), screen.height()])
                .map(|inset| inset * scale),
            titlebar: device.titlebar(style).map(|length| length * scale),
        }
    }

    /// The cover of the surface `root` draws on, `area` being that surface:
    /// the device its `viewport` previews, else the display.
    pub(crate) fn of(
        eng: &Engine,
        placed: &[Placed],
        root: usize,
        facts: &DeviceFacts,
        area: Rect,
    ) -> Self {
        let viewport = placed[root].screen.map(|viewport| &placed[viewport].widget);
        match viewport.and_then(|widget| widget.device.map(|device| (widget, device))) {
            Some((widget, device)) => Self::previewed(eng, widget, device, area),
            None => Self::window(facts),
        }
    }

    /// Each edge as a root keeps it clear: the title bar's band in the top.
    fn kept(&self) -> [f32; 4] {
        let [left, top, right, bottom] = self.insets;
        [left, top.max(self.titlebar[0]), right, bottom]
    }

    /// `area` less what covers the `edges` it keeps clear.
    pub(crate) fn safe(&self, area: Rect, edges: [bool; 4]) -> Rect {
        let mut cover = self.kept();
        for (inset, keep) in cover.iter_mut().zip(edges) {
            if !keep {
                *inset = 0.0;
            }
        }
        // A display with no insets takes nothing off, whatever size it last reported.
        if cover.iter().all(|inset| *inset <= 0.0) {
            return area;
        }
        // A device that has not reported its size yet answers zero, and an
        // intersection with that is an empty root rather than an uninset one.
        if self.screen.width() <= 0.0 || self.screen.height() <= 0.0 {
            return area;
        }
        area.intersect(Pad::of(cover).inside(self.screen))
    }

    /// The padding a box at `rect` keeps clear of what covers it, on the
    /// screen's left, top, right and bottom, on the `edges` its
    /// `safe_padding` names: only what reaches the box where it stands.
    /// `spare` says how much wider than its content the box is without safe
    /// padding, a `fit` container in it counted at its last step with its
    /// captions cut, asked only under a title bar, `held` is the padding it
    /// has now and `own` the padding its look gives it. Under a title bar a
    /// box as tall as the bar keeps its content beside the window's buttons
    /// where it has that much to spare, and below the bar where it does
    /// not. The buttons' reach holds their margin already, so beside them
    /// the box's own padding is counted in it rather than added after it,
    /// as CSS's `max(padding, inset)`; what a notch or a bar covers is
    /// added to.
    pub(crate) fn padding(
        &self,
        rect: Rect,
        edges: [bool; 4],
        spare: impl FnOnce() -> f32,
        held: Pad,
        own: Pad,
    ) -> Pad {
        let screen = self.screen;
        let from = [
            rect.min.x - screen.min.x,
            rect.min.y - screen.min.y,
            screen.max.x - rect.max.x,
            screen.max.y - rect.max.y,
        ];
        let mut pad = [0.0; 4];
        for side in 0..4 {
            if edges[side] {
                pad[side] = (self.insets[side] - from[side]).max(0.0);
            }
        }
        let [band, left_reach, right_reach] = self.titlebar;
        if edges[1] && band > 0.0 && from[1] < band {
            let beside = [
                (left_reach - from[0] - own.left).max(0.0),
                (right_reach - from[2] - own.right).max(0.0),
            ];
            // Its height without the padding it holds now, or a box pushed
            // below the bar would be tall enough to go back beside it.
            let tall = rect.height() - held.top - held.bottom;
            if tall >= band && beside[0] + beside[1] <= spare() {
                pad[0] = pad[0].max(beside[0]);
                pad[2] = pad[2].max(beside[1]);
            } else {
                pad[1] = pad[1].max(band - from[1]);
            }
        }
        Pad::of(pad)
    }
}

/// The screen a viewport drawn at `drawn` holds: the box itself, or the
/// screen of the `device` it previews, held the way the box is, as large as
/// fits and in its middle; `None` while the box has no area.
pub(crate) fn screen_in(device: Option<&Device>, drawn: Rect) -> Option<Rect> {
    if drawn.width() <= 0.0 || drawn.height() <= 0.0 {
        return None;
    }
    Some(device.map_or(drawn, |device| {
        let size = held(device, drawn);
        crate::widget::picture::fitted(
            crate::vocabulary::words::CONTAIN,
            drawn,
            vec2(size[0], size[1]),
        )
    }))
}

/// The device's size held the way `rect` is: its long side across where
/// the rect is wider than tall.
fn held(device: &Device, rect: Rect) -> [f32; 2] {
    let [a, b] = device.size;
    let (short, long) = (a.min(b), a.max(b));
    if rect.width() > rect.height() {
        [long, short]
    } else {
        [short, long]
    }
}

/// How large a screen at `rect` is against the device's own.
fn scale_of(device: &Device, rect: Rect) -> f32 {
    let [width, _] = held(device, rect);
    rect.width() / width.max(1.0)
}

/// Draw what `device` puts over `cover`'s screen, held the way the screen
/// is and `s` times its own size: its island or camera hole, its home bar,
/// or a window's buttons over the title bar `cover` holds.
fn chrome(brush: &paint::Brush, device: &Device, cover: &Cover, s: f32, dark: bool) {
    let rect = cover.screen;
    let sideways = rect.width() > rect.height();
    let ink = if dark {
        Color32::from_white_alpha(220)
    } else {
        Color32::from_black_alpha(220)
    };
    let pill = |rect: Rect, colour: Color32| {
        brush.add(paint::filled(rect, CornerRadius::same(255), colour));
    };
    let home_bar = |width: f32, height: f32, below: f32| {
        pill(
            Rect::from_center_size(
                pos2(rect.center().x, rect.max.y - (below + height / 2.0) * s),
                vec2(width, height) * s,
            ),
            ink,
        );
    };
    match device.chrome {
        Chrome::Island => {
            let size = if sideways {
                vec2(37.0, 126.0)
            } else {
                vec2(126.0, 37.0)
            } * s;
            let at = if sideways {
                pos2(rect.min.x + 11.0 * s + size.x / 2.0, rect.center().y)
            } else {
                pos2(rect.center().x, rect.min.y + 11.0 * s + size.y / 2.0)
            };
            pill(Rect::from_center_size(at, size), Color32::BLACK);
            home_bar(134.0, 5.0, 8.0);
        }
        Chrome::PunchHole => {
            let at = if sideways {
                pos2(rect.min.x + 18.0 * s, rect.center().y)
            } else {
                pos2(rect.center().x, rect.min.y + 18.0 * s)
            };
            brush.add(paint::circle(
                at,
                9.0 * s,
                Color32::BLACK,
                egui::Stroke::NONE,
            ));
            home_bar(108.0, 4.0, 10.0);
        }
        Chrome::HomeBar => home_bar(200.0, 5.0, 8.0),
        Chrome::WindowButtons => {
            // Three 12-point buttons 20 apart, as far in from the edge as
            // the last one's far side reaches short of the buttons' reach;
            // the cover's lengths are already `s` times the device's.
            let [band, reach, _] = cover.titlebar;
            if band <= 0.0 {
                return;
            }
            let first = (reach - 54.0 * s) / 2.0 + 6.0 * s;
            let colours = [
                Color32::from_rgb(255, 95, 87),
                Color32::from_rgb(254, 188, 46),
                Color32::from_rgb(40, 200, 64),
            ];
            for (slot, colour) in colours.into_iter().enumerate() {
                let x = rect.min.x + first + 20.0 * s * slot as f32;
                let at = pos2(x, rect.min.y + band / 2.0);
                brush.add(paint::circle(at, 6.0 * s, colour, egui::Stroke::NONE));
            }
        }
    }
}

/// The safe area of a previewed screen, dashed, so what keeps clear of the
/// device's edges can be seen against them.
fn safe_outline(brush: &paint::Brush, cover: &Cover) {
    let safe = cover.safe(cover.screen, [true; 4]);
    if safe == cover.screen {
        return;
    }
    let stroke = egui::Stroke::new(1.0, Color32::from_rgb(220, 38, 38));
    let path = [
        safe.left_top(),
        safe.right_top(),
        safe.right_bottom(),
        safe.left_bottom(),
        safe.left_top(),
    ];
    for dash in paint::dashed(&path, stroke, 6.0, 5.0) {
        brush.add(dash);
    }
}

/// Draw every previewed device's shape over what it holds: each `viewport`
/// with a `device`, its safe area dashed, and the window under `balaur run
/// --device`, drawn as the device would be.
pub(crate) fn draw_chromes(
    ctx: &egui::Context,
    eng: &Engine,
    placed: &[Placed],
    facts: &DeviceFacts,
) {
    let layer = egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("balaur-device-chrome"),
    );
    let dark = facts.dark_mode;
    if let Some(device) = balaur_core::devices::previewed(eng) {
        // The window is the device, at the size the device draws itself.
        let cover = Cover::window(facts);
        let brush = paint::Brush::layer(ctx, layer).within(cover.screen);
        chrome(&brush, device, &cover, 1.0, dark);
    }
    for (index, at) in placed.iter().enumerate() {
        let Some(device) = at.widget.device else {
            continue;
        };
        if at.widget.kind != crate::vocabulary::words::VIEWPORT {
            continue;
        }
        let Some(rect) =
            crate::widget::arena::screen_of(placed, index, crate::widget::arrange::placing_at)
        else {
            continue;
        };
        let cover = Cover::previewed(eng, &at.widget, device, rect);
        let brush = paint::Brush::layer(ctx, layer).within(rect);
        chrome(&brush, device, &cover, scale_of(device, rect), dark);
        safe_outline(&brush, &cover);
    }
}
