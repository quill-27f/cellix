//! The workspace's question in a state window (#115 step 4): drawn over the window with the
//! dialog a frame window draws (`crate::dialog`), from the question the server sent, and
//! answered by its keys and presses as a frame window's is. An answer names the question it
//! answers, so one asked again in other words is never answered by a press meant for the
//! first.

use std::time::{Duration, Instant};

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
    /// The button Enter answers with: the question's default until the keys move it.
    pub selected: usize,
    /// The keys moved the pick. A question from a server that names no default (before
    /// 1.30) takes Enter only then, so Enter never answers with a button only its place
    /// picked (Codex's batch 8 review, 4).
    moved: bool,
    /// The question last drawn, and the screen it was drawn on.
    drawn: Option<(ObjectId, Rect)>,
    /// The question, and screen, the person has seen: the last drawn once its client put it
    /// on the screen. Keys and presses answer only that one, there, so input meant for one
    /// question never answers the next, nor a layout moved since (Codex's batch 8 review, 6).
    presented: Option<(ObjectId, Rect)>,
    /// Since when that question has stood on the screen as presented, unmoved and
    /// uncovered: an answer says how long, so the server takes one that loses work only
    /// after 300 ms of it (1.35, #149).
    since: Option<Instant>,
    /// A button that waits (`Button::waits`) pressed before the question had stood `WAIT`:
    /// drawn dimmed until it has, as a frame window's dialog draws it.
    refused: Option<usize>,
}

/// How long a question stands on the screen before an answer that can't be taken back is
/// sent, as the server waits for it (`Action::AnswerSeen`) and a frame window's dialog does.
pub const WAIT: Duration = Duration::from_millis(300);

/// The question up, the first of those waiting, as a frame window shows the one asked.
pub fn asked(replica: &Replica) -> Option<&Question> {
    replica
        .questions
        .first()
        .or_else(|| replica.comments.as_ref()?.checks.deleting.as_ref())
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
    dimmed: Option<usize>,
) -> Dialog<'a> {
    Dialog {
        title: &question.title,
        lines,
        // The question names no origin the window could set apart (#162).
        origin: 0,
        buttons,
        selected,
        under: 0,
        raised_words: false,
        safe: safe(question),
        dimmed,
    }
}

/// The question's safe answer, which is also Esc's: the one the server names (1.30), as
/// Cancel, Keep control or Don't allow; from an older server, its Cancel.
fn safe(question: &Question) -> Option<usize> {
    match question.cancel {
        Some(cancel) => Some(cancel as usize)
            .filter(|i| question.buttons.get(*i).is_some_and(|b| !b.destructive)),
        None => (question.buttons.iter()).position(|b| b.label == "Cancel" && !b.destructive),
    }
}

impl Asking {
    /// Starts again at the question's default for a question it hasn't shown, as a frame
    /// window's dialog starts at its pick.
    fn follow(&mut self, question: &Question) {
        if self.shown != Some(question.id) {
            self.shown = Some(question.id);
            self.selected = question.default.map_or(0, |d| d as usize);
            self.moved = false;
            self.refused = None;
        }
    }

    /// Draws the question up, if there is one, over the whole window, its buttons lit under
    /// `pointer`. Says whether it drew one.
    pub fn draw(
        &mut self,
        look: Look,
        question: Option<&Question>,
        screen: Rect,
        pointer: Option<(f32, f32)>,
        grid: &mut Grid,
    ) -> bool {
        let Some(question) = question else {
            self.shown = None;
            self.drawn = None;
            return false;
        };
        self.follow(question);
        self.drawn = Some((question.id, screen));
        let (lines, buttons) = parts(look.measure, screen, question);
        let selected = self.selected.min(buttons.len().saturating_sub(1));
        // Dimmed until the question has stood long enough for it.
        if self.wake().is_none_or(|at| Instant::now() >= at) {
            self.refused = None;
        }
        let dialog = shown(question, &lines, &buttons, selected, self.refused);
        dialog::draw(look, screen, &dialog, pointer, grid);
        grid.caret = None;
        grid.cursor = None;
        true
    }

    /// What was last drawn is on the screen now, at `now`: a question new to it, or moved,
    /// starts its time there.
    pub fn presented(&mut self, now: Instant) {
        if self.presented != self.drawn || self.since.is_none() {
            self.since = self.drawn.map(|_| now);
        }
        self.presented = self.drawn;
    }

