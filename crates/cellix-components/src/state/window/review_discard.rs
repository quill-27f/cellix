//! Discard is a question for the window that asked. The draft stays here until
//! Enter, and Undo names the discard this window was actually shown.

use cellix_render::{Grid, Measure, Rect};
use cellix_wire::review::{DiscardAsk, Press};
use cellix_wire::state::Action;
use cellix_wire::{Input, Key, MouseKind};

use super::{Out, Over, Window, review_read};
use crate::field::TextBox;
use crate::palette;
use crate::state::replica::Replica;

pub(super) struct Prompt {
    pub ask: DiscardAsk,
    pub field: TextBox,
    pub drawn: bool,
    pub shown: bool,
    answered: bool,
}

impl Prompt {
    pub fn new(ask: DiscardAsk, words: &str) -> Self {
        Self {
            ask,
            field: TextBox::new(words),
            drawn: false,
            shown: false,
            answered: false,
        }
    }

    /// What was typed to reject a change, where the question went unanswered.
    pub fn unsent(&self) -> Option<String> {
        let text = self.field.text().trim();
        (self.ask.reject && !self.answered && !text.is_empty()).then(|| text.to_owned())
    }
}

impl Window {
    pub(super) fn discard_prompt(&self) -> bool {
        self.review.asking.is_some() && self.over() == Some(Over::Review)
    }

    /// Span the cards so the prompt never cuts through a line of code.
    /// Leave a gutter on each side even in a narrow terminal.
    fn discard_area(&self) -> (Rect, Rect) {
        let (_, body) = self.review.view.layout(self.review.area);
        palette::prompt_in(Rect::new(
            body.x.saturating_add(1),
            body.y.saturating_add(2),
            body.w.saturating_sub(2),
            2,
        ))
    }

    pub(super) fn draw_discard(&mut self, grid: &mut Grid, measure: &dyn Measure, clear: bool) {
        let open = self.discard_prompt();
        let (area, line) = self.discard_area();
        let Some(q) = &mut self.review.asking else {
            return;
        };
        q.drawn = open && clear;
        if !q.drawn {
            return;
        }
        let theme = &self.theme;

        let parts = palette::prompt_bar(grid, area, theme);
        let (full, short) = if q.ask.reject {
            (palette::REJECT_ASK, "Why reject it?")
        } else if q.ask.with_reason {
            (
                "Why discard it? Enter discards, Esc cancels",
                "Why discard? Enter discards",
            )
        } else {
            (
                "Type discard and press Enter, or Esc to cancel",
                "Type discard or Esc to cancel",
            )
        };
        let label = if measure.width(full, Default::default()) <= f32::from(line.w) {
            full
        } else {
            short
        };
        palette::prompt_label(grid, area, label, theme);
        let shown = palette::Input::of(&q.field, "", true, theme.popup);
        palette::prompt_field(grid, line, &shown, parts, (measure, theme));
    }

    pub(super) fn discard_input(
        &mut self,
        replica: &Replica,
        input: &Input,
        measure: &dyn Measure,
    ) -> Vec<Out> {
        let (area, line) = self.discard_area();
        let Some(q) = &mut self.review.asking else {
            return Vec::new();
        };
        if q.answered {
            return Vec::new();
        }
        let reason = match input {
            Input::Key { key: Key::Esc, .. } => None,
            Input::Key {
                key: Key::Enter,
                repeat,
                ..
            } => {
                if *repeat || !q.shown {
                    return Vec::new();
                }
                let text = q.field.text().trim();
                if !q.ask.with_reason && text != "discard" {
                    return Vec::new();
                }
                Some(if q.ask.with_reason {
                    text.to_owned()
                } else {
                    String::new()
                })
            }
            Input::Text(text) => {
                q.field
                    .insert(text.split(['\r', '\n']).next().unwrap_or_default());
                return Vec::new();
            }
            Input::Key { key, mods, .. } => {
                q.field.key(cellix_wire::key_event(*key, *mods));
                return Vec::new();
            }
            Input::Mouse {
                kind: MouseKind::Left,
                x,
                y,
                ..
            } => {
                let at = (x.max(0.) as u16, y.max(0.) as u16);
                if area.contains(at.0, at.1) {
                    if line.contains(at.0, at.1) {
                        let shown = palette::Input::of(&q.field, "", true, self.theme.popup);
                        q.field
                            .set_caret(palette::input_press(line, &shown, *x, measure));
                    }
                    return Vec::new();
                }
                None
            }
            _ => return Vec::new(),
        };
        let Some(id) = self.review.id else {
            return Vec::new();
        };
        let Some(diff) = replica.diff(id) else {
            return Vec::new();
        };
        if diff.head.asking.as_ref() != Some(&q.ask) {
            return Vec::new();
        }
        let number = q.ask.number;
        q.answered = true;
        self.serial += 1;
        vec![self.send(
            id,
            diff.rows.revision(),
            Action::Review(Press::AnswerDiscard { number, reason }),
        )]
    }

    pub(super) fn review_undo(&mut self, replica: &Replica) -> Vec<Out> {
        if let Some(id) = self.review.id
            && let Some(diff) = replica.diff(id)
            && self.review.read.of() == Some((id, diff.rows.revision()))
            && let Some(number) = self.review.read.undo
            && diff.head.undo.as_ref().is_some_and(|u| u.number == number)
        {
            self.serial += 1;
            return vec![self.send(
                id,
                diff.rows.revision(),
                Action::Review(Press::UndoDiscard { number }),
            )];
        }
        self.said = Some(review_read::CHANGED.into());
        Vec::new()
    }
}
