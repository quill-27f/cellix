//! Find in the file in front of a state window (1.33): the frame route's bar at the top
//! right of the pane, with the same keys, and the server finding the words through the whole
//! document, which the window holds only part of. The server says where they are again after
//! each edit, so the marks follow the text as the frame route's do. From 1.39 it replaces
//! too: the server does, since it holds the whole document and a regular expression's groups
//! need the words matched.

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
/// The first minor whose server replaces what it found.
pub(super) const REPLACE_MINOR: u16 = 39;

/// What a bar over a screen that isn't a file has to look for before it's next drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Stale {
    #[default]
    No,
    /// The words changed: look, and go to the first.
    Search,
    /// Another match is asked for.
    Show,
    /// The screen changed: look, and stay.
    Again,
}

/// The bar while it shows, and what the server found.
#[derive(Debug, Default)]
pub struct Finding {
    /// The bar's words, switches and, from 1.39, what matches become.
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
    /// A match the bar was on was replaced, at the document's revision then: once the server
    /// has found again after it, the bar goes to the first match from this place on, as the
    /// frame route's goes on to the next.
    replaced: Option<(u64, (u32, usize))>,
    /// How many were found, where it looks through a program of the side pane, `id`.
    pub(super) output: Option<usize>,
    /// Over Review, a task or a list (`looking`): what's to be looked for again, and the sizes
    /// it was last looked for at.
    pub(super) stale: Stale,
    pub(super) at: Option<((u16, u16), bool)>,
}

impl Finding {
    /// Over Review, a task or a list, with no words yet.
    pub(super) fn on_screen(looked: find::Looked) -> Self {
        Self {
            find: Find {
                listed: true,
                looked,
                ..Find::default()
            },
            ..Self::default()
        }
    }

    /// As if its words had just changed: the next matches to come take the bar to one.
    #[cfg(test)]
    pub(super) fn fresh(&mut self) {
        self.fresh = true;
    }

    /// What the bar's count says.
    pub fn count(&self) -> String {
        if self.find.listed {
            let (at, count) = (self.find.current, self.find.matches.len());
            return find::count_of(at, count, self.find.invalid.is_some());
        }
        let count = self.output.unwrap_or(self.matches.len());
        find::count_of(self.current, count, self.invalid.is_some())
    }
}

impl Window {
    /// Ctrl+F: the bar over the file in front, with the keyboard, holding the selection's
    /// words where they're on one line, as the frame route's opens. Pressed again while it
    /// shows, its words are selected, so typing replaces them.
    pub(super) fn open_find(&mut self, replica: &Replica) -> Vec<Out> {
        if let Some(looked) = self.looks_at() {
            return self.find_on_screen(replica, looked);
        }
        if self.looked().is_some() {
            self.finding = None;
        }
        if self.side.focused && self.side.active.is_some() {
            return self.find_in_output(replica);
        }
        // One over the side pane's program gives way to the file's.
        let mut out = match self.over_output() {
            Some(_) => self.close_find(replica),
            None => Vec::new(),
        };
        out.extend(self.find_in_file(replica));
        out
    }

    fn find_in_file(&mut self, replica: &Replica) -> Vec<Out> {
        let Some(id) = self.file() else {
            return Vec::new();
        };
        if self.preview_tab(id) {
            self.said = Some("Find doesn't search PDFs yet".into());
            return self.close_find(replica);
        }
        if replica.minor < SEARCH_MINOR {
            self.said = Some("This server can't find in files".into());
            return Vec::new();
        }
        self.clear_carets();
        self.panes[self.focus].reveal_match();
        self.project.panel.focus = None;
        let selected = (self.panes[self.focus].selection())
            .and_then(|(from, to)| Self::text_of(&self.shown(replica, id)?, from, to))
            .filter(|words| !words.is_empty() && !words.contains('\n'));
        self.side.focused = false;
        let finding = self.finding.get_or_insert_with(Finding::default);
        finding.id = id;
        finding.focused = true;
        finding.find.finds_only = replica.minor < REPLACE_MINOR;
        if let Some(words) = selected {
            finding.find.query = TextBox::new(words);
        }
        let end = finding.find.query.text().len();
        finding.find.query.select(0, end);
        self.search(replica)
    }

