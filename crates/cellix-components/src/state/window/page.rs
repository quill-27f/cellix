//! A document shown as its page in a pane (docs/plans/client-drawing.md, section 10). The
//! client gives what lays pages out, over the text this window holds. The pane keeps the caret
//! and selection as places in the source, so copying, Find, comments and an edit of someone
//! else's need nothing of their own here.

pub(super) mod menu;

use std::collections::HashMap;
use std::rc::Rc;

use cellix_input::{Command, Direction};
use cellix_render::{Grid, Measure, Rect};
use cellix_wire::Key;
use cellix_wire::figures::{self, Want};
use cellix_wire::state::{Edited, Lines, ObjectId};

use super::{Doc, Out, Place, Window};
use crate::document::{Document, Documents, Edit, MOST};
use crate::margin;
use crate::state::replica::Replica;
use crate::theme::Theme;

/// Which layout of a page was actually shown. Another batch can be drawn
/// under a press before the terminal has put it on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Painted {
    pane: usize,
    id: ObjectId,
    area: Rect,
    revision: u64,
    selection: (Place, Place),
    top: usize,
    predicted: Option<u64>,
}

#[derive(Debug)]
pub(super) struct Open {
    pub(super) page: Box<dyn Document>,
    /// The text it was last drawn from, and the selection.
    pub(super) doc: Doc,
    pub(super) area: Rect,
    at: (Place, Place),
}

#[derive(Default)]
pub(super) struct Part {
    pub(super) painting: Vec<Painted>,
    pub(super) visible: Vec<Painted>,
    pub(super) menu_seen: bool,
    pub(super) confirm: Option<(cellix_wire::state::Question, menu::Target)>,
    pub(super) replacing: Option<menu::Target>,
    generation: u64,
    pub(super) drawn: Vec<Want>,
    watched: Vec<Want>,
    shown: Vec<(Want, Option<figures::Picture>, Option<figures::Note>)>,
    pub(super) documents: Option<&'static dyn Documents>,
    measure: Option<Rc<dyn Measure>>,
    pub(super) open: HashMap<(usize, ObjectId), Open>,
}

impl std::fmt::Debug for Part {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Part")
            .field("documents", &self.documents)
            .field("open", &self.open)
            .finish_non_exhaustive()
    }
}

fn places(view: &super::DocView) -> (Place, Place) {
    (view.anchor.unwrap_or(view.caret), view.caret)
}

impl Window {
    /// Report the rows actually presented. A redraw that doesn't change
    /// the visible slots asks for nothing, even on a slow link.
    pub fn watch_figures(&mut self) -> Option<cellix_wire::ClientMsg> {
        let page = &mut self.page;
        if page.drawn == page.watched {
            return None;
        }
        page.generation += 1;
        page.watched.clone_from(&page.drawn);
        Some(cellix_wire::ClientMsg::WatchFigures(figures::Watch {
            generation: page.generation,
            visible: page.watched.clone(),
        }))
    }

    pub(super) fn take_figures(&mut self, applied: &crate::state::replica::Applied) {
        if applied.snapshot {
            self.page.visible.clear();
            self.page.confirm = None;
            self.page.replacing = None;
        }
        let page = &mut self.page;
        if applied.snapshot {
            page.watched.clear();
            page.shown.clear();
        }
        let Some(shown) = &applied.figures else {
            return;
        };
        if shown.generation != page.generation || shown.pictures.len() != page.watched.len() {
            return;
        }
        page.shown = page
            .watched
            .iter()
            .copied()
            .zip((0..).zip(&shown.pictures))
            .map(|(want, (at, picture))| {
                let picture = picture.filter(|p| {
                    p.width > 0
                        && p.width <= u32::from(figures::MAX_WIDTH)
                        && p.height > 0
                        && p.height <= 32768
                });
                let note = shown.notes.iter().find(|(place, _)| *place == at);
                (want, picture, note.map(|(_, note)| note.clone()))
            })
            .collect();
    }

    /// What this client lays documents out with, and measures them by.
    pub fn set_documents(&mut self, with: Option<&'static dyn Documents>, by: &Rc<dyn Measure>) {
        let same = (self.page.measure.as_ref()).is_some_and(|m| Rc::ptr_eq(m, by));
        if !same {
            for open in self.page.open.values_mut() {
                open.page.set_measure(by);
            }
            self.page.measure = Some(by.clone());
        }
        self.page.documents = with;
    }

