//! Every finger's press, told to egui as its one pointer's.
//!
//! egui follows a single pointer and hears one click a pass, so a thumb that
//! lands before the other lifts, or two taps met by one slow frame, would be
//! lost. Fingers are heard in the order they landed: the first drives the
//! pointer, and the next takes it once that one lifts. A finger that lifts
//! first ends the ones before it, as a phone's keyboard types its keys.

use std::collections::VecDeque;

use egui::{Event, Pos2, TouchPhase};

/// A finger that may still press something.
struct Finger {
    id: egui::TouchId,
    landed: Pos2,
    at: Pos2,
}

#[derive(Default)]
pub(crate) struct Fingers {
    /// In the order they landed; the first drives the pointer.
    down: Vec<Finger>,
    /// The first has moved too far for a tap: a drag or a pinch, which no
    /// other finger joins or ends.
    dragging: bool,
    /// What egui has yet to be told, in order.
    unsaid: VecDeque<Event>,
}

impl Fingers {
    /// Put this pass's pointer events in `events` for the fingers its touches
    /// report, in place of what the window made of the first finger alone.
    /// `slop` is how far a tap may wobble. Whether another pass is owed.
    pub(crate) fn hear(&mut self, events: &mut Vec<Event>, slop: f32) -> bool {
        let mut touched = None;
        events.retain(|event| match event {
            Event::Touch { id, phase, pos, .. } => {
                self.touch(*id, *phase, *pos, slop);
                touched = Some(*pos);
                true
            }
            Event::PointerMoved(pos)
            | Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                ..
            } if touched == Some(*pos) => false,
            Event::PointerGone if touched.is_some() => false,
            _ => {
                touched = None;
                true
            }
        });
        // One lift a pass: egui answers one click a pass, on the widget
        // under where the pointer was last.
        while let Some(event) = self.unsaid.pop_front() {
            let lifted = event == Event::PointerGone;
            events.push(event);
            if lifted {
                break;
            }
        }
        !self.unsaid.is_empty()
    }

    fn touch(&mut self, id: egui::TouchId, phase: TouchPhase, pos: Pos2, slop: f32) {
        let place = self.down.iter().position(|finger| finger.id == id);
        match (phase, place) {
            (TouchPhase::Start, None) if !self.dragging => {
                self.down.push(Finger {
                    id,
                    landed: pos,
                    at: pos,
                });
                if self.down.len() == 1 {
                    self.press_first();
                }
            }
            (TouchPhase::Move, Some(place)) => {
                let finger = &mut self.down[place];
                finger.at = pos;
                let far = finger.landed.distance(pos) > slop;
                if place == 0 {
                    self.unsaid.push_back(Event::PointerMoved(pos));
                    if far {
                        self.dragging = true;
                        self.down.truncate(1);
                    }
                } else if far {
                    self.down.remove(place);
                }
            }
            (TouchPhase::End, Some(place)) => {
                self.down[place].at = pos;
                for _ in 0..=place {
                    self.lift_first(true);
                }
            }
            (TouchPhase::Cancel, Some(0)) => self.lift_first(false),
            (TouchPhase::Cancel, Some(place)) => {
                self.down.remove(place);
            }
            _ => {}
        }
    }

    fn press_first(&mut self) {
        if let Some(finger) = self.down.first() {
            self.unsaid.push_back(Event::PointerMoved(finger.at));
            self.unsaid.push_back(primary(finger.at, true));
        }
    }

    /// The first finger is done and the next one presses. One that is
    /// canceled lets the pointer go without a release, so it never clicks.
    fn lift_first(&mut self, released: bool) {
        let finger = self.down.remove(0);
        self.dragging = false;
        if released {
            self.unsaid.push_back(primary(finger.at, false));
        }
        self.unsaid.push_back(Event::PointerGone);
        self.press_first();
    }
}

fn primary(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::default(),
    }
}
