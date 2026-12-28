//! Last pass's arena, and how this pass gets one.
//!
//! Rebuilding the forest walks the world and clones a widget per node, which
//! was a quarter of the pass. So the arena is kept whole between passes and
//! only the slots that were written are re-read.

use std::cell::RefCell;
use std::rc::Rc;

use balaur_core::Engine;
use balaur_core::hecs::Entity;
use egui::Color32;
use smol_str::SmolStr;

use crate::widget::class_words::{self, Words};
use crate::widget::node::{Widget, lays_out};
use crate::widget::theme::{Style, WidgetTheme, face, icon_family, icon_font, styled, theme_of};

/// One widget and the widgets laid out inside it, as an arena so the draw can
/// recurse without holding a borrow of the world.
pub(crate) struct Placed {
    pub(crate) entity: Entity,
    /// The arena index of the widget that lays this one out, or `None` for a
    /// root. What lets a patched node work out the theme it inherits without
    /// the walk from the root that put it there.
    pub(crate) parent: Option<usize>,
    /// The node's name: what a tab strip labels a page with when the page
    /// says nothing itself.
    pub(crate) name: SmolStr,
    pub(crate) widget: Widget,
    /// Whether the widget has anything of its own to draw, before the scene
    /// tree has its say: `widget.visible` is folded from the two every pass.
    pub(crate) draws_itself: bool,
    pub(crate) children: Vec<usize>,
    /// The look resolved for this widget, worked out once a frame.
    ///
    /// Both the measure and the draw ask for it, and each of them more than
    /// once: without this the theme was walked, the role merged and the face
    /// built five times a widget a frame.
    pub(crate) look: RefCell<Looks>,
    /// The alpha of the node's inherited tint: every ancestor's multiplied
    /// in, so a fade on a panel reaches what it lays out.
    pub(crate) alpha: f32,
    /// Whose faces the widget's text draws in: the played content's under
    /// the subtree that plays it, the engine's own everywhere else.
    pub(crate) project: balaur_text::FontProject,
    /// The arena index of the `viewport` that is this widget's screen, or
    /// `None` where the window is.
    pub(crate) screen: Option<usize>,
    /// The class words in force at the widget: its screen's, with what it
    /// and the widgets above it put in force.
    pub(crate) words: Words,
}

/// A widget's resolved look: what to paint it with and what face to draw its
/// caption in, with the theme's roles and its own overrides already applied.
pub(crate) struct Look {
    pub(crate) style: Rc<Style>,
    pub(crate) font: egui::FontId,
    pub(crate) ink: Color32,
    /// What its icons draw in: the theme's icon font.
    pub(crate) icon: egui::FontFamily,
    /// That font as the theme names it, whose glyph names its icons are.
    pub(crate) icon_font: SmolStr,
    /// Whose faces it draws in.
    pub(crate) project: balaur_text::FontProject,
    /// What it was worked out under.
    pub(crate) under: Under,
}

/// What a look depends on besides its widget, which a write to it clears.
#[derive(Clone)]
pub(crate) struct Under {
    theme: Rc<WidgetTheme>,
    words: Words,
    families: u64,
}

impl Under {
    fn now(theme: &Rc<WidgetTheme>, words: Words) -> Self {
        Self {
            theme: Rc::clone(theme),
            words,
            families: crate::theme::families_taken(),
        }
    }

    fn holds(&self, theme: &Rc<WidgetTheme>, words: Words) -> bool {
        Rc::ptr_eq(&self.theme, theme)
            && self.words == words
            && self.families == crate::theme::families_taken()
    }
}

/// A widget's looks, kept from pass to pass until what they were worked out
/// under moves. A screen of widgets draws the same looks frame after frame, and
/// working one out clones styles and asks for a font.
#[derive(Default)]
pub(crate) struct Looks {
    resting: Option<Rc<Look>>,
    /// The look in each state the pointer or the widget has put it in so far.
    pub(crate) in_state: Vec<(crate::widget::theme::WidgetState, Rc<Look>)>,
}

impl Looks {
    /// The style it was last drawn at rest with, where it has been.
    pub(crate) fn resting_style(&self) -> Option<Rc<Style>> {
        self.resting.as_ref().map(|look| Rc::clone(&look.style))
    }
}

/// Whether the surface is on the side of every line the widget draws, and no
/// word in force hides it. A surface of nothing is a headless run, which
/// draws everything as authored.
fn fits(widget: &Widget, width: f32, height: f32) -> bool {
    if widget.hidden {
        return false;
    }
    if width <= 0.0 || height <= 0.0 {
        return true;
    }
    (widget.hide_narrower <= 0.0 || width >= widget.hide_narrower)
        && (widget.hide_wider <= 0.0 || width < widget.hide_wider)
        && (widget.hide_shorter <= 0.0 || height >= widget.hide_shorter)
        && (widget.hide_taller <= 0.0 || height < widget.hide_taller)
}