    /// Asks what this client's pages are measured by.
    pub(super) fn page_measure<T>(&self, ask: impl FnOnce(&dyn Measure) -> T) -> T {
        match &self.page.measure {
            Some(measure) => ask(&**measure),
            None => ask(&cellix_render::CellMeasure),
        }
    }

    /// Whether `id` is shown as its page here: a file the server has as one, short enough, in
    /// a client that can. Vim's keys are its source's for now.
    pub(super) fn as_page(&self, replica: &Replica, id: ObjectId) -> bool {
        self.page_or_source(replica, id) == Some(true)
    }

    /// Whether `id` is shown as its page or as its source, where this window can show either.
    pub(super) fn page_or_source(&self, replica: &Replica, id: ObjectId) -> Option<bool> {
        let tab = replica.shell.tabs.iter().find(|t| t.id == id)?;
        let facts = tab.facts.as_ref()?;
        let can = !self.vim.enabled()
            && !self.remote.wraps(id)
            && (self.page.documents).is_some_and(|with| with.opens(&tab.path))
            && (!facts.tracking || replica.minor >= cellix_wire::state::MARKED_SINCE)
            && (replica.doc(id)).is_some_and(|d| {
                // Without its cells a notebook's hidden lines would show among its words.
                let book = tab.path.to_ascii_lowercase().ends_with(".ipynb");
                // A paper without its project would have no numbers, or the wrong ones.
                let paper = [".tex", ".ltx"]
                    .iter()
                    .any(|end| tab.path.to_ascii_lowercase().ends_with(end));
                d.known
                    && d.head.bytes <= MOST
                    && (!book || d.notebook.is_some())
                    && (!paper || d.paper.is_some())
            });
        can.then_some(facts.writing)
    }

    /// Whether the page of `id` in the pane with the keyboard is drawn from its `revision`.
    /// None where it's shown as its source.
    pub(super) fn page_is_of(
        &self,
        replica: &Replica,
        id: ObjectId,
        revision: u64,
    ) -> Option<bool> {
        self.as_page(replica, id).then(|| {
            (self.page.open.get(&(self.focus, id)))
                .is_some_and(|open| open.doc.head.revision == revision)
        })
    }

    /// Whether the file is read here and never changed.
    pub(super) fn read_only(&self, replica: &Replica, id: ObjectId) -> bool {
        (replica.shell.tabs.iter().find(|t| t.id == id))
            .and_then(|tab| tab.facts.as_ref())
            .is_some_and(|facts| facts.read_only)
    }

    pub(super) fn writing_page(&self, replica: &Replica, id: ObjectId) -> bool {
        let tab = replica.shell.tabs.iter().find(|t| t.id == id);
        self.page
            .documents
            .zip(tab)
            .is_some_and(|(client, tab)| client.writing(&tab.path))
    }

    /// The lines a page needs: all of them.
    pub(super) fn page_lines(&self, replica: &Replica, id: ObjectId) -> Option<Lines> {
        let doc = replica.doc(id).filter(|_| self.as_page(replica, id))?;
        Some(Lines::new(0, doc.head.lines.max(1)))
    }

    /// Lets go of the pages of files no longer open.
    pub(super) fn forget_pages(&mut self, replica: &Replica) {
        let panes = self.panes.len();
        let tabs = &replica.shell.tabs;
        (self.page.open).retain(|(i, id), _| *i < panes && tabs.iter().any(|t| t.id == *id));
    }

