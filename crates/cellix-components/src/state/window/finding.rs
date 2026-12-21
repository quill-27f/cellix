//! Find in the file in front of a state window (1.33): the frame route's bar at the top
//! right of the pane, with the same keys, and the server finding the words through the whole
//! document, which the window holds only part of. The server says where they are again after
//! each edit, so the marks follow the text as the frame route's do.

use cellix_core::pattern::Options;
use cellix_render::{Grid, Measure, Rect};
use cellix_wire::state::{Action, Match, ObjectId};
use cellix_wire::{Input, Key, Mods, MouseKind};

use super::{Out, Window};
use crate::field::TextBox;
use crate::find::{self, Find, Part};
use crate::look::Look;
use crate::state::replica::{Applied, Replica};

/// The first minor whose server finds in a document.
pub(super) const SEARCH_MINOR: u16 = 33;

/// The bar while it shows, and what the server found.
#[derive(Debug, Default)]
pub struct Finding {
    /// The bar's words and switches. It finds and doesn't replace, so it has no chevron.
    pub find: Find,
    /// The document it looks through: the one in front.
    pub id: ObjectId,
    /// The search last sent, and the serial of its act: matches the server sent before it
    /// took that act are of the search before.
    sent: Option<(ObjectId, String, Options)>,
    asked: u64,
    /// Where the server found the words, as last taken, and the match the bar is on.
    pub matches: Vec<Match>,
    pub current: usize,
    pub invalid: Option<String>,
    /// The words or switches changed, and the matches for them are still to come: when they
    /// do, the bar goes to the first at or after the caret, as the frame route's does.
    fresh: bool,
    /// The bar has the keyboard; a press in the text gives it back to the file.
    pub focused: bool,
}

impl Finding {
    /// What the bar's count says.
    pub fn count(&self) -> String {
        find::count_of(self.current, self.matches.len(), self.invalid.is_some())
    }
}

impl Window {
    /// Ctrl+F: the bar over the file in front, with the keyboard, holding the selection's
    /// words where they're on one line, as the frame route's opens. Pressed again while it
    /// shows, its words are selected, so typing replaces them.
    pub(super) fn open_find(&mut self, replica: &Replica) -> Vec<Out> {
        let Some(id) = self.active() else {
            return Vec::new();
        };
        if replica.minor < SEARCH_MINOR {
            self.said = Some("This server can't find in files".into());
            return Vec::new();
        }
        let selected = (self.panes[self.focus].selection())
            .and_then(|(from, to)| Self::text_of(&self.shown(replica, id)?, from, to))
            .filter(|words| !words.is_empty() && !words.contains('\n'));
        self.side.focused = false;
        let finding = self.finding.get_or_insert_with(Finding::default);
        finding.id = id;
        finding.focused = true;
        finding.find.finds_only = true;
        if let Some(words) = selected {
            finding.find.query = TextBox::new(words);
        }
        let end = finding.find.query.text().len();
        finding.find.query.select(0, end);
        self.search(replica)
    }

    /// Sends the bar's search where it isn't what the server has: the words, the switches or
    /// the document changed. An empty one stops it.
    fn search(&mut self, replica: &Replica) -> Vec<Out> {
        let Some(finding) = &self.finding else {
            return Vec::new();
        };
        let (id, query, options) = (
            finding.id,
            finding.find.query.text().to_string(),
            finding.find.options,
        );
        let was = finding.sent.clone();
        if was.as_ref() == Some(&(id, query.clone(), options)) {
            return Vec::new();
        }
        // Nothing looked for yet, so nothing to stop.
        if was.is_none() && query.is_empty() {
            return Vec::new();
        }
        let changed = was
            .as_ref()
            .is_none_or(|(_, q, o)| *q != query || *o != options);
        let mut out = Vec::new();
        // The file it looked through before, where a pane still shows it, stops; one let go
        // of stopped as it was.
        if let Some((old, ..)) = was.filter(|(old, ..)| *old != id)
            && self.panes.iter().any(|p| p.doc == Some(old))
        {
            out.extend(self.act_on(replica, old, stop()));
        }
        let search = Action::Search {
            query: query.clone(),
            case: options.case,
            whole: options.whole,
            regex: options.regex,
        };
        out.extend(self.act_on(replica, id, search));
        let serial = self.serial;
        if let Some(finding) = &mut self.finding {
            finding.sent = Some((id, query.clone(), options));
            finding.asked = serial;
            finding.fresh = changed && !query.is_empty();
            if query.is_empty() || changed {
                finding.matches.clear();
                finding.current = 0;
                finding.invalid = None;
            }
        }
        out
    }

