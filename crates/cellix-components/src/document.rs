//! A document shown as its page, behind what each client fills, as `markdown` is for cards. The
//! terminal client holds the frame route's own editor over the text it has (`held_page`), so a
//! page looks and edits the same on both routes and a key shows before the server answers.
//! That editor is too heavy for every client: one without it shows the source.
//!
//! Places are bytes of the text, as on the wire. A window counts lines and characters and the
//! page's layout characters alone, and they don't break lines at the same characters.

use std::collections::BTreeMap;
use std::fmt::Debug;
use std::rc::Rc;

use cellix_input::{Command, Format};
use cellix_render::{Grid, Measure, Rect};
use cellix_wire::notebook::{Cell, Kernel};

use crate::margin::Edited;
use crate::theme::Theme;

/// What a window holds of a notebook beside its words.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Notebook {
    /// Those of its cells with something under them, by their numbers.
    pub cells: BTreeMap<u32, Cell>,
    pub kernel: Kernel,
}

/// One change to the text: from, to, and what stands there instead.
pub type Edit = (u64, u64, String);

/// What the toolbar's pickers put in at the caret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Insert {
    /// Rows and columns.
    Table(usize, usize),
    /// Of `panels::SYMBOLS`.
    Symbol(usize),
    /// Of `cellix_core::diagram::TEMPLATES`.
    Diagram(usize),
    /// By its path from the document.
    Image(String),
    ReplaceImage(String),
    TableEdit(cellix_core::table::Edit),
    Cells(cellix_core::cells::CellEdit),
    ImageWidth(u32),
    RemoveImage,
    /// What's typed or pasted at the caret or over what's selected, by lines that end in `\n`.
    Words(String),
    /// Takes out what's selected.
    Nothing,
    /// A paper's citation, by its key.
    Cite(String),
    /// What the spell check would put at the caret, by its place among those.
    Fix(usize),
    /// A notebook's cell, of code or of words, after the one the caret is in.
    Cell {
        code: bool,
    },
}

/// The longest text a window lays out as a page, in bytes. It's laid out from its first line, all
/// of it held, so a longer one is its source.
pub const MOST: u64 = 256 << 10;

/// Opens documents as pages.
pub trait Documents: Debug {
    /// The local client's text clipboard, when available.
    fn clipboard(&self) -> Option<String> {
        None
    }
    /// Whether a file of this name can be shown as a page here.
    fn opens(&self, name: &str) -> bool;
    /// A writing page takes the format bar. Data sheets take only the source switch.
    fn writing(&self, name: &str) -> bool;
    /// A page for a file of this name, or none where it's shown as its source. The name says
    /// what kind it is. It's never a path to open: the file may be on another machine.
    fn open(&self, name: &str, measure: Rc<dyn Measure>) -> Option<Box<dyn Document>>;
}

/// A document's page in one pane.
pub trait Document: Debug {
    /// Lays it out by another measure, as when the font's size changes, from where it was
    /// scrolled to.
    fn set_measure(&mut self, measure: &Rc<dyn Measure>);
    /// Sets its words at `size` percent of their own, keeping what stands at the top of `area`.
    fn set_zoom(&mut self, _size: u16, _area: Rect) {}
    /// What a level of indentation is in its file: tabs or spaces, and how many columns.
    fn set_indentation(&mut self, _tabs: bool, _size: usize) {}
    /// Whether what's changed here is written in as suggestions.
    fn set_tracking(&mut self, _on: bool) {}
    /// Its lines' numbers beside it, or none.
    fn set_line_numbers(&mut self, _on: bool) {}
    /// Whether it keeps to a reading width in a wider pane, or runs across it.
    fn set_reading_width(&mut self, _on: bool) {}
    /// The text as the window has it, its own unanswered edits in it, and the selection.
    fn set(&mut self, text: &str, anchor: u64, head: u64);
    /// What stands under a notebook's cells. None for any other file, and one the server can't
    /// read as a notebook.
    fn set_notebook(&mut self, notebook: Option<&Rc<Notebook>>);

    /// The pictures occupying this view of the laid-out page, including any
    /// that still stand as their alternative text.
    fn figures(&self, _area: Rect) -> Vec<cellix_wire::figures::Slot> {
        Vec::new()
    }

    fn set_figure(
        &mut self,
        _slot: cellix_wire::figures::Slot,
        _picture: Option<cellix_wire::figures::Picture>,
        _note: Option<cellix_wire::figures::Note>,
    ) {
    }