    /// Draws pane `i`'s document as its page. False where it's to be drawn as its source.
    pub(super) fn draw_page(
        &mut self,
        replica: &Replica,
        (i, id): (usize, ObjectId),
        doc: &Doc,
        (area, focused, keys): (Rect, bool, bool),
        (grid, theme): (&mut Grid, &Theme),
    ) -> bool {
        if !self.as_page(replica, id) {
            // To its source, with the caret in view.
            if self.page.open.remove(&(i, id)).is_some() {
                self.panes[i].set_area(area);
                self.panes[i].show_caret();
            }
            return false;
        }
        self.panes[i].set_area(area);
        grid.fill(area, theme.text);
        // With lines still on their way it's as it last was, or an empty sheet: the source for
        // a moment would jump.
        if !self.lay_page(replica, i, id, doc) && !self.page.open.contains_key(&(i, id)) {
            return true;
        }
        let find = (self.finding.as_ref()).filter(|f| f.id == id && i == self.focus);
        let found: Vec<(u64, u64)> = (find.iter().flat_map(|f| &f.matches))
            .filter_map(|m| {
                let from = doc.byte_at(m.from.0, m.from.1 as usize)?;
                Some((from, doc.byte_at(m.to.0, m.to.1 as usize)?))
            })
            .collect();
        let zoom = self.panes[i].zoom_asked(id);
        let open = self.page.open.get_mut(&(i, id)).expect("laid out");
        // By the text laid out: with lines on their way it's the one before.
        let changed: Vec<(u64, margin::Edited)> = (open.doc.edited_lines())
            .filter_map(|(line, how)| {
                let how = match how {
                    Edited::Added => margin::Edited::Added,
                    Edited::Modified => margin::Edited::Modified,
                    Edited::DeletedAbove => margin::Edited::DeletedAbove,
                    Edited::Unknown => return None,
                };
                Some((open.doc.byte_at(line, 0)?, how))
            })
            .collect();
        open.area = area;
        open.page.set_zoom(zoom, area);
        open.page.set_line_numbers(replica.shell.page_numbers);
        open.page.set_reading_width(!replica.shell.wide_pages);
        open.page.mark(&found);
        open.page.changed(&changed);
        let path = (replica.shell.tabs.iter().find(|t| t.id == id)).map(|t| t.path.as_str());
        let commented: Vec<u64> = (replica.comments.iter().flat_map(|c| &c.threads))
            .map(|card| &card.thread)
            .filter(|t| !t.resolved && path == Some(t.file.as_str()))
            .filter_map(|t| {
                let line = u32::try_from(t.line).ok()?.checked_sub(1)?;
                open.doc.byte_at(line, 0)
            })
            .collect();
        open.page.commented(&commented);
        let quoted: Vec<(u64, u64)> = (super::glance::words(replica, id, &open.doc).into_iter())
            .map(|(_, words)| words)
            .collect();
        open.page.quoted(&quoted);
        // The keys go to Ask's field while its card is open, and so does the caret.
        let keys = keys && self.ask.is_none();
        open.page.draw(grid, area, theme, focused && keys);
        self.page.painting.push(Painted {
            pane: i,
            id,
            area,
            revision: open.doc.head.revision,
            selection: open.at,
            top: open.page.top(),
            predicted: (!self.prediction.is_empty()).then_some(self.serial),
        });
        if replica.minor >= figures::SINCE && area.w > 0 && area.h > 0 {
            for slot in open.page.figures(area) {
                let want = Want {
                    id,
                    revision: open.doc.head.revision,
                    slot,
                };
                if self.page.drawn.len() < figures::MOST && !self.page.drawn.contains(&want) {
                    self.page.drawn.push(want);
                }
            }
        }
        // Words chosen show where typing goes, with no caret beside them, as on frames.
        if focused && keys && open.at.0 == open.at.1 {
            grid.cursor = open.page.caret_cell(area).map(|(x, y)| (x as u16, y));
        }
        true
    }

