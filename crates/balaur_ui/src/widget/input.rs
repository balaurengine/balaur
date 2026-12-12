//! What the draw saw, applied inside the next tick.
//!
//! egui pumps its events during the render pass, which runs after the tick and
//! not at all headless. Acting on a click there moved the digest of a tick no
//! recording could reproduce, and a click's handler never ran on a replay or
//! under `--headless`. The draw now only reports what it saw; this takes that
//! report at the top of the next tick, from a resource a recording carries.

use crate::widget::graph;
use crate::widget::view::Pointed;
use balaur_core::hecs::{Entity, World};
use balaur_core::{Engine, Stage, hooks, replay};
use balaur_script::Value;
use serde::{Deserialize, Serialize};

use crate::vocabulary::keys as k;
use crate::vocabulary::words as w;
use crate::widget::layer::Edit;
use crate::widget::node::{Widget, WidgetFields};
use crate::widget::properties::{Numeral, SharedProperties, WidgetProperties};
use crate::widget::schema::follow;

/// How a frame names a widget: its stable id, and its entity bits for a tree
/// built by hand. Bits alone would not survive the respawn a rollback does.
type WidgetKey = (String, u64);

/// One frame of widget input, in the form a recording replays.
///
/// Registered as a replay resource under `ui`, so a verified session feeds the
/// same clicks back rather than asking a window that is not there.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct WidgetInputSnapshot {
    clicked: Vec<WidgetKey>,
    /// The widget focus arrived at, recorded only on the frame it changed.
    focused: Option<WidgetKey>,
    edits: Vec<(WidgetKey, Edit)>,
}

/// What the last draw reported and no tick has taken yet.
#[derive(Default)]
pub struct WidgetInputBuffer(Option<WidgetInputSnapshot>);

/// The watch that says whose hearers of a click may have changed.
pub(crate) struct ClickHearers(balaur_core::events::HearerWatch);

/// Whether a click on this widget is heard: by a row on its node, its
/// script's `on_pointer_click`, a listener or a waiter naming it, or the
/// handler its control table names; a `view`'s `view_clicked` too. What a label, a panel or a picture
/// senses a click for.
fn hears_click(eng: &Engine, entity: Entity) -> bool {
    [hooks::POINTER_CLICK, VIEW_CLICKED_EVENT]
        .into_iter()
        .any(|event| heard_on(eng, entity, event))
}

/// Whether `event` from this node is heard: by its control table's handler,
/// a row on it, its script, a listener or a waiter naming it.
fn heard_on(eng: &Engine, entity: Entity, event: &str) -> bool {
    crate::widget::write::hears(eng, entity, event)
        || balaur_core::events::is_heard_on(eng, entity, event)
}

/// Bring each widget whose hearers may have changed to know whether its
/// click is heard, and a `view` whether its pointer is. Before the pass reads them, so a row written this tick
/// is clicked this pass, and every tick, so a run that never draws keeps none.
pub(crate) fn follow_hearers(eng: &Engine) {
    let Some(watch) = eng.try_resource::<ClickHearers>() else {
        return;
    };
    let watch = watch.borrow().0;
    let (_, nodes) = balaur_core::events::take_changed_hearers(eng, watch);
    for entity in nodes {
        if !eng.world().contains(entity) {
            continue;
        }
        let hears = hears_click(eng, entity);
        let pointer = heard_on(eng, entity, VIEW_POINTER_EVENT);
        let world = eng.world();
        let Ok(mut widget) = world.get::<&mut Widget>(entity) else {
            continue;
        };
        if (widget.hears_click, widget.hears_pointer) != (hears, pointer) {
            widget.hears_click = hears;
            widget.hears_pointer = pointer;
            crate::widget::arena::widget_changed(entity);
        }
    }
}

pub(crate) fn register(reg: &mut balaur_plugin::Registry<'_>) {
    let clicks = balaur_core::events::watch_hearers(
        reg.engine(),
        &[hooks::POINTER_CLICK, VIEW_CLICKED_EVENT, VIEW_POINTER_EVENT],
    );
    reg.insert_resource(ClickHearers(clicks));
    reg.insert_resource(WidgetInputBuffer::default());
    reg.insert_resource(Hovered::default());
    reg.insert_resource(Shown::default());
    reg.insert_resource(crate::widget::shut::install());
    reg.insert_resource(WidgetInputSnapshot::default());
    reg.add_replay_resource::<WidgetInputSnapshot>(w::general::UI);
    // After core's replay restore, which is the first system in the stage, and
    // before `update`, so a handler runs in the tick that owns the click.
    reg.add_system(Stage::First, apply_system);
}

fn key_of(world: &World, entity: Entity) -> WidgetKey {
    (
        balaur_core::ids::of(world, entity).unwrap_or_default(),
        entity.to_bits().get(),
    )
}

/// The widget a key names now, which is a different entity after a respawn.
fn resolve(eng: &Engine, key: &WidgetKey) -> Option<Entity> {
    let world = eng.world();
    if !key.0.is_empty()
        && let Some(entity) = balaur_core::ids::find(&world, eng.root(), &key.0)
    {
        return Some(entity);
    }
    let entity = Entity::from_bits(key.1)?;
    world.contains(entity).then_some(entity)
}

