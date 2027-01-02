//! A document's page in a window drawn from data: the editor frames use, over the text the
//! window holds. The file may be on another machine, so nothing here opens a path. Pictures and
//! notebook results use references to the host's bitmaps
//! (docs/plans/client-drawing.md, section 10).

use std::path::{Path, PathBuf};
use std::rc::Rc;

use cellix_components::document::{Document, Documents, Edit, Insert, Notebook};
use cellix_components::margin::Edited;
use cellix_components::panels::SYMBOLS;
use cellix_components::theme::Theme;
use cellix_core::diagram::TEMPLATES;
use cellix_core::{Buffer, Rope, Selection};
use cellix_doc::latex::{Counters, Macro, Project, Theorem};
use cellix_doc::notebook::{Cells, Output, Shown};
use cellix_doc::prose::Issue;
use cellix_input::{Command, Format};
use cellix_lang::Registry;
use cellix_render::{Grid, Measure, Rect};
use cellix_review::LineChange;
use cellix_wire::notebook::{Cell, Kind, digest};
use cellix_wire::paper::{self, Paper};
use cellix_wire::state::Spelling;

use crate::editor::{Editor, Marks};
use crate::rendered::{Dialect, Target};

thread_local! {
    /// The grammars a block of code is coloured by, compiled the first time one is.
    static REGISTRY: Rc<Registry> = Rc::default();
}

/// Undo is the server's. What the held text has gathered of its own is let go past this.
const HISTORY: usize = 4 << 20;

/// The terminal client's pages.
#[derive(Debug, Default, Clone, Copy)]
pub struct HeldPages;

impl Documents for HeldPages {
    fn clipboard(&self) -> Option<String> {
        crate::app::system_clipboard()
    }

    fn opens(&self, name: &str) -> bool {
        Dialect::of(Path::new(name)).is_some()
    }

    fn writing(&self, name: &str) -> bool {
        Dialect::of(Path::new(name)).is_some_and(Dialect::is_writing)
    }

    fn open(&self, name: &str, measure: Rc<dyn Measure>) -> Option<Box<dyn Document>> {
        let path = Path::new(name).file_name().filter(|_| self.opens(name))?;
        Some(Box::new(HeldPage::new(path.into(), measure)))
    }
}

/// What the server said stands under a notebook's cells.
#[derive(Debug)]
struct Told(Rc<Notebook>);

impl Told {
    fn cell(&self, cell: usize) -> Option<&Cell> {
        self.0.cells.get(&u32::try_from(cell).ok()?)
    }
}

impl Cells for Told {
    fn language(&self) -> &str {
        &self.0.kernel.language
    }

    fn count(&self, cell: usize) -> Option<u64> {
        self.cell(cell)?.count
    }

    fn is_running(&self, cell: usize) -> bool {
        self.cell(cell).is_some_and(|c| c.running)
    }

    fn picture(&self, cell: usize, shown: usize) -> Option<(u32, u64)> {
        self.cell(cell)?.outputs.get(shown)?.picture
    }

    fn shown(&self, cell: usize, _: bool) -> Vec<Shown> {
        let outputs = self.cell(cell).map_or(&[][..], |c| &c.outputs);
        let shown = outputs.iter().map(|o| Shown {
            output: match o.kind {
                Kind::Error => Output::Error(o.text.clone()),
                Kind::Text | Kind::Unknown => Output::Text(o.text.clone()),
            },
            more: usize::try_from(o.more).unwrap_or(usize::MAX),
        });
        shown.collect()
    }
}