    /// Has the page of pane `i` hold `doc` and the pane's selection. False while text is missing.
    fn lay_page(&mut self, replica: &Replica, i: usize, id: ObjectId, doc: &Doc) -> bool {
        let Some(text) = doc.text(0, doc.head.bytes) else {
            return false;
        };
        let view = self.panes[i].view();
        let at = places(&view);
        let bytes = |(line, column)| doc.byte_at(line, column);
        let (Some(anchor), Some(head)) = (bytes(at.0), bytes(at.1)) else {
            return false;
        };
        let key = (i, id);
        if !self.page.open.contains_key(&key) {
            let name = (replica.shell.tabs.iter().find(|t| t.id == id)).map(|t| t.path.clone());
            let page = (self.page.documents.zip(self.page.measure.clone()))
                .and_then(|(with, by)| with.open(&name.unwrap_or_default(), by));
            let Some(page) = page else {
                return false;
            };
            let open = Open {
                page,
                doc: doc.clone(),
                area: self.panes[i].area(),
                at,
            };
            self.page.open.insert(key, open);
        }
        let area = self.panes[i].area();
        let level = super::typing::Level::of(
            (replica.shell.tabs.iter().find(|t| t.id == id)).and_then(|t| t.facts.as_ref()),
        );
        let open = self.page.open.get_mut(&key).expect("opened above");
        open.page.set_indentation(level.tabs, level.size);
        (open.page).set_tracking(replica.shell.tracked.iter().any(|t| t.0 == id));
        let moved = open.at != at && open.doc.head.revision == doc.head.revision;
        open.page.set(&text, anchor, head);
        // In the batch of the text that numbered them, so they're under the right cells.
        open.page
            .set_notebook(replica.doc(id).and_then(|d| d.notebook.as_ref()));
        // Also seed a second pane opened on this document at the same width.
        // Its visible set can be identical to the one already requested.
        (open.page).set_paper(replica.doc(id).and_then(|d| d.paper.as_ref()));
        // Only for the text it was found in: the page drops it itself once that changes.
        if let Some(found) = replica.doc(id).and_then(|d| d.spelling.as_ref())
            && found.revision == doc.head.revision
            && !self.prediction.waits(id)
        {
            open.page.set_spelling(found);
        }
        for (want, picture, note) in &self.page.shown {
            if want.id == id && want.revision == doc.head.revision {
                (open.page).set_figure(want.slot, *picture, note.clone());
            }
        }
        open.doc = doc.clone();
        open.at = at;
        // The caret moved in the same text, as Find and Go to Line move it. In text someone
        // else changed it's where it was, and the view stays.
        if moved {
            open.page.reveal(area);
        }
        true
    }

    /// A page can still be showing the previous revision while lines are in flight.
    pub(super) fn selection_on_page(
        &self,
        revision: u64,
        labels: crate::selection::Labels,
    ) -> Option<crate::selection::Bar> {
        let open = self.page.open.get(&(self.focus, self.file()?))?;
        if open.doc.head.revision != revision || open.at != places(&self.panes[self.focus].view()) {
            return None;
        }
        open.page.selection_bar(open.area, labels)
    }

    /// The page in the pane in use and where it is, once it shows this revision and the caret.
    pub(super) fn page_at(&self, revision: u64) -> Option<(&dyn Document, Rect)> {
        let open = self.page.open.get(&(self.focus, self.file()?))?;
        let caught_up =
            open.doc.head.revision == revision && open.at == places(&self.panes[self.focus].view());
        caught_up.then_some((&*open.page, open.area))
    }

    /// The page in the pane in use, as it was last laid out.
    pub(super) fn page_shown(&self) -> Option<&dyn Document> {
        let open = self.page.open.get(&(self.focus, self.file()?))?;
        Some(&*open.page)
    }

    /// Where the caret is on the page in the pane in use.
    pub(super) fn page_caret(&self) -> Option<(u16, u16)> {
        let open = self.page.open.get(&(self.focus, self.file()?))?;
        open.page.caret_cell(open.area).map(|(x, y)| (x as u16, y))
    }

    /// The first row in view of the page in the pane in use, where it shows one.
    pub fn page_top(&self) -> Option<usize> {
        self.page_shown().map(|page| page.top())
    }

    /// Whether the page the keyboard is on writes what's changed in as suggestions.
    pub(super) fn page_marks(&self, replica: &Replica) -> bool {
        self.tracking(replica) && self.page_in_use(replica).is_some()
    }

    /// The page the keyboard is on.
    pub(super) fn page_in_use(&self, replica: &Replica) -> Option<ObjectId> {
        self.file().filter(|&id| self.as_page(replica, id))
    }

    /// A key on a page, as the page's command. None for one that isn't, or without a page.
    pub(super) fn page_key(
        &mut self,
        replica: &Replica,
        key: Key,
        extend: bool,
    ) -> Option<Vec<Out>> {
        // Jupyter's: Shift+Enter runs the cell and moves on.
        if key == Key::Enter && extend && self.in_notebook(replica) {
            return self.notebook_command(replica, Command::RunCell, true);
        }
        let go = |direction| Command::Move(direction, extend);
        let command = match key {
            Key::Char(c) => Command::Type(c),
            Key::Enter => Command::Newline,
            Key::BackTab => Command::Outdent,
            Key::Tab if extend => Command::Outdent,
            Key::Tab => Command::Indent,
            Key::Backspace => Command::DeleteBackward,
            Key::Delete => Command::DeleteForward,
            Key::Left => go(Direction::Left),
            Key::Right => go(Direction::Right),
            Key::Up => go(Direction::Up),
            Key::Down => go(Direction::Down),
            Key::Home => go(Direction::LineStart),
            Key::End => go(Direction::LineEnd),
            Key::PageUp => go(Direction::PageUp),
            Key::PageDown => go(Direction::PageDown),
            _ => return None,
        };
        self.page_command(replica, command)
    }