/// Hand one pass's clicks, edits and focus arrival to the next tick.
///
/// Nothing is written to the world here: the draw walks a snapshot of the
/// tree, and a handler may free or reparent the nodes it is walking.
pub(crate) fn record(
    eng: &Engine,
    clicked: &[Entity],
    edits: Vec<(Entity, Edit)>,
    focused: Option<Entity>,
) {
    let (hit, arrived, changes) = {
        let world = eng.world();
        (
            clicked
                .iter()
                .map(|&e| key_of(&world, e))
                .collect::<Vec<_>>(),
            focused.map(|e| key_of(&world, e)),
            edits
                .into_iter()
                .map(|(entity, edit)| (key_of(&world, entity), edit))
                .collect::<Vec<_>>(),
        )
    };
    let buffer = eng.resource::<WidgetInputBuffer>();
    let mut buffer = buffer.borrow_mut();
    // Added to, not replaced: a display faster than the tick draws twice
    // between two ticks, and neither pass's clicks may be dropped.
    let frame = buffer.0.get_or_insert_with(WidgetInputSnapshot::default);
    for key in hit {
        if !frame.clicked.contains(&key) {
            frame.clicked.push(key);
        }
    }
    if arrived.is_some() {
        frame.focused = arrived;
    }
    // In order, so the last width a drag reported is the one that lands.
    frame.edits.extend(changes);
}

/// Click a widget as the pointer would, settled at the next tick: no window
/// or draw pass needed, so a headless harness drives the game with it. False,
/// and nothing clicked, for a node a pointer could not click: hidden, left
/// out (a row of a menu that is shut, `widget::shut`), disabled, or no widget
/// at all. `hidden` clicks such a one anyway, as a test emitting a button's
/// signal does; a disabled one never. A click opens and shuts menus as a
/// pointer's does, and puts the caret in a field as a pointer's does.
pub fn click(eng: &Engine, entity: Entity, hidden: bool) -> bool {
    click_at(eng, entity, None, hidden)
}

/// [`click`], landing at `at` in the window's design pixels: on a `view`, it
/// says `view_clicked` there as a pointer's click does.
pub fn click_at(eng: &Engine, entity: Entity, at: Option<[f32; 2]>, hidden: bool) -> bool {
    let clickable = {
        let world = eng.world();
        // Shown as the tree stands now, as `visible_in_tree` answers, before
        // the frame's sync copies a change down; a shut menu's row takes none.
        let shown = hidden
            || (balaur_core::scene::composed_appearance(&world, entity).visible
                && !crate::widget::shut::hidden_by(eng, &world, entity));
        let enabled = world.get::<&Widget>(entity).is_ok_and(|w| !w.disabled);
        shown && enabled
    };
    if clickable {
        let on_view = at.filter(|_| {
            eng.world()
                .get::<&Widget>(entity)
                .is_ok_and(|widget| widget.kind == w::VIEW)
        });
        let mut edits: Vec<_> = on_view
            .map(|point| (entity, Edit::View(Pointed::Click(point))))
            .into_iter()
            .collect();
        edits.extend(crate::widget::shut::after_click(&eng.world(), entity));
        record(eng, &[entity], edits, None);
        take_caret(eng, entity);
    }
    clickable
}

/// A click into a field is focus arriving there, caret and all, as
/// `ui::set_focus` puts it: the next draw takes it and says `focus_entered`.
fn take_caret(eng: &Engine, entity: Entity) {
    let types = eng
        .world()
        .get::<&Widget>(entity)
        .is_ok_and(|widget| crate::widget::focus::typed_into(&widget.kind));
    if !types {
        return;
    }
    if let Some(focus) = eng.try_resource::<crate::UiFocus>() {
        let mut focus = focus.borrow_mut();
        focus.focused = Some(entity);
        focus.taking = true;
    }
}

/// Pick the option at `index` of a `text_field`'s `options` as Enter or a
/// press on its menu would, settled at the next tick, the menu hung or not:
/// the field says `option_picked`. False for a disabled widget or an index
/// past its options.
pub fn pick_option(eng: &Engine, entity: Entity, index: usize) -> bool {
    let option = eng
        .world()
        .get::<&Widget>(entity)
        .ok()
        .filter(|widget| !widget.disabled && widget.kind == w::TEXT_FIELD)
        .and_then(|widget| widget.options.get(index).map(ToString::to_string));
    let Some(option) = option else {
        return false;
    };
    record(
        eng,
        &[],
        vec![(entity, Edit::OptionPicked(index, option))],
        None,
    );
    true
}

/// What `option_picked` and `option_walked` carry: the option's words and
/// its index.
fn option_picked(index: usize, option: &str) -> Value {
    Value::Map(vec![
        (w::OPTION.into(), Value::Str(option.to_owned())),
        (
            w::INDEX.into(),
            Value::Int(i64::try_from(index).unwrap_or(i64::MAX)),
        ),
    ])
}

/// Submit a `text_field` as Enter would, settled at the next tick: the text lands
/// on the widget and it says `submitted`, then `enter_pressed`. What a headless harness types with, and
/// what proves a written control hears it.
pub fn submit(eng: &Engine, entity: Entity, text: &str) -> bool {
    let writable = eng
        .world()
        .get::<&Widget>(entity)
        .is_ok_and(|widget| !widget.disabled);
    if writable {
        record(
            eng,
            &[],
            vec![
                (entity, Edit::Submit(text.to_owned())),
                (entity, Edit::EnterPressed(text.to_owned())),
            ],
            None,
        );
    }
    writable
}