/// One widget as this pass sees it: what the scene authored, with any class
/// table the screen answers to folded over it.
fn for_classes(eng: &Engine, entity: Entity, widget: &Widget, classes: &[&str]) -> Widget {
    let mut read = crate::widget::schema::for_classes(eng, entity, widget, classes)
        .unwrap_or_else(|| Widget::clone(widget));
    crate::widget::scroll::fill_rows(&mut read);
    read
}

/// The theme in force at one node, folded down its ancestors.
///
/// The walk from the root does this on the way past; a node patched on its
/// own has to climb to it instead.
pub(crate) fn theme_at(
    eng: &Engine,
    arena: &[Placed],
    index: usize,
    base: &Rc<WidgetTheme>,
) -> Rc<WidgetTheme> {
    let inherited = arena[index]
        .parent
        .map_or_else(|| base.clone(), |parent| theme_at(eng, arena, parent, base));
    theme_of(
        eng,
        &arena[index].widget.theme,
        &theme_above(eng, arena, index, &inherited),
    )
}

/// What a widget's own `theme` folds over: its parent's, `outer`, except on
/// the first widget of another project's played content, which starts where
/// that project's roots do, so an edited game looks as it does when it runs.
pub(crate) fn theme_above(
    eng: &Engine,
    arena: &[Placed],
    index: usize,
    outer: &Rc<WidgetTheme>,
) -> Rc<WidgetTheme> {
    let content = balaur_text::FontProject::Content;
    let placed = &arena[index];
    let enters = placed.project == content
        && placed
            .parent
            .is_none_or(|parent| arena[parent].project != content);
    if enters {
        crate::widget::theme_files::content_theme_root(eng).unwrap_or_else(|| outer.clone())
    } else {
        outer.clone()
    }
}

/// The look of one widget at rest, worked out when what it depends on moved.
pub(crate) fn look_of(arena: &[Placed], index: usize, theme: &Rc<WidgetTheme>) -> Rc<Look> {
    let placed = &arena[index];
    if let Some(held) = placed.look.borrow().resting.as_ref()
        && held.under.holds(theme, placed.words)
    {
        return Rc::clone(held);
    }
    let style = styled(theme, &placed.widget, placed.words);
    let (ink, font) = face(theme, &style, (&placed.widget, placed.project));
    let made = Rc::new(Look {
        style,
        font,
        ink,
        icon: icon_family(theme, placed.project),
        icon_font: icon_font(theme).into(),
        project: placed.project,
        under: Under::now(theme, placed.words),
    });
    *placed.look.borrow_mut() = Looks {
        resting: Some(Rc::clone(&made)),
        in_state: Vec::new(),
    };
    made
}