/// The project the layout reads, from what the host said of it. Its files are named from this
/// one's folder, and none is opened by it.
fn project(paper: &Paper, name: &Path) -> Project {
    let counters = |c: &paper::Counters| Counters {
        algorithms: c.algorithms as usize,
        sections: c.sections.map(|n| n as usize),
        equations: c.equations as usize,
        figures: c.figures as usize,
        tables: c.tables as usize,
        theorems: (c.theorems.iter())
            .map(|(name, n)| (name.clone(), *n as usize))
            .collect(),
        appendix: c.appendix,
    };
    Project {
        macros: (paper.macros.iter())
            .map(|m| {
                let made = Macro {
                    name: m.name.clone(),
                    arguments: m.arguments as usize,
                    body: m.body.clone(),
                };
                (m.name.clone(), made)
            })
            .collect(),
        theorems: (paper.theorems.iter())
            .map(|t| {
                let made = Theorem {
                    title: t.title.clone(),
                    counter: t.counter.clone(),
                    numbered: t.numbered,
                };
                (t.name.clone(), made)
            })
            .collect(),
        labels: paper.labels.iter().cloned().collect(),
        starts: (paper.start.iter())
            .map(|start| (name.to_path_buf(), counters(start)))
            .collect(),
        after: (paper.after.iter())
            .map(|(file, end)| (PathBuf::from(file), counters(end)))
            .collect(),
        citations: paper.citations.iter().cloned().collect(),
        references: paper.references.iter().cloned().collect(),
        style: paper.style.clone(),
        cited: paper.cited.clone(),
        ..Project::default()
    }
}

struct HeldPage {
    name: PathBuf,
    notebook: Option<Rc<Notebook>>,
    paper: Option<Rc<Paper>>,
    spelling: Option<Rc<Spelling>>,
    measure: Rc<dyn Measure>,
    editor: Editor,
    /// The lines with open comments, counting from one.
    comments: Vec<usize>,
}

impl std::fmt::Debug for HeldPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HeldPage")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// What differs between two texts, in characters of the first and the second: where it starts,
/// and where it ends in each.
fn difference(old: &Rope, new: &Rope) -> Option<(usize, usize, usize)> {
    let start = (old.chars().zip(new.chars()))
        .take_while(|(a, b)| a == b)
        .count();
    let (before, after) = (old.len_chars(), new.len_chars());
    if start == before && start == after {
        return None;
    }
    let most = before.min(after) - start;
    let mut ends = (
        old.chars_at(before).reversed(),
        new.chars_at(after).reversed(),
    );
    let same = (ends.0.by_ref().zip(ends.1.by_ref()))
        .take(most)
        .take_while(|(a, b)| a == b)
        .count();
    Some((start, before - same, after - same))
}

impl HeldPage {
    fn new(name: PathBuf, measure: Rc<dyn Measure>) -> Self {
        let editor = Self::editor(&name, &measure, "");
        Self {
            name,
            notebook: None,
            paper: None,
            spelling: None,
            comments: Vec::new(),
            measure,
            editor,
        }
    }

    fn editor(name: &Path, measure: &Rc<dyn Measure>, text: &str) -> Editor {
        let registry = REGISTRY.with(Rc::clone);
        // Named after it's made: an editor made with a path reads the settings beside it.
        let mut editor = Editor::new(Buffer::from_text(text), measure.clone(), registry);
        editor.buffer.set_path(name.into());
        editor.held = true;
        editor.rendered = true;
        editor.minimap_on = false;
        editor
    }

    fn tell(&mut self) {
        let told = self.notebook.clone().map(|book| Rc::new(Told(book)) as _);
        self.editor.tell_cells(told);
        let project = (self.paper.as_ref()).map(|paper| Rc::new(project(paper, &self.name)));
        self.editor.tell_paper(project);
    }