/// Change a widget's value as the reader would, settled at the next tick: the
/// value lands and the widget announces `value_changed`. A number sets a slider or a
/// number field, a colour a swatch, a boolean a fold, and text a field, a
/// dropdown's pick, a list's row or a tab. False for a disabled widget or a
/// value its kind does not take.
pub fn edit(eng: &Engine, entity: Entity, value: &Value) -> bool {
    let edit = {
        let world = eng.world();
        let Ok(widget) = world.get::<&Widget>(entity) else {
            return false;
        };
        if widget.disabled {
            return false;
        }
        let kind = widget.kind.as_str();
        match value {
            Value::Num(n) => Some(Edit::Value(*n as f32)),
            Value::Int(n) => Some(Edit::Value(*n as f32)),
            Value::Bool(open) => Some(Edit::Open(*open)),
            Value::Color(rgba) => Some(Edit::Color(*rgba)),
            Value::Str(text) if kind == w::DROPDOWN || kind == w::MENU => {
                Some(Edit::Choice(text.clone()))
            }
            Value::Str(text) if kind == w::LIST || kind == w::TREE || kind == w::TABLE => {
                Some(Edit::Picked(text.clone(), Vec::new()))
            }
            Value::Str(text) if kind == w::TABS => Some(Edit::Active(text.clone())),
            Value::Str(text) => Some(Edit::Text(text.clone())),
            _ => None,
        }
    };
    let Some(edit) = edit else {
        return false;
    };
    record(eng, &[], vec![(entity, edit)], None);
    true
}

/// What a widget announces from its own node when its value changes, and
/// when a field is submitted, with the new value: a `[[nodes.bindings.rows]]`
/// row answers `emitted:value_changed` on any node's script, as a Godot signal
/// connected in a scene does. A click is `pointer_click`, as a world node's.
pub const VALUE_CHANGED_EVENT: &str = "value_changed";
pub const SUBMITTED_EVENT: &str = "submitted";
/// What a field emits when Enter is pressed in it, with its text, after
/// `submitted`: a form's send, where `submitted` also hears a click away.
pub const ENTER_PRESSED_EVENT: &str = "enter_pressed";
/// What a `text_field` emits when one of its `options` is picked from the
/// menu under it, or by `ui::click(field, { option: index })`, with
/// `{ option, index }`: its words and its place in `options`.
pub const OPTION_PICKED_EVENT: &str = "option_picked";
/// What a `text_field` emits when its menu walks to another row, by an
/// arrow or the pointer over it, before anything is picked, with
/// `{ option, index }`.
pub const OPTION_WALKED_EVENT: &str = "option_walked";

/// What a `[url]` span emits when it is clicked, with its target.
pub const LINK_CLICKED_EVENT: &str = "link_clicked";

/// What a `code` widget emits when its gutter is clicked, with the line.
pub const GUTTER_CLICKED_EVENT: &str = "gutter_clicked";
/// What a `view` emits when it is clicked, beside its `pointer_click`, with
/// where the click landed in the window's design pixels: what
/// `render::view_point` turns into the point of the world its camera shows.
pub const VIEW_CLICKED_EVENT: &str = "view_clicked";
/// What a `view` emits as the pointer moves over it, a press on it is
/// dragged, the wheel turns over it and two fingers pinch on it, with
/// `{ what, at, turn, unit, scale, start, delta, shift, ctrl, alt, cmd }`:
/// `what` is `move`, `drag`, `wheel` or `pinch`, `at` where the pointer is in
/// the window's design pixels, `turn` the wheel's `[x, y]` in its `unit`,
/// `pixel`, `line` or `page`, `scale` the pinch's factor, as
/// `pointer_gestured` says it, and the keys held. A `drag` is a press moved
/// past egui's threshold, said each pass it moves with the press's `start`
/// and the `delta` since the last, held past the view's edge and never also
/// a click or a `move`. A pass's turns are one `wheel` for each unit, summed,
/// and its pinches one `pinch`. A view whose wheel is heard takes it from the
/// page it scrolls in; it says the pointer leaving as any widget does,
/// `pointer_exit`.
pub const VIEW_POINTER_EVENT: &str = "view_pointer";
/// What a `code` widget emits when its caret moved, with `{ x, y, index }`:
/// where a completion list opens, and what it completes.
pub const CARET_CHANGED_EVENT: &str = "caret_changed";

/// What a row view emits when a dragged row is dropped, with the row moved,
/// the row it landed on, and where it went.
pub const MOVED_EVENT: &str = "moved";

/// What a `list` emits when a card dragged out of it is let go, with the card.
pub const DROPPED_EVENT: &str = "dropped";

/// What a `list` or `tree` emits when a mark on a row is clicked, with the row
/// and the mark's name.
pub const MARKED_EVENT: &str = "marked";

/// What a widget emits when the primary button clicks twice over it, when
/// focus arrives at it, and when focus leaves it.
pub const DOUBLE_CLICKED_EVENT: &str = "double_clicked";
pub const FOCUS_ENTERED_EVENT: &str = "focus_entered";
pub const FOCUS_EXITED_EVENT: &str = "focus_exited";

/// What a widget emits once a drag or a typed number that changed its value
/// is over, when a row is double-clicked, and when a tree row folds.
pub const COMMITTED_EVENT: &str = "committed";
pub const ACTIVATED_EVENT: &str = "activated";
pub const FOLDED_EVENT: &str = "folded";
/// What a widget emits when its popup, dialog or window comes up and goes
/// away, and when its `scroll_offset` moves.
pub const OPENED_EVENT: &str = "opened";
pub const CLOSED_EVENT: &str = "closed";
pub const SCROLLED_EVENT: &str = "scrolled";
/// What a `window` emits when its close button is pressed, before it shuts
/// or, with `hide_on_close` off, instead of shutting.
pub const CLOSE_REQUESTED_EVENT: &str = "close_requested";
/// What a widget emits when the box it was laid out in moved or changed size,
/// with the box: only from a node someone listens to it on, and once for a
/// node that stopped drawing, with an empty box.
pub const RESIZED_EVENT: &str = "resized";
/// What the UI says from no node when text was pasted and no field took it,
/// with the text: the platform clipboard is not readable on demand.
pub const PASTED_EVENT: &str = "pasted";
/// What the UI says from no node when an image was pasted and no field took
/// it, with its `{ width, height }`: `ui::save_pasted_image` writes it out.
pub const IMAGE_PASTED_EVENT: &str = "image_pasted";