    /// Ctrl+R, or Replace in File: the bar with its replace row, the keyboard in it where
    /// there are words to find, as the frame route's opens. A server before 1.39 finds only.
    pub(super) fn open_replace(&mut self, replica: &Replica) -> Vec<Out> {
        let out = self.open_find(replica);
        // Nothing there is replaced, as in a program's output.
        if self.looked().is_some() {
            return out;
        }
        if replica.minor < SEARCH_MINOR {
            return out;
        }
        if replica.minor < REPLACE_MINOR {
            self.said = Some("This server can't replace in files".into());
            return out;
        }
        if let Some(finding) = &mut self.finding {
            finding.find.replace = Some(TextBox::default());
            finding.find.in_replace = !finding.find.query.is_empty();
        }
        out
    }

    /// Replace, on the match the bar is on, or Replace All: the server replaces, and finds
    /// again after it, so the marks and the count follow.
    fn replace_found(&mut self, replica: &Replica, all: bool) -> Vec<Out> {
        let Some(finding) = &self.finding else {
            return Vec::new();
        };
        let Some(with) = finding.find.replace.as_ref().map(|w| w.text().to_string()) else {
            return Vec::new();
        };
        let (id, options) = (finding.id, finding.find.options);
        let query = finding.find.query.text().to_string();
        let count = finding.matches.len();
        let current = finding.matches.get(finding.current).copied();
        let (Some(doc), false) = (replica.doc(id), query.is_empty() || count == 0) else {
            return Vec::new();
        };
        let revision = doc.head.revision;
        let only = match current {
            _ if all => None,
            None => return Vec::new(),
            Some(m) => {
                let from = doc.byte_at(m.from.0, m.from.1 as usize);
                let to = doc.byte_at(m.to.0, m.to.1 as usize);
                // Not held here, which a match the bar is on always is: nothing to say where.
                let (Some(from), Some(to)) = (from, to) else {
                    return Vec::new();
                };
                Some((from, to))
            }
        };
        // Where the bar goes on from: past what went in where it can tell, as the frame
        // route's does, or just past where the match started.
        let after = current.map(|m| {
            let one_line = !options.regex && !with.contains('\n');
            let past = if one_line { with.chars().count() } else { 1 };
            (m.from.0, m.from.1 as usize + past)
        });
        let action = Action::Replace {
            query,
            case: options.case,
            whole: options.whole,
            regex: options.regex,
            with,
            only,
        };
        let out = self.act_on(replica, id, action);
        if let Some(finding) = &mut self.finding {
            finding.replaced = if all {
                None
            } else {
                after.map(|a| (revision, a))
            };
        }
        if all {
            self.said = Some(format!("Replaced {count}"));
        }
        out
    }