    /// What a paper's page needs beside its text. None for any other file.
    fn set_paper(&mut self, _paper: Option<&Rc<cellix_wire::paper::Paper>>) {}

    /// What the spell check found in the text last `set`. It shows until that text changes.
    fn set_spelling(&mut self, _found: &Rc<cellix_wire::state::Spelling>) {}
    /// What the spell check found at the caret, if anything.
    fn flagged(&self) -> Option<crate::page_menu::Flagged> {
        None
    }

    /// A press on row `y`, where the whole row is one: the file it names, by its path from
    /// this one's folder, or None once the page has done it, as a paper's preamble opens.
    fn press_row(&mut self, _area: Rect, _y: u16) -> Option<Option<String>> {
        None
    }
    /// The line of the code cell the caret is in, and its code (`cellix_wire::notebook::digest`).
    fn cell(&self) -> Option<(u32, u64)>;
    /// The code of every cell, where there's any.
    fn all_cells(&self) -> Option<u64>;
    /// Moves to the next code cell.
    fn next_cell(&mut self, area: Rect);
    /// Where the selection starts and where its caret is.
    fn selection(&self) -> (u64, u64);
    /// Where Find found its words. The one it's on is the selection too.
    fn mark(&mut self, found: &[(u64, u64)]);
    /// The lines that differ from the last commit, each by where it starts. They're of the text
    /// last `set`.
    fn changed(&mut self, lines: &[(u64, Edited)]);
    /// The lines with open comments, each by where it starts in the text last `set`.
    fn commented(&mut self, lines: &[u64]);
    /// The words comments are about, as bytes of the text, tinted on the page.
    fn quoted(&mut self, _words: &[(u64, u64)]) {}
    fn draw(&mut self, grid: &mut Grid, area: Rect, theme: &Theme, focused: bool);
    /// The place in the text at a spot of the screen.
    fn place_at(&self, area: Rect, spot: (f32, u16)) -> u64;
    /// The selection's buttons, measured against this layout's words and blocks.
    fn selection_bar(
        &self,
        area: Rect,
        labels: crate::selection::Labels,
    ) -> Option<crate::selection::Bar>;
    /// Where the suggestion at a place on the page starts.
    fn change_at(&self, area: Rect, x: u16, y: u16) -> Option<u64>;
    /// Where the suggestion pointed at, or else the caret's, starts, and its Reject and Accept.
    fn change_chips(
        &self,
        area: Rect,
        pointed: Option<u64>,
    ) -> Option<(u64, crate::selection::ChangeChips)>;
    fn ask_cell(&self, area: Rect, byte: u64, last: bool) -> Option<(f32, u16)>;
    fn caret_cell(&self, area: Rect) -> Option<(f32, u16)>;
    /// The menu at the caret and whether a press keeps the selection.
    /// What the link at a byte goes to, if one is there.
    fn link_kind(&self, byte: u64) -> Option<crate::links::Kind>;
    fn checkbox(&self, area: Rect, x: f32, y: u16) -> Option<u64>;
    fn tick(&mut self, area: Rect, x: f32, y: u16, mark: u64) -> Option<Edit>;
    fn menu_about(&self) -> crate::page_menu::About;
    fn holds(&self, byte: u64) -> bool;
    /// Moves, or changes the text, as the page does, and says what changed for the window to
    /// send. A change here is only its prediction: the next `set` says what holds.
    fn run(&mut self, command: Command, area: Rect) -> Option<Edit>;
    /// As `run`, with what a picker chose.
    fn insert(&mut self, what: Insert, area: Rect) -> Option<Edit>;
    /// Makes the words chosen, or the word at the caret, a link to `address`.
    fn link(&mut self, address: &str, area: Rect) -> Option<Edit>;
    /// The caret's paragraph, by its style's name, and the formats it's in.
    fn formats(&self) -> (&'static str, Vec<Format>);
    /// The first row in view.
    fn top(&self) -> usize;
    fn scroll(&mut self, rows: isize);
    fn on_scrollbar(&self, area: Rect, x: u16) -> bool;
    /// Brings what row `y` of the scrollbar stands for to the middle of the view.
    fn scroll_to_row(&mut self, area: Rect, y: u16);
    /// Scrolls no further than shows the caret.
    fn reveal(&mut self, area: Rect);
}