    /// Whether the page in use is a notebook's.
    pub(super) fn in_notebook(&self, replica: &Replica) -> bool {
        let doc = self.page_in_use(replica).and_then(|id| replica.doc(id));
        doc.is_some_and(|doc| doc.notebook.is_some())
    }

    /// A notebook's command. The server has its kernel, so it runs the cells: only the code
    /// shown here as this was pressed. None for any other command, and with no notebook in use.
    pub(super) fn notebook_command(
        &mut self,
        replica: &Replica,
        command: Command,
        advance: bool,
    ) -> Option<Vec<Out>> {
        use cellix_wire::notebook::Press;
        let plain = match command {
            Command::RunCell | Command::RunAllCells => None,
            Command::InterruptKernel => Some(Press::Interrupt),
            Command::RestartKernel => Some(Press::Restart),
            Command::ClearOutputs => Some(Press::Clear),
            _ => return None,
        };
        let id = (self.over().is_none() && self.in_notebook(replica))
            .then(|| self.page_in_use(replica))
            .flatten();
        let Some(id) = id else {
            self.said = Some("Open a notebook to do that".into());
            return Some(Vec::new());
        };
        let all = command == Command::RunAllCells;
        let mut press = plain;
        if plain.is_none() {
            let mut out = self.page_edit(replica, false, |page, area| {
                press = if all {
                    page.all_cells().map(|code| Press::All { code })
                } else {
                    page.cell().map(|(line, code)| Press::Run { line, code })
                };
                if advance {
                    page.next_cell(area);
                }
                None
            })?;
            if self.blocked {
                return Some(out);
            }
            let Some(press) = press else {
                self.said = Some(
                    match all {
                        true => "This notebook has no code cells",
                        false => "Put the caret in a code cell to run it",
                    }
                    .into(),
                );
                return Some(out);
            };
            out.extend(self.act_on(replica, id, cellix_wire::state::Action::Cells(press)));
            return Some(out);
        }
        press.map(|press| self.act_on(replica, id, cellix_wire::state::Action::Cells(press)))
    }

    /// Runs `command` on the page in use, shows what it did and sends it.
    pub(super) fn page_command(&mut self, replica: &Replica, command: Command) -> Option<Vec<Out>> {
        let typed = matches!(command, Command::Type(_));
        self.page_edit(replica, typed, |page, area| page.run(command, area))
    }

    /// Makes a change on the page in use, shows it and sends it.
    pub(super) fn page_edit(
        &mut self,
        replica: &Replica,
        typed: bool,
        make: impl FnOnce(&mut dyn Document, Rect) -> Option<Edit>,
    ) -> Option<Vec<Out>> {
        let id = self.page_in_use(replica)?;
        let i = self.focus;
        let Some(doc) = self.shown(replica, id) else {
            self.blocked = true;
            return Some(Vec::new());
        };
        if !self.lay_page(replica, i, id, &doc) {
            // Its text isn't all here, and a key means what the page shows: it waits.
            self.blocked = true;
            return Some(Vec::new());
        }
        let area = self.panes[i].area();
        let open = self.page.open.get_mut(&(i, id))?;
        let edit = make(&mut *open.page, area);
        let (anchor, head) = open.page.selection();
        let mut out = Vec::new();
        let mut shown = doc;
        if let Some((at, end, insert)) = edit {
            out = self.edit_placing(replica, typed, |_, _, _| {
                let caret = insert.len();
                Some((at, end, insert, caret..caret))
            });
            shown = self.shown(replica, id)?;
        } else {
            self.last_typed = None;
        }
        if let (Some(anchor), Some(head)) = (shown.position_of(anchor), shown.position_of(head)) {
            self.panes[i].place(anchor, false);
            self.panes[i].place(head, anchor != head);
            let open = self.page.open.get_mut(&(i, id))?;
            open.at = (anchor, head);
            open.doc = shown;
            open.page.reveal(area);
        }
        Some(out)
    }

