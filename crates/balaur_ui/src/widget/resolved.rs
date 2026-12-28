//! A widget as the class words in force at it read, with what is worked out
//! from that alone.
//!
//! The fields read through `Placed`, and no `DerefMut` hands them out: a slot
//! takes a new widget by taking a whole [`Resolved`], so none of them can be
//! left answering for the widget before.

use std::cell::RefCell;

use balaur_core::Engine;
use balaur_core::hecs::Entity;

use crate::widget::arena::Looks;
use crate::widget::class_words::Words;
use crate::widget::node::{Widget, lays_out};

pub(crate) struct Resolved(ResolvedFields);

pub(crate) struct ResolvedFields {
    pub(crate) widget: Widget,
    /// The class words in force at the widget: its screen's, with what it
    /// and the widgets above it put in force.
    pub(crate) words: Words,
    /// Whether the widget has anything of its own to draw, before the scene
    /// tree has its say: `Placed.visible` is folded from the two.
    pub(crate) draws_itself: bool,
    /// The look resolved for this widget, worked out once a frame.
    ///
    /// Both the measure and the draw ask for it, and each of them more than
    /// once: without this the theme was walked, the role merged and the face
    /// built five times a widget a frame.
    pub(crate) look: RefCell<Looks>,
}

impl std::ops::Deref for Resolved {
    type Target = ResolvedFields;
    fn deref(&self) -> &ResolvedFields {
        &self.0
    }
}

impl Resolved {
    /// What the scene authored, with any class table `words` answers to
    /// folded over it.
    pub(crate) fn of(eng: &Engine, entity: Entity, authored: &Widget, words: Words) -> Self {
        let mut widget = crate::widget::schema::for_classes(eng, entity, authored, &words.list())
            .unwrap_or_else(|| Widget::clone(authored));
        crate::widget::scroll::fill_rows(&mut widget);
        Self(ResolvedFields {
            draws_itself: draws_itself(&widget),
            widget,
            words,
            look: RefCell::default(),
        })
    }

    /// The one number a scroll frame moves, which no look answers for.
    pub(crate) fn scroll_to(&mut self, offset: [f32; 2]) {
        std::sync::Arc::make_mut(&mut self.0.widget.egui).scroll_offset = offset;
    }

    /// Whether the walk would put `next` where it put this, and what is under
    /// it with it.
    pub(crate) fn sits_as(&self, next: &Self) -> bool {
        let sits = |widget: &Widget| (lays_out(&widget.kind), overlays(widget), is_screen(widget));
        sits(&self.widget) == sits(&next.widget)
    }
}

/// Whether a widget is a root wherever it sits: a `dialog`, or one drawn
/// `on_top`. Anywhere else in the tree it would be laid out in its parent's
/// box, where a dialog could neither dim the screen nor be shut.
pub(crate) fn overlays(widget: &Widget) -> bool {
    widget.kind == crate::vocabulary::words::DIALOG || widget.on_top
}

/// Whether what sits in it is placed against it as against the window: each
/// widget under a `viewport` is a root of that screen.
pub(crate) fn is_screen(widget: &Widget) -> bool {
    widget.kind == crate::vocabulary::words::VIEWPORT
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