    /// Closes the bar, and the server stops looking.
    fn close_find(&mut self, replica: &Replica) -> Vec<Out> {
        let Some(finding) = self.finding.take() else {
            return Vec::new();
        };
        match finding.sent {
            Some((id, ..)) if self.panes.iter().any(|p| p.doc == Some(id)) => {
                self.act_on(replica, id, stop())
            }
            _ => Vec::new(),
        }
    }

    /// The bar looks through whichever file is in front, and closes with the last.
    pub(super) fn follow_find(&mut self, replica: &Replica) -> Vec<Out> {
        let active = self.active();
        let Some(finding) = &mut self.finding else {
            return Vec::new();
        };
        match active {
            None => {
                self.finding = None;
                return Vec::new();
            }
            Some(id) if id != finding.id => {
                finding.id = id;
                finding.matches.clear();
                finding.current = 0;
                finding.invalid = None;
            }
            Some(_) => {}
        }
        self.search(replica)
    }

    /// Takes the matches a batch brought for the bar's file, once the server has taken the
    /// search they answer.
    pub(super) fn found(&mut self, replica: &Replica, applied: &Applied) {
        let Some(finding) = &mut self.finding else {
            return;
        };
        if !applied.searched.contains(&finding.id) || replica.through < finding.asked {
            return;
        }
        let Some(searched) = replica.doc(finding.id).and_then(|d| d.searched.clone()) else {
            return;
        };
        finding.matches = searched.matches;
        finding.invalid = searched.invalid;
        let last = finding.matches.len().saturating_sub(1);
        if std::mem::take(&mut finding.fresh) {
            let pane = &self.panes[self.focus];
            let from = pane.selection().map_or(pane.view().caret, |(from, _)| from);
            finding.current = (finding.matches.iter())
                .position(|m| (m.from.0, m.from.1 as usize) >= from)
                .unwrap_or(0);
            self.show_match();
        } else {
            // Found again after an edit: it stays on the match it was on.
            finding.current = finding.current.min(last);
        }
    }

    /// Selects the match the bar is on, and brings it into the middle of the pane where it's
    /// out of view.
    fn show_match(&mut self) {
        let Some(m) = (self.finding.as_ref()).and_then(|f| f.matches.get(f.current).copied())
        else {
            return;
        };
        let pane = &mut self.panes[self.focus];
        pane.place((m.from.0, m.from.1 as usize), false);
        pane.place((m.to.0, m.to.1 as usize), true);
        let rows = pane.rows();
        if let Some(view) = pane.view_mut()
            && (m.from.0 < view.top || m.to.0 >= view.top + rows)
        {
            view.top = m.from.0.saturating_sub(rows / 2);
        }
    }

    fn step_find(&mut self, by: isize) {
        if let Some(finding) = &mut self.finding {
            let count = finding.matches.len() as isize;
            if count > 0 {
                finding.current = (finding.current as isize + by).rem_euclid(count) as usize;
            }
        }
        self.show_match();
    }

    /// Where the bar stands: at the top right of the pane with the keyboard, as the frame
    /// route's stands in the file.
    pub(super) fn find_area(&self) -> Option<Rect> {
        self.finding.as_ref()?;
        let pane = *self.layout().panes.get(self.focus)?;
        Some(find::bar_area(pane, 1, false))
    }

    pub(super) fn draw_find(&self, look: Look, grid: &mut Grid) {
        let (Some(finding), Some(area)) = (&self.finding, self.find_area()) else {
            return;
        };
        let count = finding.count();
        let mut find = &finding.find;
        // Its field shows the caret only while it has the keyboard.
        let unfocused;
        if !finding.focused {
            unfocused = Find {
                in_replace: true,
                ..clone_of(find)
            };
            find = &unfocused;
        }
        let hover = self.hover;
        find::draw_bar(
            grid,
            area,
            (find, &count),
            hover,
            (look.measure, look.theme),
        );
    }