    /// What `make` changes, for the window to send.
    fn made(&mut self, make: impl FnOnce(&mut Editor)) -> Option<Edit> {
        let before = self.editor.buffer.rope().clone();
        let revision = self.editor.buffer.revision();
        make(&mut self.editor);
        if self.editor.buffer.revision() == revision {
            return None;
        }
        // As it was made, where it was one change: beside text like it, a comparison can't say
        // which side it's on, and someone else may be typing there.
        let made = (self.editor.buffer.splices_since(revision)).and_then(|mut made| {
            let one = made.next().filter(|_| made.next().is_none())?;
            let at = one.at as u64;
            Some((at, at + one.remove as u64, one.insert.clone()))
        });
        let ran = self.editor.buffer.rope().clone();
        self.editor.renumber_lists();
        let after = self.editor.buffer.rope();
        if made.is_some() && *after == ran {
            return made;
        }
        // Several, as with a list numbered again: the one that covers them.
        let (start, end, to) = difference(&before, after)?;
        let bytes = |at| before.char_to_byte(at) as u64;
        Some((bytes(start), bytes(end), after.slice(start..to).to_string()))
    }

    fn byte(&self, at: usize) -> u64 {
        let rope = self.editor.buffer.rope();
        rope.char_to_byte(at.min(rope.len_chars())) as u64
    }

    fn char(&self, at: u64) -> usize {
        let rope = self.editor.buffer.rope();
        rope.byte_to_char(rope.len_bytes().min(at as usize))
    }
}

impl Document for HeldPage {
    fn set_measure(&mut self, measure: &Rc<dyn Measure>) {
        self.measure = measure.clone();
        let text = self.editor.buffer.rope().to_string();
        let mut editor = Self::editor(&self.name, &self.measure, &text);
        editor.top = self.editor.top;
        editor.keep_zoom(self.editor.zoom_asked());
        editor.page_line_numbers = self.editor.page_line_numbers;
        editor.indentation = self.editor.indentation;
        editor.selections = std::mem::take(&mut self.editor.selections);
        editor.issues = (
            editor.buffer.revision(),
            self.editor.current_issues().to_vec(),
        );
        self.editor = editor;
        self.tell();
    }

    fn set_zoom(&mut self, size: u16, area: Rect) {
        if self.editor.zoom_asked() != size {
            self.editor.set_zoom(area, size);
        }
    }

    fn set_indentation(&mut self, tabs: bool, size: usize) {
        self.editor.indentation = crate::editorconfig::Indentation { tabs, size };
    }

    fn set_tracking(&mut self, on: bool) {
        self.editor.tracking = on;
    }

    fn set_line_numbers(&mut self, on: bool) {
        self.editor.page_line_numbers = on;
    }

    fn set_reading_width(&mut self, on: bool) {
        self.editor.reading_width = on;
    }

    fn set_notebook(&mut self, notebook: Option<&Rc<Notebook>>) {
        let same = match (&self.notebook, notebook) {
            (Some(held), Some(new)) => Rc::ptr_eq(held, new),
            (held, new) => held.is_none() && new.is_none(),
        };
        if !same {
            self.notebook = notebook.cloned();
            self.tell();
        }
    }

    fn set_spelling(&mut self, found: &Rc<Spelling>) {
        if self
            .spelling
            .as_ref()
            .is_some_and(|held| Rc::ptr_eq(held, found))
        {
            return;
        }
        let issues = (found.flags.iter())
            .map(|flag| Issue {
                start: self.char(flag.start),
                end: self.char(flag.end),
                message: String::new(),
                fixes: flag.fixes.clone(),
                spelling: flag.spelling,
            })
            .collect();
        self.editor.issues = (self.editor.buffer.revision(), issues);
        self.spelling = Some(found.clone());
    }

    fn flagged(&self) -> Option<cellix_components::page_menu::Flagged> {
        self.editor.flagged()
    }

    fn set_paper(&mut self, paper: Option<&Rc<Paper>>) {
        let same = match (&self.paper, paper) {
            (Some(held), Some(new)) => Rc::ptr_eq(held, new),
            (held, new) => held.is_none() && new.is_none(),
        };
        if !same {
            self.paper = paper.cloned();
            self.tell();
        }
    }

