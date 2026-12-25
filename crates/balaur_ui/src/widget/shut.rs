//! What the UI leaves out of the picture though nothing there is hidden, read
//! as the scene stands so a headless run answers as a drawn one: core's
//! `visible_in_tree` and a scripted click both go by it.
//!
//! A menu's rows are up while its `showing` is: a click on its button turns
//! it over, a row picked shuts the menus it sits in, a click elsewhere shuts
//! the others, as a pointer's does. The draw follows `showing` and writes
//! back what egui did besides (Escape, a click on nothing).

use balaur_core::Engine;
use balaur_core::hecs::{Entity, World};
use balaur_core::scene::{Children, Name, Parent, Shut};

use crate::vocabulary::words as w;
use crate::widget::layer::Edit;
use crate::widget::node::Widget;

/// Core's [`Shut`], answered by this layer.
pub(crate) fn install() -> Shut {
    Shut {
        left_out,
        drawn: rustc_hash::FxHashSet::default(),
    }
}

/// Whether a node is left out as the scene stands: a dialog or a window that
/// is closed; a row of a menu that is shut, the body of a folded fold (each
/// but a child drawn in its title bar); a page of `tabs` not showing.
fn left_out(world: &World, node: Entity) -> bool {
    let (widget, titled) = match world.get::<&Widget>(node) {
        Ok(own) => {
            if matches!(own.kind.as_str(), w::DIALOG | w::WINDOW) && !own.open {
                return true;
            }
            (true, own.title_bar)
        }
        Err(_) => (false, false),
    };
    let Ok(parent) = world.get::<&Parent>(node).map(|parent| parent.0) else {
        return false;
    };
    let Ok(host) = world.get::<&Widget>(parent) else {
        return false;
    };
    match host.kind.as_str() {
        w::MENU => !host.showing && !titled,
        w::FOLD => !host.open && !titled,
        w::TABS => widget && showing_page(world, parent, &host.active) != Some(node),
        _ => false,
    }
}

/// The page `tabs` show: the one `current_page` names, by its node name or,
/// with none, its text; else the first.
fn showing_page(world: &World, tabs: Entity, current: &str) -> Option<Entity> {
    let children = world.get::<&Children>(tabs).ok()?;
    let mut pages = children
        .0
        .iter()
        .copied()
        .filter(|&child| world.get::<&Widget>(child).is_ok());
    let first = pages.clone().next();
    pages
        .find(|&page| match world.get::<&Name>(page) {
            Ok(name) if !name.0.is_empty() => name.0 == current,
            _ => world
                .get::<&Widget>(page)
                .is_ok_and(|widget| widget.text == current),
        })
        .or(first)
}

/// What the pass left out besides the scene: each viewport with no size.
pub(crate) fn record_drawn(eng: &Engine, placed: &[crate::widget::arena::Placed]) {
    let drawn = crate::widget::shortcuts::shut(placed)
        .into_iter()
        .map(|at| placed[at].entity)
        .collect();
    eng.resource::<Shut>().borrow_mut().drawn = drawn;
}

/// Whether `node` is left out of the picture now.
pub(crate) fn hidden_by(eng: &Engine, world: &World, node: Entity) -> bool {
    eng.try_resource::<Shut>()
        .is_some_and(|shut| shut.borrow().hides(world, node))
}

/// The menus a click on `clicked` opens and shuts, as a pointer's would: a
/// menu clicked turns over; a row picked (not a menu, not `keep_open`)
/// shuts every menu it sits in; any other menu up shuts unless its
/// `close_on` is `never`, and one that says `click` shuts on a row kept open
/// too. In tree order, the order their `showing` is then written in.
pub(crate) fn after_click(world: &World, clicked: Entity) -> Vec<(Entity, Edit)> {
    let mut above = Vec::new();
    let mut at = clicked;
    while let Ok(parent) = world.get::<&Parent>(at).map(|parent| parent.0) {
        above.push(parent);
        at = parent;
    }
    let (menu, keeps) = world
        .get::<&Widget>(clicked)
        .map_or((false, true), |widget| {
            (widget.kind == w::MENU, widget.keep_open)
        });
    balaur_core::scene::query_in_tree_order::<&Widget, _>(world, |entity, widget| {
        if widget.kind != w::MENU {
            return None;
        }
        let close_on = widget.egui.close_on.as_str();
        let up = if entity == clicked {
            !widget.showing
        } else if !widget.showing {
            return None;
        } else if above.contains(&entity) {
            (menu || keeps) && close_on != w::CLICK
        } else {
            close_on == w::NEVER
        };
        (up != widget.showing).then_some(Edit::Showing(up))
    })
}

/// What a menu's draw last stood for: the `showing` it read or wrote, and
/// the tick a write of it went out at, which lands at the next.
#[derive(Clone, Copy)]
struct Held {
    seen: bool,
    written_at: Option<u64>,
}

fn held_id(entity: Entity) -> egui::Id {
    egui::Id::unique(("balaur-menu-showing", entity))
}

/// Whether a menu is up this pass: its `showing` where that moved since the
/// draw last stood for it (a script, or a scripted click, opened or shut
/// it), else what egui holds, a click on the button turning it over. A
/// write of the draw's own not landed yet is no move.
pub(crate) fn held_open(
    ctx: &egui::Context,
    (entity, tick): (Entity, u64),
    showing: bool,
    open: bool,
    clicked: bool,
) -> bool {
    let moved = match ctx.data(|d| d.get_temp::<Held>(held_id(entity))) {
        None => showing != open,
        Some(Held {
            written_at: Some(at),
            ..
        }) if at == tick => false,
        Some(held) => showing != held.seen,
    };
    if clicked {
        !open
    } else if moved {
        showing
    } else {
        open
    }
}

/// What a menu's pass leaves its `showing`: written as `up` where they
/// differ, as egui shut or opened it.
pub(crate) fn held_up(
    ctx: &egui::Context,
    (entity, tick): (Entity, u64),
    showing: bool,
    up: bool,
) -> Option<Edit> {
    let wrote = up != showing;
    let held = Held {
        seen: up,
        written_at: wrote.then_some(tick),
    };
    ctx.data_mut(|d| d.insert_temp(held_id(entity), held));
    wrote.then_some(Edit::Showing(up))
}

/// The `showing` of a menu up last pass and not drawn this one: its button
/// went off the clip or was hidden, so its rows are gone and it is shut. None
/// for one whose own pass shut it, which [`held_up`] wrote.
pub(crate) fn gone(ctx: &egui::Context, (entity, tick): (Entity, u64)) -> Option<Edit> {
    let held = ctx.data(|d| d.get_temp::<Held>(held_id(entity)))?;
    if !held.seen {
        return None;
    }
    held_up(ctx, (entity, tick), true, false)
}
