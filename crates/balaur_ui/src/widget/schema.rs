//! The `widget` component: its definition, and the [`Widget`] the layer reads,
//! built from the [`WidgetProperties`] a scene or a script wrote.
//!
//! A write of one property or several redoes only the fields of the
//! [`Widget`] those properties fill, where each fills one alone: the editor
//! writes widget properties hundreds of times while it is used. Any other
//! write builds the [`Widget`] whole.

use std::sync::Arc;

use anyhow::{Result, anyhow, bail};
use balaur_core::Engine;
use balaur_core::components::derived::{Component, Fields, Written};
use balaur_core::components::{ApplyFn, ComponentDef, GetFn};
use balaur_core::hecs::Entity;
use balaur_plugin::Registry;

use crate::vocabulary::{keys as k, words as w};
use crate::widget::class_words;
use crate::widget::node::{Bits, EguiOptions, Widget, WidgetFields};
use crate::widget::properties::{Edge, SharedProperties, WidgetProperties};
use crate::widget::text_look::TextLook;

/// The class tables a widget was written with, in the order they apply:
/// each its class word and the properties it writes while the screen
/// answers to that word.
pub(crate) type ClassTables = Arc<[(&'static str, toml::map::Map<String, toml::Value>)]>;

/// The `widget` key: a [`WidgetProperties`] on the node, and the [`Widget`]
/// built from it beside.
///
/// Beside its properties a scene may write a table of them per screen class
/// (`[narrow]`, `[touch]`, ...), which the struct does not hold: `apply`
/// hands them to the [`Widget`] and `get` reports them back. `clicked` is
/// declared `readonly`: [`crate::widget::input`] writes it every tick and
/// every write clears it, but it is in the schema so that `get`'s output
/// round-trips and the inspector can see it.
pub(crate) fn register_widget_component(reg: &mut Registry<'_>) {
    let derived = ComponentDef::written_by::<SharedProperties>(Some(written));
    let (whole, table) = (derived.apply, derived.get);
    // Writes `WidgetProperties`, and the `Widget` built from it with the
    // class tables beside.
    reg.register_component(
        <SharedProperties as Component>::NAME,
        ComponentDef {
            events: crate::widget::input::EVENTS,
            tags: &[balaur_core::components::tag::UI],
            apply: Box::new(move |eng, entity, params| apply(eng, entity, params, &whole)),
            get: Box::new(move |eng, entity| read(eng, entity, &table)),
            remove: Box::new(remove),
            ..derived
        },
    );
    // A class word's table, whose word and keys `check_class_tables` checks
    // once the project's own words are read.
    reg.accept_keys(<SharedProperties as Component>::NAME, |_, value| {
        value.is_table()
    });
}

/// A whole write: the properties through the derived `apply`, and the class
/// tables beside them onto the [`Widget`] it built.
fn apply(eng: &Engine, entity: Entity, params: &toml::Value, whole: &ApplyFn) -> Result<()> {
    // The project's own words, before a table or a `classes` naming one is
    // checked: a scene is applied before the first pass reads `[ui]`.
    if names_words(params) {
        class_words::declare_from(eng);
    }
    check_class_tables(params)?;
    whole(eng, entity, params)?;
    if let Ok(mut widget) = eng.world().get::<&mut Widget>(entity) {
        widget.classes = classes_of(params);
    }
    Ok(())
}

/// Whether a write names a class word past the screen's: a table that is
/// not a property's, or `classes`.
fn names_words(params: &toml::Value) -> bool {
    params.as_table().is_some_and(|table| {
        table.iter().any(|(key, value)| {
            key == k::CLASSES
                || (value.is_table()
                    && !WidgetProperties::NAMES.contains(&key.as_str())
                    && !class_words::SCREEN.contains(&key.as_str()))
        })
    })
}

/// The properties as a table, and the class tables with them: they are not
/// properties, so nothing else would put them back, and a scene saved without
/// them would have lost what it was written with.
fn read(eng: &Engine, entity: Entity, table: &GetFn) -> Option<toml::Value> {
    let mut out = table(eng, entity)?;
    let world = eng.world();
    if let (Some(map), Ok(widget)) = (out.as_table_mut(), world.get::<&Widget>(entity))
        && let Some(classes) = &widget.classes
    {
        for (word, written) in classes.iter() {
            map.insert((*word).to_owned(), toml::Value::Table(written.clone()));
        }
    }
    Some(out)
}

#[allow(
    clippy::unnecessary_wraps,
    reason = "the shape a component's `remove` hook is registered as"
)]
fn remove(eng: &Engine, entity: Entity) -> Result<()> {
    crate::widget::arena::widget_changed(entity);
    // A node being freed is despawned whole right after.
    if balaur_core::components::freeing(entity) {
        return Ok(());
    }
    let _ = eng.remove_one::<SharedProperties>(entity);
    let _ = eng.remove_one::<Widget>(entity);
    Ok(())
}