/// Which widgets the pointer was over at the end of the last pass.
#[derive(Default)]
pub(crate) struct Hovered(Vec<Entity>);

/// Which widgets had a popup, a dialog or a window up at the end of the last
/// pass.
#[derive(Default)]
pub(crate) struct Shown(Vec<Entity>);

/// What the pass saw over its whole length: the pointer's edits, and each
/// popup, dialog and window that came up or went away.
/// Say `image_pasted` for an image pasted where no field took it, and keep
/// the image for `ui::save_pasted_image`. Every pass, as the pasted text is
/// read: a pass that draws nothing still saw the paste.
pub(crate) fn hear_pasted_image(eng: &Engine, ctx: &egui::Context) {
    if ctx.egui_wants_keyboard_input() || !balaur_core::events::heard(eng, IMAGE_PASTED_EVENT) {
        return;
    }
    let image = ctx.input(|i| {
        i.events.iter().rev().find_map(|event| match event {
            egui::Event::PasteImage(image) => Some(image.clone()),
            _ => None,
        })
    });
    let Some(image) = image else {
        return;
    };
    let [width, height] = image.size;
    eng.resource::<crate::UiState>().borrow_mut().pasted_image = Some(image);
    balaur_core::events::emit(
        eng,
        IMAGE_PASTED_EVENT,
        Value::Map(vec![
            (
                k::WIDTH.into(),
                Value::Int(i64::try_from(width).unwrap_or(i64::MAX)),
            ),
            (
                k::HEIGHT.into(),
                Value::Int(i64::try_from(height).unwrap_or(i64::MAX)),
            ),
        ]),
    );
}

pub(crate) fn pass_edits(
    eng: &Engine,
    ctx: &egui::Context,
    painting: &crate::widget::layer::Painting<'_>,
) -> Vec<(Entity, Edit)> {
    let mut out = pointer_edits(eng, ctx, &painting.under);
    let shown = &painting.shown;
    let was = std::mem::replace(&mut eng.resource::<Shown>().borrow_mut().0, shown.clone());
    out.extend(
        shown
            .iter()
            .filter(|e| !was.contains(e))
            .map(|e| (*e, Edit::Opened)),
    );
    out.extend(
        was.iter()
            .filter(|e| !shown.contains(e))
            .map(|e| (*e, Edit::Closed)),
    );
    out
}

/// The pointer's edits for this pass: enter and exit for every widget it
/// came over or left, and the button presses over the innermost one.
fn pointer_edits(eng: &Engine, ctx: &egui::Context, under: &[Entity]) -> Vec<(Entity, Edit)> {
    let mut out = Vec::new();
    let was = std::mem::replace(
        &mut eng.resource::<Hovered>().borrow_mut().0,
        under.to_vec(),
    );
    out.extend(
        under
            .iter()
            .filter(|e| !was.contains(e))
            .map(|e| (*e, Edit::Entered)),
    );
    out.extend(
        was.iter()
            .filter(|e| !under.contains(e))
            .map(|e| (*e, Edit::Left)),
    );
    let Some(innermost) = under.last().copied() else {
        return out;
    };
    let buttons = [
        egui::PointerButton::Primary,
        egui::PointerButton::Secondary,
        egui::PointerButton::Middle,
    ];
    ctx.input(|i| {
        for (button, name) in buttons.into_iter().zip(balaur_core::hooks::BUTTONS) {
            if i.pointer.button_pressed(button) {
                out.push((innermost, Edit::Pressed(name.to_string())));
            }
            if i.pointer.button_released(button) {
                out.push((innermost, Edit::Released(name.to_string())));
            }
        }
        if i.pointer
            .button_double_clicked(egui::PointerButton::Primary)
        {
            out.push((innermost, Edit::DoubleClicked));
        }
    });
    out
}

/// Every event a widget announces from its node past the pointer's own, with
/// what it carries.
pub(crate) const EVENTS: &[(&str, &str)] = &[
    (VALUE_CHANGED_EVENT, "the new value"),
    (SUBMITTED_EVENT, "the text"),
    (ENTER_PRESSED_EVENT, "the text"),
    (OPTION_PICKED_EVENT, "`{ option, index }`"),
    (OPTION_WALKED_EVENT, "`{ option, index }`"),
    (LINK_CLICKED_EVENT, "the link's target"),
    (GUTTER_CLICKED_EVENT, "the line"),
    (
        VIEW_CLICKED_EVENT,
        "where it landed, a `Vec2` in the window's design pixels",
    ),
    (
        VIEW_POINTER_EVENT,
        "`{ what, at, turn, unit, scale, start, delta, shift, ctrl, alt, cmd }`",
    ),
    (CARET_CHANGED_EVENT, "`{ x, y, index }`"),
    (MOVED_EVENT, "`[moved, target, side]`"),
    (DROPPED_EVENT, "the card"),
    (MARKED_EVENT, "`{ row, mark }`"),
    (DOUBLE_CLICKED_EVENT, "nil"),
    (FOCUS_ENTERED_EVENT, "nil"),
    (FOCUS_EXITED_EVENT, "nil"),
    (
        COMMITTED_EVENT,
        "the value, once the drag or the typing is over",
    ),
    (ACTIVATED_EVENT, "the row double-clicked"),
    (FOLDED_EVENT, "`{ row, open }`"),
    (OPENED_EVENT, "nil"),
    (CLOSED_EVENT, "nil"),
    (SCROLLED_EVENT, "the offset, `[x, y]`"),
    (CLOSE_REQUESTED_EVENT, "nil"),
    (graph::LINKED_EVENT, "`{ from, output, to, input }`"),
    (graph::UNLINKED_EVENT, "`{ from, output, to, input }`"),
    (graph::NODE_MOVED_EVENT, "`{ node, at }`"),
    (graph::NODE_PICKED_EVENT, "the child's name"),
    (graph::LINK_PICKED_EVENT, "the link's place in `links`"),
    (
        RESIZED_EVENT,
        "`{ x, y, width, height }`, while someone listens on the node",
    ),
];

