//! Suggestions in the file in front of a state window (1.33): typing a word asks the server
//! what completes it, from the words of every file it has open, the language's keywords, a
//! paper's citation and label keys and an env file's keys, as the frame route ranks them. The
//! window shows them in the frame route's list at the caret; Tab, or Enter outside prose, puts
//! the picked one in place of what's typed of it.

use cellix_render::Rect;
use cellix_wire::state::{Action, ObjectId, Suggestion};
use cellix_wire::{Input, Key, MouseKind};

use super::{Out, Window};
use crate::state::replica::{Applied, Replica};
use crate::suggest;

/// The first minor whose server suggests words.
pub(super) const SUGGEST_MINOR: u16 = 33;

/// The words the server suggested last, and the ask they answer.
#[derive(Debug, Default)]
pub struct Suggesting {
    /// The document they complete a word in.
    pub id: ObjectId,
    /// The serial of the last ask: words the server sent before it took that one are for a
    /// word typed since.
    asked: u64,
    /// Asked for with Ctrl+Space, so it shows with fewer letters typed, and in prose.
    forced: bool,
    pub items: Vec<Suggestion>,
    pub selected: usize,
    /// Characters before the caret that the picked word takes the place of.
    typed: u32,
    /// Nothing completes the word as typed so far, so nothing will as it grows: the server
    /// ranks by what's typed, letters in order. Typing on in it doesn't ask again, which
    /// keeps a letter's cost on the wire to the edit's.
    dry: bool,
}

/// What an input does to the list.
enum Typing {
    /// A letter, digit or underscore went in: ask again.
    Word,
    /// Another mark went in: in a paper it may be in a citation or label key, as `\cite{` or
    /// `sec:`, so it asks there, and closes the list elsewhere.
    Mark,
    /// Backspace: ask again where it shows.
    Back,
    /// Nothing to the list, as the pointer moving.
    Nothing,
    /// Anything else closes it.
    Other,
}

impl Window {
    /// Keys for the list while it shows: Up and Down pick, Esc closes, Tab, and Enter outside
    /// prose, put the picked word in. A press on a row puts that one in.
    pub(super) fn suggest_input(&mut self, replica: &Replica, input: &Input) -> Option<Vec<Out>> {
        let area = self.suggest_area()?;
        let suggesting = self.suggesting.as_mut()?;
        let count = suggesting.items.len();
        let selected = suggesting.selected;
        match input {
            Input::Key { key, mods, .. } if !mods.ctrl && !mods.cmd && !mods.alt => match key {
                Key::Down => suggesting.selected = (selected + 1) % count,
                Key::Up => suggesting.selected = (selected + count - 1) % count,
                Key::Esc => self.suggesting = None,
                Key::Tab if !mods.shift => return Some(self.accept_suggestion(replica, selected)),
                Key::Enter if !mods.shift && !self.in_prose(replica) => {
                    return Some(self.accept_suggestion(replica, selected));
                }
                _ => return None,
            },
            Input::Mouse {
                kind: MouseKind::Left,
                x,
                y,
                ..
            } => {
                let row = suggest::row_at(area, (x.max(0.0) as u16, y.max(0.0) as u16))?;
                return Some(self.accept_suggestion(replica, row));
            }
            _ => return None,
        }
        Some(Vec::new())
    }

    /// After input reached the file: a word typed asks what completes it, unless nothing did as
    /// it was typed so far, Backspace asks again while the list shows, a mark asks in a paper,
    /// and anything else closes the list.
    pub(super) fn follow_typing(&mut self, replica: &Replica, input: &Input) -> Vec<Out> {
        match typing(input) {
            Typing::Word if self.suggesting.as_ref().is_some_and(|s| s.dry) => Vec::new(),
            Typing::Word => self.ask_suggestions(replica, false),
            Typing::Mark if self.in_paper(replica) => self.ask_suggestions(replica, false),
            Typing::Back if self.suggest_area().is_some() => {
                let forced = self.suggesting.as_ref().is_some_and(|s| s.forced);
                self.ask_suggestions(replica, forced)
            }
            Typing::Nothing | Typing::Back => Vec::new(),
            Typing::Mark | Typing::Other => {
                self.suggesting = None;
                Vec::new()
            }
        }
    }

