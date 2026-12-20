//! The workspace's question in a state window (#115 step 4): drawn over the window with the
//! dialog a frame window draws (`crate::dialog`), from the question the server sent, and
//! answered by its keys and presses as a frame window's is. An answer names the question it
//! answers, so one asked again in other words is never answered by a press meant for the
//! first.

use cellix_render::{Grid, Measure, Rect};
use cellix_wire::Key;
use cellix_wire::state::{ObjectId, Question};

use crate::dialog::{self, Button, Dialog};
use crate::look::Look;

use super::super::replica::Replica;

/// What the window keeps of the question it shows: which it is, and its picked button.
#[derive(Clone, Debug, Default)]
pub struct Asking {
    shown: Option<ObjectId>,
    /// The button Enter answers with, the first until the keys move it.
    pub selected: usize,
}

/// The question up, the first of those waiting, as a frame window shows the one asked.
pub fn asked(replica: &Replica) -> Option<&Question> {
    replica.questions.first()
}

/// The dialog's lines and buttons for `question`, in a window whose screen is `screen`.
fn parts<'a>(
    measure: &dyn Measure,
    screen: Rect,
    question: &'a Question,
) -> (Vec<String>, Vec<Button<'a>>) {
    let width = dialog::WIDTH.min(screen.w);
    let lines = dialog::lines(measure, &question.detail, width);
    let buttons = (question.buttons.iter())
        .map(|b| Button {
            label: &b.label,
            destructive: b.destructive,
        })
        .collect();
    (lines, buttons)
}

fn shown<'a>(
    question: &'a Question,
    lines: &'a [String],
    buttons: &'a [Button<'a>],
    selected: usize,
) -> Dialog<'a> {
    Dialog {
        title: &question.title,
        lines,
        buttons,
        selected,
        under: 0,
        raised_words: false,
        safe: safe(question),
        dimmed: None,
    }
}

/// The question's safe answer: its Cancel, which is also Esc's.
fn safe(question: &Question) -> Option<usize> {
    (question.buttons.iter()).position(|b| b.label == "Cancel" && !b.destructive)
}

impl Asking {
    /// Starts again at the first button for a question it hasn't shown.
    fn follow(&mut self, question: &Question) {
        if self.shown != Some(question.id) {
            self.shown = Some(question.id);
            self.selected = 0;
        }
    }

    /// Draws the question up, if there is one, over the whole window, its buttons lit under
    /// `pointer`. Says whether it drew one.
    pub fn draw(
        &mut self,
        look: Look,
        replica: &Replica,
        screen: Rect,
        pointer: Option<(f32, f32)>,
        grid: &mut Grid,
    ) -> bool {
        let Some(question) = asked(replica) else {
            self.shown = None;
            return false;
        };
        self.follow(question);
        let (lines, buttons) = parts(look.measure, screen, question);
        let selected = self.selected.min(buttons.len().saturating_sub(1));
        let dialog = shown(question, &lines, &buttons, selected);
        dialog::draw(look, screen, &dialog, pointer, grid);
        grid.caret = None;
        grid.cursor = None;
        true
    }

    /// The question and the answer a key gives, as a frame window's dialog takes keys: Enter
    /// the picked button, the arrows and Tab move the pick, y and n the first and second, a
    /// letter the first whose label starts with it, and Esc Cancel. Only buttons the dialog
    /// shows on `screen` answer: in a window too narrow for all of them, the others can't
    /// be picked.
    pub fn key(
        &mut self,
        measure: &dyn Measure,
        replica: &Replica,
        screen: Rect,
        key: Key,
    ) -> Option<(ObjectId, usize)> {
        let question = asked(replica)?;
        self.follow(question);
        let (lines, buttons) = parts(measure, screen, question);
        let dialog = shown(question, &lines, &buttons, self.selected);
        let on = dialog::shown(measure, screen, &dialog);
        let pick = dialog::picked(&on, &dialog);
        let at = |i: usize| on.iter().position(|s| *s == i);
        let count = on.len();
        let picked = match key {
            // A state window's answers are the question's buttons: Esc is its Cancel.
            Key::Esc => safe(question),
            Key::Enter => pick,
            Key::Right | Key::Down | Key::Tab if count > 0 => {
                self.selected = on[at(self.selected).map_or(0, |a| (a + 1) % count)];
                None
            }
            Key::Left | Key::Up | Key::BackTab if count > 0 => {
                let back = at(self.selected).map_or(count - 1, |a| (a + count - 1) % count);
                self.selected = on[back];
                None
            }
            Key::Char('y' | 'Y') => Some(0),
            Key::Char('n' | 'N') => Some(1),
            Key::Char(c) => {
                let letter = c.to_ascii_lowercase();
                let starts =
                    |i: &usize| (question.buttons[*i].label.to_lowercase()).starts_with(letter);
                on.iter().copied().find(starts)
            }
            _ => None,
        };
        picked.filter(|i| on.contains(i)).map(|i| (question.id, i))
    }

    /// The question and the answer a press at `at` gives: its button there, if any.
    pub fn press(
        &mut self,
        measure: &dyn Measure,
        replica: &Replica,
        screen: Rect,
        at: (f32, f32),
    ) -> Option<(ObjectId, usize)> {
        let question = asked(replica)?;
        self.follow(question);
        let (lines, buttons) = parts(measure, screen, question);
        let dialog = shown(question, &lines, &buttons, self.selected);
        dialog::pressed(measure, screen, &dialog, at).map(|i| (question.id, i))
    }
}