/// Say `pasted` for a paste no field took, where someone listens for it.
pub(crate) fn hear_paste(eng: &Engine, ctx: &egui::Context) {
    if ctx.egui_wants_keyboard_input() || !balaur_core::events::heard(eng, PASTED_EVENT) {
        return;
    }
    let pasted = ctx.input(|i| {
        i.events.iter().rev().find_map(|event| match event {
            egui::Event::Paste(text) => Some(text.clone()),
            _ => None,
        })
    });
    if let Some(text) = pasted {
        balaur_core::events::emit(eng, PASTED_EVENT, Value::Str(text));
    }
}

/// Whether a recording replays this widget: it is in the subtree
/// `debugger.set_scope` names, or no subtree is named. One that is gone is the
/// recording's, which named it.
fn replayed(eng: &Engine, key: &WidgetKey) -> bool {
    let Some(game) = eng.debug_scope() else {
        return true;
    };
    resolve(eng, key).is_none_or(|entity| balaur_core::scene::is_within(&eng.world(), entity, game))
}

/// A replayed tick's input: the recording's for the widgets it replays, the
/// draw's for every other one, which is a tool hosting the game.
fn replayed_frame(
    eng: &Engine,
    recorded: WidgetInputSnapshot,
    drawn: WidgetInputSnapshot,
) -> WidgetInputSnapshot {
    let mut frame = WidgetInputSnapshot {
        clicked: recorded
            .clicked
            .into_iter()
            .filter(|key| replayed(eng, key))
            .collect(),
        focused: recorded.focused.filter(|key| replayed(eng, key)),
        edits: recorded
            .edits
            .into_iter()
            .filter(|(key, _)| replayed(eng, key))
            .collect(),
    };
    frame
        .clicked
        .extend(drawn.clicked.into_iter().filter(|key| !replayed(eng, key)));
    if let Some(focused) = drawn.focused.filter(|key| !replayed(eng, key)) {
        frame.focused = Some(focused);
    }
    frame.edits.extend(
        drawn
            .edits
            .into_iter()
            .filter(|(key, _)| !replayed(eng, key)),
    );
    frame
}

/// The widget input this tick applies. A re-simulated tick applies what its
/// first run had and leaves the draw's report to the live tick after it. A
/// replayed tick keeps nothing, so a paused replay does not apply it again.
/// `true` beside it where the tick hands the frame back once applied: a
/// re-simulated tick's for the next one, a live tick's for the recording.
fn this_frame(eng: &Engine) -> (WidgetInputSnapshot, bool) {
    let kept = eng.resource::<WidgetInputSnapshot>();
    if balaur_core::rollback::is_resimulating(eng) {
        return (std::mem::take(&mut *kept.borrow_mut()), true);
    }
    let drawn = eng
        .resource::<WidgetInputBuffer>()
        .borrow_mut()
        .0
        .take()
        .unwrap_or_default();
    if replay::is_playing(eng) {
        let recorded = std::mem::take(&mut *kept.borrow_mut());
        return (replayed_frame(eng, recorded, drawn), false);
    }
    (drawn, true)
}

fn apply_system(eng: &Engine, _dt: f32) {
    follow_hearers(eng);
    let (frame, keep) = this_frame(eng);
    // In the order they happened: a press and its release, the click they
    // made, then the check that click flipped.
    let mut said = Vec::new();
    let mut flipped = Vec::new();
    let mut keys = Resolved::default();
    settle_edits(eng, &frame.edits, &mut said, &mut keys);
    settle_clicks(eng, &frame.clicked, &mut said, &mut flipped, &mut keys);
    said.append(&mut flipped);
    // copy: found once the handlers ran, which may free the node it names.
    let focused = frame.focused.clone();
    // Put back before a handler runs, which may record what the next tick takes.
    if keep {
        *eng.resource::<WidgetInputSnapshot>().borrow_mut() = frame;
    }
    // The controls hear their edits and clicks here, and whom each calls
    // is found before any handler runs, which may reshape the tree.
    let mut heard = crate::widget::write::heard(eng, &said).into_iter();
    // Each is the node's own event: its rows and its `on_<name>` now, its
    // listeners at the next pump.
    for (entity, event, value) in said {
        balaur_core::events::announce(eng, entity, event, value);
        if let Some(Some(call)) = heard.next() {
            call.run(eng);
        }
    }
    if let Some(entity) = focused.and_then(|key| resolve(eng, &key)) {
        balaur_core::events::announce(eng, entity, FOCUS_ENTERED_EVENT, Value::Nil);
    }
}

/// The widgets a tick's keys named, each looked up once: a key with a stable
/// id is found by walking the tree, and a hover's enter and a press share one.
#[derive(Default)]
struct Resolved<'a>(Vec<(&'a WidgetKey, Option<Entity>)>);

impl<'a> Resolved<'a> {
    fn of(&mut self, eng: &Engine, key: &'a WidgetKey) -> Option<Entity> {
        if let Some((_, found)) = self.0.iter().find(|(held, _)| *held == key) {
            return *found;
        }
        let found = resolve(eng, key);
        self.0.push((key, found));
        found
    }
}