    /// Sends the bar's search where it isn't what the server has: the words, the switches or
    /// the document changed. An empty one stops it.
    fn search(&mut self, replica: &Replica) -> Vec<Out> {
        if let Some(finding) = self.finding.as_mut().filter(|f| f.find.listed) {
            finding.stale = Stale::Search;
            return Vec::new();
        }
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
                finding.output = finding.output.map(|_| 0);
                finding.matches.clear();
                finding.current = 0;
                finding.invalid = None;
            }
        }
        out
    }

    /// Closes the bar, and the server stops looking.
    pub(super) fn close_find(&mut self, replica: &Replica) -> Vec<Out> {
        let program = self.over_output();
        let Some(finding) = self.finding.take().filter(|f| !f.find.listed) else {
            return Vec::new();
        };
        if let Some(id) = program {
            if let Some(part) = self.programs.iter_mut().find(|p| p.id == id) {
                part.leave_found();
            }
            // One that closed has nothing to stop.
            let shown = replica.program(id).is_some() && finding.sent.is_some();
            return if shown {
                self.act_on(replica, id, stop())
            } else {
                Vec::new()
            };
        }
        match finding.sent {
            Some((id, ..)) if self.panes.iter().any(|p| p.doc == Some(id)) => {
                self.act_on(replica, id, stop())
            }
            _ => Vec::new(),
        }
    }

    /// The bar looks through whichever file is in front, and closes with the last.
    pub(super) fn follow_find(&mut self, replica: &Replica) -> Vec<Out> {
        if let Some(looked) = self.looked() {
            if !self.still_shows(looked) {
                self.finding = None;
            }
            return Vec::new();
        }
        if let Some(id) = self.over_output() {
            // With the tab it looks through out of view, it closes.
            return if self.output_area().is_some() && replica.program(id).is_some() {
                self.search(replica)
            } else {
                self.close_find(replica)
            };
        }
        let active = self.active();
        if self.finding.is_some()
            && active.is_some_and(|id| {
                replica
                    .shell
                    .tabs
                    .iter()
                    .any(|t| t.id == id && t.preview.is_some())
            })
        {
            return self.close_find(replica);
        }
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
        if let Some(finding) = self.finding.as_mut().filter(|f| f.find.listed) {
            if finding.stale == Stale::No {
                finding.stale = Stale::Again;
            }
            return;
        }
        if let Some(id) = self.over_output() {
            self.found_output(replica, applied, id);
            return;
        }
        let hidden = self.over().is_some();
        let Some(finding) = &mut self.finding else {
            return;
        };
        if !applied.searched.contains(&finding.id) || replica.through < finding.asked {
            return;
        }
        let Some(searched) = replica.doc(finding.id).and_then(|d| d.searched.clone()) else {
            return;
        };
        let revision = searched.revision;
        finding.matches = searched.matches;
        finding.invalid = searched.invalid;
        let last = finding.matches.len().saturating_sub(1);
        if hidden {
            // Under a page nothing moves the file's caret or selection.
            finding.current = finding.current.min(last);
            return;
        }
        if let Some((_, after)) = finding.replaced.filter(|(at, _)| revision > *at) {
            finding.replaced = None;
            finding.current = (finding.matches.iter())
                .position(|m| (m.from.0, m.from.1 as usize) >= after)
                .unwrap_or(0);
            self.show_match();
        } else if std::mem::take(&mut finding.fresh) {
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
        pane.reveal_match();
        pane.place((m.from.0, m.from.1 as usize), false);
        pane.place((m.to.0, m.to.1 as usize), true);
        let rows = pane.rows();
        if let Some(view) = pane.view_mut()
            && (m.from.0 < view.top || m.to.0 >= view.top + rows)
        {
            view.top = m.from.0.saturating_sub(rows / 2);
        }
    }

    fn step_find(&mut self, replica: &mut Replica, by: isize) {
        if let Some(finding) = self.finding.as_mut().filter(|f| f.find.listed) {
            finding.find.step(by);
            if finding.stale == Stale::No || finding.stale == Stale::Again {
                finding.stale = Stale::Show;
            }
            return;
        }
        if let Some(id) = self.over_output() {
            let Some(body) = self.output_area() else {
                return;
            };
            let cells = self.program_cells(replica, id, body);
            if let Some(part) = self.programs.iter_mut().find(|p| p.id == id) {
                // What it then shows is watched with the rest, after the input.
                part.step_found(replica, cells, by > 0);
                let now = part.found_now(replica);
                if let Some(finding) = &mut self.finding {
                    (finding.output, finding.current) = (Some(now.0), now.1);
                }
            }
            return;
        }
        if let Some(finding) = &mut self.finding {
            let count = finding.matches.len() as isize;
            if count > 0 {
                finding.current = (finding.current as isize + by).rem_euclid(count) as usize;
            }
        }
        self.show_match();
    }

    /// Where the bar stands: at the top right of the pane with the keyboard, as the frame
    /// route's stands in the file. None while a page hides the file.
    pub(super) fn find_area(&self) -> Option<Rect> {
        self.finding.as_ref()?;
        if let Some(looked) = self.looked() {
            return self.looked_bar(looked).filter(|_| self.still_shows(looked));
        }
        if self.over_output().is_some() {
            // It ends where the pane's lists' words do, two columns in.
            return Some(find::bar_area(self.output_screen()?, 2, false));
        }
        self.file()?;
        let pane = *self.layout().panes.get(self.focus)?;
        let replacing = self.finding.as_ref()?.find.replace.is_some();
        Some(find::bar_area(pane, 1, replacing))
    }

    pub(super) fn draw_find(&self, look: Look, grid: &mut Grid) {
        let (Some(finding), Some(area)) = (&self.finding, self.find_area()) else {
            return;
        };
        if let Some(screen) = self.output_screen().filter(|_| finding.output.is_some()) {
            find::clear_beside(grid, screen, area, look.theme);
        }
        if self.looked() == Some(find::Looked::Pane)
            && let Some(side) = self.layout().side
        {
            find::clear_beside(grid, side.screen(), area, look.theme);
        }
        let count = finding.count();
        let mut find = &finding.find;
        // Its fields show the caret only while it has the keyboard.
        let unfocused;
        if !finding.focused {
            unfocused = clone_of(find);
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
        replica: &mut Replica,
        input: &Input,
        measure: &dyn Measure,
    ) -> Option<Vec<Out>> {
        let over_output = self.over_output().is_some();
        if !over_output && self.looked().is_none() {
            self.file()?;
        }
        let finding = self.finding.as_ref()?;
        // A terminal's own keys go to it while it has the keyboard, Esc and F3 among them.
        let focused = finding.focused && (!over_output || self.side.focused);
        if over_output && !focused && matches!(input, Input::Key { .. } | Input::Text(_)) {
            return None;
        }
        match input {
            Input::Key { key: Key::Esc, .. } => Some(self.close_find(replica)),
            Input::Key {
                key: Key::F(3),
                mods,
                ..
            } if !mods.ctrl && !mods.cmd && !mods.alt => {
                self.step_find(replica, if mods.shift { -1 } else { 1 });
                Some(Vec::new())
            }
            Input::Key { key, mods, .. } if focused => {
                let out = self.find_key(replica, *key, *mods);
                let palette = *key == Key::F(1) || matches!(key, Key::Char('p' | 'P'));
                // A chord it leaves to the window isn't the terminal's.
                match out {
                    None if over_output && !palette => Some(Vec::new()),
                    out => out,
                }
            }
            Input::Text(text) if focused => {
                // Match pasted line endings exactly, including CRLF. This
                // is literal field text and never a sequence of keys.
                if let Some(finding) = &mut self.finding {
                    finding.find.paste(text);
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
                if over_output {
                    self.side.focused = true;
                }
                let finding = self.finding.as_mut()?;
                Some(match part {
                    Part::Query(at) => {
                        finding.find.query.set_caret(at);
                        finding.find.in_replace = false;
                        Vec::new()
                    }
                    Part::Replacement(at) => {
                        finding.find.in_replace = true;
                        if let Some(with) = &mut finding.find.replace {
                            with.set_caret(at);
                        }
                        Vec::new()
                    }
                    // The chevron shows the replace row, or hides it.
                    Part::Toggle => {
                        let find = &mut finding.find;
                        find.replace = match find.replace {
                            Some(_) => None,
                            None => Some(TextBox::default()),
                        };
                        find.in_replace = find.replace.is_some() && !find.query.is_empty();
                        Vec::new()
                    }
                    Part::Replace(all) => self.replace_found(replica, all),
                    Part::Switch(index) => {
                        finding.find.options.flip(index);
                        self.search(replica)
                    }
                    Part::Previous => {
                        self.step_find(replica, -1);
                        Vec::new()
                    }
                    Part::Next => {
                        self.step_find(replica, 1);
                        Vec::new()
                    }
                    Part::Close => self.close_find(replica),
                    Part::Bar => Vec::new(),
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
    /// and the rest edit them as in any box. Ctrl+R shows the replace row, Tab goes between
    /// its box and the query's, and in it Enter replaces the match the bar is on and Alt+Enter
    /// every one, as on frames. The window's own chords (saving, closing, the tabs and the
    /// palette) go on to the window.
    fn find_key(&mut self, replica: &mut Replica, key: Key, mods: Mods) -> Option<Vec<Out>> {
        let command = mods.ctrl || mods.cmd;
        let finding = self.finding.as_mut()?;
        match key {
            Key::Enter if finding.find.in_replace => {
                return Some(self.replace_found(replica, mods.alt));
            }
            Key::Char('r' | 'R') if command && finding.find.replaces() => {
                let find = &mut finding.find;
                find.replace = Some(find.replace.take().unwrap_or_default());
                find.in_replace = !find.query.is_empty();
            }
            Key::Tab | Key::BackTab if !command && finding.find.replace.is_some() => {
                finding.find.in_replace = !finding.find.in_replace;
            }
            Key::Enter if mods.shift => self.step_find(replica, -1),
            Key::Enter | Key::Down => self.step_find(replica, 1),
            Key::Up => self.step_find(replica, -1),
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

    /// The program Find looks through, while it's one and not a file.
    pub(super) fn over_output(&self) -> Option<ObjectId> {
        (self.finding.as_ref())
            .filter(|f| f.output.is_some())
            .map(|f| f.id)
    }

    /// Whether Find's bar over a program has the keyboard, and the program hasn't.
    pub(super) fn finds_in_output(&self) -> bool {
        self.over_output().is_some() && self.finding.as_ref().is_some_and(|f| f.focused)
    }

    /// Where the program Find looks through is shown.
    fn output_area(&self) -> Option<Rect> {
        let id = self.over_output()?;
        let side = self.layout().side?;
        (self.side.active == Some(id)).then_some(side.body)
    }

    /// What the bar stands over there: the pane's last column too, which a program is kept out of.
    fn output_screen(&self) -> Option<Rect> {
        let body = self.output_area()?;
        let side = self.layout().side?;
        let whole = self.side.group_rects(side).is_empty();
        Some(if whole { side.screen() } else { body })
    }

    /// Ctrl+F with the keyboard in a program's tab: the bar over that, as on frames. An agent
    /// that keeps its own screen has no scrollback, so its whole chat opens to be looked through.
    fn find_in_output(&mut self, replica: &Replica) -> Vec<Out> {
        let Some(id) = self.side.active else {
            return Vec::new();
        };
        let Some(prog) = replica.program(id) else {
            return Vec::new();
        };
        if prog.head.conversation.is_some() {
            self.said = Some("Find isn't in this tab".into());
            return Vec::new();
        }
        if replica.minor < cellix_wire::state::PROGRAM_SEARCH_SINCE {
            self.said = Some("This server can't find in terminals".into());
            return Vec::new();
        }
        let agent = (replica.shell.programs.iter())
            .find(|t| t.id == id)
            .is_some_and(super::program::drawn_as_agent);
        if agent && prog.head.alternate {
            return self.act_on(replica, id, Action::Command("open_transcript".into()));
        }
        let mut out = Vec::new();
        if self.over_output() != Some(id) {
            out = self.close_find(replica);
            self.finding = Some(Finding {
                id,
                output: Some(0),
                find: Find {
                    pane: true,
                    ..Find::default()
                },
                ..Finding::default()
            });
        }
        if let Some(finding) = &mut self.finding {
            finding.focused = true;
            let end = finding.find.query.text().len();
            finding.find.query.select(0, end);
        }
        out.extend(self.search(replica));
        out
    }

    /// Takes what the server found in the program, once it has taken the words asked for.
    fn found_output(&mut self, replica: &Replica, applied: &Applied, id: ObjectId) {
        let Some(finding) = &self.finding else {
            return;
        };
        let asked = finding.sent.as_ref().is_some_and(|(_, q, _)| !q.is_empty());
        if !asked || !applied.programs.contains(&id) || replica.through < finding.asked {
            return;
        }
        let Some(body) = self.output_area() else {
            return;
        };
        let (fresh, cells) = (finding.fresh, self.program_cells(replica, id, body));
        let Some(part) = self.programs.iter_mut().find(|p| p.id == id) else {
            return;
        };
        let now = part.take_found(replica, cells, fresh);
        if let (Some((count, at)), Some(finding)) = (now, &mut self.finding) {
            finding.fresh = false;
            (finding.output, finding.current) = (Some(count), at);
            // The server finds nothing for words it can't read; why is said here.
            finding.invalid = (finding.find.options)
                .matcher(finding.find.query.text())
                .err();
        }
    }

    /// `body` as the program `id` is drawn in it and pressed: less the rows Find's bar makes
    /// room with over the match it's on.
    pub(super) fn under_find(&self, replica: &Replica, id: ObjectId, body: Rect) -> Rect {
        let lift = (|| {
            if self.over_output()? != id || self.output_area()? != body {
                return None;
            }
            let part = self.programs.iter().find(|p| p.id == id)?;
            let row = i32::try_from(part.found_row(replica)?).ok()?;
            let zoom = self.program_zoom(replica, id);
            Some(find::lift(body, self.find_area()?, row, zoom))
        })()
        .unwrap_or(0);
        Rect::new(body.x, body.y + lift, body.w, body.h - lift)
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

/// The bar's state as drawn without the keyboard: its words, switches and replace row, no
/// caret in either box.
fn clone_of(find: &Find) -> Find {
    Find {
        query: find.query.clone(),
        options: find.options,
        finds_only: find.finds_only,
        pane: find.pane,
        listed: find.listed,
        replace: find.replace.clone(),
        in_replace: find.in_replace,
        idle: true,
        ..Find::default()
    }
}