    fn press_row(&mut self, area: Rect, y: u16) -> Option<Option<String>> {
        match self.editor.row_target(area, y)? {
            Target::File(path) => Some(Some(path.to_str()?.to_string())),
            Target::Preamble => {
                self.editor.toggle_preamble();
                Some(None)
            }
        }
    }

    fn cell(&self) -> Option<(u32, u64)> {
        let head = self.editor.selections.primary().head;
        let line = self.editor.buffer.rope().char_to_line(head);
        let (_, _, code) = self.editor.code_cell_at(line)?;
        Some((u32::try_from(line).ok()?, digest([code.as_str()])))
    }

    fn all_cells(&self) -> Option<u64> {
        let cells = self.editor.code_cells();
        let codes = cells.iter().map(|(_, code)| code.as_str());
        (!cells.is_empty()).then(|| digest(codes))
    }

    fn next_cell(&mut self, area: Rect) {
        self.editor.go_to_next_cell(area);
    }

    fn set(&mut self, text: &str, anchor: u64, head: u64) {
        let new = Rope::from_str(text);
        if let Some((start, end, to)) = difference(self.editor.buffer.rope(), &new) {
            if self.editor.buffer.history_cost() > HISTORY {
                let (top, zoomed) = (
                    self.editor.top,
                    Self::editor(&self.name, &self.measure, text),
                );
                self.editor = zoomed;
                self.editor.top = top;
                self.tell();
            } else {
                let insert = new.slice(start..to).to_string();
                let editor = &mut self.editor;
                (editor.buffer).edit_ranges(&mut editor.selections, &[(start, end, insert)]);
            }
        }
        let (anchor, head) = (self.char(anchor), self.char(head));
        let now = self.editor.selections.primary();
        // The same selection keeps the column that moving up and down goes back to.
        if (now.anchor, now.head) != (anchor, head) {
            self.editor.selections.set_single(Selection {
                anchor,
                head,
                goal: None,
            });
        }
    }

    fn selection(&self) -> (u64, u64) {
        let now = self.editor.selections.primary();
        (self.byte(now.anchor), self.byte(now.head))
    }

    fn mark(&mut self, found: &[(u64, u64)]) {
        let found = found.iter().map(|&(a, b)| (self.char(a), self.char(b)));
        self.editor.found = found.collect();
    }

    fn changed(&mut self, lines: &[(u64, Edited)]) {
        let rope = self.editor.buffer.rope();
        let lines = (lines.iter()).map(|&(at, how)| {
            let line = rope.byte_to_line(rope.len_bytes().min(at as usize));
            let how = match how {
                Edited::Added => LineChange::Added,
                Edited::Modified => LineChange::Modified,
                Edited::DeletedAbove => LineChange::DeletedAbove,
            };
            (line, how)
        });
        let lines = lines.collect();
        self.editor.hold_line_changes(lines);
    }

    fn figures(&self, area: Rect) -> Vec<cellix_wire::figures::Slot> {
        self.editor.held_slots(area)
    }

    fn set_figure(
        &mut self,
        slot: cellix_wire::figures::Slot,
        picture: Option<cellix_wire::figures::Picture>,
        note: Option<cellix_wire::figures::Note>,
    ) {
        self.editor.held_picture(slot, picture, note);
    }

    fn commented(&mut self, lines: &[u64]) {
        let rope = self.editor.buffer.rope();
        self.comments = (lines.iter())
            .map(|&at| rope.byte_to_line(rope.len_bytes().min(at as usize)) + 1)
            .collect();
    }

    fn quoted(&mut self, words: &[(u64, u64)]) {
        let rope = self.editor.buffer.rope();
        let at = |byte: u64| rope.byte_to_char(rope.len_bytes().min(byte as usize));
        *self.editor.quoted.borrow_mut() = words.iter().map(|&(a, b)| (at(a), at(b))).collect();
    }

    fn draw(&mut self, grid: &mut Grid, area: Rect, theme: &Theme, focused: bool) {
        let registry = REGISTRY.with(Rc::clone);
        let marks = Marks {
            comments: self.comments.clone(),
            ..Marks::default()
        };
        (self.editor).draw(grid, area, theme, focused, &registry, &marks);
    }