thread_local! {
    /// Last pass's arena, kept whole. Rebuilding it walked the world, looked
    /// each node's widget and name up and cloned both, which was a quarter of
    /// the pass and answered "nothing moved" every time.
    static ARENA: RefCell<Cached> = RefCell::new(Cached::default());
    /// The widgets written since the last pass, by entity bits. Named rather
    /// than counted: one inspector row changing its number should re-read that
    /// row, not the ten thousand nodes around it.
    pub(crate) static DIRTY: RefCell<rustc_hash::FxHashSet<u64>> = RefCell::new(rustc_hash::FxHashSet::default());
    /// The widgets written since the last pass in what they paint alone: read
    /// again with their looks dropped, and left where taffy has them.
    static LOOKED: RefCell<rustc_hash::FxHashSet<u64>> = RefCell::new(rustc_hash::FxHashSet::default());
    /// The widgets the reader scrolled since the last pass: the one number a
    /// scroll frame moves, read from the world onto the arena's copy in place.
    static SCROLLED: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
    /// The tree's appearance revision last pass drew at: when it moves, a
    /// node was hidden or shown and every widget's visibility is re-read.
    static SEEN: std::cell::Cell<u64> = const { std::cell::Cell::new(u64::MAX) };
    /// The surface the last pass read visibility against, in whole design
    /// pixels: when it moves, every widget with a line is re-read.
    static SURFACE: std::cell::Cell<(i32, i32)> = const { std::cell::Cell::new((-1, -1)) };
    /// The assets' generation the kept looks answer for.
    static LOOKS_AT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[derive(Default)]
struct Cached {
    arena: Vec<Placed>,
    roots: Vec<usize>,
    /// Which arena slot each entity holds, so a widget that was written can be
    /// refreshed in place rather than by rebuilding the forest around it.
    index_of: rustc_hash::FxHashMap<u64, usize>,
    /// The scene shape and locale the arena was built at. Widget properties
    /// are not in here: those name the entity that changed instead.
    stamp: Option<(u64, u64)>,
}

/// Say that one widget's properties changed, so the next pass re-reads it.
///
/// Every path that writes a `Widget` names it here: the component's `apply`
/// and `remove`, and the input pass writing a click or an edit back.
pub(crate) fn widget_changed(entity: Entity) {
    DIRTY.with(|d| {
        d.borrow_mut().insert(entity.to_bits().get());
    });
}

/// Say that one widget changed only in how it is painted, so the next pass
/// re-reads it and drops its looks without laying it out again.
pub(crate) fn widget_looked(entity: Entity) {
    LOOKED.with(|d| {
        d.borrow_mut().insert(entity.to_bits().get());
    });
}

/// A widget the reader scrolled: its arena copy takes the offset next pass,
/// with no re-read, no look dropped and nothing laid out again.
pub(crate) fn widget_scrolled(entity: Entity) {
    SCROLLED.with(|s| s.borrow_mut().push(entity.to_bits().get()));
}

/// Whether the last pass held `entity` as a widget, hidden or shown; true
/// before the first. One added since is written, which owes a pass by itself.
pub(crate) fn holds(entity: Entity) -> bool {
    ARENA.with(|held| {
        let held = held.borrow();
        held.stamp.is_none() || held.index_of.contains_key(&entity.to_bits().get())
    })
}

/// Whether a widget was written since the last pass began, which owes one.
pub(crate) fn has_dirty() -> bool {
    DIRTY.with(|d| !d.borrow().is_empty()) || LOOKED.with(|d| !d.borrow().is_empty())
}

pub(crate) fn stamp_now(eng: &Engine) -> (u64, u64) {
    use std::hash::{Hash as _, Hasher as _};
    // The locale is a whole-forest change and belongs here: a `text_key` is
    // resolved every pass, so a switch re-captions every widget at once
    // without any component being written.
    let mut hasher = rustc_hash::FxHasher::default();
    balaur_core::strings::locale(eng).hash(&mut hasher);
    // A rotation is the same shape of change: every class table resolves
    // again, and no component was written to say so.
    pass_classes().hash(&mut hasher);
    crate::widget::screens::hash(eng, &mut hasher);
    // A container's fit moved a step: the words under it are others.
    class_words::generation().hash(&mut hasher);
    (balaur_core::scene::shape_revision(), hasher.finish())
}

thread_local! {
    /// The classes this pass answers to, read once at its start.
    static CLASSES: std::cell::Cell<[&'static str; 3]> = const {
        std::cell::Cell::new([balaur_core::tags::POINTER, balaur_core::facts::TALL, balaur_core::facts::WIDE])
    };
}

/// Read the screen once for the pass; everything after reads this.
pub(crate) fn begin_classes(eng: &Engine) -> [&'static str; 3] {
    class_words::declare_from(eng);
    crate::widget::screens::begin(eng);
    let now = read_classes(eng);
    CLASSES.with(|held| held.set(now));
    now
}

/// The classes the pass began with.
pub(crate) fn pass_classes() -> [&'static str; 3] {
    CLASSES.with(std::cell::Cell::get)
}

/// The class words the theme's tables are resolved against this pass, in the
/// order they override: the input class, then the height, then the width.
/// A widget's own class tables answer to its screen's instead (`screens`).
///
/// Measured against the game's own area rather than the window, so a game
/// played in a small viewport lays out as the viewport, not as the editor
/// around it.
pub(crate) fn read_classes(eng: &Engine) -> [&'static str; 3] {
    let facts = balaur_core::facts::device(eng);
    let [width, height] = facts.design_game_size();
    let lines = crate::class_lines(eng);
    [
        balaur_core::tags::input_class(balaur_core::facts::platform_with(eng, |facts| {
            facts.touchscreen
        })),
        balaur_core::facts::height_class(height, lines),
        balaur_core::facts::width_class(width, lines),
    ]
}

/// The arena kept from last pass, when nothing has changed since.
/// Last pass's arena: `Ok` when it still describes the tree, `Err` with its
/// buffers to refill when it does not.
///
/// Taken either way, and never cloned. Handing the buffers back on a miss is
/// what keeps a pass that changed one widget from allocating a second arena
/// beside the one it is about to drop, and from growing it from nothing.
pub(crate) type Arena = (Vec<Placed>, Vec<usize>, rustc_hash::FxHashMap<u64, usize>);

fn kept(stamp: (u64, u64)) -> Result<Arena, Arena> {
    ARENA.with(|held| {
        let mut held = held.borrow_mut();
        let fresh = held.stamp == Some(stamp) && !held.arena.is_empty();
        let taken = (
            std::mem::take(&mut held.arena),
            std::mem::take(&mut held.roots),
            std::mem::take(&mut held.index_of),
        );
        if fresh { Ok(taken) } else { Err(taken) }
    })
}

/// Hand the arena back for the next pass to reuse.
pub(crate) fn keep(
    arena: Vec<Placed>,
    roots: Vec<usize>,
    index_of: rustc_hash::FxHashMap<u64, usize>,
    stamp: (u64, u64),
) {
    ARENA.with(|held| {
        let mut held = held.borrow_mut();
        held.arena = arena;
        held.roots = roots;
        held.index_of = index_of;
        held.stamp = Some(stamp);
    });
}

/// Re-read the widgets written since the last pass, in place.
///
/// `None` where the arena cannot answer for a change and the forest has to be
/// walked again: a node that gained or lost its `widget` component is one the
/// arena has no slot for, or a slot it should no longer hold.
fn patch(
    eng: &Engine,
    arena: &mut [Placed],
    index_of: &rustc_hash::FxHashMap<u64, usize>,
    dirty: &rustc_hash::FxHashSet<u64>,
) -> Option<Vec<usize>> {
    let world = eng.world();
    let mut touched = Vec::with_capacity(dirty.len());
    for bits in dirty {
        let index = *index_of.get(bits)?;
        let entity = arena[index].entity;
        // Gone from the world, or its component removed: either way the shape
        // of the forest is not what the arena says it is.
        let widget = world.get::<&Widget>(entity).ok()?;
        // Words it puts in force changed: it and everything under it answer
        // others.
        if widget.named_classes != arena[index].widget.named_classes {
            reword(eng, arena, index_of, entity, &mut touched)?;
            continue;
        }
        let words = arena[index].words;
        reread(eng, &mut arena[index], &widget, words);
        touched.push(index);
    }
    // A write under a node whose words changed is read with the rest of it.
    touched.sort_unstable();
    touched.dedup();
    Some(touched)
}

/// The written slots `solve` pushes at their own nodes. Never its root: synced
/// with the box it was handed, it would be restyled as a child with none. Nor
/// one under a written container, whose deep sync goes down to it already.
pub(crate) fn pushed(arena: &[Placed], root: usize, touched: &[usize]) -> Vec<usize> {
    let written: rustc_hash::FxHashSet<usize> = touched.iter().copied().collect();
    let reached = |index: usize| {
        arena[index].parent.is_some_and(|parent| {
            let host = &arena[parent];
            parent != root
                && written.contains(&parent)
                && crate::widget::taffy::owns_children(&host.widget.kind)
                && !(host.widget.kind == crate::vocabulary::words::WINDOW
                    && crate::widget::window::folded(host.entity, &host.widget))
                && !crate::widget::kinds::in_title_bar(arena, parent, index)
        })
    };
    touched
        .iter()
        .copied()
        .filter(|&index| index != root && !reached(index))
        .collect()
}

/// What a widget hands down: the words reaching it, its classes, its fit step.
fn hands_down(above: Words, entity: Entity, widget: &Widget) -> Words {
    above
        .with(class_words::words_of(&widget.named_classes))
        .with(class_words::fit_words(entity.to_bits().get()))
}

fn reread(eng: &Engine, placed: &mut Placed, widget: &Widget, words: Words) {
    let mut widget = for_classes(eng, placed.entity, widget, &words.list());
    placed.draws_itself = draws_itself(&widget);
    // Whether the last pass showed it, which the authored `visible` would
    // cover: `shown_by_tree` tells a widget shown since by it.
    widget.visible = placed.widget.visible;
    placed.widget = widget;
    placed.words = words;
    *placed.look.borrow_mut() = Looks::default();
}

/// `top` and every widget under it read again in place with the words that
/// reach them now; `None` where one holds no slot.
fn reword(
    eng: &Engine,
    arena: &mut [Placed],
    index_of: &rustc_hash::FxHashMap<u64, usize>,
    top: Entity,
    touched: &mut Vec<usize>,
) -> Option<()> {
    use balaur_core::scene::{Children, Parent};
    let world = eng.world();
    let classes = pass_classes();
    let mut above = Words::EMPTY;
    let mut at = top;
    while let Ok(parent) = world.get::<&Parent>(at) {
        at = parent.0;
        if let Ok(widget) = world.get::<&Widget>(at) {
            above = hands_down(above, at, &widget);
        }
    }
    let mut stack = vec![(top, above)];
    while let Some((entity, above)) = stack.pop() {
        let mut next_above = above;
        if let Ok(widget) = world.get::<&Widget>(entity) {
            let index = *index_of.get(&entity.to_bits().get())?;
            next_above = hands_down(above, entity, &widget);
            let own = crate::widget::screens::classes(eng, arena, arena[index].screen, classes);
            reread(eng, &mut arena[index], &widget, next_above.with(own));
            touched.push(index);
        }
        if let Ok(children) = world.get::<&Children>(entity) {
            for child in &children.0 {
                stack.push((*child, next_above));
            }
        }
    }
    Some(())
}

/// A node on the walk: it, the widget laying it out, whose faces, the
/// viewport it draws in, the words the widgets above it put in force, and
/// whether it is inside what the walk's scope takes whole.
type Walked = (
    Entity,
    Option<usize>,
    balaur_text::FontProject,
    Option<usize>,
    Words,
    bool,
);

/// The part of the forest a walk builds: all of it, for a pass; or the
/// widgets above `top` and `top`'s whole subtree, for a measure between
/// passes, `above` holding every node over `top`.
#[derive(Clone, Copy)]
enum Scope<'a> {
    Whole,
    Under {
        top: Entity,
        above: &'a rustc_hash::FxHashSet<Entity>,
    },
}