    /// A box is one edit at the mark of the displayed task. A later layout
    /// must never make this press toggle another task instead.
    pub(super) fn tick_page(&mut self, replica: &Replica, x: f32, y: u16) -> Option<Vec<Out>> {
        if self.over().is_some() {
            return None;
        }
        let pane = self
            .layout()
            .panes
            .iter()
            .position(|a| a.contains(x as u16, y))?;
        let id = self.panes[pane].doc?;
        let open = self.page.open.get(&(pane, id))?;
        let mark = open.page.checkbox(open.area, x, y)?;
        let doc = self.shown(replica, id)?;
        if !self.page_presented(pane, id)
            || doc.head.revision != open.doc.head.revision
            || doc.text(0, doc.head.bytes) != open.doc.text(0, open.doc.head.bytes)
        {
            self.said = Some("The page changed. Press the box again".into());
            return Some(Vec::new());
        }
        self.focus = pane;
        self.side.focused = false;
        self.clear_carets();
        self.page_edit(replica, false, |page, area| page.tick(area, x, y, mark))
    }

    /// A press on a row of a page that's one button: a file a paper takes in, or its preamble.
    pub(super) fn press_page_row(&mut self, replica: &Replica, x: f32, y: u16) -> Option<Vec<Out>> {
        if self.over().is_some() {
            return None;
        }
        let panes = self.layout().panes;
        let pane = panes.iter().position(|a| a.contains(x as u16, y))?;
        let id = self.panes[pane].doc?;
        if !self.as_page(replica, id) || !self.page_presented(pane, id) {
            return None;
        }
        let open = self.page.open.get_mut(&(pane, id))?;
        let named = open.page.press_row(open.area, y)?;
        self.focus = pane;
        self.side.focused = false;
        let Some(named) = named else {
            return Some(Vec::new());
        };
        let tab = replica.shell.tabs.iter().find(|t| t.id == id)?;
        let mut path: Vec<&str> = tab.path.split(['/', '\\']).collect();
        path.pop();
        for part in named.split(['/', '\\']).filter(|p| !matches!(*p, "" | ".")) {
            if part != ".." {
                path.push(part);
            } else if path.pop().is_none() {
                self.said = Some("That file is outside the project".into());
                return Some(Vec::new());
            }
        }
        Some(self.open(replica, path.join("/")))
    }

    /// The place in the source at a spot of pane `i`, where it shows a page.
    pub(super) fn page_place(&self, i: usize, (x, y): (f32, u16)) -> Option<Place> {
        let open = self.page.open.get(&(i, self.panes[i].doc?))?;
        // Cells name one character. Measured letters can share a column.
        let fine = self.page_measure(|m| if m.in_cells() { x.floor() } else { x });
        open.doc
            .position_of(open.page.place_at(open.area, (fine, y)))
    }

    /// Whether pane `i` shows a page.
    pub(super) fn on_page(&self, i: usize) -> bool {
        (self.panes[i].doc).is_some_and(|id| self.page.open.contains_key(&(i, id)))
    }

    /// Scrolls the page in pane `i` by `rows`. False where it shows none.
    pub(super) fn scroll_page(&mut self, i: usize, rows: i64) -> bool {
        let open = (self.panes[i].doc).and_then(|id| self.page.open.get_mut(&(i, id)));
        open.map(|open| open.page.scroll(rows as isize)).is_some()
    }

    /// The scrollbar of a page, at a cell of it.
    pub(super) fn page_bar(&self, x: u16, y: u16) -> Option<usize> {
        (0..self.panes.len()).find(|&i| {
            (self.panes[i].doc)
                .and_then(|id| self.page.open.get(&(i, id)))
                .is_some_and(|o| o.area.contains(x, y) && o.page.on_scrollbar(o.area, x))
        })
    }

    pub(super) fn page_to_row(&mut self, i: usize, y: u16) -> bool {
        let open = (self.panes[i].doc).and_then(|id| self.page.open.get_mut(&(i, id)));
        open.map(|open| open.page.scroll_to_row(open.area, y))
            .is_some()
    }
}