    /// Input for the bar: every key while it has the keyboard, but the window's own chords,
    /// and a press on it. Esc closes it from the file too. None for what it doesn't take.
    pub(super) fn find_input(
        &mut self,
        replica: &Replica,
        input: &Input,
        measure: &dyn Measure,
    ) -> Option<Vec<Out>> {
        let finding = self.finding.as_ref()?;
        let focused = finding.focused;
        match input {
            Input::Key { key: Key::Esc, .. } => Some(self.close_find(replica)),
            Input::Key { key, mods, .. } if focused => self.find_key(replica, *key, *mods),
            Input::Text(text) if focused => {
                let words: String = text.chars().filter(|c| !c.is_control()).collect();
                if let Some(finding) = &mut self.finding {
                    finding.find.paste(&words);
                }
                Some(self.search(replica))
            }
            Input::Mouse {
                kind: MouseKind::Left,
                x,
                y,
                ..
            } => {
                let area = self.find_area()?;
                let at = (x.max(0.0) as u16, y.max(0.0) as u16, *x);
                let theme = self.theme;
                let finding = self.finding.as_mut()?;
                let Some(part) = find::part_at(area, &finding.find, at, (measure, &theme)) else {
                    // A press elsewhere gives the keyboard back, and is the file's.
                    finding.focused = false;
                    return None;
                };
                finding.focused = true;
                Some(match part {
                    Part::Query(at) => {
                        finding.find.query.set_caret(at);
                        Vec::new()
                    }
                    Part::Switch(index) => {
                        finding.find.options.flip(index);
                        self.search(replica)
                    }
                    Part::Previous => {
                        self.step_find(-1);
                        Vec::new()
                    }
                    Part::Next => {
                        self.step_find(1);
                        Vec::new()
                    }
                    Part::Close => self.close_find(replica),
                    Part::Toggle | Part::Replacement(_) | Part::Replace(_) | Part::Bar => {
                        Vec::new()
                    }
                })
            }
            // A drag or the wheel over the bar does nothing, and nothing under it.
            Input::Mouse { x, y, kind, .. }
                if *kind != MouseKind::Move
                    && (self.find_area()).is_some_and(|a| a.contains(*x as u16, *y as u16)) =>
            {
                Some(Vec::new())
            }
            _ => None,
        }
    }

    /// A key while the bar has the keyboard: Enter and Shift+Enter, or Down and Up, go from
    /// match to match, Alt+C, Alt+W and Alt+R flip the switches, Ctrl+F selects the words,
    /// and the rest edit them as in any box. The window's own chords (saving, closing, the
    /// tabs and the palette) go on to the window.
    fn find_key(&mut self, replica: &Replica, key: Key, mods: Mods) -> Option<Vec<Out>> {
        let command = mods.ctrl || mods.cmd;
        let finding = self.finding.as_mut()?;
        match key {
            Key::Enter if mods.shift => self.step_find(-1),
            Key::Enter | Key::Down => self.step_find(1),
            Key::Up => self.step_find(-1),
            Key::Char(c) if mods.alt && finding.find.options.flip_key(c) => {
                return Some(self.search(replica));
            }
            Key::Char('f' | 'F') if command => {
                let end = finding.find.query.text().len();
                finding.find.query.select(0, end);
            }
            Key::Char('s' | 'w' | 'S' | 'W')
            | Key::Tab
            | Key::BackTab
            | Key::PageUp
            | Key::PageDown
                if command =>
            {
                return None;
            }
            Key::Char('p' | 'P') if command && mods.shift => return None,
            Key::F(1) => return None,
            _ => {
                if finding.find.key(cellix_wire::key_event(key, mods)) {
                    return Some(self.search(replica));
                }
            }
        }
        Some(Vec::new())
    }
}

/// The search that stops the server looking.
fn stop() -> Action {
    Action::Search {
        query: String::new(),
        case: false,
        whole: false,
        regex: false,
    }
}

/// The bar's state as drawn without the keyboard: its words and switches, nothing else.
fn clone_of(find: &Find) -> Find {
    Find {
        query: find.query.clone(),
        options: find.options,
        finds_only: find.finds_only,
        ..Find::default()
    }
}