/// One edit written onto the properties of the widget it names, the widget's
/// fields brought after them, and what the edit says pushed onto `said`.
/// Whether it wrote a property.
fn settle_one(
    entity: Entity,
    asked: &mut WidgetProperties,
    widget: &mut WidgetFields,
    edit: &Edit,
    said: &mut Vec<(Entity, &'static str, Value)>,
) -> bool {
    let keys = written(asked, edit);
    if !keys.is_empty() {
        follow(widget, asked, keys);
    }
    let saying = match edit {
        Edit::Width(_) | Edit::Height(_) | Edit::Moved(_) | Edit::Widths(_) | Edit::Sorted(..) => {
            None
        }
        Edit::Active(name) => Some((VALUE_CHANGED_EVENT, Value::Str(name.clone()))),
        Edit::Text(text) => Some((VALUE_CHANGED_EVENT, Value::Str(text.clone()))),
        Edit::Submit(text) => Some((SUBMITTED_EVENT, Value::Str(text.clone()))),
        Edit::EnterPressed(text) => Some((ENTER_PRESSED_EVENT, Value::Str(text.clone()))),
        Edit::Value(value) => Some((VALUE_CHANGED_EVENT, Value::Num(f64::from(*value)))),
        Edit::Open(open) => Some((VALUE_CHANGED_EVENT, Value::Bool(*open))),
        Edit::Color(rgba) => Some((VALUE_CHANGED_EVENT, Value::Color(*rgba))),
        Edit::Choice(choice) => Some((VALUE_CHANGED_EVENT, Value::Str(choice.clone()))),
        Edit::Picked(row, rows) => Some((VALUE_CHANGED_EVENT, picked(widget.multi, row, rows))),
        Edit::Dropped(moved, target, side) => {
            let parts = [moved, target, side]
                .into_iter()
                // copy: the event takes its own.
                .map(|part| Value::Str(part.clone()))
                .collect();
            Some((MOVED_EVENT, Value::List(parts)))
        }
        Edit::Carried(card) => Some((DROPPED_EVENT, Value::Str(card.clone()))),
        Edit::Marked(row, mark) => Some((MARKED_EVENT, marked(row, mark))),
        // Written nowhere: a link and a gutter mark are the script's to act on.
        Edit::Link(target) => Some((LINK_CLICKED_EVENT, Value::Str(target.clone()))),
        Edit::Gutter(line) => Some((GUTTER_CLICKED_EVENT, Value::Int(*line))),
        Edit::View(Pointed::Click(point)) => Some((VIEW_CLICKED_EVENT, Value::Vec2(*point))),
        Edit::View(Pointed::Over(said)) => Some((VIEW_POINTER_EVENT, said.clone())),
        Edit::OptionPicked(index, option) => {
            Some((OPTION_PICKED_EVENT, option_picked(*index, option)))
        }
        Edit::OptionWalked(index, option) => {
            Some((OPTION_WALKED_EVENT, option_picked(*index, option)))
        }
        Edit::Linked(wire) => Some((graph::LINKED_EVENT, wire.said())),
        Edit::Unlinked(wire) => Some((graph::UNLINKED_EVENT, wire.said())),
        Edit::NodePicked(node) => Some((graph::NODE_PICKED_EVENT, Value::Str(node.clone()))),
        Edit::LinkPicked(link) => Some((graph::LINK_PICKED_EVENT, Value::Int(*link))),
        Edit::NodeMoved(node, to) => Some((graph::NODE_MOVED_EVENT, graph::moved_said(node, *to))),
        Edit::GraphView(..) | Edit::GraphPlaced(_) => None,
        _ => heard(edit),
    };
    if let Some((event, value)) = saying {
        said.push((entity, event, value));
    }
    !keys.is_empty()
}

/// What an edit writes onto the properties, and the keys it wrote: where
/// the reader left a drag, a pick or a keystroke, for `get` to report and
/// the widget to follow.
fn written(asked: &mut WidgetProperties, edit: &Edit) -> &'static [&'static str] {
    match edit {
        Edit::Width(width) => {
            asked.width = *width;
            &[k::WIDTH]
        }
        Edit::Height(height) => {
            asked.height = *height;
            &[k::HEIGHT]
        }
        Edit::Moved([dx, dy]) => {
            let (sx, sy) = crate::widget::window::drag_signs(&asked.anchor.0);
            asked.x += dx * sx;
            asked.y += dy * sy;
            &[k::X, k::Y]
        }
        Edit::Text(text) | Edit::Submit(text) => {
            asked.text = text.as_str().into();
            &[k::TEXT]
        }
        // A dropdown shows what was picked; a menu keeps its caption.
        Edit::Choice(choice) if asked.kind.0 != w::MENU => {
            asked.text = choice.as_str().into();
            &[k::TEXT]
        }
        Edit::Picked(row, _) => {
            asked.text = row.as_str().into();
            &[k::TEXT]
        }
        _ => &[],
    }
}