/// What a write owes past the properties: the [`Widget`] the layer reads,
/// `clicked` cleared, which only the event pump sets, and the arena told its
/// copy is a frame behind.
fn written(eng: &Engine, entity: Entity, written: Written) -> Result<()> {
    let alone = match written {
        Written::Property(index) => one_property(eng, entity, index),
        // Stops at the first that fills more than its field; the rebuild
        // covers those already put.
        Written::Properties(indexes) => {
            indexes.iter().all(|index| one_property(eng, entity, index))
        }
        Written::Whole => false,
    };
    if alone {
        return Ok(());
    }
    rebuild(eng, entity)
}

/// Redo the one field of the [`Widget`] property `index` fills, where it
/// fills one alone. `false` leaves the write to a whole rebuild.
fn one_property(eng: &Engine, entity: Entity, index: usize) -> bool {
    let Some(name) = WidgetProperties::NAMES.get(index) else {
        return false;
    };
    {
        let world = eng.world();
        let (Ok(asked), Ok(mut widget)) = (
            world.get::<&SharedProperties>(entity),
            world.get::<&mut Widget>(entity),
        ) else {
            return false;
        };
        if !put_one(&mut widget, &asked, name) {
            return false;
        }
    }
    if PAINTED.contains(name) {
        crate::widget::arena::widget_looked(entity);
    } else {
        crate::widget::arena::widget_changed(entity);
    }
    true
}

/// The properties that change how a widget is painted and never the box it
/// is laid out in: a write of one is not laid out again.
const PAINTED: &[&str] = &[
    k::TEXT_COLOR,
    k::FILL,
    k::FILL_OVER,
    k::STROKE,
    k::STROKE_OVER,
    k::TEXT_OVER,
    k::TEXT_GLOW,
    k::SHADOW,
    k::SHADOW_COLOR,
    k::DASHED,
    k::CORNER_RADIUS,
    k::OFFSET,
    k::SCALE,
    k::ROTATION,
    k::ROTATION_Y,
    k::STATE,
    k::TOOLTIP,
    k::TOOLTIP_KEY,
    k::CURSOR,
    k::FADE_IN,
];

/// Build the [`Widget`] whole from the properties and the components beside
/// them.
fn rebuild(eng: &Engine, entity: Entity) -> Result<()> {
    let (mut next, fresh) = {
        let world = eng.world();
        let Ok(asked) = world.get::<&SharedProperties>(entity) else {
            return Ok(());
        };
        let mut next = widget_of(&asked);
        crate::widget::beside::put_all(&world, entity, &asked, &mut next);
        // What the properties do not hold is kept from the widget before.
        let held = world.get::<&Widget>(entity).ok();
        next.classes = held.as_ref().and_then(|held| held.classes.clone());
        next.hears_click = held.as_ref().is_some_and(|held| held.hears_click);
        next.hears_pointer = held.as_ref().is_some_and(|held| held.hears_pointer);
        (next, held.is_none())
    };
    dress(eng, &mut next);
    eng.insert_one(entity, Widget::from(next))
        .map_err(|_| anyhow!("node is dead"))?;
    crate::widget::arena::widget_changed(entity);
    // A row or a script may have been on the node before its widget was.
    if fresh {
        balaur_core::events::hearers_may_have_changed(eng, entity);
    }
    Ok(())
}

