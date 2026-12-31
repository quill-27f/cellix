//! A document shown as its page, behind what each client fills, as `markdown` is for cards. The
//! terminal client holds the frame route's own editor over the text it has (`held_page`), so a
//! page looks and edits the same on both routes and a key shows before the server answers.
//! That editor is too heavy for every client: one without it shows the source.
//!
//! Places are bytes of the text, as on the wire. A window counts lines and characters and the
//! page's layout characters alone, and they don't break lines at the same characters.

use std::fmt::Debug;
use std::rc::Rc;

use cellix_input::Command;
use cellix_render::{Grid, Measure, Rect};

use crate::theme::Theme;

/// One change to the text: from, to, and what stands there instead.
pub type Edit = (u64, u64, String);

/// Opens documents as pages.
pub trait Documents: Debug {
    /// A page for a file of this name, or none where it's shown as its source. The name says
    /// what kind it is. It's never a path to open: the file may be on another machine.
    fn open(&self, name: &str, measure: Rc<dyn Measure>) -> Option<Box<dyn Document>>;
}

/// A document's page in one pane.
pub trait Document: Debug {
    /// The text as the window has it, its own unanswered edits in it, and the selection.
    fn set(&mut self, text: &str, anchor: u64, head: u64);
    /// Where the selection starts and where its caret is.
    fn selection(&self) -> (u64, u64);
    fn draw(&mut self, grid: &mut Grid, area: Rect, theme: &Theme, focused: bool);
    /// The place in the text at a spot of the screen.
    fn place_at(&self, area: Rect, spot: (f32, u16)) -> u64;
    fn caret_cell(&self, area: Rect) -> Option<(f32, u16)>;
    /// Moves, or changes the text, as the page does, and says what changed for the window to
    /// send. A change here is only its prediction: the next `set` says what holds.
    fn run(&mut self, command: Command, area: Rect) -> Option<Edit>;
    /// The first row in view.
    fn top(&self) -> usize;
    fn scroll(&mut self, rows: isize);
    /// Scrolls no further than shows the caret.
    fn reveal(&mut self, area: Rect);
}