/// What the pointer, focus or a finished gesture did, as the event it is.
fn heard(edit: &Edit) -> Option<(&'static str, Value)> {
    let said = match edit {
        Edit::Entered => (hooks::POINTER_ENTER, Value::Nil),
        Edit::Left => (hooks::POINTER_EXIT, Value::Nil),
        Edit::Pressed(button) => (hooks::POINTER_DOWN, Value::Str(button.clone())),
        Edit::Released(button) => (hooks::POINTER_UP, Value::Str(button.clone())),
        Edit::DoubleClicked => (DOUBLE_CLICKED_EVENT, Value::Nil),
        Edit::Blurred => (FOCUS_EXITED_EVENT, Value::Nil),
        Edit::Committed(value) => (COMMITTED_EVENT, Value::Num(f64::from(*value))),
        Edit::ColorCommitted(rgba) => (COMMITTED_EVENT, Value::Color(*rgba)),
        // A row double-clicked, or a `graph`'s child.
        Edit::Activated(row) => (ACTIVATED_EVENT, Value::Str(row.clone())),
        Edit::Folded(row, open) => {
            let said = vec![
                (k::ROW.into(), Value::Str(row.clone())),
                (k::OPEN.into(), Value::Bool(*open)),
            ];
            (FOLDED_EVENT, Value::Map(said))
        }
        Edit::Opened => (OPENED_EVENT, Value::Nil),
        Edit::Closed => (CLOSED_EVENT, Value::Nil),
        Edit::Scrolled(offset) => (SCROLLED_EVENT, Value::Vec2(*offset)),
        Edit::Caret(x, y, index) => (
            CARET_CHANGED_EVENT,
            Value::Map(vec![
                (k::X.into(), Value::Num(f64::from(*x))),
                (k::Y.into(), Value::Num(f64::from(*y))),
                (
                    "index".into(),
                    Value::Int(i64::try_from(*index).unwrap_or(i64::MAX)),
                ),
            ]),
        ),
        Edit::CloseRequested => (CLOSE_REQUESTED_EVENT, Value::Nil),
        _ => return None,
    };
    Some(said)
}

/// What a `marked` event carries: the row, and the name of the mark on it.
fn marked(row: &str, mark: &str) -> Value {
    Value::Map(vec![
        (k::ROW.into(), Value::Str(row.to_owned())),
        (k::MARK.into(), Value::Str(mark.to_owned())),
    ])
}

/// What a row pick says: the whole set where the widget holds many, and the
/// row hit where it holds one.
fn picked(multi: bool, row: &str, rows: &[String]) -> Value {
    if multi {
        // copy: the event takes its own.
        return Value::List(rows.iter().map(|row| Value::Str(row.clone())).collect());
    }
    Value::Str(row.to_owned())
}

/// Apply a dragged seam, a chosen tab or typed text to the widget that owns
/// it, and collect what each says.
fn settle_edits<'a>(
    eng: &Engine,
    edits: &'a [(WidgetKey, Edit)],
    said: &mut Vec<(Entity, &'static str, Value)>,
    keys: &mut Resolved<'a>,
) {
    for (key, edit) in edits {
        let Some(entity) = keys.of(eng, key) else {
            continue;
        };
        // Raised on a node that need not be a widget.
        if let Edit::Shortcut(name) = edit {
            said.push((
                entity,
                crate::widget::shortcuts::SHORTCUT_PRESSED_EVENT,
                Value::Str(name.clone()),
            ));
            continue;
        }
        {
            let world = eng.world();
            let (Ok(mut asked), Ok(mut widget)) = (
                world.get::<&mut SharedProperties>(entity),
                world.get::<&mut Widget>(entity),
            ) else {
                continue;
            };
            // Only an edit that wrote a property leaves the arena's copy stale:
            // a hover or a press is painted from egui's state, a scroll's one
            // number is taken in place, and a row beside it says so itself.
            if settle_one(entity, &mut asked, &mut widget, edit, said) {
                crate::widget::arena::widget_changed(entity);
            }
        }
        besides_written(eng, entity, edit);
    }
}

/// A scroll the reader moved, written onto `widget_scroll` and the widget's
/// own row; a node that never held `widget_scroll` is given it.
fn scrolled_to(eng: &Engine, entity: Entity, offset: [f32; 2]) {
    use crate::widget::beside::{self, Beside as _, WidgetScroll};
    {
        let world = eng.world();
        let (Ok(mut held), Ok(mut widget)) = (
            world.get::<&mut WidgetScroll>(entity),
            world.get::<&mut Widget>(entity),
        ) else {
            drop(world);
            beside::edit::<WidgetScroll>(eng, entity, &[k::SCROLL_OFFSET], |held| {
                held.scroll_offset = offset;
            });
            return;
        };
        if !WidgetScroll::reads(&widget.kind) {
            return;
        }
        held.scroll_offset = offset;
        held.put_row(&mut widget, k::SCROLL_OFFSET);
    }
    crate::widget::arena::widget_scrolled(entity);
}

/// What an edit writes onto a component beside the widget, where the rows
/// it changes are a kind's own: a picked colour, a table's column shares
/// and the column it sorts by. Written down so the scene keeps them.
fn besides_written(eng: &Engine, entity: Entity, edit: &Edit) {
    use crate::widget::beside::{
        self, WidgetColorPicker, WidgetMenu, WidgetRange, WidgetTable, WidgetWindow,
    };
    use crate::widget::beside_box::{WidgetFold, WidgetTabs};
    use crate::widget::beside_controls::WidgetRows;
    match edit {
        Edit::Picked(_, rows) => {
            beside::edit::<WidgetRows>(eng, entity, &[k::SELECTION], |held| {
                held.selection = rows.iter().map(|row| row.as_str().into()).collect();
            });
        }
        Edit::Active(name) => {
            beside::edit::<WidgetTabs>(eng, entity, &[k::CURRENT_PAGE], |held| {
                held.current_page = name.as_str().into();
            });
        }
        // Whichever the kind reads: the other leaves the node as it is.
        Edit::Open(open) => {
            beside::edit::<WidgetFold>(eng, entity, &[k::OPEN], |held| held.open = *open);
            beside::edit::<WidgetWindow>(eng, entity, &[k::OPEN], |held| held.open = *open);
        }
        Edit::Showing(up) => {
            beside::edit::<WidgetMenu>(eng, entity, &[k::SHOWING], |held| held.showing = *up);
        }
        Edit::Value(value) => {
            beside::edit::<WidgetRange>(eng, entity, &[k::VALUE], |held| held.value = *value);
        }
        // Written down as well as heard, so `scroll_offset` reads back where
        // the reader left it.
        Edit::Scrolled(offset) => scrolled_to(eng, entity, *offset),
        Edit::Color(rgba) => {
            beside::edit::<WidgetColorPicker>(eng, entity, &[k::PICKED_COLOR], |held| {
                held.picked_color = *rgba;
            });
        }
        // The chrome a reader dragged, reported to nobody, as a seam between
        // two containers is.
        Edit::Widths(shares) => beside::edit::<WidgetTable>(eng, entity, &[k::WIDTHS], |held| {
            held.widths = shares.iter().copied().map(Numeral::of).collect();
        }),
        Edit::Sorted(column, reverse) => {
            beside::edit::<WidgetTable>(eng, entity, &[k::SORT, k::REVERSE], |held| {
                held.sort = column.as_str().into();
                held.reverse = *reverse;
            });
        }
        _ => graph_written(eng, entity, edit),
    }
}