/// Refuse what a class table could not write: a key it invents, a row no
/// component the widget's kind reads holds, a value of the wrong shape.
fn check_class_tables(params: &toml::Value) -> Result<()> {
    let kind = params
        .get(k::KIND)
        .and_then(toml::Value::as_str)
        .unwrap_or(w::LABEL);
    // A table is a class word's, and a word is the screen's or the project's.
    if let Some(table) = params.as_table() {
        for (key, value) in table {
            if value.is_table()
                && !WidgetProperties::NAMES.contains(&key.as_str())
                && class_words::word(key).is_none()
            {
                bail!(
                    "widget: `{key}` is no class word: the screen's ({}) or one `[ui] classes` declares",
                    class_words::SCREEN.join(", ")
                );
            }
        }
    }
    let named = params.get(k::CLASSES).and_then(toml::Value::as_array);
    for word in named.into_iter().flatten().filter_map(toml::Value::as_str) {
        if class_words::word(word).is_none() {
            bail!("widget: `classes` names `{word}`, which `[ui] classes` does not declare");
        }
    }
    for (word, table) in class_tables(params) {
        let Some(table) = table.as_table() else {
            bail!("widget: `{word}` is a class word and takes a table of properties");
        };
        for (key, value) in table {
            if key == k::KIND {
                bail!("widget: `{word}.{key}` -- a widget cannot change kind with the screen");
            }
            let written = match WidgetProperties::NAMES.iter().position(|name| name == key) {
                Some(index) => WidgetProperties::default().write(index, value.into()),
                None => crate::widget::beside::check_class_row(kind, key, value),
            };
            written.map_err(|why| anyhow!("widget: `{word}.{key}` {why}"))?;
        }
    }
    Ok(())
}

/// The class tables a whole write carries, `None` where it carries none.
fn classes_of(params: &toml::Value) -> Option<ClassTables> {
    let found: Vec<_> = class_tables(params)
        // copy: the write is lent; the widget keeps its tables.
        .filter_map(|(word, table)| Some((word, table.as_table()?.clone())))
        .collect();
    (!found.is_empty()).then(|| found.into())
}

/// The `[nodes.widget.<word>]` tables a widget states, in the order their
/// words override: the screen's, then the project's own.
fn class_tables(params: &toml::Value) -> impl Iterator<Item = (&'static str, &toml::Value)> {
    class_words::all().into_iter().filter_map(move |word| {
        let table = params.get(word)?;
        table.as_table().map(|_| (word, table))
    })
}

/// Read the style a widget's `text_style` names into its text look.
pub(crate) fn dress(eng: &Engine, widget: &mut WidgetFields) {
    if widget.text_look.text_style.is_empty() {
        return;
    }
    let style = balaur_text::text_style::of(eng, &widget.text_look.text_style);
    Arc::make_mut(&mut widget.text_look).dress_with(style);
}

/// Read again the style of every widget naming a style file once the asset
/// cache moved, so a style saved in the editor shows on every widget naming
/// it, as a material does on every body naming it. `read_at` is the
/// generation last read under.
pub(crate) fn reread_text_styles(eng: &Engine, read_at: &mut u64) {
    let generation = balaur_core::assets::generation(eng);
    if std::mem::replace(read_at, generation) == generation {
        return;
    }
    // order: each widget is dressed alone.
    let named: Vec<(Entity, smol_str::SmolStr)> = eng
        .world()
        .query::<(Entity, &Widget)>()
        .iter()
        .filter(|(_, widget)| balaur_text::text_style::names_a_file(&widget.text_look.text_style))
        // copy: a handle; the query ends before restyling.
        .map(|(entity, widget)| (entity, widget.text_look.text_style.clone()))
        .collect();
    for (entity, reference) in named {
        let style = balaur_text::text_style::of(eng, &reference);
        if let Ok(mut widget) = eng.world().get::<&mut Widget>(entity) {
            Arc::make_mut(&mut widget.text_look).dress_with(style);
        }
        crate::widget::arena::widget_changed(entity);
    }
}