impl Scope<'_> {
    /// Whether the walk goes down to `child` from a node outside `top`'s
    /// subtree.
    fn reaches(self, child: Entity) -> bool {
        match self {
            Self::Whole => true,
            Self::Under { top, above } => child == top || above.contains(&child),
        }
    }
}

/// The widget forest, in scene-tree order.
///
/// A widget's parent is its nearest *widget* ancestor, not its parent node:
/// a menu is usually a panel with an empty grouping node or two inside it,
/// and the layout should not care. Tree order is sibling order, which is what
/// makes a row read left to right the way the scene reads top to bottom.
fn forest(
    eng: &Engine,
    arena: Vec<Placed>,
    roots: Vec<usize>,
    index_of: rustc_hash::FxHashMap<u64, usize>,
    classes: [&'static str; 3],
    written: &rustc_hash::FxHashSet<u64>,
) -> Arena {
    crate::widget::screens::forget();
    walk(
        eng,
        (arena, roots, index_of),
        classes,
        Scope::Whole,
        Some(written),
    )
}

/// One widget's subtree with the widgets above it, between passes: an arena
/// of its own, and where the widget sits in it. Each widget under it is shown
/// as its nodes below the widget say, and the widget itself as if shown, so a
/// fold measures what it would open to.
pub(crate) fn under(eng: &Engine, top: Entity) -> Option<(Vec<Placed>, usize)> {
    let mut above = rustc_hash::FxHashSet::default();
    {
        let world = eng.world();
        let mut at = top;
        while let Ok(parent) = world.get::<&balaur_core::scene::Parent>(at) {
            at = parent.0;
            above.insert(at);
        }
    }
    let scope = Scope::Under { top, above: &above };
    let empty = (Vec::new(), Vec::new(), rustc_hash::FxHashMap::default());
    let (mut placed, _, index_of) = walk(eng, empty, pass_classes(), scope, None);
    let index = *index_of.get(&top.to_bits().get())?;
    let world = eng.world();
    let shown_below = |mut at: Entity| {
        while at != top {
            if world
                .get::<&balaur_core::scene::Appearance>(at)
                .is_ok_and(|a| !a.visible)
            {
                return false;
            }
            let Ok(parent) = world.get::<&balaur_core::scene::Parent>(at) else {
                return false;
            };
            at = parent.0;
        }
        true
    };
    // The walk lays the subtree out after `top`, in tree order.
    for one in &mut placed[index..] {
        one.widget.visible = one.draws_itself && one.widget.visible && shown_below(one.entity);
    }
    Some((placed, index))
}

fn walk(
    eng: &Engine,
    (mut arena, mut roots, mut index_of): Arena,
    classes: [&'static str; 3],
    scope: Scope<'_>,
    written: Option<&rustc_hash::FxHashSet<u64>>,
) -> Arena {
    use balaur_core::scene::Children;
    let world = eng.world();
    // A widget nobody wrote since last pass is moved over, not read again:
    // a node added or freed anywhere walks the whole forest.
    let mut last: rustc_hash::FxHashMap<u64, Placed> = rustc_hash::FxHashMap::default();
    if written.is_some() {
        last.reserve(arena.len());
        last.extend(
            arena
                .drain(..)
                .map(|placed| (placed.entity.to_bits().get(), placed)),
        );
    }
    // Refilled, not rebuilt: last pass's buffers hold room for about as many
    // nodes as this one has, so the walk pushes without growing.
    arena.clear();
    roots.clear();
    index_of.clear();
    // The subtree drawing in the played content's faces, when it has faces
    // apart from this project's.
    let content_scope = balaur_core::project::content_scope(eng)
        .filter(|_| balaur_text::content_apart(eng).is_some());
    let mut stack: Vec<Walked> = vec![(
        eng.root(),
        None,
        balaur_text::FontProject::Host,
        None,
        Words::EMPTY,
        matches!(scope, Scope::Whole),
    )];
    while let Some((entity, owner, project, screen, above, inside)) = stack.pop() {
        let inside = inside || matches!(scope, Scope::Under { top, .. } if top == entity);
        let project = if content_scope == Some(entity) {
            balaur_text::FontProject::Content
        } else {
            project
        };
        let mut next_owner = owner;
        let mut next_screen = screen;
        let mut next_above = above;
        if let Ok(widget) = world.get::<&Widget>(entity) {
            let index = arena.len();
            let passed = hands_down(above, entity, &widget);
            let own = crate::widget::screens::classes(eng, &arena, screen, classes);
            let words = passed.with(own);
            next_above = passed;
            let bits = entity.to_bits().get();
            let kept = last.remove(&bits).filter(|held| {
                held.words == words
                    && held.project == project
                    && written.is_some_and(|written| !written.contains(&bits))
            });
            let (widget, look) = match kept {
                Some(held) => (held.widget, held.look),
                None => (
                    for_classes(eng, entity, &widget, &words.list()),
                    RefCell::default(),
                ),
            };
            let name = world
                .get::<&balaur_core::scene::Name>(entity)
                .map_or_else(|_| SmolStr::default(), |n| SmolStr::new(&n.0));
            // Only a container adopts what is under it; a label with nodes
            // beneath it leaves them to be anchored on their own. Read before
            // the widget moves, so the arena is built with one clone a node.
            next_owner = lays_out(&widget.kind).then_some(index);
            // What sits in a viewport is placed against it as against the
            // window: each widget under it is a root of that screen.
            if widget.kind == crate::vocabulary::words::VIEWPORT {
                next_screen = Some(index);
            }
            // A dialog, and a widget drawn `on_top`, opens over the screen
            // wherever the scene puts it: a screen authors its own confirm
            // and its own toast, and neither takes a place in its layout.
            let owner = if overlays(&widget) { None } else { owner };
            arena.push(Placed {
                entity,
                parent: owner,
                name,
                draws_itself: draws_itself(&widget),
                widget,
                children: Vec::new(),
                look,
                alpha: 1.0,
                project,
                screen,
                words,
            });
            index_of.insert(entity.to_bits().get(), index);
            match owner {
                Some(parent) => arena[parent].children.push(index),
                None => roots.push(index),
            }
        }
        if let Ok(children) = world.get::<&Children>(entity) {
            // Pushed in reverse so the stack pops them in declaration order.
            for child in children.0.iter().rev() {
                if inside || scope.reaches(*child) {
                    stack.push((*child, next_owner, project, next_screen, next_above, inside));
                }
            }
        }
    }
    (arena, roots, index_of)
}

/// Whether a widget is a root wherever it sits: a `dialog`, or one drawn
/// `on_top`. Anywhere else in the tree it would be laid out in its parent's
/// box, where a dialog could neither dim the screen nor be shut.
fn overlays(widget: &Widget) -> bool {
    widget.kind == crate::vocabulary::words::DIALOG || widget.on_top
}

/// What a pass starts from, and whether the arena behind it is new.
pub(crate) struct Begun {
    pub(crate) placed: Vec<Placed>,
    pub(crate) roots: Vec<usize>,
    pub(crate) index_of: rustc_hash::FxHashMap<u64, usize>,
    /// Whether the arena was rebuilt, which is what says the layout pass has
    /// to walk it rather than trust what taffy already holds.
    pub(crate) fresh: bool,
    /// The slots a patch re-read, for a caller that only wants those.
    pub(crate) touched: Vec<usize>,
}

/// Three ways a pass can start. Rebuilt: the tree's shape or the locale
/// moved, so the forest is walked. Patched: some widgets were written, and
/// those slots are re-read where they stand. Kept: neither, and last pass's
/// arena is this pass's.
pub(crate) fn begin(eng: &Engine, stamp: (u64, u64)) -> Begun {
    let mut written = DIRTY.with(|d| std::mem::take(&mut *d.borrow_mut()));
    let mut looked_at = LOOKED.with(|d| std::mem::take(&mut *d.borrow_mut()));
    looked_at.retain(|bits| !written.contains(bits));
    // What the pass began with, so a widget re-read here resolves against the
    // same words the stamp and the kept arena did.
    let classes = pass_classes();
    let mut fresh = true;
    let mut touched = Vec::new();
    let mut looked = Vec::new();
    let (mut placed, roots, index_of) = match kept(stamp) {
        Ok((mut arena, roots, index_of)) => {
            let patched = patch(eng, &mut arena, &index_of, &written).and_then(|patched| {
                Some((patched, patch(eng, &mut arena, &index_of, &looked_at)?))
            });
            if let Some((patched, repainted)) = patched {
                fresh = false;
                touched = patched;
                looked = repainted;
                (arena, roots, index_of)
            } else {
                written.extend(looked_at);
                forest(eng, arena, roots, index_of, classes, &written)
            }
        }
        Err((arena, roots, index_of)) => {
            written.extend(looked_at);
            forest(eng, arena, roots, index_of, classes, &written)
        }
    };
    for bits in SCROLLED.with(|s| std::mem::take(&mut *s.borrow_mut())) {
        let world = eng.world();
        if let Some(&index) = index_of.get(&bits)
            && let Ok(held) = world.get::<&Widget>(placed[index].entity)
        {
            let offset = held.egui.scroll_offset;
            std::sync::Arc::make_mut(&mut placed[index].widget.egui).scroll_offset = offset;
        }
    }
    shown_by_tree(eng, &mut placed, (fresh, &looked), &mut touched);
    // A font named before its file was there is asked for again when the
    // assets move; a look holds the answer it got.
    let assets = balaur_core::assets::generation(eng);
    if LOOKS_AT.with(|at| at.replace(assets)) != assets {
        for placed in &placed {
            *placed.look.borrow_mut() = Looks::default();
        }
    }
    Begun {
        placed,
        roots,
        index_of,
        fresh,
        touched,
    }
}

/// A `menu` with no caption, icon or image has no button: it only opens from
/// a `context`, whose rows are its children, drawn all the same.
fn draws_itself(widget: &Widget) -> bool {
    widget.kind != crate::vocabulary::words::MENU
        || !widget.text.is_empty()
        || !widget.text_key.is_empty()
        || !widget.icon.is_empty()
        || !widget.source.is_empty()
}

/// A widget draws only while its node does: `visible = false` on the node,
/// or on any node above it, hides the widget and everything it lays out, as
/// it hides a sprite; and it draws at its node's inherited tint's alpha, so a
/// fade reaches the UI as it reaches a sprite.
///
/// Read against the tree's appearance revision, so a pass in which nothing
/// was hidden or shown costs nothing; a slot re-read from its component this
/// pass is folded again either way, its class tables being read anew.
fn shown_by_tree(
    eng: &Engine,
    placed: &mut [Placed],
    (fresh, looked): (bool, &[usize]),
    touched: &mut Vec<usize>,
) {
    let revision = balaur_core::scene::appearance_revision();
    let moved = SEEN.with(|seen| seen.replace(revision)) != revision;
    let [width, height] = crate::widget::screens::window(eng);
    let surface = (width as i32, height as i32);
    let resized = SURFACE.with(|seen| seen.replace(surface)) != surface;
    // copy: the slots re-read, which the fold below adds to.
    let mut reread = touched.clone();
    reread.extend_from_slice(looked);
    let world = eng.world();
    let mut fold = |index: usize, placed: &mut [Placed]| {
        // Each widget with a line, against its room (`room_of`); a room not
        // laid out yet is the screen's for this pass alone (`LINES_UNLAID`).
        let (roomed, laid) = if has_lines(&placed[index].widget) {
            let ([w, h], laid) = room_of(placed, index, [width, height]);
            (fits(&placed[index].widget, w, h), laid)
        } else {
            (true, true)
        };
        let one = &mut placed[index];
        let authored = one.draws_itself && roomed;
        // A tree built this tick (a scene switch) has no propagated
        // appearance yet: compose it, or every hidden node shows one frame.
        let (shown, alpha) = world
            .get::<&balaur_core::GlobalAppearance>(one.entity)
            .map_or_else(
                |_| {
                    let a = balaur_core::scene::composed_appearance(&world, one.entity);
                    (a.visible, a.tint.w.clamp(0.0, 1.0))
                },
                |a| (a.visible, a.tint.w.clamp(0.0, 1.0)),
            );
        // Drawn over, not laid out: a fade changes no size, so it is written
        // without marking the slot for the layout pass.
        one.alpha = alpha;
        let visible = authored && shown;
        if shown && !laid {
            LINES_UNLAID.set(true);
        }
        if one.widget.visible != visible {
            one.widget.visible = visible;
            if !fresh && !touched.contains(&index) {
                touched.push(index);
            }
        }
    };
    if fresh || moved || resized {
        for index in 0..placed.len() {
            fold(index, placed);
        }
    } else {
        for &index in &reread {
            if index < placed.len() {
                fold(index, placed);
            }
        }
        // A container can change size without the screen doing so, as a dock
        // drag does, so a widget with a line is asked every pass.
        for index in 0..placed.len() {
            if has_lines(&placed[index].widget) && !reread.contains(&index) {
                fold(index, placed);
            }
        }
    }
}

fn has_lines(widget: &Widget) -> bool {
    widget.hidden
        || widget.hide_narrower > 0.0
        || widget.hide_wider > 0.0
        || widget.hide_shorter > 0.0
        || widget.hide_taller > 0.0
}

/// The room a widget's lines are read against, in design pixels: its nearest
/// sized container, else its screen, the viewport it sits in or `window`.
/// `false` with it where that container has not been laid out yet, and the
/// screen stood in for it.
fn room_of(placed: &[Placed], index: usize, window: [f32; 2]) -> ([f32; 2], bool) {
    let surface = crate::widget::screens::room(placed, placed[index].screen, window);
    let mut up = placed[index].parent;
    while let Some(at) = up {
        let one = &placed[at];
        let w = &one.widget;
        // A root that states a size is a room like any other; one that hugs
        // its contents is the screen's, and so is a line above every root.
        if w.width > 0.0 || w.height > 0.0 || (w.grow > 0.0 && one.parent.is_some()) {
            return crate::widget::arrange::drawn_at(one.entity).map_or((surface, false), |rect| {
                ([rect.width(), rect.height()], true)
            });
        }
        up = one.parent;
    }
    (surface, true)
}

thread_local! {
    /// Whether this pass read a shown widget's line against a room not laid
    /// out yet: the pass is run again with the room in place, so the guess
    /// never draws.
    static LINES_UNLAID: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether a line was read against the screen in place of its room since
/// last asked (`LINES_UNLAID`); asking clears it.
pub(crate) fn take_lines_unlaid() -> bool {
    LINES_UNLAID.replace(false)
}

/// The rect a viewport is a screen of, from `drawn`: `None` while it is hidden
/// or has no area, so nothing in it draws or takes the keyboard. One
/// previewing a `device` is that device's screen, as large as fits in it.
pub(crate) fn screen_of(
    placed: &[Placed],
    viewport: usize,
    drawn: fn(balaur_core::hecs::Entity) -> Option<egui::Rect>,
) -> Option<egui::Rect> {
    if !placed[viewport].widget.visible {
        return None;
    }
    drawn(placed[viewport].entity)
        .and_then(|rect| crate::widget::cover::screen_in(placed[viewport].widget.device, rect))
}

/// Whether egui hands a root's layer the pointer: not when the root lets it
/// through and holds nothing that could take it, as a notice or an overlay
/// drawn on top whose every part lets it through too, nor an empty viewport,
/// whose contents are roots that take their own.
pub(crate) fn takes_pointer(placed: &[Placed], root: usize) -> bool {
    let held = &placed[root];
    if held.widget.kind == crate::vocabulary::words::VIEWPORT {
        return !held.children.is_empty();
    }
    !held.widget.pointer_through || held.children.iter().any(|&child| reaches(placed, child))
}

/// Whether a widget, or one under it, could take the pointer: shown, and
/// not letting it through.
fn reaches(placed: &[Placed], index: usize) -> bool {
    let held = &placed[index];
    held.widget.visible
        && (!held.widget.pointer_through
            || held.children.iter().any(|&child| reaches(placed, child)))
}

/// A kind that draws and lays out but takes no press of its own.
pub(crate) fn passive(widget: &crate::widget::node::Widget) -> bool {
    matches!(
        widget.kind.as_str(),
        crate::vocabulary::words::LABEL
            | crate::vocabulary::words::PANEL
            | crate::vocabulary::words::ROW
            | crate::vocabulary::words::COLUMN
            | crate::vocabulary::words::GRID
            | crate::vocabulary::words::STACK
            | crate::vocabulary::words::SCROLL
            | crate::vocabulary::words::PROGRESS_BAR
            | crate::vocabulary::words::VIEWPORT
    )
}