/// What an edit of a `graph` writes: its links, its view and the link
/// picked on the graph, and where a child sits on the child.
fn graph_written(eng: &Engine, entity: Entity, edit: &Edit) {
    use crate::vocabulary::keys::graph as g;
    use crate::widget::beside::edit as write;
    use crate::widget::beside_box::WidgetChild;
    use crate::widget::graph::{WidgetGraph, linked, unlinked};
    match edit {
        Edit::Linked(wire) => write::<WidgetGraph>(eng, entity, &[g::LINKS], |held| {
            linked(&mut held.links, wire);
        }),
        Edit::Unlinked(wire) => write::<WidgetGraph>(eng, entity, &[g::LINKS], |held| {
            unlinked(&mut held.links, wire);
        }),
        Edit::LinkPicked(link) => write::<WidgetGraph>(eng, entity, &[g::PICKED_LINK], |held| {
            held.picked_link = *link;
        }),
        Edit::NodePicked(_) => write::<WidgetGraph>(eng, entity, &[g::PICKED_LINK], |held| {
            held.picked_link = -1;
        }),
        Edit::GraphView(pan, zoom) => {
            write::<WidgetGraph>(eng, entity, &[g::PAN, g::ZOOM], |held| {
                held.pan = *pan;
                held.zoom = *zoom;
            });
        }
        Edit::GraphPlaced(at) => write::<WidgetChild>(eng, entity, &[g::GRAPH_POSITION], |held| {
            held.graph_position = *at;
        }),
        _ => {}
    }
}

/// Tick what this frame's clicks tick: each click onto `said`, and each
/// check it flipped onto `changed`.
fn settle_clicks<'a>(
    eng: &Engine,
    clicked: &'a [WidgetKey],
    said: &mut Vec<(Entity, &'static str, Value)>,
    changed: &mut Vec<(Entity, &'static str, Value)>,
    keys: &mut Resolved<'a>,
) {
    let hit: Vec<Entity> = clicked.iter().filter_map(|key| keys.of(eng, key)).collect();
    // The grouped checks this tick ticked, unticked below: the rest of a
    // group are other widgets.
    let mut ticked: Vec<(Entity, smol_str::SmolStr)> = Vec::new();
    for entity in hit {
        // The primary button's, as a world node's click names its button.
        let button = Value::text(hooks::BUTTONS[0]);
        said.push((entity, hooks::POINTER_CLICK, button));
        let Some(click) = click_of(eng, entity) else {
            continue;
        };
        // A click on a check or toggle is the tick itself, by mouse or by
        // `accept`. One in a group is a radio: it ticks and stays ticked, and
        // the pass below unticks the rest of its group.
        if click.flips {
            let grouped = !click.radio_group.is_empty();
            // Grouped, a click picks: it ticks and a second click leaves it
            // ticked, because something in the group has to be. On its own, a
            // click flips.
            let now = grouped || !click.checked;
            set_checked(eng, entity, now);
            if now != click.checked {
                changed.push((entity, VALUE_CHANGED_EVENT, Value::Bool(now)));
            }
            if grouped {
                ticked.push((entity, click.radio_group));
            }
        }
    }
    for (struck, group) in &ticked {
        let others: Vec<Entity> = eng
            .world()
            .query::<(Entity, &Widget)>()
            .iter()
            .filter(|(entity, widget)| {
                *entity != *struck
                    && flips(widget)
                    && widget.radio_group == *group
                    && widget.checked
            })
            .map(|(entity, _)| entity)
            .collect();
        for entity in others {
            set_checked(eng, entity, false);
            changed.push((entity, VALUE_CHANGED_EVENT, Value::Bool(false)));
        }
    }
}

/// What a click on one widget has to know of it.
struct ClickOf {
    flips: bool,
    checked: bool,
    radio_group: smol_str::SmolStr,
}

fn click_of(eng: &Engine, entity: Entity) -> Option<ClickOf> {
    let world = eng.world();
    let widget = world.get::<&Widget>(entity).ok()?;
    Some(ClickOf {
        flips: flips(&widget),
        checked: widget.checked,
        radio_group: widget.radio_group.clone(),
    })
}

fn set_checked(eng: &Engine, entity: Entity, now: bool) {
    use crate::widget::beside::edit;
    use crate::widget::beside_controls::WidgetCheck;
    edit::<WidgetCheck>(eng, entity, &[k::CHECKED], |held| held.checked = now);
}

/// A widget a click ticks and unticks: a `checkbox`, or a `toggle` button.
fn flips(widget: &Widget) -> bool {
    widget.kind == w::CHECKBOX || widget.kind == w::SWITCH || widget.toggle
}