    fn place_at(&self, area: Rect, (x, y): (f32, u16)) -> u64 {
        self.byte(self.editor.position_at(area, x, y))
    }

    fn selection_bar(
        &self,
        area: Rect,
        labels: cellix_components::selection::Labels,
    ) -> Option<cellix_components::selection::Bar> {
        self.editor.selection_bar(area, labels)
    }

    fn change_at(&self, area: Rect, x: u16, y: u16) -> Option<u64> {
        let change = self.editor.suggestion_under(area, x, y)?;
        Some(self.byte(change.start))
    }

    fn change_chips(
        &self,
        area: Rect,
        pointed: Option<u64>,
    ) -> Option<(u64, cellix_components::selection::ChangeChips)> {
        let pointed = pointed.map(|at| self.char(at));
        let change = self.editor.suggestion_for_chips(pointed)?;
        let chips = self.editor.change_chips(area, &change)?;
        Some((self.byte(change.start), chips))
    }

    fn ask_cell(&self, area: Rect, byte: u64, last: bool) -> Option<(f32, u16)> {
        self.editor
            .cell_of(area, self.char(byte).saturating_sub(usize::from(last)))
    }

    fn caret_cell(&self, area: Rect) -> Option<(f32, u16)> {
        self.editor.caret_cell(area)
    }

    fn link_kind(&self, byte: u64) -> Option<cellix_components::links::Kind> {
        self.editor.page_link(self.char(byte))?.kind()
    }

    fn checkbox(&self, area: Rect, x: f32, y: u16) -> Option<u64> {
        self.editor
            .checkbox_at(area, x, y)
            .map(|mark| self.byte(mark))
    }

    fn tick(&mut self, area: Rect, x: f32, y: u16, mark: u64) -> Option<Edit> {
        if self.checkbox(area, x, y) != Some(mark) {
            return None;
        }
        self.made(|editor| {
            editor.click_checkbox(area, x, y);
        })
    }

    fn menu_about(&self) -> cellix_components::page_menu::About {
        self.editor.menu_about(self.notebook.is_some())
    }

    fn holds(&self, byte: u64) -> bool {
        self.editor.holds(self.char(byte))
    }

    fn run(&mut self, command: Command, area: Rect) -> Option<Edit> {
        self.made(|editor| match command {
            Command::Format(format) => _ = editor.format(format, area),
            // A letter goes in where the caret shows, past a mark the page hides.
            Command::Type(c) => {
                editor.prepare_edit(area);
                editor.type_char(c);
            }
            command => editor.run(command, area),
        })
    }

    fn insert(&mut self, what: Insert, area: Rect) -> Option<Edit> {
        self.made(|editor| {
            editor.prepare_edit(area);
            match what {
                Insert::Table(rows, columns) => editor.insert_table(rows, columns),
                Insert::Symbol(index) => {
                    if let Some(symbol) = SYMBOLS.get(index) {
                        editor.insert_math(symbol);
                    }
                }
                Insert::Image(path) => editor.insert_image(&path),
                Insert::ReplaceImage(path) => editor.replace_image(&path),
                Insert::TableEdit(edit) => editor.edit_table(edit),
                Insert::Cells(edit) => {
                    editor.edit_cells(edit);
                }
                Insert::ImageWidth(width) => editor.set_image_width(width),
                Insert::RemoveImage => editor.remove_image(),
                Insert::Words(text) => editor.paste(&text),
                Insert::Nothing => editor.cut_selection(),
                Insert::Cite(key) => editor.insert_text(&format!("\\cite{{{key}}}")),
                Insert::Fix(index) => {
                    let found = editor.issue_at_caret().and_then(|issue| {
                        Some((issue.start, issue.end, issue.fixes.get(index)?.clone()))
                    });
                    if let Some((start, end, words)) = found {
                        editor.apply_fix(start, end, &words);
                    }
                }
                Insert::Cell { code } => editor.insert_cell(code),
                Insert::Diagram(index) => {
                    if let Some((_, language, source)) = TEMPLATES.get(index) {
                        editor.insert_diagram(language, source);
                    }
                }
            }
        })
    }