/// The widget a scene wrote, read again for the classes in force: its
/// properties with each class table it carries for them written over.
///
/// `None` where it carries no class table in force, which is almost every
/// widget: the caller keeps the one it has rather than building a second.
pub(crate) fn for_classes(
    eng: &Engine,
    entity: Entity,
    widget: &Widget,
    active: &[&str],
) -> Option<Widget> {
    let tables = widget.classes.as_ref()?;
    let mut merged: Option<WidgetProperties> = None;
    let mut beside: Vec<(&str, &toml::Value)> = Vec::new();
    let world = eng.world();
    let held = || world.get::<&SharedProperties>(entity).ok();
    // Broad to narrow, so the narrowest class named wins the key.
    for (word, table) in tables.iter() {
        if !active.contains(word) {
            continue;
        }
        for (key, value) in table {
            let Some(index) = WidgetProperties::NAMES.iter().position(|name| name == key) else {
                beside.push((key.as_str(), value));
                continue;
            };
            if merged.is_none() {
                merged = Some(WidgetProperties::clone(&*held()?));
            }
            // A value the property refuses leaves what the widget holds.
            let _ = merged.as_mut()?.write(index, value.into());
        }
    }
    if merged.is_none() && beside.is_empty() {
        return None;
    }
    let merged = match merged {
        Some(merged) => merged,
        None => WidgetProperties::clone(&*held()?),
    };
    let mut classed = widget_of(&merged);
    crate::widget::beside::put_all(&world, entity, &merged, &mut classed);
    crate::widget::beside::put_class_rows(&world, entity, &merged.kind.0, &beside, &mut classed);
    drop(world);
    classed.classes.clone_from(&widget.classes);
    classed.hears_click = widget.hears_click;
    classed.hears_pointer = widget.hears_pointer;
    dress(eng, &mut classed);
    Some(Widget::from(classed))
}

/// A [`Widget`] built from the properties, its text style not yet read.
pub(crate) fn widget_of(asked: &WidgetProperties) -> WidgetFields {
    let mut widget = WidgetFields {
        visible: true,
        scale: [1.0, 1.0],
        ..WidgetFields::default()
    };
    put_every(&mut widget, asked);
    widget
}

/// The egui options of a widget, to write one: a copy where the arena still
/// shares them.
fn egui(widget: &mut WidgetFields) -> &mut EguiOptions {
    Arc::make_mut(&mut widget.egui)
}

/// Which of the four edges a `safe_area` or a `safe_padding` names, in
/// `EDGES` order.
fn edges(named: &[Edge]) -> [bool; 4] {
    let mut out = [false; 4];
    for (slot, edge) in out.iter_mut().zip(w::EDGES) {
        *slot = named.iter().any(|held| held.0 == *edge);
    }
    out
}

/// Redo the fields of `widget` that `names` fill, each a property with a
/// field of its own: the event pump writes a reader's edit onto the
/// properties, and the widget follows them here.
pub(crate) fn follow(widget: &mut WidgetFields, asked: &WidgetProperties, names: &[&str]) {
    for name in names {
        let alone = put_one(widget, asked, name);
        debug_assert!(alone, "`{name}` fills a field of its own");
    }
}

/// Each property's place in the [`Widget`], written once for both ways it is
/// filled: `put_every` builds a widget whole, `put_one` redoes the field one
/// property fills.
///
/// `alone` is a property with a field of its own; `whole` is one read into a
/// part built with others, or checked once the widget is built, which a write
/// of it rebuilds the widget for: `kind` above all, which decides the
/// components beside it the widget reads.
macro_rules! cache_fields {
    (
        $widget:ident, $asked:ident;
        alone { $($key:path => $write:expr;)* }
        whole [$($whole_key:path),* $(,)?] { $($whole:expr;)* }
    ) => {
        fn put_every($widget: &mut WidgetFields, $asked: &WidgetProperties) {
            $($write;)*
            $($whole;)*
        }

        fn put_one($widget: &mut WidgetFields, $asked: &WidgetProperties, name: &str) -> bool {
            match name {
                $($key => $write,)*
                $($whole_key)|* => return false,
                _ => return false,
            }
            true
        }

        /// Every property the table places, alone or whole.
        #[cfg(test)]
        const PLACED: &[&str] = &[$($key,)* $($whole_key,)*];
    };
}

