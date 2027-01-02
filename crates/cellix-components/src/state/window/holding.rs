//! A selection's drag held past the top or bottom of the text it selects in: the text scrolls
//! on its own that way, in the file or in a program's output, until the pointer comes back or
//! lets go, at the frame route's pace.

use std::time::{Duration, Instant};

use cellix_render::Rect;
use cellix_wire::{Input, Mods, MouseKind};

use super::{Hit, Out, Window};
use crate::state::replica::Replica;

/// How fast it scrolls, in rows a second: a crawl just past the edge, and this much faster for
/// each row further, as browsers grow it with the distance.
const RATE: f32 = 8.0;
const GAIN: f32 = 16.0;
/// How often it moves while it's held.
const STEP: Duration = Duration::from_millis(33);

#[derive(Debug, Default)]
pub(super) struct Holding {
    /// The pane a press began to select in.
    pub from: Option<usize>,
    held: Option<Held>,
}

#[derive(Clone, Copy, Debug)]
struct Held {
    at: (f32, f32),
    /// When the text last moved for it, and the part of a row it owes since.
    last: Instant,
    owed: f32,
}

/// How far past the top (negative) or bottom of `text` a pointer is, in rows, when it's outside.
fn past(text: Rect, y: f32) -> Option<f32> {
    let (top, bottom) = (f32::from(text.y), f32::from(text.bottom()));
    if y < top {
        Some((y - top).min(-0.01))
    } else if y >= bottom {
        Some((y - bottom).max(0.01))
    } else {
        None
    }
}

impl Window {
    /// The program being selected in, and where its output stands.
    fn selecting_in(&self, replica: &Replica) -> Option<Rect> {
        if !self.side.focused {
            return None;
        }
        let id = self.side.active?;
        (self.programs.iter()).find(|p| p.id == id && p.selecting())?;
        Some(self.under_find(replica, id, self.layout().side?.body))
    }

    /// The text being selected in: the program's output, or the file's as it was drawn.
    fn selected_in(&self, replica: &Replica) -> Option<Rect> {
        if let Some(body) = self.selecting_in(replica) {
            return Some(body);
        }
        let from = self.holding.from.filter(|pane| *pane == self.focus)?;
        if self.over().is_some() {
            return None;
        }
        (self.hits.iter())
            .filter(|(_, hit)| matches!(hit, Hit::Text { pane, .. } if *pane == from))
            .map(|(rect, _)| *rect)
            .reduce(|a, b| {
                let (x, y) = (a.x.min(b.x), a.y.min(b.y));
                Rect::new(
                    x,
                    y,
                    a.right().max(b.right()) - x,
                    a.bottom().max(b.bottom()) - y,
                )
            })
    }

    /// Keeps a selection's drag past the edge of its text, and takes it from whatever it's
    /// over there. Any other press, or letting go, ends it.
    pub(super) fn hold_drag(&mut self, replica: &Replica, input: &Input, now: Instant) -> bool {
        let Input::Mouse { kind, x, y, .. } = input else {
            return false;
        };
        match kind {
            MouseKind::Drag => {
                let text = self.selected_in(replica);
                let outside = text.is_some_and(|text| text.h > 0 && past(text, *y).is_some());
                let was = self.holding.held.take();
                if outside {
                    self.holding.held = Some(Held {
                        at: (*x, *y),
                        last: was.map_or(now, |was| was.last),
                        owed: was.map_or(0.0, |was| was.owed),
                    });
                }
                outside
            }
            MouseKind::Left | MouseKind::Up | MouseKind::Right | MouseKind::Middle => {
                self.holding = Holding::default();
                false
            }
            _ => false,
        }
    }

    /// When a held drag next moves the text.
    pub(super) fn held_wake(&self) -> Option<Instant> {
        self.holding.held.map(|held| held.last + STEP)
    }

    /// Moves the text a drag is held past the edge of, by how long and how far, and takes the
    /// selection on to what stands at the edge.
    pub(crate) fn step_held(&mut self, replica: &mut Replica, now: Instant) -> Vec<Out> {
        let Some(mut held) = self.holding.held else {
            return Vec::new();
        };
        if now < held.last + STEP {
            return Vec::new();
        }
        let text = self.selected_in(replica).filter(|text| text.h > 0);
        let Some((text, past)) = text.and_then(|text| Some((text, past(text, held.at.1)?))) else {
            self.holding.held = None;
            return Vec::new();
        };
        let seconds = now.saturating_duration_since(held.last).as_secs_f32();
        let rows = seconds * (RATE + GAIN * past.abs()) + held.owed;
        held.owed = rows.fract();
        held.last = now;
        self.holding.held = Some(held);
        let rows = rows as i64 * if past < 0.0 { -1 } else { 1 };
        let right = f32::from(text.right()) - 0.01;
        let x = held.at.0.clamp(f32::from(text.x), right);
        let edge = if past < 0.0 {
            text.y
        } else {
            text.bottom() - 1
        };
        if self.selecting_in(replica).is_some() {
            if let Some(id) = self.side.active
                && let Some(part) = self.programs.iter_mut().find(|p| p.id == id)
            {
                part.scroll(replica, rows);
            }
            let drag = Input::Mouse {
                kind: MouseKind::Drag,
                x,
                y: f32::from(edge) + 0.5,
                steps: 1,
                mods: Mods::default(),
            };
            let Some(body) = self.layout().side.map(|side| side.body) else {
                return Vec::new();
            };
            return self.send_to_program(replica, &drag, body);
        }
        // What's at the edge as it was drawn, and then the text moves: a page's last row can
        // be the air under its words, so the nearest with some is taken.
        let place = (0..4u16.min(text.h)).find_map(|by| {
            let y = if past < 0.0 { edge + by } else { edge - by };
            match self.hit_at(x, y) {
                Some(Hit::Text { pane, line, column }) if pane == self.focus => {
                    Some((line, column))
                }
                _ => None,
            }
        });
        let pane = self.focus;
        if let Some(place) = place {
            self.panes[pane].place(place, true);
            self.selection_bar.dragging = true;
        }
        if rows != 0 && !self.scroll_page(pane, rows) {
            let total = self.total(replica, pane);
            self.panes[pane].scroll(total, rows);
        }
        self.watch(replica)
    }
}