    fn link(&mut self, address: &str, area: Rect) -> Option<Edit> {
        self.made(|editor| {
            editor.prepare_edit(area);
            editor.make_link(address);
        })
    }

    fn formats(&self) -> (&'static str, Vec<Format>) {
        self.editor.caret_formats()
    }

    fn top(&self) -> usize {
        self.editor.top
    }

    fn scroll(&mut self, rows: isize) {
        self.editor.scroll_by(rows);
    }

    fn on_scrollbar(&self, area: Rect, x: u16) -> bool {
        self.editor.on_scrollbar(area, x)
    }

    fn scroll_to_row(&mut self, area: Rect, y: u16) {
        self.editor.scroll_to_row(area, y);
    }

    fn reveal(&mut self, area: Rect) {
        self.editor.reveal(area);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cellix_components::theme::Theme;
    use cellix_input::Direction;
    use cellix_render::{CellMeasure, FontMeasure, Paint};

    const TEXT: &str = "# Queue\n\nA **bounded** queue, with `code` and é.\n\n- one\n- two\n\n\
                        | a | b |\n| - | - |\n| 1 | 2 |\n\n```rust\nfn main() {}\n```\n";
    const AREA: Rect = Rect {
        x: 2,
        y: 1,
        w: 70,
        h: 24,
    };

    fn measures() -> [Rc<dyn Measure>; 2] {
        [Rc::new(CellMeasure), Rc::new(FontMeasure::new(17, 37))]
    }

    fn held(text: &str, measure: &Rc<dyn Measure>) -> Box<dyn Document> {
        let mut page = HeldPages.open("/srv/work/n.md", measure.clone()).unwrap();
        page.set(text, 0, 0);
        page
    }

    fn drawn(draw: impl FnOnce(&mut Grid, &Theme)) -> Grid {
        let theme = Theme::default();
        let mut grid = Grid::new(76, 26, theme.text);
        draw(&mut grid, &theme);
        grid
    }

    /// A page from the text alone is the frame route's of the file, on both tiers.
    #[test]
    fn a_held_page_is_drawn_as_the_frame_routes_editor_draws_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("n.md");
        std::fs::write(&path, TEXT).unwrap();
        for measure in measures() {
            let buffer = Buffer::open(&path).unwrap();
            let mut frame = Editor::new(buffer, measure.clone(), Rc::default());
            frame.minimap_on = false;
            assert!(frame.rendered);
            let marks = Marks::default();
            let theirs = drawn(|g, t| frame.draw(g, AREA, t, true, &Registry::default(), &marks));
            let mut page = held(TEXT, &measure);
            let ours = drawn(|g, t| page.draw(g, AREA, t, true));
            assert!(!ours.text().contains("**"), "{}", ours.text());
            assert_eq!(ours.text(), theirs.text());
            assert_eq!(ours.paint, theirs.paint);
            assert_eq!(ours.caret, theirs.caret);
        }
    }