    /// The screen shows none of this window now, behind another or covered: its question
    /// is answered only once it's presented again, and its time starts again then.
    pub fn unseen(&mut self) {
        self.presented = None;
        self.since = None;
    }

    /// Whether button `index` of the question up waits and came before the question had
    /// stood `WAIT`: then it's not sent, and is drawn dimmed until it has.
    pub fn too_soon(&mut self, replica: &Replica, index: usize, ms: u32) -> bool {
        let waits = asked(replica)
            .and_then(|q| q.buttons.get(index))
            .is_some_and(|b| b.waits);
        let soon = waits && Duration::from_millis(u64::from(ms)) < WAIT;
        if soon {
            self.refused = Some(index);
        }
        soon
    }

    /// When the button refused for coming too soon can be pressed: the window is drawn again
    /// then, to light it.
    pub fn wake(&self) -> Option<Instant> {
        self.refused.and(self.since).map(|since| since + WAIT)
    }

    /// Whether it stands on the screen now.
    pub fn up(&self) -> bool {
        self.presented.is_some()
    }

    /// How long the question has stood on the screen, read now, in ms.
    pub fn stood(&self, now: Instant) -> u32 {
        (self.since).map_or(0, |since| {
            u32::try_from(now.saturating_duration_since(since).as_millis()).unwrap_or(u32::MAX)
        })
    }

    /// The question up, if it's the one presented on `screen`: input in the meantime, between
    /// a question coming and its being seen, answers nothing.
    fn seen<'a>(&self, question: &'a Question, screen: Rect) -> Option<&'a Question> {
        Some(question)
            .filter(|q| self.presented == Some((q.id, screen)) && self.shown == Some(q.id))
    }

    /// The question and the answer a key gives, as a frame window's dialog takes keys: Enter
    /// the picked button, the arrows and Tab move the pick, a letter names the
    /// same answer at every width, and Esc cancels. Only buttons the dialog
    /// shows on `screen` answer: in a window too narrow for all of them, the others can't
    /// be picked.
    pub fn key(
        &mut self,
        measure: &dyn Measure,
        question: &Question,
        comment: bool,
        screen: Rect,
        key: Key,
    ) -> Option<(ObjectId, usize)> {
        let question = self.seen(question, screen)?;
        let (lines, buttons) = parts(measure, screen, question);
        let dialog = shown(question, &lines, &buttons, self.selected, None);
        let on = dialog::shown(measure, screen, &dialog);
        let pick = dialog::picked(&on, &dialog);
        let at = |i: usize| on.iter().position(|s| *s == i);
        let count = on.len();
        let picked = match key {
            // A state window's answers are the question's buttons: Esc is its Cancel.
            Key::Esc => safe(question),
            Key::Enter => pick.filter(|_| question.default.is_some() || self.moved),
            Key::Right | Key::Down | Key::Tab if count > 0 => {
                self.selected = on[at(self.selected).map_or(0, |a| (a + 1) % count)];
                self.moved = true;
                None
            }
            Key::Left | Key::Up | Key::BackTab if count > 0 => {
                let back = at(self.selected).map_or(count - 1, |a| (a + count - 1) % count);
                self.selected = on[back];
                self.moved = true;
                None
            }
            // The local comment confirmation has an explicit Yes key.
            Key::Char('y' | 'Y') if comment => Some(0),
            Key::Char(c) => dialog::letter(
                question
                    .buttons
                    .iter()
                    .map(|b| (b.label.as_str(), b.waits || b.destructive)),
                safe(question),
                c,
            ),
            _ => None,
        };
        picked.filter(|i| on.contains(i)).map(|i| (question.id, i))
    }

    /// The question and the answer a press at `at` gives: its button there, if any.
    pub fn press(
        &mut self,
        measure: &dyn Measure,
        question: &Question,
        screen: Rect,
        at: (f32, f32),
    ) -> Option<(ObjectId, usize)> {
        let question = self.seen(question, screen)?;
        let (lines, buttons) = parts(measure, screen, question);
        let dialog = shown(question, &lines, &buttons, self.selected, None);
        dialog::pressed(measure, screen, &dialog, at).map(|i| (question.id, i))
    }
}