cache_fields! {
    widget, asked;
    alone {
        k::TEXT => widget.text = asked.text.clone();
        k::ENABLED => widget.disabled = !asked.enabled;
        k::ANCHOR => widget.anchor = asked.anchor.0.clone();
        k::X => widget.x = asked.x;
        k::Y => widget.y = asked.y;
        k::WIDTH => widget.width = asked.width;
        k::HEIGHT => widget.height = asked.height;
        k::WIDTH_PERCENT => widget.layout.width_percent = Bits::of(asked.width_percent);
        k::HEIGHT_PERCENT => widget.layout.height_percent = Bits::of(asked.height_percent);
        k::MIN_WIDTH => widget.min_width = asked.min_width;
        k::MIN_HEIGHT => widget.min_height = asked.min_height;
        k::MAX_WIDTH => widget.layout.max_width = Bits::of(asked.max_width);
        k::MAX_HEIGHT => widget.layout.max_height = Bits::of(asked.max_height);
        k::ASPECT_RATIO => widget.layout.aspect_ratio = Bits::of(asked.aspect_ratio);
        k::MARGIN => widget.layout.margin = asked.margin.map(Bits::of);
        k::GROW => widget.grow = asked.grow;
        k::SHRINK => widget.layout.shrink = Bits::of(asked.shrink);
        k::BASIS => widget.layout.basis = Bits::of(asked.basis);
        k::ALIGN_SELF => widget.layout.align_self = asked.align_self.0.clone();
        k::ABSOLUTE => widget.layout.absolute = asked.absolute;
        k::INSET => widget.inset = asked.inset;
        k::OFFSET => widget.offset = asked.offset;
        k::SCALE => widget.scale = asked.scale;
        k::ROTATION => widget.rotation = asked.rotation;
        k::ROTATION_Y => widget.rotation_y = asked.rotation_y;
        k::SAFE_AREA => widget.safe_area = edges(&asked.safe_area);
        k::SAFE_PADDING => widget.safe_padding = edges(&asked.safe_padding);
        k::DEVICE => widget.device = balaur_core::devices::Device::named(&asked.device.0);
        k::DEVICE_TITLEBAR => widget.device_titlebar = balaur_core::project::Titlebar::parse(&asked.device_titlebar.0);
        k::MOVABLE => egui(widget).movable = asked.movable;
        k::CONSTRAIN => egui(widget).constrain = asked.constrain;
        k::DRAGS_WINDOW => widget.drags_window = asked.drags_window;
        k::HIDE_NARROWER => widget.hide_narrower = asked.hide_narrower;
        k::HIDE_WIDER => widget.hide_wider = asked.hide_wider;
        k::HIDE_SHORTER => widget.hide_shorter = asked.hide_shorter;
        k::HIDE_TALLER => widget.hide_taller = asked.hide_taller;
        k::HIDDEN => widget.hidden = asked.hidden;
        k::PADDING => widget.padding = asked.padding.0;
        k::BORDER => widget.layout.border = asked.border.map(Bits::of);
        k::THEME => widget.theme = asked.theme.clone();
        k::ROLE => widget.role = asked.role.clone();
        k::FILL => widget.fill = asked.fill.clone();
        k::FILL_OVER => widget.fill_over = asked.fill_over;
        k::STROKE_OVER => widget.stroke_over = asked.stroke_over;
        k::TEXT_OVER => widget.text_over = asked.text_over;
        k::TEXT_GLOW => widget.text_glow = asked.text_glow;
        k::SHADOW => widget.shadow = asked.shadow;
        k::SHADOW_COLOR => widget.shadow_color = asked.shadow_color;
        k::STROKE => widget.stroke = asked.stroke.clone();
        k::TEXT_COLOR => widget.text_color = asked.text_color;
        k::CORNER_RADIUS => widget.radius = asked.corner_radius;
        k::DASHED => widget.dashed = asked.dashed;
        k::FADE_IN => egui(widget).fade_in = asked.fade_in;
        k::STATE => widget.state = asked.state.0.clone();
        k::FONT => widget.font = asked.font.clone();
        k::FONT_SIZE => widget.font_size = asked.font_size;
        k::FONT_WEIGHT => widget.font_weight = asked.font_weight as f32;
        k::FONT_STYLE => widget.font_style = asked.font_style.0.clone();
        k::TEXT_KEY => widget.text_key = asked.text_key.clone();
        k::TOOLTIP => widget.tooltip = asked.tooltip.clone();
        k::TOOLTIP_KEY => widget.tooltip_key = asked.tooltip_key.clone();
        k::INTERACTIVE => widget.pointer_through = !asked.interactive;
        k::WHEEL_THROUGH => widget.wheel_through = asked.wheel_through;
        k::ON_TOP => widget.on_top = asked.on_top;
        k::ANNOUNCE => widget.announce = asked.announce;
        k::FOCUSABLE => widget.focusable = asked.focusable;
        k::NEIGHBOUR_UP => widget.neighbours[0] = asked.neighbour_up.clone();
        k::NEIGHBOUR_DOWN => widget.neighbours[1] = asked.neighbour_down.clone();
        k::NEIGHBOUR_LEFT => widget.neighbours[2] = asked.neighbour_left.clone();
        k::NEIGHBOUR_RIGHT => widget.neighbours[3] = asked.neighbour_right.clone();
        k::CURSOR => widget.cursor = asked.cursor.0.clone();
        k::CONTEXT => widget.context = asked.context.clone();
        k::CLASSES => widget.named_classes.clone_from(&asked.classes);
    }
    whole [k::KIND, k::TEXT_STYLE] {
        widget.kind = asked.kind.0.clone();
        widget.text_look = Arc::new(TextLook::of(asked));
    }
}