    /// The text may name any file, and the page may be another machine's: a picture that is
    /// here stays its source, and so does a diagram.
    #[test]
    fn a_held_page_opens_no_file_the_text_names() {
        let dir = tempfile::tempdir().unwrap();
        let picture = dir.path().join("p.png");
        image::RgbImage::new(40, 30).save(&picture).unwrap();
        let text = format!(
            "![Mine]({})\n\n```mermaid\ngraph TD; A-->B\n```\n",
            picture.display()
        );
        let measure = measures()[1].clone();
        let images = |grid: &Grid| {
            let image = |p: &&Paint| matches!(p, Paint::Image { .. });
            grid.paint.iter().filter(image).count()
        };
        let path = dir.path().join("n.md");
        std::fs::write(&path, &text).unwrap();
        let frame = Editor::new(Buffer::open(&path).unwrap(), measure.clone(), Rc::default());
        let marks = Marks::default();
        let theirs = drawn(|g, t| frame.draw(g, AREA, t, false, &Registry::default(), &marks));
        assert!(images(&theirs) > 0, "frames show it");
        let mut page = held(&text, &measure);
        let ours = drawn(|g, t| page.draw(g, AREA, t, false));
        assert_eq!(images(&ours), 0, "{}", ours.text());
        assert!(ours.text().contains("Mine"), "{}", ours.text());
    }

    /// A key on the page is one change to send, in bytes, as the page makes it.
    #[test]
    fn a_key_on_a_held_page_says_the_one_change_it_made() {
        let measure = measures()[0].clone();
        let mut page = held("é\n\n- one\n", &measure);
        drawn(|g, t| page.draw(g, AREA, t, true));
        let end = "é\n\n- one".len() as u64;
        page.set("é\n\n- one\n", end, end);
        let edit = page.run(Command::Newline, AREA);
        assert_eq!(edit, Some((end, end, "\n- ".into())), "the list goes on");
        assert_eq!(page.selection(), (end + 3, end + 3));
        assert_eq!(page.run(Command::Move(Direction::Up, false), AREA), None);

        // Several at once, as a list that numbers itself again, are sent as one.
        let list = "1. a\n2. b\n3. c\n";
        page.set(list, 4, 4);
        let (from, to, insert) = page.run(Command::Newline, AREA).unwrap();
        let mut made = list.to_string();
        made.replace_range(from as usize..to as usize, &insert);
        assert_eq!(made, "1. a\n2. \n3. b\n4. c\n");

        // What the window says the text is holds, whatever the page made of the key.
        page.set("é\n", 0, 0);
        let grid = drawn(|g, t| page.draw(g, AREA, t, true));
        assert!(!grid.text().contains("one"), "{}", grid.text());
    }

    #[test]
    fn markdown_notebooks_and_delimited_data_are_held_pages() {
        let measure = measures()[0].clone();
        for (name, page) in [
            ("README.md", true),
            ("a.markdown", true),
            ("main.rs", false),
            ("paper.tex", true),
            ("run.ipynb", true),
            ("data.csv", true),
            ("data.tsv", true),
        ] {
            assert_eq!(
                HeldPages.open(name, measure.clone()).is_some(),
                page,
                "{name}"
            );
        }
    }

    /// What a letter costs on pages of growing sizes, in an optimised build:
    /// `cargo test --release -p cellix --lib -- --ignored --nocapture held_page_times`.
    #[test]
    #[ignore = "a measurement, read by a person"]
    fn held_page_times() {
        let measure: Rc<dyn Measure> = Rc::new(FontMeasure::new(17, 37));
        for kib in [4, 16, 64, 128, 256] {
            let text = TEXT.repeat((kib << 10) / TEXT.len() + 1);
            let mut middle = text.len() / 2;
            while !text.is_char_boundary(middle) {
                middle += 1;
            }
            let mut page = held(&text, &measure);
            page.set(&text, middle as u64, middle as u64);
            let started = std::time::Instant::now();
            drawn(|g, t| page.draw(g, AREA, t, true));
            let first = started.elapsed();
            let mut each = Vec::new();
            for _ in 0..20 {
                let started = std::time::Instant::now();
                page.run(Command::Type('a'), AREA).unwrap();
                page.reveal(AREA);
                drawn(|g, t| page.draw(g, AREA, t, true));
                each.push(started.elapsed());
            }
            each.sort();
            println!(
                "{kib:4} KiB  first {first:?}  a letter {:?}, at worst {:?}",
                each[10], each[19]
            );
        }
    }
}