    /// Asks the server what completes the word before the caret: as it's typed, or with
    /// Ctrl+Space (`forced`), as Complete asks on frames.
    pub(super) fn ask_suggestions(&mut self, replica: &Replica, forced: bool) -> Vec<Out> {
        let Some(id) = self.file() else {
            return Vec::new();
        };
        if replica.minor < SUGGEST_MINOR {
            return Vec::new();
        }
        let pane = &self.panes[self.focus];
        // A selection is replaced by what's typed, not completed.
        if pane.selection().is_some() {
            self.suggesting = None;
            return Vec::new();
        }
        let caret = pane.view().caret;
        let Some(doc) = self.shown(replica, id) else {
            return Vec::new();
        };
        let Some(at) = doc.byte_at(caret.0, caret.1) else {
            return Vec::new();
        };
        // Typing into the start or middle of a word, it doesn't ask: the word it's in would
        // complete itself, and each letter would cost an ask and an answer on the wire.
        // Complete asks there too.
        let after = doc.line(caret.0).and_then(|l| l.chars().nth(caret.1));
        if !forced && after.is_some_and(|c| c.is_alphanumeric() || c == '_') {
            self.suggesting = None;
            return Vec::new();
        }
        let out = self.act_on(replica, id, Action::Suggest { at, forced });
        let serial = self.serial;
        let suggesting = match &mut self.suggesting {
            Some(s) if s.id == id => s,
            _ => self.suggesting.insert(Suggesting {
                id,
                ..Suggesting::default()
            }),
        };
        suggesting.asked = serial;
        suggesting.forced = forced;
        suggesting.dry = false;
        out
    }

    /// Takes the words a batch brought, once the server has taken the ask they answer.
    pub(super) fn suggested(&mut self, replica: &Replica, applied: &Applied) {
        let Some((id, items, typed, more)) = &applied.suggested else {
            return;
        };
        let Some(suggesting) = &mut self.suggesting else {
            return;
        };
        if *id != suggesting.id || replica.through < suggesting.asked {
            return;
        }
        // None for a word typed, and none will come as it grows; none before a word is typed
        // closes it. Not while a language server may still answer (1.39): it may know words
        // no file here has.
        if items.is_empty() && *typed == 0 && !more {
            self.suggesting = None;
            return;
        }
        suggesting.dry = items.is_empty() && !more;
        suggesting.items = items.clone();
        suggesting.typed = *typed;
        suggesting.selected = 0;
    }

    /// Puts word `index` in place of what's typed of it, as the window's own edit.
    fn accept_suggestion(&mut self, replica: &Replica, index: usize) -> Vec<Out> {
        let Some(suggesting) = self.suggesting.take() else {
            return Vec::new();
        };
        let Some(label) = suggesting.items.get(index).map(|s| s.label.clone()) else {
            return Vec::new();
        };
        let typed = suggesting.typed as usize;
        self.edit(replica, false, |doc, from, to| {
            if from != to {
                return None;
            }
            let (line, column) = doc.position_of(from)?;
            let start = doc.byte_at(line, column.saturating_sub(typed))?;
            Some((start, from, label))
        })
    }

    /// Whether the file in front is prose, where Enter is a new line and only Tab takes a
    /// word, as on frames.
    fn in_prose(&self, replica: &Replica) -> bool {
        self.active_path_ends(replica, &[".md", ".markdown"])
    }

    /// Whether the file in front is a paper, whose keys suggest after marks too.
    fn in_paper(&self, replica: &Replica) -> bool {
        self.active_path_ends(replica, &[".tex"])
    }

    fn active_path_ends(&self, replica: &Replica, ends: &[&str]) -> bool {
        let id = self.active();
        (replica.shell.tabs.iter())
            .find(|t| Some(t.id) == id)
            .is_some_and(|t| {
                let path = t.path.to_ascii_lowercase();
                ends.iter().any(|end| path.ends_with(end))
            })
    }

    /// Where the list shows: at the caret of the focused pane, while it shows the file.
    pub(super) fn suggest_area(&self) -> Option<Rect> {
        let suggesting = self.suggesting.as_ref().filter(|s| !s.items.is_empty())?;
        let pane = &self.panes[self.focus];
        if self.file() != Some(suggesting.id) {
            return None;
        }
        // A page's caret is where its words are laid out, not on the source's row.
        let caret = if self.on_page(self.focus) {
            self.page_caret()?
        } else {
            pane.caret_cell()?
        };
        let rows = suggesting.items.len().min(usize::from(u16::MAX)) as u16;
        Some(suggest::area(caret, rows, self.size))
    }
}

fn typing(input: &Input) -> Typing {
    match input {
        Input::Text(text) => match text.chars().collect::<Vec<_>>()[..] {
            [c] => of_char(c),
            _ => Typing::Other,
        },
        Input::Key { key, mods, .. } => match key {
            // Complete asks itself.
            Key::Char(' ') if mods.ctrl => Typing::Nothing,
            Key::Char(c) if !mods.ctrl && !mods.cmd && !mods.alt => of_char(*c),
            Key::Backspace => Typing::Back,
            _ => Typing::Other,
        },
        Input::Mouse { kind, .. } => match kind {
            MouseKind::Move | MouseKind::ScrollDown | MouseKind::ScrollUp => Typing::Nothing,
            _ => Typing::Other,
        },
    }
}

fn of_char(c: char) -> Typing {
    match c {
        c if c.is_alphanumeric() || c == '_' => Typing::Word,
        c if c.is_whitespace() => Typing::Other,
        _ => Typing::Mark,
    }
}