/// A value of property `index` other than what `held` holds, for a test
/// writing each property in turn.
#[cfg(test)]
pub(crate) fn changed_value<F: Fields>(held: &F, index: usize) -> toml::Value {
    let value = held.read(index).expect("every property reads");
    let spec = F::specs().swap_remove(index);
    let options = spec
        .get("options")
        .or_else(|| spec.get("of").and_then(|of| of.get("options")))
        .and_then(toml::Value::as_array);
    match (&value, options) {
        (toml::Value::String(word), Some(options)) => options
            .iter()
            .find(|option| option.as_str() != Some(word))
            .cloned()
            .expect("an enum offers two words"),
        (toml::Value::Array(_), Some(options)) => toml::Value::Array(vec![options[1].clone()]),
        (toml::Value::String(_), None) => toml::Value::String("7".into()),
        (toml::Value::Boolean(flag), _) => toml::Value::Boolean(!flag),
        (toml::Value::Integer(number), _) => toml::Value::Integer(number + 3),
        (toml::Value::Float(number), _) => toml::Value::Float(number + 3.0),
        (toml::Value::Array(items), None) if items.is_empty() => {
            let of = spec.get("of").and_then(|of| of.get("type"));
            toml::Value::Array(vec![
                if of.and_then(toml::Value::as_str) == Some("record") {
                    toml::Value::Table(toml::map::Map::new())
                } else {
                    toml::Value::String("7".into())
                },
            ])
        }
        (toml::Value::Array(items), None) => toml::Value::Array(
            items
                .iter()
                .map(|item| toml::Value::Float(item.as_float().unwrap_or(0.0) + 0.25))
                .collect(),
        ),
        (other, _) => panic!("no changed value for {other}"),
    }
}

#[cfg(test)]
mod tests {
    use balaur_core::components::derived::from_table;

    use super::*;
    use crate::widget::theme::Style;

    fn widget(params: &toml::Value) -> Widget {
        widget_of(&from_table(params).expect("the table reads")).into()
    }

    // A widget that states no size reads as 0, which tells `face` to take the size its role or its
    // kind carries.
    #[test]
    fn an_unstated_size_leaves_the_role_to_answer() {
        let bare = widget(&toml::toml! { kind = "label" role = "meta" }.into());
        assert!(
            bare.font_size.abs() < f32::EPSILON,
            "the default shadowed the role"
        );
        let stated = widget(&toml::toml! { kind = "label" font_size = 13.0 }.into());
        assert!(
            (stated.font_size - 13.0).abs() < f32::EPSILON,
            "a stated size must still win"
        );
    }

    #[test]
    fn a_widget_lets_the_pointer_through_only_when_it_says_so() {
        let through = widget(&toml::toml! { kind = "panel" interactive = false }.into());
        assert!(through.pointer_through);
        assert!(!widget(&toml::toml! { kind = "panel" }.into()).pointer_through);
    }

    #[test]
    fn a_cursor_word_reads_onto_the_widget() {
        let hand = widget(&toml::toml! { kind = "label" cursor = "hand" }.into());
        assert_eq!(hand.cursor, "hand");
        let bare = widget(&toml::toml! { kind = "label" }.into());
        assert_eq!(bare.cursor, "arrow", "an unstated cursor is the schema's");
    }

    // The shaper is told the role's font, which the theme read out of its
    // `[fonts]` when the role named one there.
    #[test]
    fn the_shaper_is_told_the_role_s_font() {
        let widget = widget(&toml::toml! { kind = "label" role = "meta" }.into());
        let style = Style {
            font: Some("fonts/JetBrainsMono-Regular.ttf".into()),
            ..Style::default()
        };
        let font = egui::FontId::new(11.0, egui::FontFamily::Proportional);
        let request = crate::widget::text::text_request(
            (&widget, balaur_text::FontProject::Host),
            "editing",
            None,
            &font,
            &style,
        );
        assert_eq!(request.font, "fonts/JetBrainsMono-Regular.ttf");
    }

    #[test]
    fn a_widget_s_own_font_wins() {
        let widget =
            widget(&toml::toml! { kind = "label" font = "fonts/SourceSans3-Semibold.ttf" }.into());
        let style = Style {
            font: Some("fonts/JetBrainsMono-Regular.ttf".into()),
            ..Style::default()
        };
        let font = egui::FontId::new(11.0, egui::FontFamily::Proportional);
        let request = crate::widget::text::text_request(
            (&widget, balaur_text::FontProject::Host),
            "x",
            None,
            &font,
            &style,
        );
        assert_eq!(request.font, "fonts/SourceSans3-Semibold.ttf");
    }

    fn app_with_label() -> (balaur_core::App, Entity) {
        let mut app = balaur_core::App::new(balaur_core::AppConfig::bare(".")).unwrap();
        balaur_plugin::load(&mut app, &mut crate::UiPlugin).unwrap();
        let root = app.engine.root();
        let node = balaur_core::scene::spawn_node(&mut app.engine.world_mut(), "L", root);
        let table = toml::toml! { kind = "label" x = 1.0 y = 2.0 text = "a" };
        balaur_core::components::add(&app.engine, node, "widget", Some(&table.into())).unwrap();
        (app, node)
    }

    #[test]
    fn a_write_of_two_keys_shows_both_and_leaves_the_rest() {
        let (app, node) = app_with_label();
        let two = toml::toml! { x = 10.0 text = "b" };
        balaur_core::components::patch(&app.engine, node, "widget", &two.into()).unwrap();
        let world = app.engine.world();
        let widget = world.get::<&Widget>(node).unwrap();
        assert!((widget.x - 10.0).abs() < f32::EPSILON);
        assert_eq!(widget.text, "b");
        assert!(
            (widget.y - 2.0).abs() < f32::EPSILON,
            "an unwritten key moved"
        );
        assert_eq!(widget.kind, w::LABEL);
    }

    #[test]
    fn a_write_naming_a_whole_key_still_shows_every_key() {
        let (app, node) = app_with_label();
        let mixed = toml::toml! { kind = "button" x = 3.0 };
        balaur_core::components::patch(&app.engine, node, "widget", &mixed.into()).unwrap();
        let world = app.engine.world();
        let widget = world.get::<&Widget>(node).unwrap();
        assert_eq!(widget.kind, w::BUTTON);
        assert!((widget.x - 3.0).abs() < f32::EPSILON);
        assert_eq!(widget.text, "a");
    }

    // The table places every property once: one it forgot would be left at
    // the zero of its field whatever a scene says.
    #[test]
    fn every_property_has_one_place() {
        for name in WidgetProperties::NAMES {
            let places = PLACED.iter().filter(|placed| *placed == name).count();
            assert_eq!(places, 1, "`{name}` is placed {places} times");
        }
        assert_eq!(PLACED.len(), WidgetProperties::NAMES.len());
    }

    // A one-property write fills exactly what a whole build fills: every
    // property the table puts alone, written to a value of its own, leaves
    // the widget as building it whole from the same properties does.
    #[test]
    fn one_property_fills_what_a_whole_build_fills() {
        let base = WidgetProperties::default();
        for (index, name) in WidgetProperties::NAMES.iter().enumerate() {
            let mut asked = base.clone();
            let mut widget = widget_of(&asked);
            let changed = changed_value::<WidgetProperties>(&asked, index);
            asked
                .write(index, (&changed).into())
                .expect("the value fits the property");
            if !put_one(&mut widget, &asked, name) {
                continue;
            }
            assert_eq!(
                format!("{widget:?}"),
                format!("{:?}", widget_of(&asked)),
                "`{name}` written alone left the widget other than a whole build"
            );
        }
    }
}
