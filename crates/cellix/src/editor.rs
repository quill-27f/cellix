mod large;

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use cellix_components::margin::{self, Edited};
pub use cellix_core::cells::{CellBlock, CellForm};
use cellix_core::{Buffer, Motion, Selection, Selections};
use cellix_doc::cells::{Area, CellEdit, Package};
use cellix_doc::changes::{self, Change, Kind, Syntax};
use cellix_doc::latex::Project;
use cellix_doc::notebook::{Marker, Notebook, marker};
use cellix_doc::prose::{Issue, Source};
use cellix_doc::table::Edit as TableEdit;
use cellix_input::{Command, Direction, Format};
use cellix_lang::{Registry, Span, Token, Worker};
use cellix_render::{
    Bounds, Font, Grid, INTERFACE_SIZE, Icon, Measure, Paint, Pixels, Rect, Rgb, Strip, units,
};
use cellix_review::LineChange;
use unicode_width::UnicodeWidthChar;

use crate::brackets::{self, Bracket};
use crate::editorconfig::{Indentation, Rules};
use crate::fold;
use crate::panels::Symbol;
use crate::rendered::{
    self, Callout, Dialect, Extras, Figure, Glyph, Intent, Library, Row, Target, Tone,
};
use crate::rows::{CodeRow, Rows};
use crate::snippets::Snippet;
use crate::theme::{KindColours, Theme};

/// The most header lines sticky scroll keeps at the top, as VS Code's default.
pub const STICKY_LINES: usize = 5;
const GUTTER_MIN_DIGITS: usize = 4;
/// Pixels a failed step's chip has either side of its word (`Tone::FailedChip`), as a chip's
/// words have.
const FAILED_SIDE: f32 = 12.0;
/// Where a commented line's ◆ is painted in the gutter's first column, in columns from the
/// sheet's edge, and its size: half a column in, so it keeps 8 px from that edge, where it
/// stood on it; as big as a page's ◆ (16 px) where the line's number leaves the column after
/// it free, as one under 1000 does, and two thirds of that where the number starts there.
/// At two thirds everywhere it was 11 px beside a page's 17, with 34 px free after it.
const COMMENT_MARK_IN: f32 = 0.5;
const COMMENT_MARK_SIZE: u8 = 100;
const COMMENT_MARK_SMALL: u8 = 70;
const NARROW_PANE: u16 = 60;
/// Left margin of a rendered page, which also carries comment marks.
/// Heading levels the toolbar steps through before going back to plain text.
const MAX_HEADING_CYCLE: usize = 3;
const MINIMAP_WIDTH: u16 = 13;
/// A column of air between code and the minimap: code cut off at the pane's minimap ran to its
/// edge with none (#126, 02-code-other-terminal).
const MINIMAP_AIR: u16 = 1;
/// Lines of code a minimap fits in one row of the grid.
const MINIMAP_LINES_PER_ROW: usize = 6;
/// Columns of code a minimap shows, past which lines are cut off.
const MINIMAP_COLUMNS: usize = 96;
/// Narrower panes spend every column on the code, as beside an agent.
const MIN_MINIMAP_PANE: u16 = 90;
/// Files up to this size highlight as they're drawn. Past it, a background thread does it,
/// because a full reparse on each key starts to show.
const MAX_INLINE_HIGHLIGHT: usize = 32 * 1024;
/// Beyond the parser's whole-document limit, open as source and work in windows.
pub(crate) const LARGE: usize = cellix_lang::MAX_HIGHLIGHT_BYTES;
/// How far a tall heading sits below its row: closer to its own text than to what's above.
pub(crate) const TALL_DROP: f32 = 0.78;
/// Columns left of a page's text: a comment's ◆ and a change's bar each have a cell of
/// their own there at every width, clear of each other and of the text.
const PAGE_MARGIN: u16 = 4;
/// A page's line numbers, in percent of the interface size: a little under its text.
const PAGE_NUMBER_SIZE: u8 = 90;
/// Columns right of it, which a narrow pane gives back to the text.
const NARROW_RIGHT_MARGIN: u16 = 2;
/// How wide a page can be set.
const MAX_PAGE_WIDTH: u16 = 512;
/// The widest a page's text is set when pages keep to a reading width: about 140 characters
/// a line in the interface font, and 88 on cells. Past that the eye loses its line.
pub const READING_WIDTH: u16 = 88;

/// A new identity for an open document. The first numbers are the state protocol's own
/// (`cellix_wire::state::FIXED`).
pub fn next_object() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 =
        std::sync::atomic::AtomicU64::new(cellix_wire::state::FIRST_DOCUMENT);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Per-line marks for the gutter, as 1-based lines.
#[derive(Default)]
pub struct Marks {
    pub comments: Vec<usize>,
    /// The file's problems, from its language server and from tasks: each one's line and
    /// column, counting from zero, and its severity, 1 an error and 2 a warning.
    pub problems: Vec<(usize, usize, u64)>,
}

pub use cellix_components::selection::{ASCENT, DESCENT, Ink};

/// A page's rows, its figures, and where its formulas and images are.
type LaidOut = (
    Rc<Vec<Row>>,
    Vec<(usize, cellix_wire::figures::Slot)>,
    Vec<Figure>,
    Vec<(usize, usize)>,
    Option<usize>,
);

/// A laid-out page, and what it was made for.
struct PageCache {
    revision: u64,
    width: usize,
    /// The zoom it was set at, in percent.
    zoom: u16,
    /// Columns past `width` a table or block of code could take.
    wide: usize,
    /// The formula showing as source.
    open: Option<(usize, usize)>,
    rows: Rc<Vec<Row>>,
    figures: Rc<Vec<Figure>>,
    slots: Vec<(usize, cellix_wire::figures::Slot)>,
    /// Every formula and image, which the caret opens by moving into.
    spans: Rc<Vec<(usize, usize)>>,
    /// The picture of a formula being edited in a line.
    preview: Option<usize>,
    /// For each row that's part of a table or a block of code, the source line that block
    /// starts on, how far right it reaches, in cells from the page's left edge, and whether
    /// the row moves with it: these can be wider than the pane, and then each moves sideways
    /// on its own. None for every other row, which is set to fit.
    blocks: Rc<Vec<Option<(usize, f32, bool)>>>,
}

/// The table or block of code each row is part of, as the source line it starts on, how far
/// right it reaches, and whether the row moves sideways with it. None for the rest.
fn blocks_of(rows: &[Row]) -> Vec<Option<(usize, f32, bool)>> {
    let mut blocks = vec![None; rows.len()];
    let mut index = 0;
    while index < rows.len() {
        let row = &rows[index];
        let code = |r: &Row| r.shaded && r.table.is_none();
        let same = |r: &Row| (row.table.is_some() && r.table.is_some()) || (code(row) && code(r));
        if !same(row) {
            index += 1;
            continue;
        }
        let block = rows[index..].iter().take_while(|r| same(r)).count();
        let of_row = |r: &Row| {
            let text = r.glyphs.iter().map(|g| g.x + g.advance);
            let table = r.table.as_ref().and_then(|t| t.columns.last().copied());
            text.chain(table).fold(0.0, f32::max)
        };
        let reach = rows[index..index + block]
            .iter()
            .map(of_row)
            .fold(0.0, f32::max);
        // Code keeps the room inside its block's right edge that it has inside its left.
        let reach = reach + if code(row) { row.lead } else { 0.0 };
        // A row the caret can't stop on is a label over the code, which stays put, or a
        // rule between a table's lines, which moves with it. Each stands out with its block
        // where that's widened.
        for (at, part) in rows[index..index + block].iter().enumerate() {
            let moves = part.stop || part.table.is_some();
            blocks[index + at] = Some((row.line, reach, moves));
        }
        index += block;
    }
    blocks
}

/// One open document and where the view is within it.
/// A colour pulled towards the background, as text is at a minimap's size.
fn dimmed(color: Rgb, bg: Rgb) -> Rgb {
    let mix = |a: u8, b: u8| ((a as u16 * 3 + b as u16 * 2) / 5) as u8;
    Rgb(mix(color.0, bg.0), mix(color.1, bg.1), mix(color.2, bg.2))
}

/// Bracket pairs, with the revision they were found at and whether strings were known.
type Pairs = ((u64, bool), Rc<Vec<Bracket>>);

/// Where code folds, with the revision and the server's answer it was worked out for.
type Regions = ((u64, usize), Rc<Vec<fold::Range>>);

/// Regions as a state window is sent them, and those they were made from.
type WireFolds = (Rc<Vec<fold::Range>>, Rc<[cellix_wire::state::Fold]>);

/// What a code view's rows were laid out for: the revision, the wrap width, and the folds.
type RowsKey = (u64, Option<usize>, u64);

/// A minimap's bars, with the revision, height, width and sheet they were built for.
type MinimapRows = ((u64, u16, u16, Rgb), Vec<Vec<Strip>>);

pub struct Editor {
    pub buffer: Buffer,
    /// Its identity to state windows for the server's lifetime (#115): never reused, and not
    /// its place among the tabs.
    pub object: u64,
    scan: large::Scan,
    pub(crate) restore_view: Option<(usize, usize)>,
    /// A PDF opened as a document: its pages stand where its text would. Its buffer is an
    /// empty read-only stand-in, so the tab, closing and restoring work as a file's do.
    pub pdf: Option<Box<crate::pdfview::PdfView>>,
    pub selections: Selections,
    /// Char ranges to mark, while find is open.
    pub found: Vec<(usize, usize)>,
    /// The last commit's copy of this file, to mark changed lines against.
    pub committed: Option<String>,
    /// Changed lines by number, with the revision they were worked out at.
    changes: RefCell<(u64, HashMap<usize, LineChange>)>,
    /// Bars for each row of the minimap, with what they were built for.
    minimap: RefCell<Option<MinimapRows>>,
    /// The bars built before those, kept so two windows of different sizes or sheets
    /// showing this file don't build them again for each other's every frame.
    minimap_other: RefCell<Option<MinimapRows>>,
    #[cfg(test)]
    pub(crate) minimap_builds: Cell<usize>,
    pub top: usize,
    pub left: usize,
    /// How far each table or block of code wider than its page has been moved sideways,
    /// by the source line it starts on.
    sideways: HashMap<usize, usize>,
    spans: RefCell<Option<(u64, Vec<Span>)>>,
    /// How many rows the pane showed last, which is what bounds scrolling.
    view_rows: Cell<u16>,
    /// Started for the first large file, and only then.
    worker: OnceCell<Worker>,
    /// The revision the worker was last asked about.
    asked: Cell<(u64, usize)>,
    /// What the cached spans were read from, to carry them across an edit.
    spans_bytes: Cell<usize>,
    /// Show Markdown as an editable page rather than its source, as Xcode does.
    pub rendered: bool,
    /// Its text is all there is of it here, as in a window drawn from data: the file it's
    /// named for may be on another machine, so nothing it names is opened.
    pub(crate) held: bool,
    /// What its tab says, when not its file's name: a transcript's page is named for its
    /// agent.
    pub label: Option<String>,
    /// The file changed on disk under unsaved edits, so saving would erase that change.
    pub conflict: bool,
    /// The file on disk as the question about that change found it: Overwrite writes over
    /// that one only (#138).
    pub asked_about: Option<cellix_core::OnDisk>,
    /// Whether the minimap may show, given the room.
    pub minimap_on: bool,
    /// Whether a page keeps its text to `READING_WIDTH` columns, in the middle of a pane
    /// wider than that. Off, a page runs the width of its pane.
    pub reading_width: bool,
    /// A typeset page numbers its source lines at the pane's left edge.
    pub page_line_numbers: bool,
    /// The size this tab's words are asked to show at, in percent: View: Zoom In and Zoom
    /// Out, Ctrl+= and Ctrl+0. What shows is kept to what a row can hold (`zoom_shown`).
    zoom: u16,
    /// The zoom the pictures in `library` were made for: a formula is typeset at the size of
    /// the words around it.
    library_zoom: Cell<u16>,
    /// The language server's inlay hints, as places in the text in order and what each
    /// says. They're drawn before the char at their place and are never part of the text.
    hints: Vec<(usize, String)>,
    /// The text's length and revision the hints were last moved to, so an edit carries them
    /// along until the server's new ones come.
    hints_for: (usize, u64),
    /// The revision and lines last asked about, so each is asked once.
    pub hints_asked: Option<(u64, usize, usize)>,
    /// The laid-out page, for one revision and width.
    page: RefCell<Option<PageCache>>,
    /// The page laid out before that one, at another width, kept so two windows of different
    /// widths showing this file don't lay it out again for each other's every frame.
    page_other: RefCell<Option<PageCache>>,
    /// Formulas and images already drawn, so typing doesn't redo them.
    library: RefCell<Library>,
    /// Whether the sheet is dark, which diagrams are drawn for.
    dark: Cell<bool>,
    /// How wide the text was drawn, for what's drawn beside it.
    view_width: Cell<u16>,
    /// How far down the scrollbar's track something floats over its top, in rows: a page's
    /// Show Source button. The thumb's painted track starts under it.
    pub scrollbar_clear: Cell<f32>,
    /// Whether typing here is kept as suggested changes.
    pub tracking: bool,
    /// A notebook Track Changes was on for, before it left notebooks alone: said once, as the
    /// file next changes outside.
    pub tracked_before: bool,
    /// The suggestions in the text, for the revision they were found at: every frame asks
    /// for them, for the chips by one and the row that counts them.
    suggestions: RefCell<Option<(u64, Rc<[Change]>)>>,
    /// While an agent's edits stand as suggestions nobody has touched: the text from before
    /// its first edit, and the buffer as Cellix last marked it. A later edit from the same
    /// turn is marked against that text again, so the edits pile up into one review.
    pub agent_review: Option<(String, String)>,
    /// The word count, how many files it took in, and what it was counted at: this file's
    /// revision, and a stamp of the other open files' unsaved edits.
    words: Cell<Option<Counted>>,
    /// The paper's other files as last read.
    paper_files: RefCell<cellix_doc::paper::Files>,
    /// The paper a LaTeX file belongs to, looked for again only once the file is saved.
    paper_root: RefCell<Option<PathBuf>>,
    /// The notebook this page was read from, which saving writes back into.
    pub notebook: Option<Notebook>,
    /// What a window was told stands under the cells, where the notebook is the server's.
    told: Option<Rc<dyn cellix_doc::notebook::Cells>>,
    /// Changes to what the page shows, independent of each window's measure.
    page_stamp: u64,
    /// Whether results here couldn't be saved when that was last tried.
    pub results_failed: bool,
    /// Spelling and grammar, for the revision they were checked at.
    pub issues: (u64, Vec<Issue>),
    /// The revision last sent to be checked.
    pub checked: u64,
    /// The revision whose spelling and grammar have come back, once any have.
    pub spelled: Option<u64>,
    /// Where built pieces of LaTeX are kept.
    pub built: Option<PathBuf>,
    /// Pieces of LaTeX this page is waiting for, for the app to have built.
    wanted: RefCell<Vec<Snippet>>,
    /// Text comments are about, as char ranges, tinted on a page.
    pub quoted: RefCell<Vec<(usize, usize)>>,
    /// The paper this file belongs to, and the revision it was read at.
    project: RefCell<Option<(u64, Rc<Project>)>>,
    /// What the host said of it, where the page is laid out from text alone.
    held_paper: Option<Rc<Project>>,
    show_preamble: bool,
    measure: Rc<dyn Measure>,
    registry: Rc<Registry>,
    /// The revision last sent to a language server.
    pub synced: u64,
    /// Whether code's brackets are coloured by depth, with the caret's pair marked.
    pub bracket_pairs: bool,
    /// Bracket pairs, for the revision they were found at and whether strings were known.
    brackets: RefCell<Option<Pairs>>,
    /// Whether long lines of code wrap at the pane's width: Alt+Z.
    pub wrap: bool,
    /// The code's rows, for what they were laid out for.
    rows: RefCell<Option<(RowsKey, Rc<Rows>)>>,
    /// Folded regions by their header line and its text, so a fold follows its line through
    /// edits, with the revision and line count they were last followed at.
    folded: RefCell<Folded>,
    /// Where the language server says the code folds, as (first line, last line), with how
    /// many answers it has given, so each new one is noticed.
    server_folds: Option<(usize, Vec<(usize, usize)>)>,
    /// Where the code can fold, for the revision and server answer it was worked out for.
    fold_ranges: RefCell<Option<Regions>>,
    /// The same for state windows, and the regions they were made from.
    wire_folds: RefCell<Option<WireFolds>>,
    /// How many header lines of the scopes scrolled into may stay at the top: 0 for none.
    pub sticky_lines: usize,
    /// What a level of indentation is here, from `.editorconfig` or the default.
    pub indentation: Indentation,
    /// What saving does to the lines, from `.editorconfig`.
    pub rules: Rules,
}

/// Folded header lines with their text, and the revision and line count they're right for.
#[derive(Default)]
struct Folded {
    revision: u64,
    lines: usize,
    headers: Vec<(usize, String)>,
}

/// A word count, how many files it took in, and what it was counted at: the file's revision and a
/// stamp of the other open files' unsaved edits.
type Counted = ((u64, u64), usize, usize);

fn display_width(c: char, column: usize, tab: usize) -> usize {
    if c == '\t' {
        tab - column % tab
    } else {
        c.width().unwrap_or(0)
    }
}

/// A page's table as its box is drawn under its words: its head's ground, coloured cells, what's
/// selected (`ranges`), the lines between its lines and its columns, and the box round it, open
/// where it's cut. `rows` are the table's, the first standing at `top`; its columns count from
/// `start`, and what shows of it is between `left` and `edge`. A card showing Markdown draws its
/// tables with it too.
pub(crate) fn draw_table_box(
    grid: &mut Grid,
    rows: &[Row],
    top: f32,
    (start, left, edge): (f32, f32, f32),
    ranges: &[(usize, usize)],
    (theme, (head_fill, lines)): (&Theme, (Rgb, Rgb)),
) {
    let Some(table) = rows.first().and_then(|row| row.table.as_ref()) else {
        return;
    };
    let (end, height) = (rows.len(), rows.len() as f32);
    let y_of = |at: usize| top + at as f32;
    let reach = table.columns.last().copied().unwrap_or(0.0);
    let (from, to) = (start.max(left), (start + reach).min(edge));
    let width = (to - from).max(0.0);
    let part_of = |at: usize| rows[at].table.as_ref().map(|t| (t.header, t.part));
    // Where it's cut, its box is left open: a closed end says the table ends there.
    let (cut_left, cut_right) = (start < left, start + reach > edge);
    let open = cut_left || cut_right;
    if table.header {
        // Its line of the table can take several rows.
        let rows = (0..end).take_while(|at| part_of(*at).is_some_and(|p| p.0));
        let head = Bounds::cells(from, top + 0.02, width, rows.count() as f32);
        grid.panel(head, if open { 0 } else { 14 }, Some(head_fill), None);
    }
    // A coloured cell stands on its colour, from its lines to its lines, as in a PDF.
    for (at, row) in rows.iter().enumerate().take(end) {
        let Some(laid) = &row.table else {
            continue;
        };
        for (column, shade) in laid.shades.iter().enumerate() {
            let Some(shade) = shade else {
                continue;
            };
            let (Some(&a), Some(&b)) = (laid.columns.get(column), laid.columns.get(column + 1))
            else {
                continue;
            };
            let (a, b) = ((start + a).max(from), (start + b).min(to));
            // A whole row, from line to line: a panel less than a row tall
            // stands at the line's height in the middle of a taller row.
            if b > a {
                let bounds = Bounds::cells(a, y_of(at), b - a, 1.0);
                grid.panel(bounds, 0, Some(theme.cell_shade(*shade)), None);
            }
        }
    }
    // What's selected stands under the table's lines, which still say it's a table:
    // a cell taken whole fills its box from line to line, and one taken in part
    // has its words selected, each row of it whole.
    for at in (0..end).filter(|_| !ranges.is_empty()) {
        let row = &rows[at];
        let Some(laid) = &row.table else {
            continue;
        };
        let taken = rendered::taken_in(row, ranges);
        for cell in 0..row.cells.len() {
            let Some((first, last)) = laid.edges(cell) else {
                continue;
            };
            let (a, b) = if row.cell_taken(cell, ranges) {
                (first, last)
            } else {
                let inside = |(g, taken): &(&Glyph, &bool)| {
                    **taken && g.tone != Tone::TableLine && g.x >= first && g.x < last
                };
                let mut words = row.glyphs.iter().zip(&taken).filter(inside);
                let Some((head, _)) = words.next() else {
                    continue;
                };
                let tail = words.next_back().map_or(*head, |(g, _)| *g);
                (head.x, tail.x + tail.advance)
            };
            let (a, b) = ((start + a).max(from), (start + b).min(to));
            if b > a {
                let bounds = Bounds::cells(a, y_of(at), b - a, 1.0);
                grid.panel(bounds, 0, Some(theme.selection), None);
            }
        }
    }
    // A line under each line of the table, not under each row one takes, nor
    // through a cell merged down across it.
    for at in (1..end).filter(|at| part_of(*at).is_some_and(|p| p.1 == 0)) {
        let Some(laid) = &rows[at].table else {
            continue;
        };
        let count = laid.columns.len().saturating_sub(1);
        let joined = |c: usize| laid.joined.get(c).copied().unwrap_or(false);
        let mut column = 0;
        while column < count {
            if joined(column) {
                column += 1;
                continue;
            }
            let first = column;
            while column < count && !joined(column) {
                column += 1;
            }
            let a = (start + laid.columns[first]).max(from);
            let b = (start + laid.columns[column]).min(to);
            if b > a {
                grid.hairline(Bounds::cells(a, y_of(at), b - a, 0.0), lines);
            }
        }
    }
    // The lines between columns, each as one line down the rows it runs through,
    // and none inside a merged cell.
    let inner = table.columns.len().saturating_sub(2);
    let shows = |at: usize, column: usize| rows[at].table.as_ref().is_some_and(|t| t.bar(column));
    for (column, &offset) in table.columns.iter().enumerate().take(inner + 1).skip(1) {
        let x = start + offset;
        if x <= from || x >= to {
            continue;
        }
        let mut at = 0;
        while at < end {
            if !shows(at, column) {
                at += 1;
                continue;
            }
            let first = at;
            while at < end && shows(at, column) {
                at += 1;
            }
            let whole = first == 0 && at == end;
            let over = if first == 0 && !whole && at - first > 1 {
                top + 0.02
            } else {
                y_of(first)
            };
            let under = if at == end && at - first > 1 {
                top + height - 0.02
            } else {
                y_of(at)
            };
            let (over, under) = if whole {
                (top + 0.02, top + height - 0.02)
            } else {
                (over, under)
            };
            let line = Bounds::cells(x, over, 0.0, under - over);
            grid.hairline(line, lines);
        }
    }
    if open {
        let (above, below) = (top + 0.02, top + height - 0.02);
        for y in [above, below] {
            grid.hairline(Bounds::cells(from, y, width, 0.0), lines);
        }
        let ends = [(from, cut_left), (to, cut_right)];
        for (x, _) in ends.into_iter().filter(|(_, cut)| !cut) {
            let line = Bounds::cells(x, above, 0.0, below - above);
            grid.hairline(line, lines);
        }
    } else {
        let bounds = Bounds::cells(from, top + 0.02, width, height - 0.04);
        grid.panel(bounds, 14, None, Some(lines));
    }
}

/// The colour a page's words of a tone are drawn in: a card showing Markdown takes the same.
pub(crate) fn tone_ink(tone: Tone, theme: &Theme) -> Rgb {
    match tone {
        Tone::Text | Tone::Block(None) => theme.text.fg,
        Tone::Heading => theme.heading,
        Tone::Code => theme.string,
        Tone::Block(Some(token)) => theme.token(token),
        Tone::Link | Tone::Check(_) => theme.accent,
        Tone::Dim | Tone::TableLine => theme.gutter.fg,
        Tone::Formula { .. } | Tone::Source | Tone::Marked => theme.text.fg,
        Tone::Struck | Tone::Raised | Tone::Lowered => theme.text.fg,
        Tone::Footnote => theme.accent,
        Tone::Callout(kind) => callout_colour(kind, theme),
        Tone::Inserted => theme.inserted(),
        Tone::Deleted | Tone::Failed => theme.deleted(),
        Tone::FailedChip => theme.failed_ink(),
        Tone::Margin(_) => theme.gutter.fg,
        Tone::Note => theme.text.fg,
        Tone::NoteMark => theme.accent,
    }
}

/// The colour a callout's bar and title take. Dark, Important and Warning are graphite's
/// magenta and yellow: the light theme's purple was 3.8 to 1 on herdr's sheet.
pub(crate) fn callout_colour(kind: Callout, theme: &Theme) -> Rgb {
    let light = theme.is_light();
    match kind {
        Callout::Note => theme.accent,
        Callout::Tip => theme.inserted(),
        Callout::Important if light => Rgb(0x88, 0x57, 0xe0),
        Callout::Important => Rgb(0xb5, 0xa2, 0xce),
        Callout::Warning if light => Rgb(0xc0, 0x86, 0x10),
        Callout::Warning => theme.warning(),
        Callout::Caution => theme.deleted(),
    }
}

/// How far below a paper's figure the line naming its image can be.
const FIGURE_LINES: usize = 6;

#[cfg(test)]
thread_local! {
    /// What a test does the moment new cells are written, before they're run by their numbers.
    pub(crate) static AFTER_NUMBERED: RefCell<Option<Box<dyn FnOnce()>>> = RefCell::new(None);
}

/// An edit at one place: what stands there, what's put in its place, and where the caret
/// is in that.
struct Tracked {
    from: usize,
    to: usize,
    text: String,
    caret: usize,
}

/// What a tracked deletion takes at one place.
#[derive(Clone, Copy, Debug)]
struct Take {
    from: usize,
    to: usize,
    how: Taken,
}

/// How it takes it. In the order in which one counts where two take the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Taken {
    /// It simply goes: a line's end, or words of a suggestion.
    Gone,
    /// The character next to a caret, crossed out.
    Next,
    /// What's selected, crossed out.
    Selected,
    /// Nothing: a caret that stays.
    Nothing,
}

impl Taken {
    fn is_crossed(self) -> bool {
        matches!(self, Self::Next | Self::Selected)
    }
}

/// Whether the page of these `rows` hides the marks a line begins with, if there are any.
fn hides(rows: &[Row], marks: std::ops::Range<usize>) -> bool {
    let mut shown = rows.iter().flat_map(|row| &row.glyphs);
    !marks.is_empty() && !shown.any(|g| g.at.is_some_and(|at| marks.contains(&at)))
}

/// How many characters these ranges cover, in the order they start: one that two of them hold
/// counts once.
pub(crate) fn covered(ranges: impl Iterator<Item = (usize, usize)>) -> usize {
    let (mut count, mut till) = (0, 0);
    for (from, to) in ranges {
        let from = from.max(till);
        count += to.saturating_sub(from);
        till = till.max(to);
    }
    count
}

/// `text` with `end` for each `\n`, and where the place `at` in it is then.
fn ending_so(text: &str, at: usize, end: &str) -> (String, usize) {
    let ends = text.chars().take(at).filter(|c| *c == '\n').count();
    let at = at + ends * (end.len() - 1);
    (cellix_core::line_end::ending(text, end), at)
}

impl Editor {
    pub fn new(buffer: Buffer, measure: Rc<dyn Measure>, registry: Rc<Registry>) -> Self {
        // A file of definitions is code: it has no page to show.
        let definitions = |text: &str| {
            let lines = text.lines().filter(|l| !l.trim().is_empty());
            let marks = [
                "\\newcommand",
                "\\renewcommand",
                "\\def",
                "\\usepackage",
                "\\Declare",
            ];
            let (total, defining) = lines.fold((0, 0), |(total, defining), line| {
                let is = marks.iter().any(|m| line.trim_start().starts_with(m));
                (total + 1, defining + usize::from(is))
            });
            total > 0 && defining * 2 > total
        };
        let is_page = !buffer.incomplete()
            && buffer.rope().len_bytes() <= LARGE
            && buffer.path().is_some_and(|p| Dialect::of(p).is_some())
            && !definitions(&buffer.text());
        let rules = buffer.path().map(Rules::for_file).unwrap_or_default();
        let indentation = rules.indentation(Indentation::default());
        Self {
            buffer,
            object: next_object(),
            restore_view: None,
            scan: large::Scan::default(),
            pdf: None,
            selections: Selections::default(),
            found: Vec::new(),
            committed: None,
            changes: RefCell::new((u64::MAX, HashMap::new())),
            minimap: RefCell::new(None),
            minimap_other: RefCell::new(None),
            #[cfg(test)]
            minimap_builds: Cell::new(0),
            top: 0,
            left: 0,
            sideways: HashMap::new(),
            spans: RefCell::new(None),
            view_rows: Cell::new(0),
            worker: OnceCell::new(),
            asked: Cell::new((u64::MAX, 0)),
            spans_bytes: Cell::new(0),
            rendered: is_page,
            held: false,
            label: None,
            conflict: false,
            asked_about: None,
            minimap_on: true,
            reading_width: true,
            page_line_numbers: false,
            zoom: crate::zoom::NORMAL,
            library_zoom: Cell::new(crate::zoom::NORMAL),
            hints: Vec::new(),
            hints_for: (0, 0),
            hints_asked: None,
            page: RefCell::new(None),
            page_other: RefCell::new(None),
            library: RefCell::default(),
            dark: Cell::new(false),
            view_width: Cell::new(0),
            scrollbar_clear: Cell::new(0.0),
            tracking: false,
            tracked_before: false,
            suggestions: RefCell::new(None),
            agent_review: None,
            words: Cell::new(None),
            paper_files: RefCell::default(),
            paper_root: RefCell::new(None),
            notebook: None,
            told: None,
            page_stamp: 0,
            results_failed: false,
            issues: (0, Vec::new()),
            checked: 0,
            spelled: None,
            built: None,
            wanted: RefCell::default(),
            quoted: RefCell::default(),
            project: RefCell::new(None),
            held_paper: None,
            show_preamble: false,
            measure,
            registry,
            synced: 0,
            bracket_pairs: true,
            brackets: RefCell::new(None),
            wrap: false,
            rows: RefCell::new(None),
            folded: RefCell::default(),
            server_folds: None,
            fold_ranges: RefCell::new(None),
            wire_folds: RefCell::new(None),
            sticky_lines: STICKY_LINES,
            indentation,
            rules,
        }
    }

    pub(crate) fn large(&self) -> bool {
        self.buffer.incomplete() || self.buffer.rope().len_bytes() > LARGE
    }

    pub fn title(&self) -> String {
        if let Some(label) = &self.label {
            return label.clone();
        }
        let title = self
            .buffer
            .path()
            .and_then(Path::file_name)
            .map_or_else(|| "untitled".into(), |n| n.to_string_lossy().into_owned());
        if self.buffer.incomplete() {
            format!("Loading… {title}")
        } else {
            title
        }
    }

    /// Whether a pane has room for a minimap, which only pixels can draw.
    fn shows_minimap(&self, area: Rect) -> bool {
        if !self.minimap_on || self.measure.in_cells() || area.w < MIN_MINIMAP_PANE {
            return false;
        }
        if !self.rendered {
            return true;
        }
        // A page not laid out yet is, as it would stand beside a minimap, so the answer is
        // the same before its first frame as after: one that fits that way fits without.
        if self.page.borrow().is_none() {
            let beside = Rect::new(area.x, area.y, area.w - MINIMAP_WIDTH - MINIMAP_AIR, area.h);
            let _ = self.page(beside);
        }
        // A document that fits has nothing for a minimap to show.
        let cache = self.page.borrow();
        !cache
            .as_ref()
            .is_some_and(|p| p.rows.len() <= area.h as usize)
    }

    /// Where text goes in `area`: all of it, less the minimap or the scrollbar. Zoomed code
    /// is laid out in columns of its own, each `code_scale` cells across: this is the area in
    /// those, as many as fit, from the same left edge. Everything code works out from it, its
    /// rows, wrapping, scrolling and folds, is in those columns; what's drawn of it is moved
    /// onto the screen's (`zoom::blit`), and what's asked of it from outside, a press or a
    /// place to stand a popup, goes through `on_screen` and `in_columns`.
    pub(crate) fn text_area(&self, area: Rect) -> Rect {
        let screen = self.screen_area(area);
        let scale = self.code_scale();
        if scale == 1.0 {
            return screen;
        }
        let columns = (f32::from(screen.w) / scale).floor().max(1.0) as u16;
        Rect::new(screen.x, screen.y, columns, screen.h)
    }

    /// Where text goes in `area` on the screen, in its cells.
    fn screen_area(&self, area: Rect) -> Rect {
        let side = if self.shows_minimap(area) {
            MINIMAP_WIDTH + MINIMAP_AIR
        } else {
            1
        };
        Rect::new(area.x, area.y, area.w.saturating_sub(side), area.h)
    }

    /// How many cells across one of code's columns is: a letter's width at the zoom shown,
    /// on pixels, where code is zoomed. 1 for a page and on the cell tier.
    fn code_scale(&self) -> f32 {
        let zoom = self.zoom_shown();
        if self.rendered || self.measure.in_cells() || zoom == crate::zoom::NORMAL {
            return 1.0;
        }
        crate::zoom::code_scale(zoom, &*self.measure)
    }

    /// The screen's column, with its fraction, that code's column `x` (in `area`) is drawn at.
    fn on_screen(&self, area: Rect, x: f32) -> f32 {
        let scale = self.code_scale();
        let left = f32::from(area.x);
        left + (x - left) * scale
    }

    /// Code's column, with its fraction, that the screen's column `x` (in `area`) shows.
    fn in_columns(&self, area: Rect, x: f32) -> f32 {
        let scale = self.code_scale();
        let left = f32::from(area.x);
        left + (x - left) / scale
    }

    /// Forgets the changed lines, as when the file's committed copy changes.
    pub fn refresh_changes(&self) {
        self.changes.borrow_mut().0 = u64::MAX;
    }

    /// The changed lines of the text as it is, for a page that has no committed copy to compare.
    pub(crate) fn hold_line_changes(&mut self, lines: HashMap<usize, LineChange>) {
        self.changes = RefCell::new((self.buffer.revision(), lines));
    }

    fn line_changes(&self) -> std::cell::Ref<'_, (u64, HashMap<usize, LineChange>)> {
        let revision = self.buffer.revision();
        if self.changes.borrow().0 != revision {
            let found = self.committed.as_ref().map_or_else(HashMap::new, |old| {
                cellix_review::line_changes(old, &self.buffer.text())
                    .into_iter()
                    .collect()
            });
            *self.changes.borrow_mut() = (revision, found);
        }
        self.changes.borrow()
    }

    /// The bar beside a changed line, in the margin of `x`.
    fn draw_change(&self, grid: &mut Grid, x: f32, y: u16, change: LineChange, theme: &Theme) {
        let how = match change {
            LineChange::Added => Edited::Added,
            LineChange::Modified => Edited::Modified,
            LineChange::DeletedAbove => Edited::DeletedAbove,
        };
        margin::draw(grid, &*self.measure, (x, y), how, (theme.gutter, theme));
    }

    /// How line `line` differs from the last commit, for a state window's margin.
    pub(crate) fn line_change(&self, line: usize) -> Option<LineChange> {
        self.line_changes().1.get(&line).copied()
    }

    /// The brackets of line `line`, each by its byte in the document and how many pairs it's
    /// inside, or none for one without a partner. Nothing where they aren't coloured.
    pub(crate) fn line_brackets(&self, line: usize, out: &mut Vec<(usize, Option<usize>)>) {
        let rope = self.buffer.rope();
        if !self.bracket_pairs || line >= rope.len_lines() {
            return;
        }
        let (from, to) = (rope.line_to_char(line), rope.line_to_char(line + 1));
        let found = self.pairs_found();
        out.extend(
            (brackets::between(&found, from, to).iter())
                .map(|b| (rope.char_to_byte(b.at), b.partner.map(|_| b.depth))),
        );
    }

    /// The words of a line of code, as (column, length, colour).
    fn code_words(&self, line: usize, spans: &[Span], theme: &Theme) -> Vec<(usize, usize, Rgb)> {
        let start = self.buffer.rope().line_to_byte(line);
        let slice = self.buffer.rope().line(line);
        let text = slice
            .slice(..slice.len_chars().min(MINIMAP_COLUMNS))
            .to_string();
        let mut words = Vec::new();
        let (mut column, mut byte) = (0, 0);
        for word in text.split_inclusive(char::is_whitespace) {
            let size = word.trim_end().chars().count();
            if size > 0 {
                let at = start + byte;
                let found = spans.partition_point(|s| s.end <= at);
                let span = spans.get(found).filter(|s| s.start <= at);
                let color = span.map_or(theme.text.fg, |s| theme.token(s.token));
                words.push((column, size, color));
            }
            column += word.chars().count();
            byte += word.len();
        }
        words
    }

    /// The words of a page row, in the same shape.
    fn page_words(row: &Row, theme: &Theme) -> Vec<(usize, usize, Rgb)> {
        let color = |tone| match tone {
            Tone::Heading => theme.heading,
            Tone::Code | Tone::Block(_) => theme.string,
            Tone::Link | Tone::Check(_) => theme.accent,
            _ => theme.text.fg,
        };
        let mut words = Vec::new();
        let mut run: Option<(usize, usize, Rgb)> = None;
        for g in &row.glyphs {
            if g.ch.is_whitespace() {
                words.extend(run.take());
            } else {
                let column = g.x as usize;
                let word = run.get_or_insert((column, 0, color(g.tone)));
                word.1 = (column + 1).saturating_sub(word.0);
            }
        }
        words.extend(run);
        words
    }

    /// Bars for each row of a minimap `rows` tall, in the colours of the code. The whole
    /// file always fits, so the map's fill shows how long the file is.
    fn minimap_rows(&self, rows: u16, text: Rect, theme: &Theme) -> Vec<Vec<Strip>> {
        #[cfg(test)]
        self.minimap_builds.set(self.minimap_builds.get() + 1);
        let page = self.rendered.then(|| self.page(text));
        let lines = page
            .as_ref()
            .map_or_else(|| self.buffer.rope().len_lines(), |p| p.len());
        let capacity = rows as usize * MINIMAP_LINES_PER_ROW;
        let shown = lines.min(capacity);
        let mut out = vec![Vec::new(); rows as usize];
        let spans = self.spans.borrow();
        let no_spans = Vec::new();
        let spans = spans.as_ref().map_or(&no_spans, |(_, spans)| spans);
        for slot in 0..shown {
            let line = slot * lines / shown.max(1);
            let words = match &page {
                Some(page) => Self::page_words(&page[line], theme),
                None => self.code_words(line, spans, theme),
            };
            let row = slot / MINIMAP_LINES_PER_ROW;
            let y = ((slot % MINIMAP_LINES_PER_ROW) * 256 / MINIMAP_LINES_PER_ROW) as u8;
            for (column, size, color) in words {
                if column < MINIMAP_COLUMNS {
                    let x = (column * 256 / MINIMAP_COLUMNS) as u8;
                    let w = (size.min(MINIMAP_COLUMNS - column) * 256 / MINIMAP_COLUMNS) as u8;
                    let color = dimmed(color, theme.text.bg);
                    out[row].push(Strip { x, y, w, color });
                }
            }
        }
        out
    }

    /// Pictures in the map, small, where they stand in the document.
    fn draw_minimap_pictures(
        &self,
        grid: &mut Grid,
        track: Rect,
        (margin, width): (f32, f32),
        theme: &Theme,
    ) {
        if !self.rendered {
            return;
        }
        // The pane again, from the text's width and the air before the track: a column short,
        // its page was laid out a third time each frame and pushed the other window's out.
        let before = self.view_width.get() + MINIMAP_AIR;
        let area = self.text_area(Rect::new(
            track.x.saturating_sub(before),
            track.y,
            before + track.w,
            track.h,
        ));
        let page = self.page(area);
        let figures = self.figures();
        let per_row = MINIMAP_LINES_PER_ROW as f32;
        let capacity = track.h as f32 * per_row;
        let squeeze = (capacity / page.len().max(1) as f32).min(1.0);
        let column = width / MINIMAP_COLUMNS as f32;
        let clip = Bounds::cells(
            track.x as f32,
            track.y as f32,
            track.w as f32,
            track.h as f32,
        );
        for (index, row) in page.iter().enumerate() {
            let Some((figure, x)) = row.figure else {
                continue;
            };
            let Some(figure) = figures.get(figure) else {
                continue;
            };
            let top = track.y as f32 + index as f32 * squeeze / per_row;
            let bounds = Bounds::cells(
                track.x as f32 + margin + x * column,
                top,
                figure.width * column,
                figure.height * squeeze / per_row,
            );
            grid.paint.push(Paint::Image {
                bounds,
                clip,
                bitmap: figure.bitmap.clone(),
                color: dimmed(theme.text.fg, theme.text.bg),
            });
        }
    }

    fn draw_minimap(&self, grid: &mut Grid, full: Rect, theme: &Theme) {
        let text = self.text_area(full);
        let screen = self.screen_area(full);
        let side = Rect::new(screen.right(), full.y, full.w - screen.w, full.h);
        grid.fill(side, theme.text);
        let track = Rect::new(side.x + MINIMAP_AIR, full.y, side.w - MINIMAP_AIR, full.h);
        let total = if self.rendered {
            self.page(text).len()
        } else {
            self.buffer.rope().len_lines()
        }
        .max(1);
        let revision = self.buffer.revision();
        let built = (revision, track.h, text.w, theme.text.bg);
        let stale = !self
            .minimap
            .borrow()
            .as_ref()
            .is_some_and(|(key, _)| *key == built);
        if stale {
            let other = self.minimap_other.borrow().as_ref().map(|(key, _)| *key);
            if other == Some(built) {
                self.minimap.swap(&self.minimap_other);
            } else {
                let rows = self.minimap_rows(track.h, text, theme);
                let old = self.minimap.replace(Some((built, rows)));
                *self.minimap_other.borrow_mut() = old.filter(|((r, ..), _)| *r == revision);
            }
        }
        let height = track.h as f32;
        let filled = (total as f32 / MINIMAP_LINES_PER_ROW as f32).min(height);
        let span = (text.h as f32 * filled / total as f32).clamp(1.0, height);
        // Past the fold the marker's top stops short, so the end of the file meets the end
        // of the map rather than sliding off it.
        let range = total.saturating_sub(text.h as usize).max(1) as f32;
        let travel = (filled - span).max(0.0);
        let first = if self.rendered {
            self.top
        } else {
            self.code_rows(text.w).get(self.top).map_or(0, |r| r.line)
        };
        let top = track.y as f32 + (first as f32 / range).min(1.0) * travel;
        let margin = 0.6;
        let width = track.w as f32 - margin * 1.5;
        let view = Bounds::cells(track.x as f32 + margin - 0.3, top, width + 0.6, span);
        // Only where there's somewhere to scroll to: over a file that's all in view the marker
        // was a slab a row tall over three lines of map.
        if total > text.h as usize {
            grid.panel(view, 12, Some(theme.minimap_view), Some(theme.popup_border));
        }
        self.draw_minimap_pictures(grid, track, (margin, width), theme);
        if let Some((_, rows)) = self.minimap.borrow().as_ref() {
            for (row, strips) in rows.iter().enumerate().filter(|(_, s)| !s.is_empty()) {
                let bounds = Bounds::cells(
                    track.x as f32 + margin,
                    track.y as f32 + row as f32,
                    width,
                    1.0,
                );
                grid.paint.push(cellix_render::Paint::Strips {
                    bounds,
                    strips: strips.clone(),
                });
            }
        }
        // Changes down the edge, so they're findable in a long file.
        let lines = self.buffer.rope().len_lines().max(1);
        let fill_lines = lines as f32;
        for (line, change) in &self.line_changes().1 {
            let y = track.y as f32 + *line as f32 * filled / fill_lines;
            let color = match change {
                LineChange::Added => theme.git_added,
                LineChange::Modified => theme.git_modified,
                LineChange::DeletedAbove => theme.error,
            };
            let height = (filled / fill_lines).max(0.1);
            let mark = Bounds::cells(track.right() as f32 - 0.45, y, 0.3, height);
            grid.panel(mark, 0, Some(color), None);
        }
    }

    /// Scrolls to a point on the minimap or scrollbar.
    fn map_filled(&self, area: Rect, lines: usize) -> usize {
        if self.shows_minimap(area) {
            (lines.div_ceil(MINIMAP_LINES_PER_ROW)).clamp(1, area.h as usize)
        } else {
            area.h.max(1) as usize
        }
    }

    /// Columns right of a page's text, which a narrow pane gives back to the text.
    fn right_margin(area: Rect) -> u16 {
        if area.w < NARROW_PANE {
            NARROW_RIGHT_MARGIN
        } else {
            PAGE_MARGIN
        }
    }

    /// Columns a pane has for a page's text, between the margins either side and after
    /// its line numbers.
    fn text_room(&self, area: Rect) -> u16 {
        area.w.saturating_sub(
            self.page_numbers_width(area) + PAGE_MARGIN + Self::right_margin(area) + 1,
        )
    }

    /// Columns a page's line numbers take at the pane's left edge when they're shown: the
    /// digits the file's last line needs, at least three, and a column after them.
    fn page_numbers_width(&self, area: Rect) -> u16 {
        if !self.rendered || !self.page_line_numbers {
            return 0;
        }
        let digits = self.buffer.rope().len_lines().to_string().len().max(3) as u16;
        // In a pane too narrow to spare them, the page keeps its columns.
        if area.w < digits + 1 + PAGE_MARGIN + 24 {
            return 0;
        }
        digits + 1
    }

    /// Whether this page keeps to the reading width. Rows of data don't: a sheet is read
    /// across, and wants every column the pane can show.
    fn keeps_reading_width(&self) -> bool {
        self.reading_width && !matches!(self.dialect(), Dialect::Data(_))
    }

    /// Columns left of a page's text: room for marks, and in a pane wider than the page,
    /// half of what's spare, so the page stands in the middle of the columns it has: the
    /// pane's, less its minimap's when one is showing.
    fn page_margin(&self, area: Rect) -> u16 {
        self.page_numbers_width(area) + PAGE_MARGIN + self.page_spare(area) / 2
    }

    /// Columns a pane has for a page's text beyond what the page is set to.
    fn page_spare(&self, area: Rect) -> u16 {
        self.text_room(area)
            .saturating_sub(self.page_width(area) as u16)
    }

    /// Columns a page's text is set to: what the pane has for it, and no more than the
    /// reading width when pages keep to one.
    fn page_width(&self, area: Rect) -> usize {
        let most = if self.keeps_reading_width() {
            READING_WIDTH
        } else {
            MAX_PAGE_WIDTH
        };
        // The reading width is so many letters, so zoomed it's as many of the larger ones,
        // as a browser's is, as far as the pane has room.
        let most = (f32::from(most) * self.page_zoom()).round() as u16;
        self.text_room(area).clamp(1, most) as usize
    }

    /// The column after the last one a page draws in. A page as wide as its pane lets its
    /// blocks run into the pane's right margin, to a column from its edge. One standing in
    /// the middle of a wider pane has one right edge: its blocks end where its text does,
    /// and what's wider than that moves sideways inside it.
    fn page_end(&self, area: Rect) -> u16 {
        let text = area.x + self.page_margin(area) + self.page_width(area) as u16;
        if self.page_spare(area) > 0 {
            text + 1
        } else {
            (text + Self::right_margin(area) + 1).min(area.right())
        }
    }

    /// The column after the last one a page's text is set in, in the area the page is drawn
    /// in: where what stands by its words ends, so it keeps to the reading column.
    pub fn text_end(&self, area: Rect) -> u16 {
        let area = self.text_area(area);
        let end = area.x + self.page_margin(area) + self.page_width(area) as u16;
        self.on_screen(area, f32::from(end)).round() as u16
    }

    /// The column after the last one what stands at place `at` is drawn in: the reading
    /// column's, or further out where it's in a table or block of code widened past it.
    pub fn text_end_at(&self, area: Rect, at: usize) -> u16 {
        let text = self.text_end(area);
        if !self.rendered {
            return text;
        }
        let area = self.text_area(area);
        let (row, _) = rendered::locate(&self.page(area), at);
        self.row_edges(area, row).1.saturating_sub(1).max(text)
    }

    /// The column a line of the text starts in: a page's left edge, or code's first column
    /// after its gutter.
    pub fn text_start(&self, area: Rect) -> u16 {
        let area = self.text_area(area);
        if self.rendered {
            area.x + self.page_margin(area)
        } else {
            let start = area.x + self.gutter_width(area.w);
            self.on_screen(area, f32::from(start)).round() as u16
        }
    }

    /// The columns a page shows of what's on it, from its own left edge to its right one.
    fn page_room(&self, area: Rect) -> f32 {
        self.page_end(area)
            .saturating_sub(area.x + self.page_margin(area)) as f32
    }

    /// The table or block of code a row is part of: the source line it starts on, how far
    /// right it reaches from the page's left edge, and whether the row moves sideways with
    /// it. None for the rest.
    fn block_of_row(&self, area: Rect, index: usize) -> Option<(usize, f32, bool)> {
        let _ = self.page(area);
        let cache = self.page.borrow();
        *cache.as_ref()?.blocks.get(index)?
    }

    /// How far a block reaching `reach` columns stands out past the page's edges, left and
    /// right. Text keeps to the reading width, and a table or block of code wider than it
    /// takes the columns the pane has beside it, as many either side so it stays on the text's
    /// middle, before it moves sideways. Beside a page as wide as its pane there are none.
    fn outset(&self, area: Rect, reach: f32) -> (u16, u16) {
        let spare = self.page_spare(area);
        let need = (reach + 1.0 - self.page_room(area)).ceil().max(0.0) as u16;
        let need = need.min(spare);
        (need / 2, need - need / 2)
    }

    /// A row's own left edge and the column after its right one, on the screen: the page's,
    /// or as far out as its table or block of code is widened.
    fn row_edges(&self, area: Rect, index: usize) -> (u16, u16) {
        let (left, right) = self
            .block_of_row(area, index)
            .map_or((0, 0), |(_, reach, _)| self.outset(area, reach));
        (
            area.x + self.page_margin(area) - left,
            self.page_end(area) + right,
        )
    }

    /// The table or block of code a row is part of, when it's wider than the pane shows: the
    /// source line it starts on, and how far it can move sideways. Text is set to fit and
    /// tables take what the pane has, so it's a table with more columns than fit, or a long
    /// line of code. Moved all the way, its end stands a column in from the pane's edge.
    fn wide_block(&self, area: Rect, index: usize) -> Option<(usize, usize)> {
        let (line, reach, _) = self.block_of_row(area, index).filter(|block| block.2)?;
        let (left, right) = self.outset(area, reach);
        let room = self.page_room(area) + f32::from(left + right);
        let most = (reach + 1.0 - room).ceil().max(0.0) as usize;
        (most > 0).then_some((line, most))
    }

    /// How far a row stands moved sideways, in cells: as far as its own block has been.
    fn row_shift(&self, area: Rect, index: usize) -> f32 {
        if self.sideways.is_empty() {
            return 0.0;
        }
        let Some((block, most)) = self.wide_block(area, index) else {
            return 0.0;
        };
        self.sideways
            .get(&block)
            .map_or(0, |left| (*left).min(most)) as f32
    }

    /// Whether a row's block has more to show than fits, and so is drawn cut at an edge.
    fn row_is_cut(&self, area: Rect, index: usize) -> bool {
        self.wide_block(area, index).is_some()
    }

    /// What a row's pictures are cut to: the row's own right end (`end`), and for a row moved
    /// sideways, no further left than its left edge (`left`).
    fn row_clip(area: Rect, (left, end): (u16, u16), moved: f32) -> Bounds {
        let edge = if moved > 0.0 { left } else { area.x };
        let width = end.saturating_sub(edge);
        Bounds::cells(edge as f32, area.y as f32, width as f32, area.h as f32)
    }

    /// Moves the table or code under row `y` of the screen sideways by `columns`, when
    /// it's wider than the pane, as far as it has more to show. Returns whether it moved.
    pub fn scroll_sideways(&mut self, area: Rect, y: u16, columns: isize) -> bool {
        if !self.rendered {
            return false;
        }
        let area = self.text_area(area);
        let index = self.top + y.saturating_sub(area.y) as usize;
        let Some((block, most)) = self.wide_block(area, index) else {
            return false;
        };
        let from = self
            .sideways
            .get(&block)
            .map_or(0, |left| (*left).min(most));
        let to = from.saturating_add_signed(columns).min(most);
        self.set_sideways(block, to);
        to != from
    }

    fn set_sideways(&mut self, block: usize, left: usize) {
        if left == 0 {
            self.sideways.remove(&block);
        } else {
            self.sideways.insert(block, left);
        }
    }

    /// The paper this file is part of, read again once each time the file is saved.
    fn project(&self, text: &str) -> Rc<Project> {
        let saved = self.buffer.is_dirty();
        let mut cache = self.project.borrow_mut();
        if let Some((revision, project)) = cache.as_ref()
            && (saved || *revision == self.buffer.revision())
        {
            return project.clone();
        }
        let project = match self.buffer.path() {
            Some(path) if !saved => {
                let root = cellix_doc::latex::root_of(path, text);
                Project::read(&root)
            }
            _ => Project::from_text(text),
        };
        let project = Rc::new(project);
        *cache = Some((self.buffer.revision(), project.clone()));
        project
    }

    /// The paper this file belongs to, where it is one.
    pub(crate) fn paper(&self) -> Option<Rc<Project>> {
        if self.dialect() != Dialect::Latex {
            return None;
        }
        // Asked for on every batch: its text is read only where the project is to be.
        if let Some((revision, project)) = self.project.borrow().as_ref()
            && (self.buffer.is_dirty() || *revision == self.buffer.revision())
        {
            return Some(project.clone());
        }
        Some(self.project(&self.buffer.rope().to_string()))
    }

    /// Where the picture of the piece of LaTeX on these lines is kept, by its key, for a window
    /// that holds only the text. It's built from what this file says there, never from words
    /// of the window's, and asked for here where it hasn't been.
    pub(crate) fn drawn_piece(
        &self,
        (first, last): (usize, usize),
        digest: u64,
    ) -> Option<(PathBuf, u64)> {
        let rope = self.buffer.rope();
        if first > last || last >= rope.len_lines() || rope.len_bytes() > 256 << 10 {
            return None;
        }
        let lines: Vec<String> = (first..=last)
            .map(|line| {
                rope.line(line)
                    .to_string()
                    .trim_end_matches(['\n', '\r'])
                    .into()
            })
            .collect();
        if cellix_wire::notebook::digest(lines.iter().map(String::as_str)) != digest {
            return None;
        }
        let (setup, body) = match self.dialect() {
            Dialect::Latex => (self.paper()?.setup.clone(), rendered::paper_piece(&lines)?),
            Dialect::Markdown => (Vec::new(), rendered::fenced_piece(&lines)?),
            Dialect::Data(_) => return None,
        };
        let folder = self.built.clone()?;
        let piece = Snippet::new(cellix_doc::latex::standalone(&setup, &body));
        let key = piece.key;
        use crate::snippets::State;
        if matches!(
            crate::snippets::state(&folder, key),
            State::Missing | State::Stopped(_)
        ) {
            self.wanted.borrow_mut().push(piece);
        }
        Some((folder, key))
    }

    /// Words in the document, and in the selection when there is one. A paper split over
    /// `\input` files counts whole, from its root, and the last says it did; any of its files
    /// open in `others` counts as edited there, saved or not. Counted once a revision.
    pub fn word_count(&self, others: &[Editor]) -> (usize, Option<usize>, bool) {
        let (all, paper) = self.document_words(others);
        let selected = self
            .selected_text()
            .and_then(|text| self.selected_words(&text));
        (all, selected, paper)
    }

    pub(crate) fn selected_words(&self, text: &str) -> Option<usize> {
        (!text.trim().is_empty())
            .then(|| cellix_doc::words::count(text, self.dialect() == Dialect::Latex))
    }

    pub(crate) fn document_words(&self, others: &[Editor]) -> (usize, bool) {
        let latex = self.dialect() == Dialect::Latex;
        // Other open papers with unsaved edits, which count as they stand.
        let chapters = if latex { others } else { &[] };
        let unsaved: Vec<&Editor> = chapters
            .iter()
            .filter(|e| e.buffer.is_dirty() && e.dialect() == Dialect::Latex)
            .filter(|e| e.buffer.path().is_some() && !std::ptr::eq(*e, self))
            .collect();
        let stamp = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            for editor in &unsaved {
                (editor.buffer.path(), editor.buffer.revision()).hash(&mut hasher);
            }
            hasher.finish()
        };
        let revision = (self.buffer.revision(), stamp);
        let (all, files) = match self.words.get() {
            Some((counted, words, files)) if counted == revision => (words, files),
            _ => {
                let text = self.buffer.text();
                let (words, files) = match self.buffer.path().filter(|_| latex) {
                    Some(path) => {
                        let root = self.paper_root(path, &text);
                        let texts: Vec<(&Path, String)> = unsaved
                            .iter()
                            .filter_map(|e| Some((e.buffer.path()?, e.buffer.text())))
                            .collect();
                        let mut open = vec![(path, text.as_str())];
                        open.extend(texts.iter().map(|(p, t)| (*p, t.as_str())));
                        let mut files = self.paper_files.borrow_mut();
                        cellix_doc::words::paper(&root, path, &open, &mut files)
                    }
                    None => (cellix_doc::words::count(&text, latex), 1),
                };
                self.words.set(Some((revision, words, files)));
                (words, files)
            }
        };
        (all, files > 1)
    }

    /// Counts again on the next look, as when another file of the paper was saved.
    pub fn recount(&self) {
        self.words.set(None);
    }

    /// The root of the paper this file is in. Finding it can read the folder, so it's found
    /// again only while the file is as saved, not on every keystroke.
    fn paper_root(&self, path: &Path, text: &str) -> PathBuf {
        let mut known = self.paper_root.borrow_mut();
        match known.as_ref() {
            Some(root) if self.buffer.is_dirty() => root.clone(),
            _ => known.insert(cellix_doc::latex::root_of(path, text)).clone(),
        }
    }

    /// How this document writes a suggestion.
    pub fn change_syntax(&self) -> cellix_doc::changes::Syntax {
        if self.dialect() == Dialect::Latex {
            cellix_doc::changes::Syntax::Latex
        } else {
            cellix_doc::changes::Syntax::Critic
        }
    }

    /// Replaces the whole text as one edit, keeping the caret where it was as far as it can.
    pub fn set_all_text(&mut self, text: &str) {
        let head = self.selections.primary().head;
        self.selections.set_single(Selection {
            anchor: 0,
            head: self.buffer.rope().len_chars(),
            goal: None,
        });
        self.buffer.replace(&mut self.selections, text);
        let end = self.buffer.rope().len_chars();
        self.selections.set_single(Selection::cursor(head.min(end)));
    }

    /// The paper this file belongs to, with its labels and citations.
    pub fn latex_project(&self) -> Rc<Project> {
        self.project(&self.buffer.text())
    }

    /// Where a clickable row leads, if there's one at this place on screen.
    pub fn row_target(&self, area: Rect, y: u16) -> Option<Target> {
        let area = self.text_area(area);
        let rows = self.page(area);
        let row = self.top + y.saturating_sub(area.y) as usize;
        rows.get(row)?.target.clone()
    }

    /// What the host said of the paper a held page is.
    pub(crate) fn tell_paper(&mut self, paper: Option<Rc<Project>>) {
        self.held_paper = paper;
        self.forget_page();
    }

    /// Shows or hides a paper's preamble.
    pub fn toggle_preamble(&mut self) {
        self.show_preamble = !self.show_preamble;
        self.forget_page();
    }

    pub fn dialect(&self) -> Dialect {
        let path = self.buffer.path();
        path.and_then(Dialect::of).unwrap_or_default()
    }

    /// Lays the page out `width` columns wide, with `wide` more for a table or block of code
    /// wider than that, and `open` showing as source.
    fn lay_out(
        &self,
        text: &str,
        (width, wide): (usize, usize),
        open: Option<(usize, usize)>,
    ) -> LaidOut {
        let zoom = self.page_zoom();
        // Pictures are made for the size of the words around them.
        let percent = self.zoom_shown();
        if self.library_zoom.replace(percent) != percent {
            *self.library.borrow_mut() = Library::default();
        }
        // Zoomed, the page is laid out that many times narrower and every place in it
        // multiplied after, so its words, margins, markers and tables all grow together.
        let (width, wide) = if zoom == 1.0 {
            (width, wide)
        } else {
            let narrower = |columns: usize| (columns as f32 / zoom).floor() as usize;
            (narrower(width).max(1), narrower(wide))
        };
        let zoomed: Rc<dyn Measure> = if zoom == 1.0 {
            self.measure.clone()
        } else {
            Rc::new(crate::zoom::LaidOut {
                inner: self.measure.clone(),
                zoom,
            })
        };
        let path = self.buffer.path().filter(|_| !self.held);
        let folder = path.and_then(Path::parent);
        let dialect = self.dialect();
        let extras = Extras {
            dialect,
            project: match dialect {
                Dialect::Latex if self.held => self.held_paper.clone(),
                Dialect::Latex => Some(self.project(text)),
                _ => None,
            },
            // A held page's is a name alone: nothing is opened by it.
            file: self.buffer.path(),
            held: self.held,
            preamble: self.show_preamble,
            open,
            folder,
            library: Some(&self.library),
            dark: self.dark.get(),
            built: self.built.as_deref(),
            notebook: self.cells(),
            wide,
            zoom,
            ..Extras::default()
        };
        let mut rows = rendered::layout_with(text, width, &*zoomed, &self.registry, &extras);
        self.wanted.borrow_mut().extend(extras.wanted.take());
        let mut figures = extras.figures.into_inner();
        if zoom != 1.0 {
            for row in &mut rows {
                rendered::scale_row(row, zoom);
            }
            // Made for cells `zoom` times wider, so this is each one's own width.
            for figure in &mut figures {
                figure.width *= zoom;
            }
        }
        (
            Rc::new(rows),
            extras.slots.into_inner(),
            figures,
            extras.spans.into_inner(),
            extras.preview.into_inner(),
        )
    }

    /// Lets go of the laid-out pages, both widths', for them to be laid out again.
    fn forget_page(&self) {
        *self.page.borrow_mut() = None;
        *self.page_other.borrow_mut() = None;
    }

    /// The rendered page for this width, laid out again only after an edit, or when the
    /// caret moves into or out of a formula.
    fn page(&self, area: Rect) -> Rc<Vec<Row>> {
        let width = self.page_width(area);
        let wide = usize::from(self.page_spare(area));
        let revision = self.buffer.revision();
        let head = self.selections.primary().head;
        let zoom = self.zoom_shown();
        let mut cache = self.page.borrow_mut();
        let fits = |c: &PageCache| {
            c.revision == revision && c.width == width && c.wide == wide && c.zoom == zoom
        };
        let stale = !cache.as_ref().is_some_and(fits);
        let mut other = self.page_other.borrow_mut();
        if stale && other.as_ref().is_some_and(fits) {
            std::mem::swap(&mut *cache, &mut *other);
        } else if stale {
            *other = cache.take().filter(|c| c.revision == revision);
            let text = self.buffer.text();
            let (rows, slots, figures, spans, _) = self.lay_out(&text, (width, wide), None);
            *cache = Some(PageCache {
                revision,
                width,
                zoom,
                wide,
                open: None,
                blocks: Rc::new(blocks_of(&rows)),
                rows,
                slots,
                figures: Rc::new(figures),
                spans: Rc::new(spans),
                preview: None,
            });
        }
        let page = cache.as_mut().expect("laid out above");
        let open = page
            .spans
            .iter()
            .copied()
            .find(|s| s.0 < head && head < s.1);
        if open != page.open {
            let text = self.buffer.text();
            let (rows, slots, figures, _, preview) = self.lay_out(&text, (width, wide), open);
            page.open = open;
            page.blocks = Rc::new(blocks_of(&rows));
            page.rows = rows;
            page.slots = slots;
            page.figures = Rc::new(figures);
            page.preview = preview;
        }
        page.rows.clone()
    }

    pub(crate) fn held_slots(&self, area: Rect) -> Vec<cellix_wire::figures::Slot> {
        let cache = self.page.borrow();
        let Some(page) = cache.as_ref() else {
            return vec![];
        };
        let end = self.top + usize::from(area.h);
        page.slots
            .iter()
            .take_while(|(row, _)| *row < end)
            .filter_map(|&(row, slot)| {
                let r = page.rows.get(row)?;
                let bottom = match r.figure {
                    Some((i, _)) => row as f32 + r.drop + 0.2 + page.figures[i].height,
                    None => (row + 1) as f32,
                };
                (bottom > self.top as f32).then_some(slot)
            })
            .take(cellix_wire::figures::MOST)
            .collect()
    }

    pub(crate) fn held_picture(
        &self,
        slot: cellix_wire::figures::Slot,
        picture: Option<cellix_wire::figures::Picture>,
        note: Option<cellix_wire::figures::Note>,
    ) {
        let mut library = self.library.borrow_mut();
        if library.held.get(&slot) == picture.as_ref() && library.notes.get(&slot) == note.as_ref()
        {
            return;
        }
        if library.notes.len() >= 512 {
            library.notes.clear();
        }
        match note {
            Some(note) => library.notes.insert(slot, note),
            None => library.notes.remove(&slot),
        };
        if let Some(picture) = picture {
            if library.held.len() >= 512 {
                library.held.clear();
            }
            library.held.insert(slot, picture);
        } else {
            library.held.remove(&slot);
        }
        self.forget_page();
    }

    fn figures(&self) -> Rc<Vec<Figure>> {
        let cache = self.page.borrow();
        cache
            .as_ref()
            .map_or_else(Rc::default, |page| page.figures.clone())
    }

    /// The picture a screen row is on, of any kind: its source line and its box on the
    /// screen, as left, right, top and bottom.
    pub fn figure_on_row(&self, area: Rect, y: u16) -> Option<(usize, [f32; 4])> {
        let area = self.text_area(area);
        let rows = self.page(area);
        let figures = self.figures();
        let left = (area.x + self.page_margin(area)) as f32;
        let row = (y as f32) + 0.5;
        for (index, found) in rows.iter().enumerate() {
            let Some((figure, x)) = found.figure else {
                continue;
            };
            let figure = figures.get(figure)?;
            let top = area.y as f32 + index as f32 - self.top as f32 + 0.2 + found.drop;
            if row < top || row > top + figure.height {
                continue;
            }
            let shown = [left + x, left + x + figure.width, top, top + figure.height];
            return Some((found.line, shown));
        }
        None
    }

    /// The source line of the code block a screen row is in, and the screen row its first
    /// row is on.
    pub fn code_block_on_row(&self, area: Rect, y: u16) -> Option<(usize, u16)> {
        let area = self.text_area(area);
        let rows = self.page(area);
        let index = self.top + y.checked_sub(area.y)? as usize;
        let row = rows.get(index).filter(|r| r.shaded)?;
        let first = (0..=index).rev().take_while(|n| rows[*n].shaded).last()?;
        let top = first.max(self.top) - self.top;
        Some((row.line, area.y + top as u16))
    }

    /// The image a screen row is on. Formulas and diagrams have no size of their own to change.
    fn image_on_row(&self, area: Rect, y: u16) -> Option<(usize, [f32; 4])> {
        let (line, shown) = self.figure_on_row(area, y)?;
        let text = self.line_text(line);
        let names_one = cellix_doc::figure::image_line(&text).is_some()
            || self.dialect() == Dialect::Latex && {
                let lines = line..self.buffer.rope().len_lines();
                let mut lines = lines.take(FIGURE_LINES);
                lines.any(|n| self.line_text(n).contains("\\includegraphics"))
            };
        names_one.then_some((line, shown))
    }

    /// What a comment on a picture is about, in words an agent can act on.
    pub fn figure_quote(&self, line: usize) -> String {
        let text = self.line_text(line);
        let next = || self.line_text(line + 1).trim().to_string();
        if let Some(image) = cellix_doc::figure::image_line(&text) {
            return format!("Image {}", image.path);
        }
        let trimmed = text.trim();
        if let Some(language) = trimmed.strip_prefix("```") {
            return format!("{} diagram: {}", language.trim(), next());
        }
        if trimmed.starts_with("$$") || trimmed.starts_with("\\[") {
            return format!("Formula: {}", trimmed.trim_matches('$'));
        }
        let lines = line..self.buffer.rope().len_lines();
        let named = lines.take(FIGURE_LINES).find_map(|n| {
            let source = self.line_text(n);
            let open = source.find("\\includegraphics")?;
            let brace = open + source[open..].find('{')?;
            let close = brace + source[brace..].find('}')?;
            Some(source[brace + 1..close].to_string())
        });
        match named {
            Some(path) => format!("Image {path}"),
            None => format!("Figure: {trimmed}"),
        }
    }

    /// Shows a handle on the image under the pointer.
    pub fn draw_hover(&self, grid: &mut Grid, area: Rect, hover: (u16, u16), theme: &Theme) {
        if self.rendered && !self.measure.in_cells() {
            self.draw_image_handle(grid, area, hover, theme);
        }
        if !self.rendered {
            let scale = self.code_scale();
            if scale == 1.0 {
                self.draw_fold_chevrons(grid, area, hover, theme);
                return;
            }
            // In code's own columns, as the code is drawn, and only its paint moved over.
            let text = self.text_area(area);
            let pointer = self.in_columns(text, f32::from(hover.0)).max(0.0) as u16;
            let mut columns = Grid::new(text.right(), grid.height(), theme.text);
            columns.roomy = grid.roomy;
            columns.row_air = grid.row_air;
            self.draw_fold_chevrons(&mut columns, area, (pointer, hover.1), theme);
            crate::zoom::blit_paint(grid, &columns, self.screen_area(area), scale);
        }
    }

    /// The image whose right edge is under the pointer, ready to be dragged.
    pub fn image_edge(&self, area: Rect, x: f32, y: u16) -> Option<usize> {
        const REACH: f32 = 1.2;
        let (line, [_, right, ..]) = self.image_on_row(area, y)?;
        ((x - right).abs() <= REACH).then_some(line)
    }

    /// Sets an image's width from where its edge was dragged to. A picture stands in the
    /// middle of the page, so the edge is half its width from there.
    pub fn drag_image(&mut self, area: Rect, line: usize, x: f32) {
        const STEP: f32 = 5.0;
        let page = self.page_width(self.text_area(area)) as f32;
        let middle = (area.x + self.page_margin(self.text_area(area))) as f32 + page / 2.0;
        let share = (x - middle).max(0.0) * 2.0 / page.max(1.0) * 100.0;
        let percent = ((share / STEP).round() * STEP).clamp(STEP * 2.0, 100.0) as u32;
        let at = self.buffer.position(line, 0);
        self.selections.set_single(Selection::cursor(at));
        self.set_image_width(percent);
    }

    /// Draws the pictures in view, including those that started above it.
    fn draw_image_handle(&self, grid: &mut Grid, area: Rect, hover: (u16, u16), theme: &Theme) {
        let Some((_, [_, right, top, bottom])) = self.image_on_row(area, hover.1) else {
            return;
        };
        let middle = (top + bottom) / 2.0;
        let handle = Bounds::cells(right + 0.25, middle - 0.8, 0.3, 1.6);
        grid.panel(handle, 30, Some(theme.accent), None);
    }

    fn draw_figures(&self, grid: &mut Grid, area: Rect, rows: &[Row], theme: &Theme) {
        let figures = self.figures();
        let left = (area.x + self.page_margin(area)) as f32;
        let end = (self.top + area.h as usize).min(rows.len());
        for (index, row) in rows.iter().enumerate().take(end) {
            let Some((figure, x)) = row.figure else {
                continue;
            };
            let Some(figure) = figures.get(figure) else {
                continue;
            };
            let top = area.y as f32 + index as f32 - self.top as f32 + row.drop;
            if top + figure.height < area.y as f32 {
                continue;
            }
            let bounds = Bounds::cells(left + x, top + 0.2, figure.width, figure.height);
            // Selected, it stands in the selection's colour as words do, so a selection over
            // a formula or a picture reads as taking it in: ink on the colour, as a word's
            // letters are, and a picture of its own colours under a see-through wash of it,
            // as a browser shows one. Only as much as shows, since neither has a clip.
            let place = row.glyphs.first().and_then(|g| g.at);
            let picked = place.is_some_and(|at| {
                let holds = |s: &Selection| !s.is_empty() && at >= s.start() && at < s.end();
                self.selections.iter().any(holds)
            });
            let ink = figure.bitmap.kind == Pixels::Coverage;
            // Ink has room round it on the colour, half a column and 7 px, as a word's
            // letters have; a wash lies on the picture's own edges.
            let (side, over) = if ink { (0.5, 0.15) } else { (0.0, 0.0) };
            let from = (top + 0.2 - over).max(area.y as f32);
            let to = (top + 0.2 + figure.height + over).min(area.bottom() as f32);
            let wide = figure.width + 2.0 * side;
            // An equation's number stands at the column's end: with it the selection is one
            // band across the column, where the number had a box of its own far off.
            let rows_of = (figure.height + 0.4 + row.drop).ceil().max(1.0) as usize;
            let number_end = (rows.iter().skip(index).take(rows_of))
                .flat_map(|row| &row.glyphs)
                .filter(|g| matches!(g.tone, Tone::Margin(_)))
                .map(|g| g.x + g.advance)
                .reduce(f32::max);
            let (band, band_wide) = match number_end {
                Some(end) if ink => (left, end.max(x + figure.width + side)),
                _ => (left + x - side, wide),
            };
            let shown =
                (picked && to > from).then(|| Bounds::cells(band, from, band_wide, to - from));
            if let Some(shown) = shown.filter(|_| ink) {
                grid.panel(shown, 6, Some(theme.selection), None);
            }
            grid.paint.push(Paint::Image {
                bounds,
                clip: Bounds::cells(area.x as f32, area.y as f32, area.w as f32, area.h as f32),
                bitmap: figure.bitmap.clone(),
                color: theme.text.fg,
            });
            if let Some(Paint::Image { bounds, bitmap, .. }) = grid.paint.last() {
                grid.tag_since(
                    grid.painted_so_far() - 1,
                    cellix_render::RegionKind::Image { bitmap: bitmap.id },
                    *bounds,
                    cellix_render::region::key((bitmap.id, bounds.x, bounds.y)),
                );
            }
            if let Some(shown) = shown.filter(|_| !ink) {
                grid.wash(shown, 6, (theme.selection, 110), None);
            }
        }
    }

    /// The page as it stands, for tests to read.
    #[cfg(test)]
    pub fn page_rows(&self, area: Rect) -> Rc<Vec<Row>> {
        self.page(self.text_area(area))
    }

    /// What this page is waiting on LaTeX for.
    pub fn take_wanted(&self) -> Vec<Snippet> {
        self.wanted.take()
    }

    /// Changes with a notebook's results. Changing the measure on entering
    /// another window only invalidates layout, never an in-flight picture.
    pub fn page_stamp(&self) -> u64 {
        self.page_stamp
    }

    /// What stands under a notebook's cells: its own, or what a window was told.
    fn cells(&self) -> Option<&dyn cellix_doc::notebook::Cells> {
        match &self.notebook {
            Some(book) => Some(book),
            None => self.told.as_deref(),
        }
    }

    /// What stands under the cells of a notebook the server holds.
    pub fn tell_cells(&mut self, told: Option<Rc<dyn cellix_doc::notebook::Cells>>) {
        self.told = told;
        self.forget_page();
    }

    pub fn refresh_page(&mut self) {
        self.page_stamp += 1;
        self.forget_page();
    }

    /// The largest this tab's words can be shown at as things stand: as large as a row
    /// holds them, which taller rows let grow further.
    pub fn zoom_most(&self) -> u16 {
        if self.rendered {
            crate::zoom::page_most(&*self.measure)
        } else {
            crate::zoom::code_most(&*self.measure)
        }
    }

    /// The size this tab's words show at, in percent: what was asked, kept to what a row
    /// holds. On the cell tier the terminal sizes the letters, so always 100. A PDF has a
    /// zoom of its own.
    pub fn zoom_shown(&self) -> u16 {
        if self.measure.in_cells() || self.pdf.is_some() {
            return crate::zoom::NORMAL;
        }
        self.zoom.min(self.zoom_most())
    }

    /// The size asked for, which a session keeps.
    pub fn zoom_asked(&self) -> u16 {
        self.zoom
    }

    /// How many times its own size a page shows at: 1 for code, which zooms its cells.
    fn page_zoom(&self) -> f32 {
        if self.rendered {
            f32::from(self.zoom_shown()) / 100.0
        } else {
            1.0
        }
    }

    /// Asks for words at `zoom` percent, keeping what stood at the top of the view there:
    /// the page or the code is laid out again, and the place in the text the view started
    /// at starts it still, as a browser keeps its place when zoomed.
    pub fn set_zoom(&mut self, area: Rect, zoom: u16) {
        let place = self.place_at_top(area);
        let (least, most) = (
            crate::zoom::STEPS[0],
            crate::zoom::STEPS[crate::zoom::STEPS.len() - 1],
        );
        self.zoom = zoom.clamp(least, most);
        self.forget_page();
        self.left = 0;
        self.sideways.clear();
        let text = self.text_area(area);
        let row = if self.rendered {
            rendered::locate(&self.page(text), place).0
        } else {
            self.place_of(&self.code_rows(text.w), place).0
        };
        self.view_rows.set(text.h);
        self.top = row.min(self.last_top());
    }

    /// Sets the size asked for as a session kept it, before anything is drawn.
    pub fn keep_zoom(&mut self, zoom: u16) {
        let (least, most) = (
            crate::zoom::STEPS[0],
            crate::zoom::STEPS[crate::zoom::STEPS.len() - 1],
        );
        self.zoom = zoom.clamp(least, most);
        self.forget_page();
    }

    /// The place in the text the view's top row starts with.
    fn place_at_top(&self, area: Rect) -> usize {
        let text = self.text_area(area);
        if self.rendered {
            let rows = self.page(text);
            let Some(row) = rows.get(self.top) else {
                return self.buffer.rope().len_chars();
            };
            return row.glyphs.iter().find_map(|g| g.at).unwrap_or(row.end);
        }
        let rows = self.code_rows(text.w);
        let Some(row) = rows.get(self.top) else {
            return self.buffer.rope().len_chars();
        };
        let rope = self.buffer.rope();
        let start = rope.line_to_char(row.line);
        let length = self.line_len(row.line);
        start + row.start.min(length)
    }

    /// Text is measured differently from here on, so the page has to be set again.
    pub fn set_measure(&mut self, measure: Rc<dyn Measure>) {
        self.measure = measure;
        self.forget_page();
        *self.library.borrow_mut() = Library::default();
    }

    /// Moves a caret out of hidden source, so typing never lands inside a marker.
    pub fn prepare_edit(&mut self, area: Rect) {
        if !self.rendered {
            return;
        }
        let area = self.text_area(area);
        let primary = self.selections.primary();
        // Only for one caret: replacing it would end a multi-cursor edit after a letter.
        if primary.is_empty() && self.selections.len() == 1 {
            let at = rendered::snap(&self.page(area), primary.head);
            self.selections.set_single(Selection::cursor(at));
        }
    }

    /// Runs a move on the page, where rows and hidden markers change what it means.
    fn move_on_page(&mut self, area: Rect, direction: Direction, extend: bool) -> bool {
        let rows = self.page(area);
        // Start from a visible place, so a selection never takes in a hidden marker.
        let mut primary = self.selections.primary();
        if primary.is_empty() {
            let at = rendered::snap(&rows, primary.head);
            primary.anchor = at;
            primary.head = at;
        }
        let head = primary.head;
        let page = area.h.max(2) as isize - 1;
        let (_, column) = rendered::locate(&rows, head);
        // Selection keeps its goal as a whole number, so this one is in paint units.
        let goal = primary
            .goal
            .map_or(column, |g| g as f32 / units(1.0) as f32);
        let vertical = |delta| rendered::vertical(&rows, head, delta, goal);
        let (next, keep_goal) = match direction {
            Direction::Left => (rendered::step(&rows, head, false), false),
            Direction::Right => (rendered::step(&rows, head, true), false),
            Direction::Up => (vertical(-1), true),
            Direction::Down => (vertical(1), true),
            Direction::PageUp => (vertical(-page), true),
            Direction::PageDown => (vertical(page), true),
            Direction::LineStart | Direction::LineColumnZero => {
                (rendered::row_edge(&rows, head, false), false)
            }
            Direction::LineEnd => (rendered::row_edge(&rows, head, true), false),
            _ => return false,
        };
        self.selections.set_single(Selection {
            anchor: if extend { primary.anchor } else { next },
            head: next,
            goal: keep_goal.then_some(units(goal) as usize),
        });
        true
    }

    fn line_of_head(&self) -> (String, usize) {
        let rope = self.buffer.rope();
        let line = rope.char_to_line(self.selections.primary().head);
        (self.line_text(line), rope.line_to_char(line))
    }

    /// Enter on a page continues lists and quotes, and ends them on an empty item. A line of code
    /// that begins as one does is neither.
    fn enter_on_page(&mut self, area: Rect) {
        let (line, start) = self.line_of_head();
        let marks = start..start + rendered::hidden_prefix(&line);
        let intent = if hides(&self.page(area), marks) {
            rendered::enter_intent(&line)
        } else {
            Intent::Plain
        };
        let head = self.selections.primary().head;
        let at_end = head == start + line.chars().count();
        match intent {
            Intent::Continue(marker) if at_end => {
                let text = self.with_its_ends(&format!("\n{marker}"));
                self.buffer.replace(&mut self.selections, &text);
            }
            Intent::EndList(hidden) => {
                self.buffer
                    .replace_range(&mut self.selections, start, start + hidden, "");
                self.selections.set_single(Selection::cursor(start));
            }
            _ => {
                let end = self.with_its_ends("\n");
                self.buffer.replace(&mut self.selections, &end);
            }
        }
    }

    /// Keeps a page's numbered lists counting on once an edit takes an item out or puts one
    /// in, as part of that edit, so one undo takes back both. Only on a Markdown page, where
    /// the numbers are hidden and can't be fixed by hand, and not while changes are tracked.
    pub fn renumber_lists(&mut self) {
        if !self.rendered || self.tracking || self.dialect() != Dialect::Markdown {
            return;
        }
        let line = {
            let rope = self.buffer.rope();
            rope.char_to_line(self.selections.primary().head)
        };
        let text = self.buffer.text();
        let lines: Vec<&str> = text.split('\n').collect();
        // From the bottom up, so what's above keeps its place.
        for (index, digits, number) in rendered::renumbering(&lines, line).into_iter().rev() {
            let indent = lines[index].chars().count() - lines[index].trim_start().chars().count();
            let start = self.buffer.rope().line_to_char(index) + indent;
            let range = (start, start + digits);
            if !self
                .buffer
                .amend(&mut self.selections, range, &number.to_string())
            {
                return;
            }
        }
    }

    /// The selections with each caret where the page shows it. The editor's own stay as they are,
    /// for an undo to give back.
    fn places_on_page(&self, area: Rect) -> Selections {
        let rows = self.page(area);
        let mut places = self.selections.clone();
        places.move_carets(|at| rendered::snap(&rows, at));
        places.stand_whole(self.buffer.rope());
        places
    }

    /// Where the marks start that a line begins with, if `head` is right behind them and the page
    /// of these `rows` hides them. In a code block they're the code's own, and shown.
    fn marks_before(&self, rows: &[Row], head: usize) -> Option<usize> {
        let rope = self.buffer.rope();
        // The page's lines end at a line feed alone.
        let back = rope.chars_at(head).reversed();
        let start = head - back.take_while(|c| *c != '\n').count();
        let rest = rope.slice(start..).chars().take_while(|c| *c != '\n');
        let line: String = rest.collect();
        let hidden = rendered::hidden_prefix(line.trim_end_matches('\r'));
        (head == start + hidden && hides(rows, start..head)).then_some(start)
    }

    /// Deletes what's selected `from` each place, or what's next to its caret. Backspace right
    /// after the marks a line starts with, which the page hides, takes those whole: a heading or
    /// a list item becomes a paragraph.
    fn delete_on_page(&mut self, rows: &[Row], from: &Selections, forward: bool) {
        let rope = self.buffer.rope();
        let mut ranges: Vec<(usize, usize)> = (from.iter())
            .map(|s| {
                if !s.is_empty() {
                    return (s.start(), s.end());
                }
                if forward {
                    return (s.head, cellix_core::line_end::after(rope, s.head));
                }
                let marks = self.marks_before(rows, s.head);
                let from = marks.unwrap_or_else(|| cellix_core::line_end::before(rope, s.head));
                (from, s.head)
            })
            .collect();
        ranges.sort_unstable();
        let mut plans: Vec<Tracked> = Vec::new();
        for (from, to) in ranges {
            match plans.last_mut() {
                // What two of them take goes once.
                Some(last) if from < last.to => last.to = last.to.max(to),
                _ => plans.push(Tracked {
                    from,
                    to,
                    text: String::new(),
                    caret: 0,
                }),
            }
        }
        self.track(plans);
    }

    /// Tab moves between table cells, and otherwise indents.
    /// The next empty `{}` of a formula being edited, for Tab.
    fn next_slot(&self, head: usize) -> Option<usize> {
        let cache = self.page.borrow();
        let (_, end) = cache.as_ref()?.open?;
        let rope = self.buffer.rope();
        let text: Vec<char> = rope
            .slice(head..end.min(rope.len_chars()))
            .chars()
            .collect();
        let found = text.windows(2).skip(1).position(|w| w == ['{', '}'])?;
        Some(head + found + 2)
    }

    fn tab_on_page(&mut self, area: Rect) {
        let rows = self.page(area);
        let head = self.selections.primary().head;
        if let Some(slot) = self.next_slot(head) {
            self.selections.set_single(Selection::cursor(slot));
            return;
        }
        if let Some(cell) = rendered::next_cell(&rows, head) {
            self.select_cell(area, cell);
            return;
        }
        // Past the last cell comes a new row, as in a sheet.
        if self.selection_in_table(area) {
            self.edit_table(TableEdit::RowBelow);
            let rows = self.page(area);
            let head = self.selections.primary().head;
            if let Some(cell) = rendered::cell_in_row(&rows, head, 0) {
                self.select_cell(area, cell);
            }
            return;
        }
        let (line, start) = self.line_of_head();
        let marks = start..start + rendered::hidden_prefix(&line);
        // A line of code that begins as a heading or a list item does is neither.
        if hides(&rows, marks) {
            self.buffer
                .replace_range(&mut self.selections, start, start, "  ");
            self.selections.set_single(Selection::cursor(head + 2));
        } else {
            self.buffer.type_text(&mut self.selections, "    ");
        }
    }

    /// Whether the caret is in a table the page is showing.
    fn selection_in_table(&self, area: Rect) -> bool {
        let rows = self.page(area);
        let head = self.selections.primary().head;
        rendered::cell_column(&rows, head).is_some() && self.table_at_caret().is_some()
    }

    /// Lands on a cell with what it holds selected, so typing replaces it.
    fn select_cell(&mut self, area: Rect, cell: usize) {
        let rows = self.page(area);
        let (anchor, head) = rendered::cell_range(&rows, cell);
        self.selections.set_single(Selection {
            anchor,
            head,
            goal: None,
        });
    }

    /// Enter in a table: the same column one row down, with a new row past the last.
    fn next_row(&mut self, area: Rect) {
        let rows = self.page(area);
        let head = self.selections.primary().start();
        let column = rendered::cell_column(&rows, head).unwrap_or(0);
        if let Some(cell) = rendered::cell_below(&rows, head) {
            self.select_cell(area, cell);
            return;
        }
        self.edit_table(TableEdit::RowBelow);
        let rows = self.page(area);
        let head = self.selections.primary().head;
        if let Some(cell) = rendered::cell_in_row(&rows, head, column) {
            self.select_cell(area, cell);
        }
    }

    /// The source character behind the box under the pointer.
    pub fn checkbox_at(&self, area: Rect, x: f32, y: u16) -> Option<usize> {
        if !self.rendered {
            return None;
        }
        let area = self.text_area(area);
        let rows = self.page(area);
        let row = self.top + y.saturating_sub(area.y) as usize;
        let column = x - (area.x + self.page_margin(area)) as f32;
        let (at, mark) = rows.get(row)?.checkbox?;
        if column < at || column >= at + rendered::MARKER {
            return None;
        }
        Some(mark)
    }

    /// Toggles a task checkbox at a click. Returns true if there was one.
    pub fn click_checkbox(&mut self, area: Rect, x: f32, y: u16) -> bool {
        let Some(mark) = self.checkbox_at(area, x, y) else {
            return false;
        };
        let checked = self.buffer.rope().char(mark) != ' ';
        let text = if checked { " " } else { "x" };
        self.buffer
            .replace_range(&mut self.selections, mark, mark + 1, text);
        true
    }

    /// True when a click at `x` lands on the scrollbar.
    pub fn on_scrollbar(&self, area: Rect, x: u16) -> bool {
        x >= self.screen_area(area).right()
    }

    /// Scrolls so that row `y` of the scrollbar's track matches the document.
    pub fn scroll_to_row(&mut self, area: Rect, y: u16) {
        let lines = if self.rendered {
            self.page(self.text_area(area)).len()
        } else {
            self.buffer.rope().len_lines()
        };
        let row = y.saturating_sub(area.y) as usize;
        if !self.rendered {
            // The map and the bar are drawn by line; the view scrolls by row.
            let filled = self.map_filled(area, lines);
            let line = (row * lines / filled).min(lines.saturating_sub(1));
            let rows = self.code_rows(self.text_area(area).w);
            let middle = rows.row_of(line, 0).saturating_sub(area.h as usize / 2);
            self.view_rows.set(area.h);
            self.top = middle.min(self.last_top());
            return;
        }
        let filled = self.map_filled(area, lines);
        // The point clicked comes to the middle of the view.
        let middle = (row * lines / filled).saturating_sub(area.h as usize / 2);
        self.view_rows.set(area.h);
        self.top = middle.min(self.last_top());
    }

    /// Where code goes in a pane, and how wide its line numbers are, for what is drawn over
    /// the code, as merge conflicts are.
    pub fn code_layout(&self, area: Rect) -> (Rect, u16) {
        let text = self.text_area(area);
        let gutter = self.gutter_width(text.w);
        // On the screen's cells, for what's drawn over the code.
        let end = self.on_screen(text, f32::from(text.x + gutter)).round() as u16;
        (self.screen_area(area), end - text.x)
    }

    /// The screen rows a line's rows stand on in the code view, for what's drawn over them:
    /// none where it's folded away, scrolled off, or under a pinned header.
    pub fn line_rows_on_screen(&self, area: Rect, line: usize) -> Vec<u16> {
        let text = self.text_area(area);
        let rows = self.code_rows(text.w);
        let pinned = self.sticky(&rows, text).len();
        rows.rows_of(line)
            .filter_map(|row| {
                let offset = row.checked_sub(self.top)?;
                (offset >= pinned && offset < text.h as usize).then(|| text.y + offset as u16)
            })
            .collect()
    }

    /// Narrow panes keep only the digits they need: every column counts there.
    fn gutter_width(&self, pane_width: u16) -> u16 {
        let digits = self.buffer.rope().len_lines().to_string().len();
        let minimum = if pane_width < NARROW_PANE {
            2
        } else {
            GUTTER_MIN_DIGITS
        };
        // A pad, the number, the cells for a fold's chevron, and a space before the text.
        (digits.max(minimum) + 2) as u16 + Self::chevron_cells(pane_width)
    }

    /// Two cells for fold chevrons, except in a narrow pane, where every column counts and
    /// folds are left to the keys and the palette.
    fn chevron_cells(pane_width: u16) -> u16 {
        if pane_width < NARROW_PANE { 0 } else { 2 }
    }

    /// How wide the line number is drawn, right-aligned, its pad included.
    fn number_width(&self, pane_width: u16) -> usize {
        (self.gutter_width(pane_width) - 1 - Self::chevron_cells(pane_width)) as usize
    }

    fn line_len(&self, line: usize) -> usize {
        self.buffer.position(line, usize::MAX) - self.buffer.rope().line_to_char(line)
    }

    /// `text`, whose lines end in `\n`, with each ending as the file's own do.
    fn with_its_ends(&self, text: &str) -> String {
        let end = cellix_core::line_end::of(self.buffer.rope());
        cellix_core::line_end::ending(text, end)
    }

    /// What the lines from `first` to `last` end in, by the first: the file's own where they're
    /// one.
    fn ends_between(&self, first: usize, last: usize) -> &'static str {
        if first == last {
            cellix_core::line_end::of(self.buffer.rope())
        } else if self.end_of_line(first).ends_with("\r\n") {
            "\r\n"
        } else {
            "\n"
        }
    }

    /// What ends this line, whichever it is, and nothing on the last.
    fn end_of_line(&self, line: usize) -> String {
        let text = self.buffer.rope().line(line).to_string();
        text[text.trim_end_matches(['\n', '\r']).len()..].to_string()
    }

    pub fn line_text(&self, line: usize) -> String {
        let text = self.buffer.rope().line(line).to_string();
        text.trim_end_matches(['\n', '\r']).to_string()
    }

    /// Takes the server's hints, as (line, column, label), for this revision.
    pub fn set_hints(&mut self, found: Vec<(usize, usize, String)>) {
        let rope = self.buffer.rope();
        let mut hints: Vec<(usize, String)> = found
            .into_iter()
            .filter(|(line, _, _)| *line < rope.len_lines())
            .map(|(line, column, label)| (self.buffer.position(line, column), label))
            .collect();
        hints.sort_by_key(|(at, _)| *at);
        self.hints = hints;
        self.hints_for = (rope.len_chars(), self.buffer.revision());
    }

    pub fn clear_hints(&mut self) {
        self.hints.clear();
        self.hints_asked = None;
    }

    /// Moves the hints with an edit made since they came: those after it by what it added
    /// or took away, and those in text it took away go.
    pub fn carry_hints(&mut self) {
        let (length, revision) = self.hints_for;
        if revision == self.buffer.revision() {
            return;
        }
        let now = self.buffer.rope().len_chars();
        let moved = now as isize - length as isize;
        let head = self.selections.primary().head as isize;
        let pivot = head - moved;
        self.hints
            .retain(|(at, _)| moved >= 0 || (*at as isize) < head || (*at as isize) >= pivot);
        for (at, _) in &mut self.hints {
            if *at as isize >= pivot {
                *at = (*at as isize + moved).clamp(0, now as isize) as usize;
            }
        }
        self.hints_for = (now, self.buffer.revision());
    }

    /// The hints at places `from..to`.
    fn hints_in(&self, from: usize, to: usize) -> &[(usize, String)] {
        let start = self.hints.partition_point(|(at, _)| *at < from);
        let end = self.hints.partition_point(|(at, _)| *at < to);
        &self.hints[start..end.max(start)]
    }

    fn hints_width(&self, from: usize, to: usize) -> usize {
        self.hints_in(from, to)
            .iter()
            .map(|(_, label)| self.hint_cells(label).2)
            .sum()
    }

    /// How a hint sits in the line: where its chip starts, how wide the chip is, and the
    /// cells it takes in all. On cells a letter or a space of padding is a cell. With pixels
    /// the chip is as wide as its smaller text needs, so the letters keep their own spacing,
    /// and padding is a sliver beside it rather than a whole cell.
    fn hint_cells(&self, label: &str) -> (f32, f32, usize) {
        const PADDING: f32 = 0.3;
        let lead = label.chars().take_while(|c| *c == ' ').count();
        let body = label.trim();
        let trail = label.chars().count() - lead - body.chars().count();
        if self.measure.in_cells() || body.is_empty() {
            let letters = body.chars().count();
            return (lead as f32, letters as f32, lead + letters + trail);
        }
        let before = PADDING * lead.min(1) as f32;
        let after = PADDING * trail.min(1) as f32;
        let chip = self.measure.width(body, Self::HINT_FONT) + 0.8;
        let total = (before + chip + after).ceil();
        // What rounding up leaves goes to the chip, so the code after it stays close.
        (before, total - before - after, total as usize)
    }

    const HINT_FONT: cellix_render::Font = cellix_render::Font {
        mono: true,
        bold: false,
        italic: false,
        size: 85,
    };

    /// Display column of a char position, counting the hints before it on its line.
    fn column_of(&self, at: usize) -> usize {
        let rope = self.buffer.rope();
        let line = rope.char_to_line(at);
        let start = rope.line_to_char(line);
        if at - start > 4096 && self.simple_line(line) {
            return at - start;
        }
        let mut column = 0;
        for c in rope.slice(start..at).chars() {
            column += display_width(c, column, self.indentation.size);
        }
        column + self.hints_width(start, at)
    }

    /// Char position at a screen cell inside `area`, clamped to the text.
    pub fn position_at(&self, area: Rect, fine_x: f32, y: u16) -> usize {
        let x = fine_x as u16;
        let area = self.text_area(area);
        if self.rendered {
            let rows = self.page(area);
            let row = self.top + y.saturating_sub(area.y) as usize;
            let from = |index: usize| f32::from(self.row_edges(area, index).0);
            let column = (fine_x - (area.x + self.page_margin(area)) as f32).max(0.0);
            let row = row.min(rows.len().saturating_sub(1));
            // A tall heading's lower half is the spacer under it, and still the heading.
            let above = row
                .checked_sub(1)
                .and_then(|r| rows.get(r))
                .filter(|r| r.tall);
            // So is any part of a picture, which opens it wherever it's clicked.
            let picture = (!rows[row].stop)
                .then(|| {
                    rows[..=row]
                        .iter()
                        .rev()
                        .find(|r| r.stop || r.figure.is_some())
                })
                .flatten()
                .filter(|r| r.figure.is_some());
            let Some(special) = above.or(picture) else {
                // A row of a table is asked with the rows around it: under a cell whose
                // text has ended, the place is that text's end.
                let stop = (row..rows.len()).find(|index| rows[*index].stop);
                return stop.map_or(self.buffer.rope().len_chars(), |index| {
                    // Under the pointer is what the row shows there, from its own left edge,
                    // moved sideways or not.
                    let column = (fine_x - from(index)).max(0.0) + self.row_shift(area, index);
                    rendered::position_in(&rows, index, column)
                });
            };
            return special.position_at(column);
        }
        let rows = self.code_rows(area.w);
        let index = (self.top + (y.saturating_sub(area.y)) as usize).min(rows.len() - 1);
        let row = rows.get(index).expect("a row in range");
        // Zoomed, the column under the pointer is one of code's own.
        let x = if self.code_scale() == 1.0 {
            x
        } else {
            self.in_columns(area, fine_x).max(0.0) as u16
        };
        let target = self.left() + x.saturating_sub(area.x + self.gutter_width(area.w)) as usize;
        self.row_char_at(row, target)
    }

    /// A folded region's ⋯ after its header's text, then the bracket it took in.
    fn draw_fold_chip(
        &self,
        grid: &mut Grid,
        (x, y): (u16, u16),
        right: u16,
        line: usize,
        (text_style, theme): (cellix_render::Style, &Theme),
    ) {
        if x + 3 > right {
            return;
        }
        let chip = cellix_render::Style {
            fg: theme.text.fg,
            bg: theme.fold_chip(),
            painted: !self.measure.in_cells(),
            ..text_style
        };
        grid.put_str(x, y, " ⋯ ", chip, right);
        if !self.measure.in_cells() {
            // One rounded shape, clear of the braces either side, lighter than both the
            // line and the caret's line.
            let pill = Bounds::cells(x as f32 + 0.2, y as f32 + 0.14, 2.6, 0.72);
            grid.panel(pill, 22, Some(theme.fold_chip()), None);
            grid.centred_text(x as f32 + 1.5, y as f32, "⋯", theme.text.fg, 100);
            // Under paint the cells stay the line's colour, so only the pill shows.
            grid.set_style(Rect::new(x, y, 3, 1), |style| cellix_render::Style {
                bg: text_style.bg,
                ..style
            });
        }
        let rope = self.buffer.rope();
        let range = self.hidden().into_iter().find(|r| r.start == line);
        let Some(range) = range else {
            return;
        };
        let Some(closer) = fold::closer(rope, range) else {
            return;
        };
        grid.put_str(x + 3, y, &closer, text_style, right);
        // Its brackets keep their pair's colour, as they would unfolded.
        if self.bracket_pairs {
            let found = self.pairs_found();
            let start = rope.line_to_char(range.end);
            let indent = self
                .line_text(range.end)
                .chars()
                .take_while(|c| c.is_whitespace())
                .count();
            let colours = theme.brackets();
            for bracket in brackets::between(
                &found,
                start + indent,
                start + indent + closer.chars().count(),
            ) {
                let fg = match bracket.partner {
                    Some(_) => colours[bracket.depth % colours.len()],
                    None => theme.error,
                };
                let at = x + 3 + (bracket.at - start - indent) as u16;
                if at < right {
                    grid.set_style(Rect::new(at, y, 1, 1), |style| cellix_render::Style {
                        fg,
                        ..style
                    });
                }
            }
        }
    }

    /// The line, counting from one, whose comment mark (◆) is at column `x`, row `y`, where
    /// `lines` are those with one: in code the gutter's first column, on a page the margin's
    /// column it's drawn in.
    pub fn comment_mark_at(&self, full: Rect, x: u16, y: u16, lines: &[usize]) -> Option<usize> {
        let area = self.text_area(full);
        let offset = y.checked_sub(area.y)? as usize;
        if y >= area.bottom() {
            return None;
        }
        let line = if self.rendered {
            // Beside a widened table or block of code, its margin is out with its edge.
            let (left, _) = self.row_edges(area, self.top + offset);
            if x != (left + 1).saturating_sub(PAGE_MARGIN) {
                return None;
            }
            self.page(area).get(self.top + offset)?.line
        } else {
            let rows = self.code_rows(area.w);
            // A header pinned over the top rows has no mark there.
            if x != area.x || offset < self.sticky(&rows, area).len() {
                return None;
            }
            rows.get(self.top + offset)?.line
        };
        lines.contains(&(line + 1)).then_some(line + 1)
    }

    /// Where a click in the gutter or on a fold's chip opens or closes a fold. True when it
    /// did.
    pub fn click_fold(&mut self, area: Rect, x: f32, y: u16) -> bool {
        let Some(line) = self.fold_spot(area, x, y) else {
            return false;
        };
        let text = self.text_area(area);
        let pinned = self.sticky(&self.code_rows(text.w), text);
        let outside = pinned.iter().position(|l| *l == line);
        self.toggle_fold(line);
        if let Some(outside) = outside {
            // A pinned header folds where it stands, so the view goes back up to it.
            let row = self.code_rows(text.w).row_of(line, 0);
            self.view_rows.set(text.h);
            self.top = row.saturating_sub(outside).min(self.last_top());
        }
        true
    }

    /// The header line of the fold a click at this place would open or close: a chevron in
    /// the gutter, or a folded region's chip.
    pub fn fold_spot(&self, area: Rect, x: f32, y: u16) -> Option<usize> {
        if self.rendered {
            return None;
        }
        let text = self.text_area(area);
        let gutter = self.gutter_width(text.w);
        let rows = self.code_rows(text.w);
        let offset = y.checked_sub(text.y)? as usize;
        let cell = self.in_columns(text, x).max(0.0) as u16;
        let cells = Self::chevron_cells(text.w);
        let first = text.x + gutter - 1 - cells;
        let chevrons = first..first + cells;
        // Over a pinned header only its chevron folds; the rest of it jumps there.
        if let Some(line) = self.sticky(&rows, text).get(offset) {
            return chevrons.contains(&cell).then_some(*line);
        }
        let row = rows.get(self.top + offset)?;
        let folded = self.fold_at(row.line)?;
        if chevrons.contains(&cell) && row.first() {
            return Some(row.line);
        }
        let last = rows.rows_of(row.line).last().and_then(|r| rows.get(r));
        if !folded || last != Some(row) {
            return None;
        }
        let start = self.buffer.rope().line_to_char(row.line);
        let line_end = start + self.line_len(row.line);
        let column = self.row_column(row, line_end).checked_sub(self.left())?;
        let chip = text.x as usize + gutter as usize + column;
        (chip..chip + 3)
            .contains(&(cell as usize))
            .then_some(row.line)
    }

    /// Chevrons beside every region that can fold, while the pointer is over the gutter.
    fn draw_fold_chevrons(&self, grid: &mut Grid, area: Rect, hover: (u16, u16), theme: &Theme) {
        let text = self.text_area(area);
        let gutter = self.gutter_width(text.w);
        if hover.0 >= text.x + gutter || hover.0 < text.x {
            return;
        }
        if Self::chevron_cells(text.w) == 0 {
            return;
        }
        let rows = self.code_rows(text.w);
        let current = self
            .buffer
            .rope()
            .char_to_line(self.selections.primary().head);
        let pinned = self.sticky(&rows, text);
        for offset in 0..text.h {
            // Pinned headers fold too, as VS Code's do.
            let line = match pinned.get(offset as usize) {
                Some(line) => *line,
                None => match rows.get(self.top + offset as usize) {
                    Some(row) if row.first() => row.line,
                    Some(_) => continue,
                    None => break,
                },
            };
            let Some(folded) = self.fold_at(line) else {
                continue;
            };
            let y = text.y + offset;
            let bg = if line == current && (offset as usize) >= pinned.len() {
                theme.line
            } else {
                theme.text.bg
            };
            let style = cellix_render::Style { bg, ..theme.gutter };
            let icon = if folded {
                Icon::ChevronRight
            } else {
                Icon::ChevronDown
            };
            self.draw_chevron(grid, (text.x + gutter, y), icon, (style, theme));
        }
    }

    /// A fold's chevron, in its own lane between the line number and the code, drawn in the
    /// text's colour so it doesn't read as part of the number.
    fn draw_chevron(
        &self,
        grid: &mut Grid,
        (code, y): (u16, u16),
        icon: Icon,
        (style, theme): (cellix_render::Style, &Theme),
    ) {
        let fallback = if icon == Icon::ChevronRight {
            "›"
        } else {
            "⌄"
        };
        let style = cellix_render::Style {
            fg: theme.text.fg,
            ..style
        };
        let x = (code - 3) as f32 + if self.measure.in_cells() { 0.0 } else { 0.3 };
        grid.glyph(x, y, icon, theme.text.fg, fallback, style);
    }

    /// The header lines of the scopes the view has scrolled into, outermost first, that stay
    /// pinned over the top rows. The line they're worked out for is the first one under them.
    fn sticky(&self, rows: &Rows, area: Rect) -> Vec<usize> {
        let most = self.sticky_lines.min(area.h as usize / 3);
        if most == 0 || self.top == 0 || self.rendered {
            return Vec::new();
        }
        // A scope's closing bracket isn't inside it here: with only the `}` left in view,
        // pinning its header above it would say nothing, and VS Code doesn't.
        let mut ranges: Vec<fold::Range> = self
            .fold_ranges()
            .iter()
            .map(|&r| match fold::closer(self.buffer.rope(), r) {
                Some(_) => fold::Range {
                    end: r.end - 1,
                    ..r
                },
                None => r,
            })
            .collect();
        ranges.sort_by_key(|r| (r.start, std::cmp::Reverse(r.end)));
        // Outermost first, each pinned at the next slot while its header has scrolled up past
        // that slot and its body still shows below it.
        let mut found: Vec<fold::Range> = Vec::new();
        for range in &ranges {
            if found.len() == most {
                break;
            }
            if found.last().is_some_and(|outer| range.end > outer.end) {
                continue;
            }
            let slot = self.top + found.len();
            if rows.row_of(range.start, 0) < slot && rows.row_of(range.end, usize::MAX) > slot {
                found.push(*range);
            }
        }
        // A scope left out because its last line would be under its own header is in view
        // without it once it's left out: that line is the first under the headers. A scope's
        // header stays while any line of it is first under them, so it's pinned after all,
        // and what's first is looked at again. Without this, `match`'s last arm showed under
        // the `while` over it with the `match` itself nowhere (0.11.0's release check, 112).
        // A line of only closing brackets closes the scope inside, and says nothing of this
        // one, as above.
        while found.len() < most {
            let first = self.top + found.len();
            let line = rows.get(first).map(|row| row.line);
            let rope = self.buffer.rope();
            let closing = line
                .filter(|line| *line < rope.len_lines())
                .is_some_and(|line| fold::is_closer(&rope.line(line).to_string()));
            if closing {
                break;
            }
            let inner = |range: &&fold::Range| {
                found
                    .last()
                    .is_none_or(|outer| range.start > outer.start && range.end <= outer.end)
            };
            let holds = ranges.iter().filter(inner).find(|range| {
                rows.row_of(range.start, 0) < first && rows.row_of(range.end, usize::MAX) >= first
            });
            match holds {
                Some(range) => found.push(*range),
                None => break,
            }
        }
        found.into_iter().map(|r| r.start).collect()
    }

    /// The line a pinned header at row `y` jumps to, when one is there.
    pub fn sticky_at(&self, area: Rect, y: u16) -> Option<usize> {
        if self.rendered {
            return None;
        }
        let text = self.text_area(area);
        let rows = self.code_rows(text.w);
        let pinned = self.sticky(&rows, text);
        pinned.get(y.checked_sub(text.y)? as usize).copied()
    }

    /// Brings a pinned header's line up under the headers outside it, with the caret at its
    /// first word, so its scope shows from the start.
    pub fn jump_to_sticky(&mut self, area: Rect, line: usize) {
        let text = self.text_area(area);
        let rows = self.code_rows(text.w);
        let outside = self
            .sticky(&rows, text)
            .iter()
            .position(|l| *l == line)
            .unwrap_or(0);
        let indent = self
            .line_text(line)
            .chars()
            .take_while(|c| c.is_whitespace())
            .count();
        let at = self.buffer.rope().line_to_char(line) + indent;
        self.selections.set_single(Selection::cursor(at));
        self.top = rows.row_of(line, 0).saturating_sub(outside);
        self.view_rows.set(text.h);
        self.top = self.top.min(self.last_top());
        self.reveal(area);
    }

    /// The pinned headers over the top rows: each line's number and text in its colours, and
    /// a soft shadow under them on pixels, a line under them on cells.
    fn draw_sticky(
        &self,
        grid: &mut Grid,
        area: Rect,
        (gutter, rows): (u16, &Rows),
        theme: &Theme,
    ) {
        let pinned = self.sticky(rows, area);
        if pinned.is_empty() {
            return;
        }
        let rope = self.buffer.rope();
        let found = self.bracket_pairs.then(|| self.pairs_found());
        let spans = self.spans.borrow();
        let spans = spans
            .as_ref()
            .filter(|(r, _)| *r == self.buffer.revision())
            .map(|(_, s)| s.as_slice());
        for (n, line) in pinned.iter().enumerate() {
            let y = area.y + n as u16;
            grid.fill(Rect::new(area.x, y, area.w, 1), theme.text);
            let number = format!("{:>w$}", line + 1, w = self.number_width(area.w));
            grid.put_str(area.x, y, &number, theme.gutter, area.x + gutter);
            let row = CodeRow {
                line: *line,
                start: 0,
                end: usize::MAX,
                indent: 0,
            };
            let start = rope.line_to_char(*line);
            let mut text = String::new();
            let mut column = 0;
            for c in self.line_text(*line).chars() {
                let width = display_width(c, column, self.indentation.size);
                if column + width > self.left() {
                    if c == '\t' {
                        text.extend(std::iter::repeat_n(' ', width));
                    } else {
                        text.push(c);
                    }
                }
                column += width;
            }
            grid.put_str(area.x + gutter, y, &text, theme.text, area.right());
            let colour = |grid: &mut Grid, from: usize, to: usize, fg: Rgb| {
                let x_from = self.row_column(row, from).saturating_sub(self.left());
                let x_to = self.row_column(row, to).saturating_sub(self.left());
                let x = (area.x + gutter).saturating_add(x_from as u16);
                let w = (x_to.saturating_sub(x_from) as u16).min(area.right().saturating_sub(x));
                grid.set_style(Rect::new(x, y, w, 1), |style| cellix_render::Style {
                    fg,
                    ..style
                });
            };
            let end = start + self.line_text(*line).chars().count();
            if let Some(spans) = spans {
                let (from, to) = (rope.char_to_byte(start), rope.char_to_byte(end));
                let first = spans.partition_point(|s| s.end <= from);
                for span in spans[first..].iter().take_while(|s| s.start < to) {
                    let a = rope.byte_to_char(span.start.max(from));
                    let b = rope.byte_to_char(span.end.min(to));
                    colour(grid, a, b, theme.token(span.token));
                }
            }
            if let Some(found) = &found {
                let colours = theme.brackets();
                for bracket in brackets::between(found, start, end) {
                    let fg = if bracket.partner.is_some() {
                        colours[bracket.depth % colours.len()]
                    } else {
                        theme.error
                    };
                    colour(grid, bracket.at, bracket.at + 1, fg);
                }
            }
        }
        let last = area.y + pinned.len() as u16 - 1;
        if grid.cursor.is_some_and(|(_, y)| y <= last) {
            grid.cursor = None;
        }
        if self.measure.in_cells() {
            grid.set_style(Rect::new(area.x, last, area.w, 1), |style| {
                cellix_render::Style {
                    underline: true,
                    ..style
                }
            });
        } else {
            // A shadow fading down from under the last pinned line.
            // About 4 px, so it ends above the next row's glyphs. Light themes take less, so
            // it stays a shadow and not the heaviest line there.
            let below = (last + 1) as f32;
            let alphas = if theme.is_light() {
                [34, 18, 8]
            } else {
                [70, 40, 18]
            };
            for (n, alpha) in alphas.into_iter().enumerate() {
                let band =
                    Bounds::cells(area.x as f32, below + n as f32 * 0.04, area.w as f32, 0.04);
                grid.wash(band, 0, (Rgb(0, 0, 0), alpha), None);
            }
            // On graphite's dark sheet a shadow hardly shows (1.05 to 1), so a hairline, as
            // between any two regions, says where the pinned lines end.
            if !theme.is_light() {
                let line = Bounds::cells(area.x as f32, below, area.w as f32, 0.0);
                grid.hairline(line, theme.border);
            }
        }
    }

    /// How far the code is scrolled sideways: never while it wraps.
    fn left(&self) -> usize {
        if self.wrap { 0 } else { self.left }
    }

    /// The rows the code shows in a text area `width` wide: a line each, unless lines wrap
    /// or fold.
    fn code_rows(&self, width: u16) -> Rc<Rows> {
        let room = width.saturating_sub(self.gutter_width(width)) as usize;
        // One column stays free for the caret after a full row.
        let wrap = (self.wrap && width > 0).then(|| room.saturating_sub(1).max(8));
        let key = (self.buffer.revision(), wrap, self.folds_stamp());
        if let Some((cached, rows)) = self.rows.borrow().as_ref()
            && *cached == key
        {
            return rows.clone();
        }
        let hidden = self.hidden();
        let rows = Rc::new(Rows::lay_out(
            self.buffer.rope(),
            &hidden,
            wrap,
            self.indentation.size,
        ));
        *self.rows.borrow_mut() = Some((key, rows.clone()));
        rows
    }

    /// The rows as last drawn, for what has no area to hand.
    fn shown_rows(&self) -> Rc<Rows> {
        self.code_rows(self.view_width.get())
    }

    /// Whether anything is folded away, for Unfold to open.
    pub fn any_folded(&self) -> bool {
        !self.hidden().is_empty()
    }

    /// Lines folded away, as regions in order.
    fn hidden(&self) -> Vec<fold::Range> {
        self.follow_folds();
        let folded = self.folded.borrow();
        if folded.headers.is_empty() {
            return Vec::new();
        }
        let ranges = self.fold_ranges();
        let mut hidden: Vec<fold::Range> = folded
            .headers
            .iter()
            .filter_map(|(line, _)| {
                ranges
                    .iter()
                    .filter(|r| r.start == *line)
                    .max_by_key(|r| r.end)
                    .copied()
            })
            .collect();
        hidden.sort();
        hidden
    }

    /// Where the code can fold: the server's regions once it has said, else the indent's.
    pub fn fold_ranges(&self) -> Rc<Vec<fold::Range>> {
        if self.rendered {
            return Rc::default();
        }
        self.code_folds()
    }

    /// Those of its code, whether or not it's shown as a page here.
    fn code_folds(&self) -> Rc<Vec<fold::Range>> {
        let answers = self
            .server_folds
            .as_ref()
            .map_or(0, |(answers, _)| *answers);
        let key = (self.buffer.revision(), answers);
        if let Some((cached, ranges)) = self.fold_ranges.borrow().as_ref()
            && *cached == key
        {
            return ranges.clone();
        }
        let rope = self.buffer.rope();
        let ranges = match &self.server_folds {
            _ if rope.len_bytes() > brackets::MAX_BYTES => Vec::new(),
            Some((_, server)) if !server.is_empty() => fold::from_server(rope, server),
            _ => fold::by_indent(rope, self.indentation.size),
        };
        let ranges = Rc::new(ranges);
        *self.fold_ranges.borrow_mut() = Some((key, ranges.clone()));
        ranges
    }

    /// Where its code folds, as a state window is sent it.
    pub fn wire_folds(&self) -> Rc<[cellix_wire::state::Fold]> {
        let ranges = self.code_folds();
        if let Some((from, folds)) = self.wire_folds.borrow().as_ref()
            && Rc::ptr_eq(from, &ranges)
        {
            return folds.clone();
        }
        let folds = ranges.iter().map(|range| {
            let mut hasher = std::hash::DefaultHasher::new();
            std::hash::Hash::hash(&self.line_text(range.start), &mut hasher);
            cellix_wire::state::Fold {
                start: range.start as u32,
                end: range.end as u32,
                closed: fold::closer(self.buffer.rope(), *range).is_some(),
                key: std::hash::Hasher::finish(&hasher) as u32,
            }
        });
        let folds: Rc<[_]> = folds.collect();
        *self.wire_folds.borrow_mut() = Some((ranges, folds.clone()));
        folds
    }

    /// Takes the language server's regions, in place of the indent's.
    pub fn set_server_folds(&mut self, ranges: Vec<(usize, usize)>) {
        let answers = self
            .server_folds
            .as_ref()
            .map_or(0, |(answers, _)| *answers);
        self.server_folds = Some((answers + 1, ranges));
    }

    /// Keeps each fold on its header line after an edit: where the line moved to, found by
    /// its text near where it was, or gone with it.
    fn follow_folds(&self) {
        let rope = self.buffer.rope();
        let revision = self.buffer.revision();
        let mut folded = self.folded.borrow_mut();
        if folded.revision == revision {
            return;
        }
        let lines = rope.len_lines();
        let moved = lines as isize - folded.lines as isize;
        let reach = moved.unsigned_abs() + 2;
        let text_of = |line: usize| (line < lines).then(|| self.line_text(line));
        let headers = std::mem::take(&mut folded.headers)
            .into_iter()
            .filter_map(|(line, text)| {
                // Where it was, where the change in length puts it, then nearer first.
                let shifted = line.saturating_add_signed(moved);
                let around = (1..=reach)
                    .flat_map(|d| [shifted.checked_sub(d), Some(shifted + d)])
                    .flatten();
                let found = [line, shifted]
                    .into_iter()
                    .chain(around)
                    .find(|l| text_of(*l).as_deref() == Some(text.as_str()));
                found.map(|l| (l, text))
            })
            .collect();
        *folded = Folded {
            revision,
            lines,
            headers,
        };
    }

    /// Whether a line heads a region that can fold, and whether it's folded.
    fn fold_at(&self, line: usize) -> Option<bool> {
        let ranges = self.fold_ranges();
        ranges.iter().any(|r| r.start == line).then(|| {
            self.follow_folds();
            self.folded.borrow().headers.iter().any(|(l, _)| *l == line)
        })
    }

    /// Folds the region headed by `line`, or opens it.
    pub fn toggle_fold(&mut self, line: usize) {
        match self.fold_at(line) {
            Some(true) => self.unfold_lines(|start, _| start == line),
            Some(false) => self.fold_lines(&[line]),
            None => {}
        }
    }

    fn fold_lines(&mut self, lines: &[usize]) {
        self.follow_folds();
        {
            let mut folded = self.folded.borrow_mut();
            for line in lines {
                if !folded.headers.iter().any(|(l, _)| l == line) {
                    folded.headers.push((*line, self.line_text(*line)));
                }
            }
        }
        // A caret inside goes to the end of the line the fold stands on.
        let rope = self.buffer.rope();
        let hidden = self.hidden();
        let moved: Vec<Selection> = self
            .selections
            .iter()
            .map(|s| {
                let line = rope.char_to_line(s.head);
                match hidden.iter().find(|r| r.start < line && line <= r.end) {
                    Some(r) => Selection::cursor(
                        rope.line_to_char(r.start) + self.line_text(r.start).chars().count(),
                    ),
                    None => *s,
                }
            })
            .collect();
        self.selections.replace_all(moved);
    }

    /// Opens every fold whose region, as (header, last line), passes `which`.
    fn unfold_lines(&mut self, which: impl Fn(usize, usize) -> bool) {
        let hidden = self.hidden();
        let open: Vec<usize> = hidden
            .iter()
            .filter(|r| which(r.start, r.end))
            .map(|r| r.start)
            .collect();
        self.folded
            .borrow_mut()
            .headers
            .retain(|(line, _)| !open.contains(line));
    }

    /// Opens any fold a caret has landed inside, as after a search or a jump.
    fn open_folds_at_carets(&mut self) {
        if self.folded.borrow().headers.is_empty() {
            return;
        }
        let rope = self.buffer.rope();
        let lines: Vec<usize> = self
            .selections
            .iter()
            .flat_map(|s| [s.head, s.anchor])
            .map(|at| rope.char_to_line(at.min(rope.len_chars())))
            .collect();
        loop {
            let before = self.folded.borrow().headers.len();
            self.unfold_lines(|start, end| lines.iter().any(|l| start < *l && *l <= end));
            if self.folded.borrow().headers.len() == before {
                break;
            }
        }
    }

    /// The fold commands: the region at the caret, or all of them.
    fn run_fold(&mut self, command: Command) {
        let rope = self.buffer.rope();
        let line = rope.char_to_line(self.selections.primary().head);
        let ranges = self.fold_ranges();
        match command {
            Command::Fold => {
                self.follow_folds();
                let folded: Vec<usize> = self
                    .folded
                    .borrow()
                    .headers
                    .iter()
                    .map(|(l, _)| *l)
                    .collect();
                // The region this line heads, or else the innermost one around it.
                let open = |r: &&fold::Range| !folded.contains(&r.start);
                let heads = ranges.iter().filter(|r| r.start == line).find(open);
                let around = ranges
                    .iter()
                    .filter(|r| r.start < line && line <= r.end)
                    .filter(open)
                    .max_by_key(|r| r.start);
                if let Some(range) = heads.or(around) {
                    self.fold_lines(&[range.start]);
                }
            }
            Command::Unfold => {
                let heads = self.hidden().iter().any(|r| r.start == line);
                if heads {
                    self.unfold_lines(|start, _| start == line);
                } else {
                    self.unfold_lines(|start, end| start < line && line <= end);
                }
            }
            Command::FoldAll => {
                let all: Vec<usize> = ranges.iter().map(|r| r.start).collect();
                self.fold_lines(&all);
            }
            Command::UnfoldAll => self.folded.borrow_mut().headers.clear(),
            _ => {}
        }
    }

    /// A stamp of the folds and where the code can fold, so rows are laid out again when
    /// either changes.
    fn folds_stamp(&self) -> u64 {
        self.follow_folds();
        let folded = self.folded.borrow();
        if folded.headers.is_empty() {
            return 0;
        }
        let answers = self
            .server_folds
            .as_ref()
            .map_or(0, |(answers, _)| *answers as u64);
        folded.headers.iter().fold(answers, |key, (line, _)| {
            key.wrapping_mul(31).wrapping_add(*line as u64 + 1)
        })
    }

    /// The column a row shows the char at `at` in, counting a wrapped row's indent.
    fn row_column(&self, row: CodeRow, at: usize) -> usize {
        let start = self.buffer.rope().line_to_char(row.line);
        let base = if row.first() {
            0
        } else {
            self.column_of(start + row.start)
        };
        row.indent as usize + self.column_of(at).saturating_sub(base)
    }

    /// The char a row shows at column `target`, or its last place when the row is shorter.
    fn row_char_at(&self, row: CodeRow, target: usize) -> usize {
        let start = self.buffer.rope().line_to_char(row.line);
        let text = self.buffer.rope().line(row.line);
        let end = row.end.min(self.line_len(row.line));
        if target > 4096 && row.end == usize::MAX && self.simple_line(row.line) {
            return start + target.min(end);
        }
        let from = row.start.min(end);
        let mut column = if row.first() {
            0
        } else {
            self.column_of(start + from)
        };
        let target = target
            .saturating_sub(row.indent as usize)
            .saturating_add(column);
        let mut hinted = 0;
        for (i, c) in text.slice(from..end).chars().enumerate() {
            // A click on a hint lands beside it, where its place is.
            let at = start + from + i;
            let hint = self.hints_width(at, at + 1);
            if column + hinted + hint > target {
                return at;
            }
            hinted += hint;
            let width = display_width(c, column, self.indentation.size);
            if column + hinted + width > target {
                return start + from + i;
            }
            column += width;
        }
        // A wrapped row ends before the char the next row starts with.
        if row.end != usize::MAX && end > from {
            start + end - 1
        } else {
            start + end
        }
    }

    /// The row the char at `at` is drawn on, and its column there.
    fn place_of(&self, rows: &Rows, at: usize) -> (usize, usize) {
        let rope = self.buffer.rope();
        let line = rope.char_to_line(at);
        let index = rows.row_of(line, at - rope.line_to_char(line));
        match rows.get(index) {
            Some(row) if row.line == line => (index, self.row_column(row, at)),
            _ => (index, 0),
        }
    }

    /// The pieces of chars `from..to`, all on one line, as they're drawn: a row in view and
    /// the columns there, from the text's left edge.
    fn pieces(&self, area: Rect, rows: &Rows, from: usize, to: usize) -> Vec<(u16, usize, usize)> {
        let rope = self.buffer.rope();
        let line = rope.char_to_line(from);
        let start = rope.line_to_char(line);
        let len = self.line_len(line);
        let left = self.left();
        let mut out = Vec::new();
        for index in rows.rows_of(line) {
            if index < self.top || index >= self.top + area.h as usize {
                continue;
            }
            let row = rows.get(index).expect("a row of the line");
            let (a, b) = (start + row.start, start + row.end.min(len));
            let (f, t) = (from.max(a), to.min(b));
            if f > t {
                continue;
            }
            let x_from = self.row_column(row, f).saturating_sub(left);
            let x_to = self.row_column(row, t).saturating_sub(left);
            out.push((area.y + (index - self.top) as u16, x_from, x_to));
        }
        out
    }

    /// The first line shown and the line after the last, with `rows` rows of code in view.
    pub fn shown_lines(&self, rows: usize) -> (usize, usize) {
        let laid = self.shown_rows();
        let line = |row: usize| laid.get(row).map(|r| r.line);
        let first = line(self.top).unwrap_or(0);
        let after = line(self.top + rows).unwrap_or_else(|| self.buffer.rope().len_lines());
        (first, after)
    }

    pub fn top(&self) -> usize {
        self.top
    }

    /// Where the view is scrolled to, to put it back later.
    pub fn view(&self) -> (usize, usize) {
        (self.top, self.left)
    }

    pub fn set_view(&mut self, (top, left): (usize, usize)) {
        self.top = top;
        self.left = left;
    }

    /// Shows the primary cursor, in the middle of the pane if it was out of view, as Go to
    /// Symbol does in VS Code.
    pub fn reveal_centred(&mut self, area: Rect) {
        if !self.rendered {
            // `top` counts rows as shown, which folds and wrapping make other than lines.
            self.open_folds_at_carets();
            let text = self.text_area(area);
            let rows = text.h.max(1) as usize;
            let head = self.selections.primary().head;
            let (row, _) = self.place_of(&self.code_rows(text.w), head);
            if row < self.top || row >= self.top + rows {
                self.top = row.saturating_sub(rows / 2).min(self.last_top());
            }
        }
        self.reveal(area);
    }

    /// The lines or page rows there are to scroll through.
    fn scroll_length(&self) -> usize {
        // A cached page is close enough to bound the scroll; draw corrects any slack.
        let rows = self.page.borrow().as_ref().map(|page| page.rows.len());
        rows.filter(|_| self.rendered)
            .unwrap_or_else(|| self.shown_rows().len())
    }

    /// The furthest down the view goes. A page goes on past its end, as VS Code's editor
    /// does, until its last row is a third of the way down, so its last block can always be
    /// brought clear of the status bar; code goes a row past its end, so its last line never
    /// sits on the status bar.
    fn last_top(&self) -> usize {
        let rows = self.view_rows.get().max(1) as usize;
        let length = self.scroll_length();
        // A page that fits has nothing to clear.
        let past = if self.rendered && length > rows {
            rows - rows / 3
        } else {
            usize::from(!self.rendered)
        };
        (length + past).saturating_sub(rows)
    }

    pub fn scroll_by(&mut self, delta: isize) {
        let last = self.last_top() as isize;
        self.top = (self.top as isize + delta).clamp(0, last) as usize;
    }

    /// What moves when the wheel does: the text, without the minimap beside it or the left
    /// column, where the sheet's rounded corners are.
    pub fn scroll_region(&self, area: Rect) -> Rect {
        let text = self.text_area(area);
        // Pinned headers stay where they are while the rows under them move.
        let pinned = if self.rendered {
            0
        } else {
            self.sticky(&self.code_rows(text.w), text).len() as u16
        };
        let screen = self.screen_area(area);
        Rect::new(
            screen.x + 1,
            text.y + pinned,
            screen.w.saturating_sub(1),
            text.h - pinned,
        )
    }

    /// Scrolls up, a row at a time, until `row` is under the headers pinned over the top
    /// rather than behind them, as VS Code reveals a line: Go to Line, a search's result, a
    /// problem or a symbol landed under `impl` and `while` with the line itself out of sight.
    /// How many are pinned changes with where the view starts, so it's looked at each row.
    fn clear_of_sticky(&mut self, rows: &Rows, area: Rect, row: usize) {
        // As many rows as headers could ever be pinned, and a few more: each row up either
        // shows the line or pins one more header over it.
        for _ in 0..12 {
            let pinned = self.sticky(rows, area).len();
            if self.top == 0 || row >= self.top + pinned {
                return;
            }
            self.top -= 1;
        }
    }

    /// Scrolls just enough to show the primary cursor.
    pub fn reveal(&mut self, area: Rect) {
        let area = self.text_area(area);
        if self.rendered {
            let (row, x) = rendered::locate(&self.page(area), self.selections.primary().head);
            let height = area.h.max(1) as usize;
            if row < self.top {
                self.top = row;
            } else if row >= self.top + height {
                self.top = row + 1 - height;
            }
            // In a table or code wider than the pane, sideways as far as shows the caret and
            // no further.
            if let Some((block, most)) = self.wide_block(area, row) {
                let (from, to) = self.row_edges(area, row);
                let room = (f32::from(to - from) - 3.0).max(1.0);
                let left = self
                    .sideways
                    .get(&block)
                    .map_or(0, |left| (*left).min(most));
                let to = if x < left as f32 + 1.0 {
                    (x - 1.0).floor().max(0.0) as usize
                } else if x > left as f32 + room {
                    ((x - room).ceil() as usize).min(most)
                } else {
                    left
                };
                self.set_sideways(block, to);
            }
            self.left = 0;
            return;
        }
        self.open_folds_at_carets();
        let head = self.selections.primary().head;
        let laid = self.code_rows(area.w);
        let (line, _) = self.place_of(&laid, head);
        let rows = area.h.max(1) as usize;
        if line < self.top {
            self.top = line;
        } else if line >= self.top + rows {
            self.top = line + 1 - rows;
        }
        self.clear_of_sticky(&laid, area, line);
        if self.wrap {
            self.left = 0;
            return;
        }
        let column = self.column_of(head);
        let cols = area.w.saturating_sub(self.gutter_width(area.w)).max(1) as usize;
        if column < self.left {
            self.left = column;
        } else if column >= self.left + cols {
            self.left = column + 1 - cols;
        }
    }

    pub fn run(&mut self, command: Command, area: Rect) {
        if self.run_view(command, area) {
            return;
        }
        // Not what the next match is looked for by, which was found as it is.
        if !matches!(
            command,
            Command::SelectNextMatch | Command::SelectAllMatches
        ) {
            self.stand_whole();
        }
        let page = area.h.max(2) as usize - 1;
        if self.rendered {
            let text_area = self.text_area(area);
            self.prepare_for_command(command, text_area);
            let handled = match command {
                Command::Move(direction, extend) => self.move_on_page(text_area, direction, extend),
                Command::DeleteBackward | Command::DeleteForward => {
                    let forward = command == Command::DeleteForward;
                    let from = self.places_on_page(text_area);
                    let rows = self.page(text_area);
                    if self.tracking {
                        self.tracked_delete(&from, forward, Some(&rows));
                    } else {
                        self.delete_on_page(&rows, &from, forward);
                    }
                    true
                }
                Command::Newline if self.selection_in_table(text_area) => {
                    self.next_row(text_area);
                    true
                }
                Command::Outdent if self.selection_in_table(text_area) => {
                    let rows = self.page(text_area);
                    let start = self.selections.primary().start();
                    if let Some(cell) = rendered::previous_cell(&rows, start) {
                        self.select_cell(text_area, cell);
                    }
                    true
                }
                Command::Newline => {
                    self.enter_on_page(text_area);
                    true
                }
                Command::Indent => {
                    self.tab_on_page(text_area);
                    true
                }
                _ => false,
            };
            if handled {
                self.reveal(area);
                return;
            }
        }
        if let Command::Move(direction, extend) = command
            && self.move_by_rows(self.text_area(area), direction, extend)
        {
            self.reveal(area);
            return;
        }
        match command {
            Command::Move(direction, extend) => {
                // The same table every text box moves through.
                let motion = crate::field::motion(direction, page);
                self.selections
                    .apply_motion(self.buffer.rope(), motion, extend);
            }
            Command::Newline => self.newline(),
            Command::Type(c) => self.type_char(c),
            Command::ToggleComment => self.toggle_comment(),
            Command::MoveLineUp => self.move_line(-1),
            Command::MoveLineDown => self.move_line(1),
            Command::DuplicateLine => self.duplicate_line(),
            Command::DeleteLine => self.delete_line(),
            Command::InsertLineBelow | Command::InsertLineAbove => {
                self.insert_line(command == Command::InsertLineAbove);
            }
            Command::SelectAllMatches => {
                // Next match until no new one comes.
                self.buffer.select_next_match(&mut self.selections);
                if !self.selections.primary().is_empty() {
                    loop {
                        let before = self.selections.len();
                        self.buffer.select_next_match(&mut self.selections);
                        if self.selections.len() == before {
                            break;
                        }
                    }
                }
            }
            Command::AddCursorAbove | Command::AddCursorBelow => {
                let rope = self.buffer.rope();
                let primary = self.selections.primary();
                let line = rope.char_to_line(primary.head);
                let column = primary.head - rope.line_to_char(line);
                let next = if command == Command::AddCursorAbove {
                    line.checked_sub(1)
                } else {
                    Some(line + 1).filter(|l| *l < rope.len_lines())
                };
                if let Some(next) = next {
                    let width = self.line_text(next).chars().count();
                    let at = rope.line_to_char(next) + column.min(width);
                    self.selections.add(Selection::cursor(at));
                }
            }
            Command::Indent => {
                let unit = self.indentation.unit();
                self.buffer.type_text(&mut self.selections, &unit);
            }
            Command::Outdent => self.outdent(),
            Command::DeleteWordLeft => self.delete_to(Motion::WordLeft),
            Command::DeleteWordRight => self.delete_to(Motion::WordRight),
            Command::DeleteToLineStart => self.delete_to(Motion::LineColumnZero),
            Command::DeleteToLineEnd => self.delete_to(Motion::LineEnd),
            Command::DeleteBackward => self.backspace(),
            Command::DeleteForward => self.buffer.delete_forward(&mut self.selections),
            Command::Undo => {
                self.buffer.undo(&mut self.selections);
            }
            Command::Redo => {
                self.buffer.redo(&mut self.selections);
            }
            Command::SelectAll => {
                let len = self.buffer.rope().len_chars();
                self.selections.set_single(Selection {
                    anchor: 0,
                    head: len,
                    goal: None,
                });
            }
            Command::SelectLines(count) => {
                let rope = self.buffer.rope();
                let line = rope.char_to_line(self.selections.primary().head);
                let last = rope.len_lines();
                self.selections.set_single(Selection {
                    anchor: rope.line_to_char(line),
                    head: rope.line_to_char((line + count).min(last)),
                    goal: None,
                });
            }
            Command::SelectNextMatch => self.buffer.select_next_match(&mut self.selections),
            _ => return,
        }
        self.reveal(area);
    }

    /// Commands about how code is laid out: wrapping and folding. Pages lay themselves out,
    /// so there they do nothing. True when the command was one of these.
    fn run_view(&mut self, command: Command, area: Rect) -> bool {
        if !matches!(
            command,
            Command::ToggleWordWrap
                | Command::Fold
                | Command::Unfold
                | Command::FoldAll
                | Command::UnfoldAll
        ) {
            return false;
        }
        if self.rendered {
            return true;
        }
        let text = self.text_area(area);
        // The line at the top stays there.
        let line = self.code_rows(text.w).get(self.top).map_or(0, |r| r.line);
        if command == Command::ToggleWordWrap {
            self.wrap = !self.wrap;
            self.left = 0;
        } else {
            self.run_fold(command);
        }
        self.top = self.code_rows(text.w).row_of(line, 0);
        self.reveal(area);
        true
    }

    /// Moves up and down by the rows on screen, over folds and through wrapped lines, and
    /// Home and End to a wrapped row's ends before the line's. False when each line is a
    /// row, where moving by line is the same thing.
    fn move_by_rows(&mut self, area: Rect, direction: Direction, extend: bool) -> bool {
        let rows = self.code_rows(area.w);
        if matches!(*rows, Rows::Lines(_)) {
            return false;
        }
        let page = area.h.max(2) as isize - 1;
        let by = match direction {
            Direction::Up => -1,
            Direction::Down => 1,
            Direction::PageUp => -page,
            Direction::PageDown => page,
            Direction::LineStart | Direction::LineEnd if self.wrap => 0,
            _ => return false,
        };
        let rope = self.buffer.rope();
        let last = rows.len() - 1;
        let mut moved = Vec::new();
        for s in self.selections.iter() {
            let (index, column) = self.place_of(&rows, s.head);
            let row = rows.get(index).expect("a row");
            let line_start = rope.line_to_char(row.line);
            let (head, goal) = if by == 0 {
                let start = line_start + row.start;
                let end = self.row_char_at(row, usize::MAX);
                let head = match direction {
                    Direction::LineStart if !row.first() && s.head > start => start,
                    Direction::LineEnd if row.end != usize::MAX && s.head < end => end,
                    _ => {
                        let mut one = Selections::single(*s);
                        let motion = if direction == Direction::LineStart {
                            Motion::LineStart
                        } else {
                            Motion::LineEnd
                        };
                        one.apply_motion(rope, motion, extend);
                        one.primary().head
                    }
                };
                (head, None)
            } else {
                let goal = s.goal.unwrap_or(column);
                let target = index as isize + by;
                let head = if target < 0 {
                    0
                } else if target as usize > last {
                    rope.len_chars()
                } else {
                    let row = rows.get(target as usize).expect("a row");
                    self.row_char_at(row, goal)
                };
                (head, Some(goal))
            };
            moved.push(Selection {
                anchor: if extend { s.anchor } else { head },
                head,
                goal,
            });
        }
        self.selections.replace_all(moved);
        true
    }

    /// No edit and no motion goes by a place between the halves of a `\r\n`, where a found `\n`
    /// can leave the caret. Each begins with this, before it looks where the caret is.
    pub(crate) fn stand_whole(&mut self) {
        self.selections.stand_whole(self.buffer.rope());
    }

    /// Edits start from a visible place. Moves start wherever the caret is.
    fn prepare_for_command(&mut self, command: Command, area: Rect) {
        if matches!(command, Command::Newline | Command::Indent) {
            let rows = self.page(area);
            let primary = self.selections.primary();
            if primary.is_empty() {
                let at = rendered::snap(&rows, primary.head);
                self.selections.set_single(Selection::cursor(at));
            }
        }
    }

    fn outdent(&mut self) {
        let head = self.selections.primary().head;
        let rope = self.buffer.rope();
        let start = rope.line_to_char(rope.char_to_line(head));
        let line = rope.line(rope.char_to_line(head));
        let spaces = if line.chars().next() == Some('\t') {
            1
        } else {
            let size = self.indentation.size;
            line.chars().take(size).take_while(|c| *c == ' ').count()
        };
        // The caret and what's selected stay by their own letters.
        if spaces > 0 {
            let gone = [(start, start + spaces, String::new())];
            self.buffer.edit_ranges(&mut self.selections, &gone);
        }
    }

    fn char_at(&self, at: usize) -> Option<char> {
        let rope = self.buffer.rope();
        (at < rope.len_chars()).then(|| rope.char(at))
    }

    /// Keeps the line's indent, adds a level after an opening bracket, and puts a closing
    /// bracket on a line of its own: at each caret by what stands around it, once what's selected
    /// there has gone.
    fn newline(&mut self) {
        self.stand_whole();
        let rope = self.buffer.rope();
        let end = self.with_its_ends("\n");
        let texts: Vec<(String, usize)> = (self.selections.iter())
            .map(|s| {
                let line = rope.line(rope.char_to_line(s.start()));
                let indent: String = line
                    .chars()
                    .take_while(|c| matches!(c, ' ' | '\t'))
                    .collect();
                let before = s.start().checked_sub(1).and_then(|at| self.char_at(at));
                let after = self.char_at(s.end());
                let opens = matches!(before, Some('{' | '(' | '['));
                let closes = matches!(
                    (before, after),
                    (Some('{'), Some('}')) | (Some('('), Some(')')) | (Some('['), Some(']'))
                );
                let unit = if opens {
                    self.indentation.unit()
                } else {
                    String::new()
                };
                let inner = format!("{end}{indent}{unit}");
                let caret = inner.chars().count();
                let closing = if closes {
                    format!("{end}{indent}")
                } else {
                    String::new()
                };
                (inner + &closing, caret)
            })
            .collect();
        self.buffer
            .replace_each_placing(&mut self.selections, &texts);
    }

    /// Types a character, closing brackets and quotes, wrapping a selection in them, and
    /// stepping over a closing one that's already there.
    pub fn type_char(&mut self, c: char) {
        self.stand_whole();
        if self.tracking && self.rendered {
            self.tracked_type(c.encode_utf8(&mut [0; 4]));
            return;
        }
        let primary = self.selections.primary();
        let close = match c {
            '(' => Some(')'),
            '[' => Some(']'),
            '{' => Some('}'),
            '"' | '`' | '\'' => Some(c),
            _ => None,
        };
        let pairs = !self.rendered && self.selections.len() == 1;
        let after = self.char_at(primary.head);
        let before = primary.head.checked_sub(1).and_then(|at| self.char_at(at));
        if pairs
            && primary.is_empty()
            && after == Some(c)
            && matches!(c, ')' | ']' | '}' | '"' | '`' | '\'')
        {
            self.selections
                .set_single(Selection::cursor(primary.head + 1));
            return;
        }
        let text = c.to_string();
        let Some(close) = close.filter(|_| pairs) else {
            self.buffer.type_text(&mut self.selections, &text);
            return;
        };
        if !primary.is_empty() {
            let (start, end) = (primary.start(), primary.end());
            let inner = self.buffer.rope().slice(start..end).to_string();
            let wrapped = format!("{c}{inner}{close}");
            self.buffer
                .replace_range(&mut self.selections, start, end, &wrapped);
            self.selections.set_single(Selection {
                anchor: start + 1,
                head: end + 1,
                goal: None,
            });
            return;
        }
        // Beside a word, a quote is an apostrophe or a lifetime, and a bracket wraps it later.
        let by_word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
        if by_word(after) || (c == close && by_word(before)) {
            self.buffer.type_text(&mut self.selections, &text);
            return;
        }
        self.buffer
            .type_text(&mut self.selections, &format!("{c}{close}"));
        self.selections
            .set_single(Selection::cursor(primary.head + 1));
    }

    /// Deletes both halves of an empty pair.
    fn backspace(&mut self) {
        let primary = self.selections.primary();
        let pair = primary.head.checked_sub(1).and_then(|at| {
            let open = self.char_at(at)?;
            let close = self.char_at(primary.head)?;
            matches!(
                (open, close),
                ('(', ')') | ('[', ']') | ('{', '}') | ('"', '"') | ('`', '`') | ('\'', '\'')
            )
            .then_some(at)
        });
        match pair.filter(|_| primary.is_empty() && self.selections.len() == 1) {
            Some(at) => {
                self.buffer
                    .replace_range(&mut self.selections, at, at + 2, "");
                self.selections.set_single(Selection::cursor(at));
            }
            None => self.buffer.delete_backward(&mut self.selections),
        }
    }

    /// The whole lines the selection touches, as (first, last, start, end in chars).
    fn selected_lines(&self) -> (usize, usize, usize, usize) {
        let primary = self.selections.primary();
        let rope = self.buffer.rope();
        let first = rope.char_to_line(primary.start());
        let last = rope.char_to_line(primary.end());
        let start = rope.line_to_char(first);
        let end = rope.line_to_char(last) + self.line_text(last).chars().count();
        (first, last, start, end)
    }

    fn toggle_comment(&mut self) {
        let Some(mark) = self.buffer.path().and_then(Registry::line_comment) else {
            return;
        };
        let (first, last, start, end) = self.selected_lines();
        let lines: Vec<String> = (first..=last).map(|line| self.line_text(line)).collect();
        let written = |line: &&String| !line.trim().is_empty();
        let commented = lines
            .iter()
            .filter(written)
            .all(|line| line.trim_start().starts_with(mark));
        let margin = lines
            .iter()
            .filter(written)
            .map(|line| line.len() - line.trim_start().len())
            .min()
            .unwrap_or(0);
        let changed: Vec<String> = lines
            .iter()
            .map(|line| {
                if line.trim().is_empty() {
                    line.clone()
                } else if commented {
                    let at = line.len() - line.trim_start().len();
                    let rest = line[at + mark.len()..]
                        .strip_prefix(' ')
                        .unwrap_or(&line[at + mark.len()..]);
                    format!("{}{rest}", &line[..at])
                } else {
                    format!("{}{mark} {}", &line[..margin], &line[margin..])
                }
            })
            .collect();
        // Each keeps the end it had.
        let ends = (first..last).map(|line| self.end_of_line(line));
        let ends = ends.chain([String::new()]);
        let text: String = (changed.into_iter().zip(ends))
            .flat_map(|(line, end)| [line, end])
            .collect();
        self.buffer
            .replace_range(&mut self.selections, start, end, &text);
        self.selections
            .set_single(Selection::cursor(start + text.chars().count()));
    }

    fn move_line(&mut self, by: isize) {
        let (first, last, start, end) = self.selected_lines();
        let rope = self.buffer.rope();
        let count = rope.len_lines();
        let trailing = rope.line(count - 1).len_chars() == 0;
        let lines = count - usize::from(trailing);
        let other = if by < 0 {
            first.checked_sub(1)
        } else {
            (last + 1 < lines).then_some(last + 1)
        };
        let Some(other) = other else {
            return;
        };
        // From between the halves of the line's end, as from before it.
        let head = self.selections.primary().head.min(end);
        let block = rope.slice(start..end).to_string();
        let neighbour = self.line_text(other);
        // The upper one's end stays between them, and the lower one's, if any, after both.
        let between = self.end_of_line(if by < 0 { other } else { last });
        let (from, to, text, moved) = if by < 0 {
            let from = rope.line_to_char(other);
            (
                from,
                end,
                format!("{block}{between}{neighbour}"),
                from + head - start,
            )
        } else {
            let to = rope.line_to_char(other) + neighbour.chars().count();
            let shift = neighbour.chars().count() + between.len();
            let text = format!("{neighbour}{between}{block}");
            (start, to, text, head + shift)
        };
        self.buffer
            .replace_range(&mut self.selections, from, to, &text);
        self.selections.set_single(Selection::cursor(moved));
    }

    /// Takes out the lines the selection touches, newline and all.
    fn delete_line(&mut self) {
        let (first, last, start, _) = self.selected_lines();
        let rope = self.buffer.rope();
        let lines = rope.len_lines();
        let end = if last + 1 < lines {
            rope.line_to_char(last + 1)
        } else {
            rope.len_chars()
        };
        // The last line, with no end of its own, takes the one before it instead.
        let start = if last + 1 == lines && first > 0 {
            cellix_core::line_end::before(rope, start)
        } else {
            start
        };
        self.buffer
            .replace_range(&mut self.selections, start, end, "");
        let rope = self.buffer.rope();
        let line = first.min(rope.len_lines().saturating_sub(1));
        self.selections
            .set_single(Selection::cursor(rope.line_to_char(line)));
    }

    /// Opens a line below this one, or above, at its indent, and goes there.
    fn insert_line(&mut self, above: bool) {
        let (first, last, start, end) = self.selected_lines();
        let line = if above { first } else { last };
        let indent: String = self
            .line_text(line)
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        let (at, text) = if above {
            (start, self.with_its_ends(&format!("{indent}\n")))
        } else {
            (end, self.with_its_ends(&format!("\n{indent}")))
        };
        self.buffer
            .replace_range(&mut self.selections, at, at, &text);
        let caret = if above {
            start + indent.chars().count()
        } else {
            at + text.chars().count()
        };
        self.selections.set_single(Selection::cursor(caret));
    }

    fn duplicate_line(&mut self) {
        let (_, _, start, end) = self.selected_lines();
        let block = self.buffer.rope().slice(start..end).to_string();
        let head = self.selections.primary().head.min(end);
        let copy = format!("{}{block}", self.with_its_ends("\n"));
        self.buffer
            .replace_range(&mut self.selections, end, end, &copy);
        let at = head + copy.chars().count();
        self.selections.set_single(Selection::cursor(at));
    }

    pub fn go_to_line(&mut self, line: usize, area: Rect) {
        self.jump_to(line.saturating_sub(1), 0, 0, area, false);
    }

    /// Where the caret is on screen, if it's in view.
    pub fn caret_cell(&self, area: Rect) -> Option<(f32, u16)> {
        self.cell_of(area, self.selections.primary().head)
    }

    /// Where a place in the text is on screen, if it's in view.
    pub fn cell_of(&self, area: Rect, head: usize) -> Option<(f32, u16)> {
        let area = self.text_area(area);
        let (row, x) = if self.rendered {
            let rows = self.page(area);
            let (row, x) = rendered::locate(&rows, head);
            // In a row moved sideways, a place left of the page's edge isn't in view.
            let x = x - self.row_shift(area, row);
            if x < 0.0 {
                return None;
            }
            (row, f32::from(self.row_edges(area, row).0) + x)
        } else {
            let (row, column) = self.place_of(&self.code_rows(area.w), head);
            let column = column.checked_sub(self.left())?;
            let gutter = self.gutter_width(area.w);
            (
                row,
                self.on_screen(area, (area.x + gutter) as f32 + column as f32),
            )
        };
        let y = row.checked_sub(self.top)?;
        (y < area.h as usize).then_some((x, area.y + y as u16))
    }

    /// Takes a finished highlight. Returns whether there's something new to draw.
    pub fn collect_highlights(&self) -> bool {
        let Some((revision, spans)) = self.worker.get().and_then(Worker::finished) else {
            return false;
        };
        // It was asked for at this revision's size, or the next answer will correct it.
        if revision == self.buffer.revision() {
            if self.large() {
                self.keep_colours(revision, spans);
                return true;
            }
            self.spans_bytes.set(self.buffer.rope().len_bytes());
            *self.spans.borrow_mut() = Some((revision, spans));
            // Its bars were drawn without colours.
            *self.minimap.borrow_mut() = None;
            *self.minimap_other.borrow_mut() = None;
            true
        } else {
            false
        }
    }

    /// Deletes from the cursor to where a motion lands, or just the selection if any.
    fn delete_to(&mut self, motion: Motion) {
        self.stand_whole();
        let primary = self.selections.primary();
        let (start, end) = if primary.is_empty() {
            let mut moved = self.selections.clone();
            moved.apply_motion(self.buffer.rope(), motion, false);
            let target = moved.primary().head;
            (target.min(primary.head), target.max(primary.head))
        } else {
            (primary.start(), primary.end())
        };
        if self.tracking && self.rendered {
            let taken = Selections::single(Selection {
                anchor: start,
                head: end,
                goal: None,
            });
            self.tracked_delete(&taken, false, None);
            return;
        }
        self.buffer
            .replace_range(&mut self.selections, start, end, "");
        self.selections.set_single(Selection::cursor(start));
    }

    fn toggle_inline(&mut self, marker: &str) {
        self.stand_whole();
        let primary = self.selections.primary();
        let (start, end) = if primary.is_empty() {
            self.buffer.word_at(primary.head)
        } else {
            (primary.start(), primary.end())
        };
        let size = marker.chars().count();
        let rope = self.buffer.rope();
        let before = start
            .checked_sub(size)
            .filter(|from| rope.slice(*from..start) == marker);
        let after_end = end + size;
        let after = after_end <= rope.len_chars() && rope.slice(end..after_end) == marker;
        let inner = rope.slice(start..end).to_string();
        let (from, to, text, selected) = match before.filter(|_| after) {
            Some(from) => (from, after_end, inner, from),
            None => (start, end, format!("{marker}{inner}{marker}"), start + size),
        };
        let length = end - start;
        self.buffer
            .replace_range(&mut self.selections, from, to, &text);
        self.selections.set_single(Selection {
            anchor: selected,
            head: selected + length,
            goal: None,
        });
    }

    /// The prefix a selected line should get, given the one it has.
    fn next_prefix(format: Format, line: &str) -> (usize, String) {
        let hashes = line.chars().take_while(|c| *c == '#').count();
        let heading = hashes > 0 && line[hashes..].starts_with(' ');
        let simple = |prefix: &str| {
            if line.starts_with(prefix) {
                (prefix.len(), String::new())
            } else {
                (0, prefix.to_string())
            }
        };
        match format {
            Format::Heading if heading && hashes < MAX_HEADING_CYCLE => {
                (hashes + 1, format!("{} ", "#".repeat(hashes + 1)))
            }
            Format::Heading if heading => (hashes + 1, String::new()),
            Format::Heading => (0, "# ".to_string()),
            Format::Level(level) => {
                let drop = if heading { hashes + 1 } else { 0 };
                let add = "#".repeat(level as usize);
                (drop, if level == 0 { add } else { format!("{add} ") })
            }
            Format::Numbered => simple("1. "),
            Format::Bullet => simple("- "),
            Format::Task => simple("- [ ] "),
            Format::PlainText if heading => (hashes + 1, String::new()),
            Format::PlainText => {
                let markers = ["- [ ] ", "- [x] ", "- ", "* ", "> "];
                let found = markers.iter().find(|m| line.starts_with(**m));
                (found.map_or(0, |m| m.len()), String::new())
            }
            _ => simple("> "),
        }
    }

    /// Makes the selected lines what `format` says, or takes that back. On a page a line of code
    /// stays as it is: it's no paragraph, and what it begins with is its own. False where all of
    /// them are code.
    fn toggle_lines(&mut self, format: Format) -> bool {
        self.stand_whole();
        let primary = self.selections.primary();
        let rope = self.buffer.rope();
        let first = rope.char_to_line(primary.start());
        let last = rope.char_to_line(primary.end());
        let code = if self.rendered {
            let lines: Vec<String> = (0..rope.len_lines()).map(|n| self.line_text(n)).collect();
            let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
            rendered::code_lines(&lines)
        } else {
            vec![false; rope.len_lines()]
        };
        if code[first..=last].iter().all(|code| *code) {
            return false;
        }
        let start = rope.line_to_char(first);
        let end = rope.line_to_char(last) + self.line_text(last).chars().count();
        let mut text = String::new();
        for (index, code) in (first..).zip(&code[first..=last]) {
            let line = self.line_text(index);
            let (drop, add) = if *code {
                (0, String::new())
            } else {
                Self::next_prefix(format, &line)
            };
            text += &add;
            text += &line[drop..];
            // Each keeps the end it had.
            if index < last {
                text += &self.end_of_line(index);
            }
        }
        self.buffer
            .replace_range(&mut self.selections, start, end, &text);
        let at = start + text.chars().count();
        self.selections.set_single(Selection::cursor(at));
        true
    }

    /// Wraps the word or selection in a command, or takes it back out.
    fn toggle_command(&mut self, open: &str) {
        self.stand_whole();
        let primary = self.selections.primary();
        let (start, end) = if primary.is_empty() {
            self.buffer.word_at(primary.head)
        } else {
            (primary.start(), primary.end())
        };
        let size = open.chars().count();
        let rope = self.buffer.rope();
        let inside = start >= size
            && rope.slice(start - size..start) == open
            && rope.get_char(end) == Some('}');
        let inner = rope.slice(start..end).to_string();
        let length = end - start;
        let selected = if inside {
            let (from, to) = (start - size, end + 1);
            self.buffer
                .replace_range(&mut self.selections, from, to, &inner);
            from
        } else {
            let text = format!("{open}{inner}}}");
            self.buffer
                .replace_range(&mut self.selections, start, end, &text);
            start + size
        };
        self.selections.set_single(Selection {
            anchor: selected,
            head: selected + length,
            goal: None,
        });
    }

    /// The caret's line and its text, with any section command taken off.
    fn line_as_text(&self) -> (usize, String) {
        let rope = self.buffer.rope();
        let line = rope.char_to_line(self.selections.primary().head);
        let text = self.line_text(line);
        let plain = text
            .split_once('{')
            .filter(|_| text.trim_start().starts_with("\\"))
            .and_then(|(_, rest)| rest.trim_end().strip_suffix('}'))
            .unwrap_or(&text)
            .to_string();
        (line, plain)
    }

    fn set_section(&mut self, level: u8) {
        self.stand_whole();
        let (line, plain) = self.line_as_text();
        let start = self.buffer.rope().line_to_char(line);
        let end = start + self.line_len(line);
        let text = match level {
            1 => format!("\\section{{{plain}}}"),
            2 => format!("\\subsection{{{plain}}}"),
            3 => format!("\\subsubsection{{{plain}}}"),
            _ => plain,
        };
        self.buffer
            .replace_range(&mut self.selections, start, end, &text);
        let at = start + text.chars().count();
        self.selections.set_single(Selection::cursor(at));
    }

    /// Puts the selected lines in an environment, each one an `\\item` if it's a list.
    fn wrap_environment(&mut self, name: &str, items: bool) {
        self.stand_whole();
        let primary = self.selections.primary();
        let rope = self.buffer.rope();
        let first = rope.char_to_line(primary.start());
        let last = rope.char_to_line(primary.end());
        let start = rope.line_to_char(first);
        let end = rope.line_to_char(last) + self.line_text(last).chars().count();
        let mut text = format!("\\begin{{{name}}}\n");
        for line in first..=last {
            let lead = if items { "  \\item " } else { "  " };
            text.push_str(&format!("{lead}{}\n", self.line_text(line).trim()));
        }
        text.push_str(&format!("\\end{{{name}}}"));
        self.buffer
            .replace_range(&mut self.selections, start, end, &text);
        let at = start + text.chars().count() - name.len() - 7;
        self.selections.set_single(Selection::cursor(at));
    }

    fn format_latex(&mut self, format: Format) {
        match format {
            Format::Bold => self.toggle_command("\\textbf{"),
            Format::Italic => self.toggle_command("\\emph{"),
            Format::Code => self.toggle_command("\\texttt{"),
            Format::Strikethrough => {
                // `\\sout` is ulem's, which a paper needs to build.
                self.ensure_package("[normalem]{ulem}", "{ulem}");
                self.toggle_command("\\sout{");
            }
            Format::Link => self.make_link("https://"),
            Format::Bullet | Format::Task => self.wrap_environment("itemize", true),
            Format::Numbered => self.wrap_environment("enumerate", true),
            Format::Quote => self.wrap_environment("quote", false),
            Format::CodeBlock => self.wrap_environment("verbatim", false),
            Format::Level(level) => self.set_section(level),
            Format::Heading => self.set_section(1),
            Format::PlainText => self.set_section(0),
            Format::Rule => self.insert_block("\\bigskip\\hrule\\bigskip", 0),
            Format::Table => self.insert_table(3, 3),
        }
    }

    /// Formats what's selected, or where the caret is. False where that's code, which no format
    /// of a whole line is for.
    pub fn format(&mut self, format: Format, area: Rect) -> bool {
        self.prepare_edit(area);
        if self.dialect() == Dialect::Latex {
            self.format_latex(format);
            return true;
        }
        match format {
            Format::Bold => self.toggle_inline("**"),
            Format::Italic => self.toggle_inline("*"),
            Format::Code => self.toggle_inline("`"),
            Format::Strikethrough => self.toggle_inline("~~"),
            Format::CodeBlock => self.fence_lines(),
            Format::Table => self.insert_table(3, 3),
            Format::Rule => self.insert_block("---", 3),
            Format::Link => self.make_link("https://"),
            _ => return self.toggle_lines(format),
        }
        true
    }

    /// Makes the word or selection a link to `address`.
    pub fn make_link(&mut self, address: &str) {
        self.stand_whole();
        let primary = self.selections.primary();
        let (start, end) = if primary.is_empty() {
            self.buffer.word_at(primary.head)
        } else {
            (primary.start(), primary.end())
        };
        let text = self.buffer.rope().slice(start..end).to_string();
        let link = if self.dialect() == Dialect::Latex {
            format!("\\href{{{address}}}{{{text}}}")
        } else {
            format!("[{text}]({address})")
        };
        self.buffer
            .replace_range(&mut self.selections, start, end, &link);
        let after = start + link.chars().count();
        self.selections.set_single(Selection::cursor(after));
    }

    /// Finds where each comment's quote is, for tinting it.
    pub fn set_quotes(&self, quotes: &[(usize, String)]) {
        let ranges = quotes
            .iter()
            .filter_map(|(line, quote)| self.quote_span(*line, quote))
            .collect();
        *self.quoted.borrow_mut() = ranges;
    }

    /// Where a comment's words are, starting on its line (counting from one), as chars of
    /// the file: across line breaks and runs of spaces as written, so words selected over a
    /// hard-wrapped paragraph are found whole. Only their first line was looked for.
    pub fn quote_span(&self, line: usize, quote: &str) -> Option<(usize, usize)> {
        let rope = self.buffer.rope();
        let index = line.checked_sub(1)?;
        if quote.trim().is_empty() || index >= rope.len_lines() {
            return None;
        }
        // As many lines as the words take, and two more for a rewrap.
        let last = (index + quote.lines().count() + 2).min(rope.len_lines());
        let start = rope.line_to_char(index);
        let slice = rope.slice(start..rope.line_to_char(last)).to_string();
        let (from, to) = cellix_review::threads::span_from(&slice, quote)?;
        Some((start + from, start + to))
    }

    /// Puts text in a block of its own below this line, with the caret `caret` chars in.
    pub fn insert_block(&mut self, block: &str, caret: usize) {
        self.stand_whole();
        let head = self.selections.primary().head;
        let rope = self.buffer.rope();
        let line = rope.char_to_line(head);
        let text = self.line_text(line);
        let at = rope.line_to_char(line) + text.chars().count();
        let gap = if text.trim().is_empty() { "" } else { "\n\n" };
        let insert = format!("{gap}{block}\n");
        self.buffer
            .replace_range(&mut self.selections, at, at, &insert);
        let spot = at + gap.chars().count() + caret;
        self.selections.set_single(Selection::cursor(spot));
    }

    /// Adds an image: a figure with a caption in a paper, a plain image in a note.
    pub fn insert_image(&mut self, path: &str) {
        if self.dialect() == Dialect::Latex {
            let figure = format!(
                "\\begin{{figure}}[h]\n  \\centering\n  \\includegraphics[width=\\linewidth]{{{path}}}\n  \\caption{{}}\n\\end{{figure}}"
            );
            let caret = figure.find("\\caption{}").unwrap_or(0) + "\\caption{".len();
            self.insert_block(&figure, caret);
        } else {
            self.insert_block(&format!("![]({path})"), 2);
        }
    }

    /// Writes this file, through its notebook if it has one. The project's `.editorconfig`
    /// tidies the lines first, as an edit that can be undone.
    pub fn save(&mut self) -> io::Result<()> {
        self.tidy()?;
        self.save_as_is()
    }

    /// The project's `.editorconfig` tidies the lines, as an edit that can be undone.
    fn tidy(&mut self) -> io::Result<()> {
        if self.buffer.incomplete() {
            return Err(io::Error::other("The file hasn't finished loading"));
        }
        // Before any edit: a file that's never written isn't left with unsaved ones.
        let writable = self.buffer.writable();
        self.results_failed |=
            writable.is_err() && self.notebook.as_ref().is_some_and(Notebook::unsaved);
        writable?;
        if self.notebook.is_none() {
            let edits = self.rules.edits(&self.buffer.text());
            self.buffer.edit_ranges(&mut self.selections, &edits);
        }
        Ok(())
    }

    /// Writes this file as it stands, as saving in a pause while typing does: tidying then
    /// would take away the space just typed.
    pub fn save_as_is(&mut self) -> io::Result<()> {
        self.write(None)
    }

    /// Saves this file over the one on disk as it was when `over` was taken, as Overwrite
    /// answers for the change it asked about (#138), tidied as Save tidies.
    pub fn save_over(&mut self, over: cellix_core::OnDisk) -> io::Result<()> {
        self.tidy()?;
        self.write(Some(over))
    }

    /// The words here as they'd be in the file: a notebook's page as its JSON, or why that
    /// can't hold them.
    pub fn as_file(&self) -> io::Result<String> {
        let text = self.buffer.text();
        match &self.notebook {
            Some(_) if cellix_doc::notebook::has_strays(&text) => Err(io::Error::other(
                "it has words outside its cells. Undo, or move them into a cell",
            )),
            Some(notebook) => Ok(notebook.write(&text)),
            None => Ok(text),
        }
    }

    /// The one place a file is written from. A notebook's results that couldn't be saved are
    /// noted, however it was to be saved, until a save succeeds (#304). One whose file changed
    /// under it is written only `over` what the person was asked about, whoever saves: its
    /// results are saved without a key pressed, and went over a newer file (#322).
    fn write(&mut self, over: Option<cellix_core::OnDisk>) -> io::Result<()> {
        let results = self.notebook.as_ref().is_some_and(Notebook::unsaved);
        let written = if self.notebook.is_some() && self.conflict && over.is_none() {
            // Refused as any save over a changed file is, so whoever saves asks as for that.
            let deleted = self.buffer.seen_disk() == Some(cellix_core::OnDisk::Absent);
            Err(io::Error::other(cellix_core::ChangedOnDisk { deleted }))
        } else {
            self.write_through(over)
        };
        self.results_failed = results && written.is_err();
        written
    }

    /// Whether the results here that aren't in the file couldn't be saved: a save failed, or the
    /// file has changed, which stops one before it begins.
    pub fn results_stuck(&self) -> bool {
        self.results_failed || self.conflict || self.buffer.differs_on_disk()
    }

    fn write_through(&mut self, over: Option<cellix_core::OnDisk>) -> io::Result<()> {
        let text = self.as_file()?;
        let page = self.buffer.text();
        match over {
            Some(over) => self.buffer.save_as_over(&text, over),
            None => self.buffer.save_as(&text),
        }?;
        if let Some(book) = &mut self.notebook {
            book.saved(&page);
        }
        Ok(())
    }

    /// Whether its file lacks something it holds: edits, or a cell's finished result, which can
    /// wait there with the text as saved, as while another cell runs (#322).
    pub fn holds_unsaved(&self) -> bool {
        self.buffer.is_dirty() || self.notebook.as_ref().is_some_and(Notebook::unsaved)
    }

    /// Saves the results of cells that ran, where nothing else here waits to be saved: they
    /// aren't in the page, so nothing else would ever write them. Gives why it couldn't, and the
    /// tab is unsaved then, with the results in it.
    pub fn save_results(&mut self) -> Option<String> {
        let waiting = self.notebook.as_ref().is_some_and(Notebook::unsaved);
        if !waiting || self.buffer.is_dirty() {
            return None;
        }
        let why = self.save().err()?;
        self.buffer.unsave();
        Some(format!(
            "The results in {} aren't saved: {why}. Save to try again",
            self.title()
        ))
    }

    /// The code in the cell numbered `cell`, as the page has it now, where nothing else in it
    /// has that number.
    pub fn code_of(&self, cell: usize) -> Option<String> {
        let lines = 0..self.buffer.rope().len_lines();
        let mut own = lines.filter(|n| {
            let line = self.buffer.rope().line(*n);
            let begins = line.chars().find(|c| !c.is_whitespace());
            begins == Some('<') && marker(&self.line_text(*n)).is_some_and(|m| m.cell == Some(cell))
        });
        let line = own.next()?;
        if own.next().is_some() {
            return None;
        }
        self.code_cell_at(line).map(|(_, _, code)| code)
    }

    /// Takes the file back from disk, through its notebook if it has one.
    pub fn reload(&mut self) -> io::Result<()> {
        // One read gives the notebook and what the buffer takes the file as.
        let read = (self.buffer.path())
            .filter(|_| self.notebook.is_some())
            .map(cellix_core::OnDisk::read);
        let Some(read) = read else {
            return self.buffer.reload(&mut self.selections);
        };
        let (disk, bytes) = read?;
        let text =
            String::from_utf8(bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        self.take_notebook(&text, disk, None)
    }

    /// Shows the notebook in `text`, which is the file `disk`, with the cells still running.
    /// `moved` says where each cell went where Cellix wrote that very text
    /// (`Notebook::take_runs`).
    fn take_notebook(
        &mut self,
        text: &str,
        disk: cellix_core::OnDisk,
        moved: Option<&[(usize, usize)]>,
    ) -> io::Result<()> {
        let mut notebook = Notebook::read(text).map_err(io::Error::other)?;
        if let Some(old) = &self.notebook {
            notebook.take_runs(old, moved);
        }
        let page = notebook.page();
        // Results carried over with no run left to save them after it.
        let unsaved = notebook.unsaved() && notebook.runs() == 0;
        self.notebook = Some(notebook);
        self.results_failed = false;
        self.refresh_page();
        self.buffer.reload_as(&mut self.selections, page, disk)?;
        if unsaved {
            self.buffer.unsave();
        }
        Ok(())
    }

    /// The cell a source line is in, as its marker's line, what it says of itself and its
    /// code. None for a line that isn't in a code cell.
    pub fn code_cell_at(&self, line: usize) -> Option<(usize, Marker, String)> {
        self.cells()?;
        let last = self.buffer.rope().len_lines();
        let top = (0..=line.min(last.saturating_sub(1)))
            .rev()
            .find(|n| marker(&self.line_text(*n)).is_some())?;
        let mark = marker(&self.line_text(top)).filter(|m| m.code)?;
        let lines = (top + 1..last).map(|n| self.line_text(n));
        let lines: Vec<String> = lines.take_while(|text| marker(text).is_none()).collect();
        let open = lines.iter().position(|l| l.starts_with("```"))?;
        let close = lines.iter().rposition(|l| l.trim() == "```")?;
        (close > open).then(|| (top, mark, lines[open + 1..close].join("\n")))
    }

    /// Every code cell, top to bottom, as its number and code.
    pub fn code_cells(&self) -> Vec<(Marker, String)> {
        let lines = 0..self.buffer.rope().len_lines();
        let tops = lines.filter(|n| marker(&self.line_text(*n)).is_some_and(|m| m.code));
        let cells = tops.filter_map(|n| self.code_cell_at(n));
        cells.map(|(_, mark, code)| (mark, code)).collect()
    }

    /// Writes new cells into the file, so they have numbers of their own to run as. The numbers
    /// are those of the text written, so it's read back, and is that very text: gone, changed or
    /// unreadable, nothing runs, and the tab is unsaved, as its new cells may be nowhere else.
    pub fn number_new_cells(&mut self) -> io::Result<()> {
        let head = self.selections.primary().head;
        let moved = Notebook::moved_by(&self.buffer.text());
        let text = self.as_file()?;
        let before = self.notebook.clone();
        self.save()?;
        #[cfg(test)]
        if let Some(then) = AFTER_NUMBERED.with(|hook| hook.borrow_mut().take()) {
            then();
        }
        let changed = |deleted| io::Error::other(cellix_core::ChangedOnDisk { deleted });
        let path = self.buffer.path().map(Path::to_path_buf);
        let read = path.map_or_else(
            || Err(io::Error::other("it has no file")),
            |path| cellix_core::OnDisk::read(&path),
        );
        let there = match read {
            Ok((disk, bytes)) if bytes == text.as_bytes() => Ok(disk),
            Ok(_) => Err(changed(false)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Err(changed(true)),
            Err(e) => Err(io::Error::other(format!(
                "written, but it couldn't be read back: {e}"
            ))),
        };
        let disk = there.inspect_err(|_| {
            self.notebook = before;
            self.buffer.unsave();
        })?;
        self.take_notebook(&text, disk, Some(&moved))?;
        self.selections.set_single(Selection::cursor(head));
        Ok(())
    }

    /// Adds a cell after the one the caret is in, with the caret ready in it.
    pub fn insert_cell(&mut self, code: bool) {
        self.stand_whole();
        let language = self.cells().map_or("python", |cells| cells.language());
        let cell = if code {
            cellix_doc::notebook::new_code_cell(language)
        } else {
            cellix_doc::notebook::new_text_cell()
        };
        let rope = self.buffer.rope();
        let line = rope.char_to_line(self.selections.primary().head);
        let next = (line + 1..rope.len_lines()).find(|n| marker(&self.line_text(*n)).is_some());
        let at = next.map_or(rope.len_chars(), |n| rope.line_to_char(n));
        let caret = if code {
            cell.find("\n\n").map_or(0, |gap| gap + 1)
        } else {
            cell.chars().count()
        };
        let lead = if at == rope.len_chars() && !self.buffer.text().ends_with("\n\n") {
            "\n"
        } else {
            ""
        };
        let block = format!("{lead}{cell}\n\n");
        self.buffer
            .replace_range(&mut self.selections, at, at, &block);
        let spot = at + lead.chars().count() + cell[..caret].chars().count();
        self.selections.set_single(Selection::cursor(spot));
    }

    /// Moves to the first line of the next code cell, if there is one.
    pub fn go_to_next_cell(&mut self, area: Rect) {
        let rope = self.buffer.rope();
        let line = rope.char_to_line(self.selections.primary().head);
        let next = (line + 1..rope.len_lines())
            .find(|n| marker(&self.line_text(*n)).is_some_and(|m| m.code));
        if let Some(next) = next {
            self.go_to_line(next + 3, area);
        }
    }

    /// What's wrong with this revision of the text.
    fn current_issues(&self) -> &[Issue] {
        if self.issues.0 == self.buffer.revision() {
            &self.issues.1
        } else {
            &[]
        }
    }

    /// What this document is written in, for the prose checker.
    pub fn prose_source(&self) -> Source {
        match self.dialect() {
            Dialect::Latex => Source::Latex,
            _ => Source::Markdown,
        }
    }

    /// The spelling or grammar issue at the caret.
    pub fn issue_at_caret(&self) -> Option<&Issue> {
        let head = self.selections.primary().head;
        let holds = |issue: &&Issue| issue.start <= head && head <= issue.end;
        self.current_issues().iter().find(holds)
    }

    /// The words of a range of the document.
    pub fn words_in(&self, start: usize, end: usize) -> String {
        self.buffer.rope().slice(start..end).to_string()
    }

    /// Puts a suggested word in place, and forgets the issue it settles.
    pub fn apply_fix(&mut self, start: usize, end: usize, text: &str) {
        self.buffer
            .replace_range(&mut self.selections, start, end, text);
        let at = start + text.chars().count();
        self.selections.set_single(Selection::cursor(at));
    }

    /// Takes a word off the list of what's wrong, wherever it stands.
    pub fn forget_issues(&mut self, word: &str) {
        let wanted = word.to_lowercase();
        let rope = self.buffer.rope().clone();
        self.issues.1.retain(|issue| {
            rope.slice(issue.start..issue.end)
                .to_string()
                .to_lowercase()
                != wanted
        });
    }

    fn syntax(&self) -> Syntax {
        match self.dialect() {
            Dialect::Latex => Syntax::Latex,
            _ => Syntax::Critic,
        }
    }

    fn changes(&self) -> Vec<Change> {
        changes::find(&self.buffer.text(), self.syntax())
    }

    /// The suggestions in a document, top to bottom, found once for each revision of its
    /// text. None in code or data, where `{++` can be code.
    pub fn suggestions(&self) -> Rc<[Change]> {
        if !self.has_page() || !self.dialect().is_writing() {
            return Rc::from(Vec::new());
        }
        let revision = self.buffer.revision();
        if let Some((at, found)) = &*self.suggestions.borrow()
            && *at == revision
        {
            return found.clone();
        }
        if self.large() {
            return Rc::default();
        }
        let found: Rc<[Change]> = Rc::from(self.changes());
        *self.suggestions.borrow_mut() = Some((revision, found.clone()));
        found
    }

    /// The change the caret is in or right after. At a shared boundary,
    /// Next Change landed on the start of the later suggestion.
    pub fn change_at_caret(&self) -> Option<Change> {
        let head = self.selections.primary().head;
        let holds = |c: &Change| c.start <= head && head <= c.end;
        if self.large() {
            return self.suggestions().iter().rfind(|c| holds(c)).cloned();
        }
        self.changes().into_iter().rfind(holds)
    }

    /// Keeps or drops the change at the caret.
    pub fn settle_change(&mut self, accept: bool) {
        if let Some(change) = self.change_at_caret() {
            self.settle(&change, accept);
        }
    }

    /// Keeps or drops the change that starts at `start`. False when none does.
    pub fn settle_change_at(&mut self, start: usize, accept: bool) -> bool {
        let found = self.changes().into_iter().find(|c| c.start == start);
        found.is_some_and(|change| {
            self.settle(&change, accept);
            true
        })
    }

    /// Puts what a change keeps in its place, as one edit to undo, with the caret after it.
    fn settle(&mut self, change: &Change, accept: bool) {
        let kept = if accept { &change.new } else { &change.old };
        self.buffer
            .replace_range(&mut self.selections, change.start, change.end, kept);
        let at = change.start + kept.chars().count();
        self.selections.set_single(Selection::cursor(at));
    }

    /// Keeps or drops every change, and says how many there were.
    pub fn settle_all_changes(&mut self, accept: bool) -> usize {
        let text = self.buffer.text();
        let count = changes::find(&text, self.syntax()).len();
        if count > 0 {
            let settled = changes::settle_all(&text, self.syntax(), accept);
            let total = self.buffer.rope().len_chars();
            self.buffer
                .replace_range(&mut self.selections, 0, total, &settled);
            let head = self.selections.primary().head.min(settled.chars().count());
            self.selections.set_single(Selection::cursor(head));
        }
        count
    }

    /// Adds `\\usepackage<what>` before `\\begin{document}`, unless `known` is already used.
    fn ensure_package(&mut self, what: &str, known: &str) {
        let text = self.buffer.text();
        if text.contains(known) {
            return;
        }
        let Some(at) = text.find("\\begin{document}") else {
            return;
        };
        let at = text[..at].chars().count();
        let mut selections = self.selections.clone();
        let line = format!("\\usepackage{what}\n");
        self.buffer.replace_range(&mut selections, at, at, &line);
        let length = line.chars().count();
        // The caret stays on the words it was on.
        let shifted: Vec<Selection> = self
            .selections
            .iter()
            .map(|s| Selection {
                anchor: s.anchor + length,
                head: s.head + length,
                goal: s.goal,
            })
            .collect();
        if let Some(first) = shifted.first() {
            self.selections.set_single(*first);
            for s in &shifted[1..] {
                self.selections.add(*s);
            }
        }
    }

    /// Turns tracking on or off. A paper needs the package that prints its marks.
    pub fn toggle_tracking(&mut self) -> bool {
        self.tracking = !self.tracking;
        let text = self.buffer.text();
        if self.tracking
            && self.dialect() == Dialect::Latex
            && !text.contains("{changes}")
            && let Some(at) = text.find("\\begin{document}")
        {
            let at = text[..at].chars().count();
            let mut selections = self.selections.clone();
            self.buffer
                .replace_range(&mut selections, at, at, "\\usepackage{changes}\n");
        }
        self.tracking
    }

    /// Apply the window's own selections using the same suggestion
    /// planner as the rendered editor. A state pane displays source, so
    /// there are no hidden row prefixes to delete.
    pub(crate) fn state_suggestion(
        &mut self,
        selections: &mut Selections,
        step: &cellix_wire::state::CaretStep,
    ) -> Result<Option<String>, String> {
        use cellix_wire::state::CaretStep;
        std::mem::swap(&mut self.selections, selections);
        self.stand_whole();
        let reply = match step {
            CaretStep::Insert(text) if self.tracking => {
                if text.is_empty() {
                    self.tracked_delete(&self.selections.clone(), false, None);
                } else {
                    let text = self.with_its_ends(&cellix_core::line_end::plain(text));
                    self.tracked_type(&text);
                }
                Ok(None)
            }
            CaretStep::Delete { forward } if self.tracking => {
                self.tracked_delete(&self.selections.clone(), *forward, Some(&[]));
                Ok(None)
            }
            CaretStep::SettleChange { accept, all } => {
                let count = if *all {
                    self.settle_all_changes(*accept)
                } else if let Some(change) = self.change_at_caret() {
                    self.settle(&change, *accept);
                    1
                } else {
                    0
                };
                if count == 0 {
                    Err("No suggestion here".into())
                } else {
                    let what = if *accept { "Accepted" } else { "Rejected" };
                    Ok(Some(format!(
                        "{what} {count} {}",
                        if count == 1 { "change" } else { "changes" }
                    )))
                }
            }
            _ => Err("Tracking changed. Check the document and try again".into()),
        };
        std::mem::swap(&mut self.selections, selections);
        self.selections.clamp(self.buffer.rope().len_chars());
        reply
    }

    /// Takes out what's selected, as a suggestion if changes are being tracked.
    pub fn cut_selection(&mut self) {
        self.stand_whole();
        if self.tracking && self.rendered {
            // Where nothing is selected, nothing was copied either.
            self.tracked_delete(&self.selections.clone(), false, None);
        } else {
            self.buffer.replace(&mut self.selections, "");
        }
    }

    /// Puts what's pasted, whose lines end in `\n`, at the caret or over what's selected, each
    /// line ending as the file's own do; as a suggestion if changes are being tracked.
    pub fn paste(&mut self, text: &str) {
        let text = self.with_its_ends(text);
        self.paste_as_is(&text);
    }

    /// The same, letter for letter: a line's end in a file's name is part of the name.
    pub fn paste_as_is(&mut self, text: &str) {
        self.stand_whole();
        if self.tracking && self.rendered {
            self.tracked_type(text);
        } else {
            self.buffer.replace(&mut self.selections, text);
        }
    }

    /// The line's end that the character at `at` is part of, whole, or that character alone.
    fn whole_at(&self, at: usize) -> (usize, usize) {
        let rope = self.buffer.rope();
        let start = match self.char_at(at) {
            Some('\n') => cellix_core::line_end::before(rope, at + 1),
            _ => at,
        };
        (start, cellix_core::line_end::after(rope, start))
    }

    /// Makes edits, worked out on the text as it is and in order, as one step to undo, with a
    /// caret in each.
    fn track(&mut self, plans: Vec<Tracked>) {
        let (mut edits, mut placed, mut shift) = (Vec::new(), Vec::new(), 0isize);
        for plan in plans {
            let at = (plan.from as isize + shift) as usize;
            placed.push(Selection::cursor(at + plan.caret));
            shift += plan.text.chars().count() as isize - (plan.to - plan.from) as isize;
            if plan.from < plan.to || !plan.text.is_empty() {
                edits.push((plan.from, plan.to, plan.text));
            }
        }
        self.buffer
            .edit_ranges_placing(&mut self.selections, &edits, placed);
    }

    /// What's from `from` to `to` crossed out, and where what's put over it goes in that: behind
    /// the first line's words. A line's end is no word: it stays as it is, outside the marks.
    fn crossed(&self, from: usize, to: usize) -> (String, usize) {
        let (open, close) = self.syntax().deletion();
        let text = self.buffer.rope().slice(from..to).to_string();
        let mut behind = None;
        let lines = text.split_inclusive('\n').map(|line| {
            // A carriage return by itself is a character like any other.
            let words = (line.strip_suffix("\r\n"))
                .or_else(|| line.strip_suffix('\n'))
                .unwrap_or(line);
            let end = &line[words.len()..];
            let marked = if words.is_empty() {
                String::new()
            } else {
                format!("{open}{words}{close}")
            };
            behind.get_or_insert(marked.chars().count());
            format!("{marked}{end}")
        });
        let crossed = lines.collect();
        (crossed, behind.unwrap_or(0))
    }

    /// Adds text as a suggestion at each caret, joining the one it's at the end of, or over what
    /// each selection holds.
    fn tracked_type(&mut self, text: &str) {
        self.stand_whole();
        let changes = self.changes();
        let (open, close) = self.syntax().insertion();
        let (opening, closing) = (open.chars().count(), close.chars().count());
        let long = text.chars().count();
        let plan = |s: &Selection| {
            let whole = format!("{open}{text}{close}");
            if !s.is_empty() {
                let (mut crossed, behind) = self.crossed(s.start(), s.end());
                let byte = crossed.char_indices().nth(behind);
                crossed.insert_str(byte.map_or(crossed.len(), |(byte, _)| byte), &whole);
                return Tracked {
                    from: s.start(),
                    to: s.end(),
                    text: crossed,
                    caret: behind + opening + long,
                };
            }
            // A caret inside something crossed out stands after it.
            let inside = |c: &&Change| c.kind == Kind::Delete && c.start < s.head && s.head < c.end;
            let head = changes.iter().find(inside).map_or(s.head, |c| c.end);
            let joins = |c: &&Change| c.kind == Kind::Insert && c.start < head && head <= c.end;
            let (at, text, caret) = match changes.iter().find(joins) {
                Some(change) => (head.min(change.end - closing), text.to_string(), long),
                None => (head, whole, opening + long),
            };
            Tracked {
                from: at,
                to: at,
                text,
                caret,
            }
        };
        let mut plans: Vec<Tracked> = self.selections.iter().map(plan).collect();
        plans.sort_by_key(|plan| plan.from);
        let mut apart: Vec<Tracked> = Vec::new();
        for mut plan in plans {
            if let Some(last) = apart.last() {
                // Two carets inside one crossing out both stand after it: that's one place.
                if (last.from, last.to) == (plan.from, plan.to) {
                    continue;
                }
                // And one may stand in what's selected behind it by that.
                plan.from = plan.from.max(last.to);
                plan.to = plan.to.max(plan.from);
            }
            apart.push(plan);
        }
        self.track(apart);
    }

    /// Crosses out what's selected `from` each place, and what's next to each caret on the page
    /// of these rows, if there are any: without, a caret takes nothing. The editor's own
    /// selections are only what an undo gives back. Words a suggestion added simply go, since
    /// nobody has seen them yet.
    fn tracked_delete(&mut self, from: &Selections, forward: bool, page: Option<&[Row]>) {
        let changes = self.changes();
        let mut takes: Vec<Take> = (from.iter())
            .map(|s| {
                let selected = Take {
                    from: s.start(),
                    to: s.end(),
                    how: if s.is_empty() {
                        Taken::Nothing
                    } else {
                        Taken::Selected
                    },
                };
                page.filter(|_| s.is_empty())
                    .and_then(|rows| self.taken_at(rows, s.head, forward, &changes))
                    .unwrap_or(selected)
            })
            .collect();
        takes.sort_by_key(|take| (take.from, std::cmp::Reverse(take.to), take.how));
        takes.dedup_by(|b, a| (b.from, b.to) == (a.from, a.to));
        // The last of a suggestion takes its marks with it, whichever carets took it.
        let (added_open, added_close) = self.syntax().insertion();
        for change in changes.iter().filter(|c| c.kind == Kind::Insert) {
            let from = change.start + added_open.chars().count();
            let to = change.end - added_close.chars().count();
            let of_it =
                |take: &&Take| take.how == Taken::Gone && from <= take.from && take.to <= to;
            let gone = covered(takes.iter().filter(of_it).map(|t| (t.from, t.to)));
            if gone > 0 && gone >= to - from {
                takes.retain(|take| !of_it(&take));
                takes.push(Take {
                    from: change.start,
                    to: change.end,
                    how: Taken::Gone,
                });
            }
        }
        takes.sort_by_key(|take| (take.from, std::cmp::Reverse(take.to), take.how));
        let mut apart: Vec<Take> = Vec::new();
        for mut take in takes {
            if let Some(last) = apart.last_mut() {
                // What another takes whole goes with that.
                if take.to <= last.to && take.from < last.to {
                    continue;
                }
                if take.from < last.to {
                    // Partly: a suggestion goes whole, and what's selected beside it is crossed.
                    if take.how == Taken::Gone {
                        last.to = take.from;
                    } else {
                        take.from = last.to;
                    }
                } else if take.from == last.to
                    && take.how.is_crossed()
                    && last.how.is_crossed()
                    && (take.how == Taken::Next || last.how == Taken::Next)
                {
                    last.to = take.to;
                    last.how = last.how.max(take.how);
                    continue;
                }
            }
            apart.push(take);
        }
        let opening = self.syntax().deletion().0.chars().count();
        let plans = (apart.iter().enumerate())
            .map(|(index, take)| {
                let &Take { from, to, how } = take;
                if !how.is_crossed() {
                    let text = String::new();
                    return Tracked {
                        from,
                        to,
                        text,
                        caret: 0,
                    };
                }
                let (text, _) = self.crossed(from, to);
                // Next to a crossing out, it joins that one.
                let joins = !forward
                    && how == Taken::Next
                    && (changes.iter()).any(|c| c.kind == Kind::Delete && c.start == to)
                    && (apart.get(index + 1)).is_none_or(|next| next.from >= to + opening);
                if joins {
                    let gone = self.buffer.rope().slice(from..to);
                    return Tracked {
                        from,
                        to: to + opening,
                        text: format!("{}{gone}", self.syntax().deletion().0),
                        caret: 0,
                    };
                }
                let caret = if forward && how == Taken::Next {
                    text.chars().count()
                } else {
                    0
                };
                Tracked {
                    from,
                    to,
                    text,
                    caret,
                }
            })
            .collect();
        self.track(plans);
    }

    /// What a caret at `head` takes of what's before it, or after it: a character, a line's end,
    /// the hidden marks a line starts with, or all of an empty suggestion. None at the text's edge.
    fn taken_at(
        &self,
        rows: &[Row],
        head: usize,
        forward: bool,
        changes: &[Change],
    ) -> Option<Take> {
        // Step over what's already crossed out, as the page shows it as gone.
        let settled = changes.iter().find(|c| {
            c.kind == Kind::Delete
                && if forward {
                    c.start <= head && head < c.end
                } else {
                    c.start < head && head <= c.end
                }
        });
        let head = settled.map_or(head, |c| if forward { c.end } else { c.start });
        let at = if forward { head } else { head.checked_sub(1)? };
        self.char_at(at)?;
        let (added_open, added_close) = self.syntax().insertion();
        let inner = |c: &Change| {
            (c.start + added_open.chars().count())..(c.end - added_close.chars().count())
        };
        let added = changes.iter().find(|c| {
            c.kind == Kind::Insert && (inner(c).contains(&at) || (!forward && head == c.end))
        });
        // The marks go whole, as they do with nothing tracked: the page shows none of them, and
        // with the space alone crossed out it's a heading no more, and shows its hashes.
        if !forward && let Some(from) = self.marks_before(rows, head) {
            let how = match added {
                Some(change) if inner(change).contains(&from) => Taken::Gone,
                _ => Taken::Next,
            };
            return Some(Take {
                from,
                to: head,
                how,
            });
        }
        let (from, to, how) = match added {
            Some(change) if inner(change).is_empty() => (change.start, change.end, Taken::Gone),
            Some(change) => {
                let last = inner(change).end - 1;
                let (from, to) = self.whole_at(if head == change.end { last } else { at });
                (from, to, Taken::Gone)
            }
            None => {
                let (from, to) = self.whole_at(at);
                let how = if self.char_at(to - 1) == Some('\n') {
                    Taken::Gone
                } else {
                    Taken::Next
                };
                (from, to, how)
            }
        };
        Some(Take { from, to, how })
    }

    /// The line that names the image the caret is on. A paper's figure counts as a whole.
    fn image_line_at_caret(&self) -> Option<usize> {
        let head = self.selections.primary().head;
        let rope = self.buffer.rope();
        let line = rope.char_to_line(head);
        if self.dialect() == Dialect::Markdown {
            return cellix_doc::figure::image_line(&self.line_text(line)).map(|_| line);
        }
        let names = |n: &usize| self.line_text(*n).contains("\\includegraphics");
        if names(&line) {
            return Some(line);
        }
        let opens = |n: &usize| self.line_text(*n).contains("\\begin{figure");
        let closes = |n: &usize| self.line_text(*n).contains("\\end{figure");
        let first = (0..=line).rev().find(opens)?;
        let last = (line..rope.len_lines()).find(closes)?;
        (first..=last).find(names)
    }

    /// The text under a press, without opening anything on the machine that draws it.
    pub fn page_link(&self, at: usize) -> Option<cellix_components::links::PageLink> {
        use cellix_components::links::PageLink;
        let rope = self.buffer.rope();
        let at = at.min(rope.len_chars());
        let line = rope.char_to_line(at);
        let text = rope.line(line).to_string();
        let column = at - rope.line_to_char(line);
        if let Some(address) = crate::rendered::link_at(text.trim_end(), column) {
            return Some(PageLink::from_address(address));
        }
        let latex = self.dialect() == Dialect::Latex;
        // A press on what a citation or a reference prints goes to its entry or its label.
        if latex && let Some((slot, key)) = cellix_doc::latex::key_under(&text, column) {
            let label = slot == cellix_doc::latex::Slot::Ref;
            return Some(PageLink::Key { key, label });
        }
        let (file, line) = cellix_components::links::place_in(text.trim_end(), column)?;
        // A command and its braces read as a path with a backslash in it.
        if latex && file.contains(['\\', '{', '}']) {
            return None;
        }
        Some(PageLink::Path(file, line))
    }

    pub fn menu_about(&self, notebook: bool) -> cellix_components::page_menu::About {
        cellix_components::page_menu::About {
            selected: self.selected_text().is_some(),
            change: self.change_at_caret().is_some(),
            image: self.image_at_caret(),
            notebook,
            table: self.table_at_caret().is_some(),
            block: self.cell_block(),
            data: !self.dialect().is_writing(),
            latex: self.dialect() == Dialect::Latex,
        }
    }

    pub fn image_at_caret(&self) -> bool {
        self.image_line_at_caret().is_some()
    }

    /// Puts a new line in place of the image's, leaving the caret where the line starts so
    /// the picture shows again.
    fn rewrite_image(&mut self, line: usize, text: &str) {
        let start = self.buffer.rope().line_to_char(line);
        let end = start + self.line_len(line);
        self.buffer
            .replace_range(&mut self.selections, start, end, text);
        self.selections.set_single(Selection::cursor(start));
    }

    /// Sets how much of the page the image at the caret takes, in percent.
    pub fn set_image_width(&mut self, percent: u32) {
        let Some(line) = self.image_line_at_caret() else {
            return;
        };
        let text = self.line_text(line);
        let sized = if self.dialect() == Dialect::Latex {
            cellix_doc::figure::set_graphics_width(&text, percent)
        } else {
            cellix_doc::figure::set_width(&text, percent)
        };
        if let Some(sized) = sized {
            self.rewrite_image(line, &sized);
        }
    }

    /// Shows another file in the image's place, keeping its words and size.
    pub fn replace_image(&mut self, path: &str) {
        let Some(line) = self.image_line_at_caret() else {
            return;
        };
        let text = self.line_text(line);
        let replaced = if self.dialect() == Dialect::Latex {
            cellix_doc::figure::set_graphics_path(&text, path)
        } else {
            cellix_doc::figure::set_path(&text, path)
        };
        if let Some(replaced) = replaced {
            self.rewrite_image(line, &replaced);
        }
    }

    /// Takes the image out, with the figure around it in a paper.
    pub fn remove_image(&mut self) {
        let Some(line) = self.image_line_at_caret() else {
            return;
        };
        let rope = self.buffer.rope();
        let (mut first, mut last) = (line, line);
        if self.dialect() == Dialect::Latex {
            let opens = |n: &usize| self.line_text(*n).contains("\\begin{figure");
            let closes = |n: &usize| self.line_text(*n).contains("\\end{figure");
            if let (Some(a), Some(b)) = (
                (0..=line).rev().find(opens),
                (line..rope.len_lines()).find(closes),
            ) {
                (first, last) = (a, b);
            }
        }
        let start = rope.line_to_char(first);
        let end = rope.line_to_char((last + 1).min(rope.len_lines() - 1));
        let end = end.max(start + self.line_text(last).chars().count());
        self.buffer
            .replace_range(&mut self.selections, start, end, "");
        self.selections.set_single(Selection::cursor(start));
    }

    /// Adds a diagram below this line, with the caret in its source to go on writing.
    pub fn insert_diagram(&mut self, language: &str, source: &str) {
        let block = format!("```{language}\n{source}\n```");
        self.insert_block(&block, language.chars().count() + 4);
    }

    /// Types text where the caret is.
    pub fn insert_text(&mut self, text: &str) {
        self.stand_whole();
        self.buffer.replace(&mut self.selections, text);
    }

    /// Whether the caret is inside a formula showing as source.
    pub fn in_formula(&self) -> bool {
        self.page
            .borrow()
            .as_ref()
            .is_some_and(|p| p.open.is_some())
    }

    /// Inserts a symbol or template. Inside a formula it goes in where the caret is, and
    /// anywhere else it starts a new formula.
    pub fn insert_math(&mut self, symbol: &Symbol) {
        self.stand_whole();
        let display = if self.dialect() == Dialect::Latex {
            ("\\begin{equation}\n", "\n\\end{equation}")
        } else {
            ("$$\n", "\n$$")
        };
        let (open, close, block) = match (self.in_formula(), symbol.block) {
            (true, _) => ("", "", false),
            (false, true) => (display.0, display.1, true),
            (false, false) => ("$", "$", false),
        };
        let chars = symbol.text.chars().count();
        let caret = symbol.caret.min(chars) + open.chars().count();
        // What's selected goes in the template's first slot, rather than being replaced.
        let selected = self.selected_text().unwrap_or_default();
        let slot = symbol.caret < chars && !selected.is_empty();
        let body = if slot {
            let at: String = symbol.text.chars().take(symbol.caret).collect();
            let rest: String = symbol.text.chars().skip(symbol.caret).collect();
            format!("{at}{selected}{rest}")
        } else {
            symbol.text.to_string()
        };
        let text = format!("{open}{body}{close}");
        if block {
            self.insert_block(&text, caret);
            return;
        }
        let primary = self.selections.primary();
        let (start, end) = (primary.start(), primary.end());
        self.buffer
            .replace_range(&mut self.selections, start, end, &text);
        self.selections.set_single(Selection::cursor(start + caret));
    }

    /// The `tabular` the caret is in, read the same way as a Markdown table.
    fn tabular_at_caret(&self) -> Option<(usize, usize, usize, usize)> {
        let head = self.selections.primary().head;
        let rope = self.buffer.rope();
        let line = rope.char_to_line(head);
        let first = (0..=line)
            .rev()
            .find(|n| self.line_text(*n).contains("\\begin{tabular"))?;
        let last =
            (line..rope.len_lines()).find(|n| self.line_text(*n).contains("\\end{tabular"))?;
        let row = (first..line)
            .filter(|n| self.line_text(*n).contains("\\\\"))
            .count();
        let before: String = self
            .line_text(line)
            .chars()
            .take(head - rope.line_to_char(line))
            .collect();
        Some((first, last, row, before.matches('&').count()))
    }

    /// The table the caret is in, as its first and last lines and the caret's row and
    /// column, with the header as row zero and the rule left out.
    pub fn table_at_caret(&self) -> Option<(usize, usize, usize, usize)> {
        if self.dialect() == Dialect::Latex {
            return self.tabular_at_caret();
        }
        if let Dialect::Data(separator) = self.dialect() {
            let head = self.selections.primary().head;
            let rope = self.buffer.rope();
            let line = rope.char_to_line(head);
            let last = (0..rope.len_lines())
                .rev()
                .find(|n| !self.line_text(*n).is_empty())
                .unwrap_or(0);
            let before = rope.slice(rope.line_to_char(line)..head).to_string();
            return Some((
                0,
                last,
                line,
                cellix_doc::table::field_of(&before, separator),
            ));
        }
        let head = self.selections.primary().head;
        let rope = self.buffer.rope();
        let line = rope.char_to_line(head);
        if let Some((first, last)) = self.html_table_lines(line) {
            let text = self.line_text(line).to_ascii_lowercase();
            if !text.contains("<tr") {
                return None;
            }
            let row = (first..line)
                .filter(|n| self.line_text(*n).to_ascii_lowercase().contains("<tr"))
                .count();
            let before: String = text.chars().take(head - rope.line_to_char(line)).collect();
            let cells = before.matches("<td").count() + before.matches("<th").count();
            return Some((first, last, row, cells.saturating_sub(1)));
        }
        let has_pipe = |n: usize| n < rope.len_lines() && self.line_text(n).contains('|');
        if !has_pipe(line) {
            return None;
        }
        let first = (0..=line)
            .rev()
            .take_while(|n| has_pipe(*n))
            .last()
            .unwrap_or(line);
        let last = (line..rope.len_lines())
            .take_while(|n| has_pipe(*n))
            .last()
            .unwrap_or(line);
        let rule = self.line_text(first + 1);
        let is_rule = |c: char| "|-: ".contains(c);
        if last == first || !rule.contains('-') || !rule.chars().all(is_rule) {
            return None;
        }
        let column = head - rope.line_to_char(line);
        let before: String = self.line_text(line).chars().take(column).collect();
        let pipes = before.matches('|').count().saturating_sub(1);
        let row = match line - first {
            0 => 0,
            1 => 1,
            below => below - 1,
        };
        Some((first, last, row, pipes))
    }

    /// Changes the table the caret is in, and leaves the caret in the cell that matters.
    pub fn edit_table(&mut self, edit: TableEdit) {
        self.stand_whole();
        let Some((first, last, row, column)) = self.table_at_caret() else {
            return;
        };
        let rope = self.buffer.rope();
        let start = rope.line_to_char(first);
        let end = rope.line_to_char(last) + self.line_text(last).chars().count();
        // It's rebuilt with `\n`, and has its own ends again as it's put back.
        let own = self.ends_between(first, last);
        let raw = rope.slice(start..end).to_string();
        let text = raw.replace("\r\n", "\n");
        let with_ends = |table: &str, at: usize| {
            let (table, at) = ending_so(table, at, own);
            (table, start + at)
        };
        let behind = cellix_core::line_end::after(rope, end);
        if let Dialect::Data(separator) = self.dialect() {
            if let Some((table, at)) =
                cellix_doc::table::edit_rows(&text, separator, row, column, edit)
            {
                let (table, at) = with_ends(&table, at);
                self.buffer
                    .replace_range(&mut self.selections, start, end, &table);
                self.selections.set_single(Selection::cursor(at));
            }
            return;
        }
        if self.html_table_lines(first).is_some() {
            let head = self.selections.primary().head.saturating_sub(start);
            let before: String = raw.chars().take(head).collect();
            let inside = before.replace("\r\n", "\n").chars().count();
            let Some(mut table) = cellix_doc::cells::Table::html(&text) else {
                return;
            };
            let Some(place) = table.locate(inside) else {
                return;
            };
            match table.edit(edit, place) {
                Some((table, at)) => {
                    let (table, at) = with_ends(&table, at);
                    self.buffer
                        .replace_range(&mut self.selections, start, end, &table);
                    self.selections.set_single(Selection::cursor(at));
                }
                None if matches!(
                    edit,
                    TableEdit::Delete | TableEdit::DeleteRow | TableEdit::DeleteColumn
                ) =>
                {
                    self.buffer
                        .replace_range(&mut self.selections, start, behind, "");
                    self.selections.set_single(Selection::cursor(start));
                }
                None => {}
            }
            return;
        }
        if self.dialect() == Dialect::Latex {
            let table = cellix_doc::latex::edit_tabular(&text, row, column, edit);
            let table = table.unwrap_or_default();
            let row = row + usize::from(edit == TableEdit::RowBelow);
            let column = column + usize::from(edit == TableEdit::ColumnRight);
            let at = cellix_doc::latex::tabular_cell_offset(&table, row, column);
            let (table, at) = with_ends(&table, at);
            self.buffer
                .replace_range(&mut self.selections, start, end, &table);
            self.selections.set_single(Selection::cursor(at));
            return;
        }
        match cellix_doc::table::apply(&text, row, column, edit) {
            Some((table, row, column)) => {
                let at = cellix_doc::table::cell_offset(&table, row, column);
                let (table, at) = with_ends(&table, at);
                self.buffer
                    .replace_range(&mut self.selections, start, end, &table);
                self.selections.set_single(Selection::cursor(at));
            }
            None => {
                // Whatever's after the table closes up behind it.
                self.buffer
                    .replace_range(&mut self.selections, start, behind, "");
                self.selections.set_single(Selection::cursor(start));
            }
        }
    }

    /// The HTML table a line of Markdown is in, as its `<table>` and `</table>` lines.
    fn html_table_lines(&self, line: usize) -> Option<(usize, usize)> {
        if !matches!(self.dialect(), Dialect::Markdown) {
            return None;
        }
        /// How far a table's rows reach, at most, from either of its ends.
        const REACH: usize = 500;
        let rope = self.buffer.rope();
        let lower = |n: usize| self.line_text(n).to_ascii_lowercase();
        let first = (line.saturating_sub(REACH)..=line)
            .rev()
            .find(|n| lower(*n).trim_start().starts_with("<table"))?;
        if (first..line).any(|n| lower(n).contains("</table>")) {
            return None;
        }
        let last =
            (line..rope.len_lines().min(line + REACH)).find(|n| lower(*n).contains("</table>"))?;
        Some((first, last))
    }

    /// The row and column of a Markdown table's cell a position is in.
    fn pipe_place(&self, first: usize, pos: usize) -> (usize, usize) {
        let rope = self.buffer.rope();
        let line = rope.char_to_line(pos);
        let before: String = self
            .line_text(line)
            .chars()
            .take(pos - rope.line_to_char(line))
            .collect();
        let column = before.matches('|').count().saturating_sub(1);
        let row = (line - first).saturating_sub(1);
        (row, column)
    }

    /// What the selection takes of the table the caret is in: its cells from one place to
    /// another, as a sheet takes them, however the text runs between.
    pub fn cell_block(&self) -> Option<CellBlock> {
        let (first, last, ..) = self.table_at_caret()?;
        let form = match self.dialect() {
            Dialect::Latex => CellForm::Tex,
            Dialect::Markdown if self.html_table_lines(first).is_some() => CellForm::Html,
            Dialect::Markdown => CellForm::Markdown,
            _ => return None,
        };
        let rope = self.buffer.rope();
        let start = rope.line_to_char(first);
        let end = rope.line_to_char(last) + self.line_text(last).chars().count();
        let text = rope.slice(start..end).to_string();
        let table = match form {
            CellForm::Tex => cellix_doc::cells::Table::tex(&text)?,
            CellForm::Html => cellix_doc::cells::Table::html(&text)?,
            CellForm::Markdown => cellix_doc::cells::Table::from_markdown(&text)?,
        };
        // A selection that ends at a cell's first letter has reached that cell.
        let primary = self.selections.primary();
        let (from, to) = (primary.start(), primary.end());
        let (from, to) = (from.clamp(start, end), to.clamp(start, end));
        let place = |pos: usize| match form {
            CellForm::Markdown => Some(self.pipe_place(first, pos)),
            _ => table.locate(pos - start),
        };
        let (a, b) = (place(from)?, place(to)?);
        let area = table.grid.grown(Area::between(a, b));
        let merged = (area.top..=area.bottom).any(|row| {
            (area.left..=area.right).any(|column| {
                table
                    .grid
                    .cell(row, column)
                    .is_some_and(cellix_doc::cells::Cell::merged)
            })
        });
        Some(CellBlock {
            form,
            from: a,
            to: b,
            cells: table.grid.count(area),
            merged,
        })
    }

    /// Merges, splits or colours the cells the selection takes, as one step to undo. A
    /// Markdown table becomes an HTML table to do it. A paper's preamble in this file gets
    /// what the table now needs; what's returned is what it needs that this file can't load,
    /// having no preamble of its own.
    pub fn edit_cells(&mut self, edit: CellEdit) -> Option<Vec<Package>> {
        self.stand_whole();
        if self.buffer.read_only {
            return None;
        }
        let block = self.cell_block()?;
        let (first, last, ..) = self.table_at_caret()?;
        let rope = self.buffer.rope();
        let start = rope.line_to_char(first);
        let end = rope.line_to_char(last) + self.line_text(last).chars().count();
        let own = self.ends_between(first, last);
        let text = rope.slice(start..end).to_string().replace("\r\n", "\n");
        let mut table = match block.form {
            CellForm::Tex => cellix_doc::cells::Table::tex(&text)?,
            CellForm::Html => cellix_doc::cells::Table::html(&text)?,
            CellForm::Markdown => cellix_doc::cells::Table::from_markdown(&text)?,
        };
        let (written, caret) = table.apply(edit, block.from, block.to)?;
        let (written, caret) = ending_so(&written, caret, own);
        let mut packages = if block.form == CellForm::Tex {
            Package::needed(&written)
        } else {
            Vec::new()
        };
        let mut edits = vec![(start, end, written)];
        let mut shift = 0isize;
        if !packages.is_empty()
            && let Some(more) = cellix_doc::cells::preamble_edits(&self.buffer.text(), &packages)
        {
            let more: Vec<_> = (more.into_iter())
                .map(|(from, to, inserted)| (from, to, self.with_its_ends(&inserted)))
                .collect();
            for (from, to, inserted) in &more {
                if *to <= start {
                    shift += inserted.chars().count() as isize - (to - from) as isize;
                }
            }
            edits.extend(more);
            packages.clear();
        }
        edits.sort_by_key(|edit| edit.0);
        self.buffer.edit_ranges(&mut self.selections, &edits);
        let at = (start as isize + shift) as usize + caret;
        self.selections.set_single(Selection::cursor(at));
        Some(packages)
    }

    /// What kind of paragraph the caret is in, and which formats it's already in.
    pub fn caret_formats(&self) -> (&'static str, Vec<Format>) {
        let head = self.selections.primary().head;
        let rope = self.buffer.rope();
        let line = self.line_text(rope.char_to_line(head));
        let hashes = line.chars().take_while(|c| *c == '#').count();
        let trimmed = line.trim_start();
        let digits = trimmed.chars().take_while(char::is_ascii_digit).count();
        let mut active = Vec::new();
        if trimmed.starts_with("- [") {
            active.push(Format::Task);
        } else if trimmed.starts_with("- ") || trimmed.starts_with("* ") {
            active.push(Format::Bullet);
        } else if digits > 0 && trimmed[digits..].starts_with(". ") {
            active.push(Format::Numbered);
        } else if trimmed.starts_with("> ") {
            active.push(Format::Quote);
        }
        let cache = self.page.borrow();
        let rows = cache.as_ref().map(|p| p.rows.clone());
        let at = rows.iter().flat_map(|r| r.iter()).find_map(|row| {
            row.glyphs
                .iter()
                .find(|g| g.at == Some(head) || g.at.map(|a| a + 1) == Some(head))
        });
        if let Some(glyph) = at {
            if glyph.font.bold && hashes == 0 {
                active.push(Format::Bold);
            }
            if glyph.font.italic {
                active.push(Format::Italic);
            }
            if glyph.tone == Tone::Code {
                active.push(Format::Code);
            }
            if glyph.tone == Tone::Link {
                active.push(Format::Link);
            }
        }
        let style = match hashes {
            1 => "Heading 1",
            2 => "Heading 2",
            3 => "Heading 3",
            4 => "Heading 4",
            5 => "Heading 5",
            6 => "Heading 6",
            _ => "Text",
        };
        (style, active)
    }

    /// Puts the selected lines in a fenced block, with the caret on its first line.
    fn fence_lines(&mut self) {
        self.stand_whole();
        let primary = self.selections.primary();
        let rope = self.buffer.rope();
        let first = rope.char_to_line(primary.start());
        let last = rope.char_to_line(primary.end());
        let start = rope.line_to_char(first);
        let end = rope.line_to_char(last) + self.line_text(last).chars().count();
        let inner = rope.slice(start..end).to_string();
        let text = format!("```\n{inner}\n```");
        self.buffer
            .replace_range(&mut self.selections, start, end, &text);
        self.selections.set_single(Selection::cursor(start + 4));
    }

    /// Adds a new table below this line, with its first heading selected to type over.
    pub fn insert_table(&mut self, rows: usize, columns: usize) {
        self.stand_whole();
        if self.dialect() == Dialect::Latex {
            let table = cellix_doc::latex::new_table(rows, columns);
            let first = table.find("Column 1").unwrap_or(0);
            self.insert_block(&table, first);
            return;
        }
        let table = cellix_doc::table::new_table(rows, columns);
        self.insert_block(&table, 2);
        let head = self.selections.primary().head;
        self.selections.set_single(Selection {
            anchor: head,
            head: head + "Column 1".len(),
            goal: None,
        });
    }

    /// Moves the selection's end to a place and keeps where it started, as a drag and a
    /// Shift+click do. On a page, an end on a formula or a picture takes in the whole of it,
    /// so it stays a picture, selected, rather than opening to half its source. One already
    /// open, showing its source, is text like any other.
    pub fn extend_selection_to(&mut self, at: usize) {
        let anchor = self.selections.primary().anchor;
        let picture = self.rendered.then(|| {
            let page = self.page.borrow();
            let page = page.as_ref()?;
            let inside = |s: &(usize, usize)| s.0 < at && at < s.1 && Some(*s) != page.open;
            page.spans.iter().copied().find(inside)
        });
        let picture = picture.flatten();
        let head = match picture {
            Some((start, end)) if at != anchor => {
                if anchor < at {
                    end
                } else {
                    start
                }
            }
            _ => at,
        };
        self.selections.set_single(Selection {
            anchor,
            head,
            goal: None,
        });
    }

    /// Selects the word at a place, as a double click does.
    pub fn select_word_at(&mut self, at: usize) {
        let (start, end) = self.buffer.word_at(at);
        self.selections.set_single(Selection {
            anchor: start,
            head: end,
            goal: None,
        });
    }

    /// Selects the whole line at a place, as a triple click does.
    pub fn select_line_at(&mut self, at: usize) {
        let rope = self.buffer.rope();
        let line = rope.char_to_line(at);
        let start = rope.line_to_char(line);
        let end = if line + 1 < rope.len_lines() {
            rope.line_to_char(line + 1)
        } else {
            rope.len_chars()
        };
        self.selections.set_single(Selection {
            anchor: start,
            head: end,
            goal: None,
        });
    }

    /// Whether this file has a page to show, whichever view it's in.
    pub fn has_page(&self) -> bool {
        self.buffer.path().is_some_and(|p| Dialect::of(p).is_some())
    }

    pub fn selected_text(&self) -> Option<String> {
        let rope = self.buffer.rope();
        let parts: Vec<String> = self
            .selections
            .iter()
            .filter(|s| !s.is_empty())
            .map(|s| rope.slice(s.start()..s.end()).to_string())
            .collect();
        (!parts.is_empty()).then(|| parts.join("\n"))
    }

    pub fn draw(
        &self,
        grid: &mut Grid,
        area: Rect,
        theme: &Theme,
        focused: bool,
        registry: &Registry,
        marks: &Marks,
    ) {
        let full = area;
        let area = self.text_area(full);
        self.view_rows.set(area.h);
        self.view_width.set(area.w);
        let dark = !theme.is_light();
        if self.dark.replace(dark) != dark {
            self.forget_page();
            let mut library = self.library.borrow_mut();
            let (held, notes) = (
                std::mem::take(&mut library.held),
                std::mem::take(&mut library.notes),
            );
            *library = Library::default();
            (library.held, library.notes) = (held, notes);
        }
        if self.rendered {
            self.draw_page(grid, area, theme, focused, marks);
            if self.shows_minimap(full) {
                self.draw_minimap(grid, full, theme);
            } else {
                let track = Rect::new(area.right(), area.y, 1, area.h);
                self.draw_scrollbar(grid, track, self.page(area).len(), theme);
            }
            return;
        }
        let rows = self.code_rows(area.w);
        let track = Rect::new(self.screen_area(full).right(), area.y, 1, area.h);
        if !self.shows_minimap(full) {
            self.draw_scrollbar(grid, track, rows.len(), theme);
        }
        let scale = self.code_scale();
        if scale != 1.0 {
            // Zoomed: drawn as it would be in code's own columns, then moved onto the screen's
            // with each column `scale` cells across and its letters painted that much larger.
            let mut columns = Grid::new(area.right(), grid.height(), theme.text);
            columns.roomy = grid.roomy;
            columns.row_air = grid.row_air;
            self.draw_code(&mut columns, area, None, theme, focused, (registry, marks));
            let size = crate::zoom::code_size(self.zoom_shown(), &*self.measure);
            crate::zoom::blit(
                grid,
                &columns,
                self.screen_area(full),
                (area.w, scale),
                size,
            );
            if self.shows_minimap(full) {
                self.draw_minimap(grid, full, theme);
            }
            return;
        }
        self.draw_code(grid, area, Some(full), theme, focused, (registry, marks));
    }

    /// Code's rows in `area`, and the minimap beside them in `full` when there's one.
    fn draw_code(
        &self,
        grid: &mut Grid,
        area: Rect,
        full: Option<Rect>,
        theme: &Theme,
        focused: bool,
        (registry, marks): (&Registry, &Marks),
    ) {
        let rows = self.code_rows(area.w);
        grid.fill(area, theme.text);
        let gutter = self.gutter_width(area.w);
        let rope = self.buffer.rope();
        let current = rope.char_to_line(self.selections.primary().head);
        let left = self.left();
        let mut hint_rows = Vec::new();
        for offset in 0..area.h {
            let Some(laid) = rows.get(self.top + offset as usize) else {
                break;
            };
            let line = laid.line;
            let y = area.y + offset;
            let active = focused && line == current;
            let bg = if active { theme.line } else { theme.text.bg };
            let text_style = cellix_render::Style { bg, ..theme.text };
            grid.fill(Rect::new(area.x, y, area.w, 1), text_style);
            // In its worst problem's colour, from the problems underlined on it.
            let worst = (marks.problems.iter())
                .filter(|problem| problem.0 == line)
                .map(|problem| problem.2)
                .min();
            let number_fg = if let Some(severity) = worst {
                cellix_components::diagnostics::colour(severity, theme)
            } else if active {
                theme.number_active
            } else {
                theme.gutter.fg
            };
            let gutter_style = cellix_render::Style {
                fg: number_fg,
                bg,
                ..theme.gutter
            };
            if laid.first() {
                let number = format!("{:>w$}", line + 1, w = self.number_width(area.w));
                grid.put_str(area.x, y, &number, gutter_style, area.x + gutter);
                if Self::chevron_cells(area.w) > 0 && self.fold_at(line) == Some(true) {
                    let icon = Icon::ChevronRight;
                    self.draw_chevron(grid, (area.x + gutter, y), icon, (gutter_style, theme));
                }
            }
            if laid.first() && marks.comments.contains(&(line + 1)) {
                // The gutter's first column, against the sheet's edge: where there are
                // pictures the mark is painted half a column in from it, and smaller, so it
                // keeps 8 px from that edge and clears a number that starts in the next
                // column. The cell tier shows it in the cell.
                let mark = cellix_render::Style {
                    fg: theme.accent,
                    bg,
                    painted: true,
                    ..theme.gutter
                };
                grid.put_str(area.x, y, "◆", mark, area.x + gutter);
                // The number is set to the right of its columns, the mark's first among them.
                let free = (line + 1).to_string().len() + 1 < self.number_width(area.w);
                let font = cellix_render::Font {
                    mono: true,
                    size: if free {
                        COMMENT_MARK_SIZE
                    } else {
                        COMMENT_MARK_SMALL
                    },
                    ..cellix_render::Font::default()
                };
                let at = (f32::from(area.x) + COMMENT_MARK_IN, f32::from(y));
                grid.text_run(at, f32::from(area.x + 2), "◆", (theme.accent, false), font);
            }

            let len = self.line_len(line);
            let end = laid.end.min(len);
            let skip = if left > 4096 && self.simple_line(line) {
                left.min(end)
            } else {
                0
            };
            let from = laid.start.min(end).max(skip);
            let mut chars = rope.line(line).slice(from..end).chars();
            let mut column = if laid.first() {
                0
            } else {
                self.column_of(rope.line_to_char(line) + from)
            };
            let mut text = String::new();
            // Hints go in the row as it's shown, by where they start on screen and how wide.
            // One where a wrapped row ends shows at the start of the next.
            let origin = column;
            column += skip;
            let mut hinted = 0;
            let start = rope.line_to_char(line);
            let mut shown_hints = Vec::new();
            let screen = |at: usize| laid.indent as isize + (at - origin) as isize - left as isize;
            for i in from..=end {
                if column + hinted >= origin + left + area.w as usize {
                    break;
                }
                if i < end || end == len {
                    for (_, label) in self.hints_in(start + i, start + i + 1) {
                        let at = column + hinted;
                        let cells = self.hint_cells(label).2;
                        // Its letters on cells; with pixels the chip is drawn over blank cells.
                        let shown = label.chars().chain(std::iter::repeat(' '));
                        let blank = std::iter::repeat_n(' ', cells);
                        let letters: Vec<char> = if self.measure.in_cells() {
                            shown.take(cells).collect()
                        } else {
                            blank.collect()
                        };
                        for (n, c) in letters.into_iter().enumerate() {
                            if at + n >= left {
                                text.push(c);
                            }
                        }
                        shown_hints.push((screen(at), label.as_str()));
                        hinted += cells;
                    }
                }
                let Some(c) = chars.next() else {
                    break;
                };
                let width = display_width(c, column, self.indentation.size);
                if column + hinted + width > left {
                    if c == '\t' {
                        text.extend(std::iter::repeat_n(' ', width));
                    } else {
                        text.push(c);
                    }
                }
                column += width;
            }
            let x = area.x + gutter + laid.indent;
            let after = grid.put_str(x, y, &text, text_style, area.right());
            hint_rows.push((y, bg, shown_hints));
            let last_row = rows
                .get(self.top + offset as usize + 1)
                .is_none_or(|r| r.line != line);
            if last_row && self.fold_at(line) == Some(true) {
                self.draw_fold_chip(grid, (after, y), area.right(), line, (text_style, theme));
            }
            let guide = cellix_render::Style {
                fg: theme.guide,
                bg,
                ..theme.text
            };
            let indent = if laid.first() {
                text.chars().take_while(|c| *c == ' ').count()
            } else {
                laid.indent as usize
            };
            for at in (0..indent).step_by(self.indentation.size) {
                let x = area.x + gutter + at as u16;
                if x < area.right() {
                    grid.put_str(x, y, "│", guide, area.right());
                }
            }
        }
        self.draw_highlights(grid, area, gutter, theme, registry);
        if self.bracket_pairs {
            self.draw_brackets(grid, area, gutter, theme, focused);
        }
        self.draw_hints(grid, area, gutter, &hint_rows, theme);
        self.draw_problems(grid, area, (gutter, &rows), &marks.problems, theme);
        if let Some(full) = full.filter(|full| self.shows_minimap(*full)) {
            self.draw_minimap(grid, full, theme);
        }
        for (line, change) in &self.line_changes().1 {
            for index in rows.rows_of(*line) {
                if index >= self.top && index < self.top + area.h as usize {
                    let y = area.y + (index - self.top) as u16;
                    let x = area.x as f32 + gutter as f32 - margin::BEFORE_CODE;
                    self.draw_change(grid, x, y, *change, theme);
                }
            }
        }
        for (start, end) in self.found.iter().copied() {
            let s = Selection {
                anchor: start,
                head: end,
                goal: None,
            };
            self.draw_range(grid, area, (gutter, &rows), &s, (theme.found, None));
        }
        for s in self.selections.iter().filter(|s| !s.is_empty()) {
            // The match Find is on, which Find selected: the blue, ringed where there are
            // pixels, so it's told from the other matches and from a selection.
            let mark = if self.found.contains(&(s.start(), s.end())) {
                (theme.current_match(), Some(theme.focus))
            } else {
                (theme.selection, None)
            };
            self.draw_range(grid, area, (gutter, &rows), s, mark);
        }
        if focused {
            let head = self.selections.primary().head;
            let (row, column) = self.place_of(&rows, head);
            if row >= self.top && column >= left {
                let x = area.x as usize + gutter as usize + column - left;
                let y = area.y as usize + row - self.top;
                if x < area.right() as usize && y < area.bottom() as usize {
                    grid.cursor = Some((x as u16, y as u16));
                }
            }
        }
        self.draw_sticky(grid, area, (gutter, &rows), theme);
    }

    /// Each problem's word underlined in dots of its colour, as a page marks a misspelling,
    /// or its cells underlined on the cell tier: the word where it starts, or the line's
    /// letters where it starts on none. Its line's number takes its worst one's colour from
    /// the same problems: line 2's was red with nothing under `count`, and line 1's warning
    /// tinted nothing (132-task-problems).
    fn draw_problems(
        &self,
        grid: &mut Grid,
        area: Rect,
        (gutter, rows): (u16, &Rows),
        problems: &[(usize, usize, u64)],
        theme: &Theme,
    ) {
        let rope = self.buffer.rope();
        for &(line, column, severity) in problems {
            if line >= rope.len_lines() {
                continue;
            }
            let chars: Vec<char> = self.line_text(line).chars().collect();
            let Some((from, to)) = cellix_components::diagnostics::span(&chars, column) else {
                continue;
            };
            let start = rope.line_to_char(line);
            let colour = cellix_components::diagnostics::colour(severity, theme);
            for (y, a, b) in self.pieces(area, rows, start + from, start + to) {
                let x = (area.x + gutter) as usize + a;
                let width = (b.saturating_sub(a)).min((area.right() as usize).saturating_sub(x));
                if width == 0 {
                    continue;
                }
                cellix_components::diagnostics::underline(
                    grid,
                    Rect::new(x as u16, y, width as u16, 1),
                    colour,
                    self.measure.in_cells(),
                );
            }
        }
    }

    /// Each hint quiet on a chip of its own, as VS Code draws them: on the cell tier the
    /// cells take the chip's colour, and on the pixel tiers a rounded chip sits under smaller
    /// text. The space a hint asks for on either side stays outside the chip.
    #[allow(clippy::type_complexity)]
    fn draw_hints(
        &self,
        grid: &mut Grid,
        area: Rect,
        gutter: u16,
        rows: &[(u16, Rgb, Vec<(isize, &str)>)],
        theme: &Theme,
    ) {
        // Each hint is placed in cells from where the row's text starts, before any it's
        // scrolled past.
        let cells = self.measure.in_cells();
        let left = area.x + gutter;
        for (y, bg, hints) in rows {
            let (fg, chip) = theme.hint(*bg);
            for (at, label) in hints {
                let (lead, wide, total) = self.hint_cells(label);
                let body = label.trim();
                if body.is_empty() {
                    continue;
                }
                if cells {
                    let Ok(from) = u16::try_from(at + lead as isize) else {
                        continue;
                    };
                    let x = left + from;
                    if x >= area.right() {
                        continue;
                    }
                    let width = (wide as u16).min(area.right() - x);
                    grid.set_style(Rect::new(x, *y, width, 1), |style| cellix_render::Style {
                        fg,
                        bg: chip,
                        ..style
                    });
                    continue;
                }
                // With pixels its cells are blank and the chip is painted over them.
                let Ok(from) = u16::try_from(*at) else {
                    continue;
                };
                let x = left + from;
                if x >= area.right() {
                    continue;
                }
                let width = (total as u16).min(area.right() - x);
                grid.set_style(Rect::new(x, *y, width, 1), |style| cellix_render::Style {
                    fg,
                    bg: *bg,
                    painted: true,
                    ..style
                });
                let start = x as f32 + lead;
                let bounds = cellix_render::Bounds::cells(start, *y as f32 + 0.14, wide, 0.72);
                grid.panel(bounds, 8, Some(chip), None);
                // The text in the middle of its chip, smaller than the code.
                let font = Self::HINT_FONT;
                let room = self.measure.width(body, font);
                let at = start + (wide - room).max(0.0) / 2.0;
                let right = area.right() as f32;
                grid.text_run((at, *y as f32), right, body, (fg, false), font);
            }
        }
    }

    fn draw_scrollbar(&self, grid: &mut Grid, track: Rect, lines: usize, theme: &Theme) {
        grid.fill(track, theme.text);
        let rows = track.h as usize;
        if lines <= rows {
            return;
        }
        let height = (rows * rows / lines).max(1);
        // A page scrolls past its end, so the thumb stops at the bottom of its track rather
        // than run on over whatever stands under the file.
        let top = (self.top * rows / lines).min(rows.saturating_sub(height));
        // A slim rounded thumb on the pixel tiers, and a block of colour on cells.
        let cells = Rect::new(track.x, track.y + top as u16, 1, height as u16);
        let thumb = cellix_render::Style {
            fg: theme.scrollbar,
            painted: true,
            ..theme.text
        };
        for y in cells.y..cells.bottom() {
            grid.put_str(cells.x, y, "▐", thumb, cells.right());
        }
        // Painted, the track starts under what floats over its top, and the thumb keeps to it.
        let clear = self.scrollbar_clear.get().clamp(0.0, track.h as f32 / 2.0);
        let scale = (track.h as f32 - clear) / track.h as f32;
        let top = track.y as f32 + clear + top as f32 * scale;
        let bounds =
            cellix_render::Bounds::cells(cells.x as f32 + 0.3, top, 0.5, height as f32 * scale);
        use cellix_render::{RegionKind, region};
        grid.panel(bounds, 20, Some(theme.scrollbar), None);
        grid.tag_since(
            grid.painted_so_far() - 1,
            RegionKind::ScrollArea {
                content_rows: lines.min(u32::MAX as usize) as u32,
                top: self.top.min(u32::MAX as usize) as u32,
            },
            cellix_render::Bounds::inset(track, 0., 0.),
            region::key(("editor scrollbar", track.x, track.y)),
        );
    }

    /// Backgrounds of code blocks and tables, drawn before the text on top of them.
    fn draw_page_blocks(&self, grid: &mut Grid, area: Rect, rows: &[Row], theme: &Theme) {
        let visible = self.top..(self.top + area.h as usize).min(rows.len());
        let y_of = |index: usize| area.y as f32 + (index - self.top) as f32;
        let mut index = visible.start;
        while index < visible.end {
            let row = &rows[index];
            let group =
                |r: &Row| (row.shaded && r.shaded) || (row.table.is_some() && r.table.is_some());
            if !group(row) {
                index += 1;
                continue;
            }
            let end = (index..visible.end)
                .find(|i| !group(&rows[*i]))
                .unwrap_or(visible.end);
            let (top, height) = (y_of(index), (end - index) as f32);
            // Its left edge, and where its right edge can be: a column in from the page's, as
            // code's is. Both further out for one wider than the text, where there's room.
            let (left, edge) = self.row_edges(area, index);
            let (left, edge) = (f32::from(left), f32::from(edge) - 1.0);
            let whole = end < visible.end || end == rows.len() || !group(&rows[end]);
            let wide = (index..end).find_map(|at| Some((at, self.wide_block(area, at)?.1)));
            if row.shaded {
                // Its box reaches a little over and under its rows, and no further than
                // the page's own: it lay over the line under the bar, and under the sheet.
                let (over, under) = (area.y as f32, area.bottom() as f32);
                // One wider than the page reaches further, so its thumb keeps clear of the
                // code over it as of the border under it.
                let room = if rows[end - 1].thumb_room {
                    rendered::THUMB_ROOM
                } else {
                    0.0
                };
                let foot = top + height + rendered::BOX_UNDER + room;
                let (from, to) = ((top - 0.08).max(over), foot.min(under));
                let bounds = Bounds::cells(left, from, edge - left, to - from);
                grid.panel(bounds, 22, Some(theme.code_bg), Some(theme.border));
                if let (Some((at, most)), true) = (wide, whole) {
                    // Inside the box, over its foot: under it, it ran through what came next,
                    // a drawing's "Drawing with LaTeX…" (82-paper-changes-row).
                    let moved = self.row_shift(area, at);
                    let y = self.thumb_inside(to);
                    // As far in from the box's sides as over its foot: its end lay on the
                    // box's left line.
                    let side = (self.measure.cell_pixels())
                        .map_or(0.0, |(wide, row)| thumb_clear(row) / wide.max(1) as f32);
                    let ends = (left + side, edge - side, y);
                    self.draw_block_thumb(grid, ends, (moved, most), theme);
                }
            } else if row.table.is_some() {
                // A table too wide even with its cells wrapped shows as much as there's room
                // for, between the page's edge and the pane's, and never over what's beside it.
                let moved = wide.map_or(0.0, |(at, _)| self.row_shift(area, at));
                let ranges = self.selected_ranges();
                let place = (left - moved, left, edge);
                let inks = (theme, (theme.code_bg, theme.popup_border));
                draw_table_box(grid, &rows[index..end], top, place, &ranges, inks);
                if let (Some((_, most)), true) = (wide, whole) {
                    let under = (top + height - 0.02).min(area.bottom() as f32 - 0.4);
                    let y = under + THUMB_UNDER;
                    self.draw_block_thumb(grid, (left, edge, y), (moved, most), theme);
                }
            }
            index = end;
        }
    }

    /// The thumb under a table or block of code that's wider than the page, under the
    /// bottom edge it's drawn with (`bottom`): how much of its width shows, and where.
    fn draw_block_thumb(
        &self,
        grid: &mut Grid,
        (left, right, y): (f32, f32, f32),
        (moved, most): (f32, usize),
        theme: &Theme,
    ) {
        let shown = right - left;
        let all = shown + most as f32;
        let long = (shown * shown / all).max(2.0);
        let start = left + moved / all * shown;
        let bounds = Bounds::cells(start, y, long.min(shown), THUMB_THICK);
        grid.panel(
            bounds,
            (THUMB_THICK * 50.0) as u8,
            Some(theme.scrollbar),
            None,
        );
    }

    /// Where a sideways thumb inside a box whose foot is at `foot` (rows) stands, its top in
    /// rows: its ink `THUMB_INSIDE` px over the box's border at its foot (`thumb_clear`).
    /// Shorter than a row, it's painted the height it has on the terminal's line, in the middle
    /// of its place (`stood`).
    fn thumb_inside(&self, foot: f32) -> f32 {
        let (row, line, clear) = self
            .measure
            .cell_pixels()
            .map_or((1.0, 1.0, 0.0), |(_, row)| {
                let tall = row.max(1) as f32;
                (
                    tall,
                    tall / self.measure.row_air().max(1.0),
                    thumb_clear(row),
                )
            });
        let ink = THUMB_THICK * line.min(row);
        foot - clear / row - (THUMB_THICK * row + ink) / 2.0 / row
    }

    fn draw_page(&self, grid: &mut Grid, area: Rect, theme: &Theme, focused: bool, marks: &Marks) {
        grid.fill(area, theme.text);
        let rows = self.page(area);
        let proportional = !self.measure.in_cells();
        let primary = self.selections.primary();
        let (caret_row, caret_x) = rendered::locate(&rows, primary.head);
        // The caret's own source line, as the status bar counts it.
        let caret_line = self.buffer.rope().char_to_line(primary.head);
        if proportional {
            self.draw_page_blocks(grid, area, &rows, theme);
            self.draw_figures(grid, area, &rows, theme);
        }
        let changes = self.line_changes();
        for (index, row) in rows.iter().enumerate().skip(self.top) {
            let y = area.y + (index - self.top) as u16;
            if y >= area.bottom() {
                break;
            }
            // The page's edges, or a widened table's or code's, whose marks stand beside it.
            let (left, page_end) = self.row_edges(area, index);
            let bg = if row.shaded && !proportional {
                theme.code_bg
            } else {
                theme.text.bg
            };
            if !proportional {
                // The page's own columns, margins and all: beside a page that stands in the
                // middle of its pane, the pane keeps its ground.
                let from = left - PAGE_MARGIN;
                grid.fill(
                    Rect::new(from, y, page_end - from, 1),
                    cellix_render::Style { bg, ..theme.text },
                );
            }
            // A tall heading's spacer shares its line, and takes no mark.
            let mut earlier = rows[..index]
                .iter()
                .rev()
                .take_while(|r| r.line == row.line);
            let first_row = row.stop && !earlier.any(|r| r.stop);
            if first_row && let Some(change) = changes.1.get(&row.line) {
                // Beside a tall heading's text, which sits in the row below its own.
                let mark = if row.tall { y + 1 } else { y };
                self.draw_change(grid, left as f32 - 1.4, mark, *change, theme);
            }
            if first_row && marks.comments.contains(&(row.line + 1)) {
                let mark = cellix_render::Style {
                    fg: theme.accent,
                    bg,
                    ..theme.text
                };
                grid.put_str(left - PAGE_MARGIN + 1, y, "◆", mark, left);
            }
            // The source line a row starts, as code numbers it: at the pane's edge, beside
            // a tall heading's words in the row they stand in, the caret's line brighter.
            let numbers = self.page_numbers_width(area);
            // Only a row that shows something: a line the page keeps as an empty row, as
            // `\end{abstract}` or the blank between paragraphs, has nothing to number.
            let shows = row.figure.is_some()
                || row.rule
                || row.table.is_some()
                || row.glyphs.iter().any(|g| !g.ch.is_whitespace());
            if first_row && numbers > 0 && shows {
                let at = if proportional && row.tall { y + 1 } else { y };
                let fg = if focused && row.line == caret_line {
                    theme.number_active
                } else {
                    theme.gutter.fg
                };
                let style = cellix_render::Style {
                    fg,
                    bg: theme.text.bg,
                    ..theme.gutter
                };
                // Just before the page's margin, where its marks stand, so a number keeps
                // near its words in a wide pane; set right, in the page's own words a
                // little smaller than its text, as VS Code numbers in the editor's font.
                // A code or formula block may have borrowed the reading
                // margin. Number it before its actual left edge as well.
                let column = left - PAGE_MARGIN - numbers;
                let number = (row.line + 1).to_string();
                let cells = number.chars().count() as u16;
                let font = cellix_render::Font {
                    size: PAGE_NUMBER_SIZE,
                    ..cellix_render::Font::default()
                };
                let right = column + numbers - 1;
                let ink = f32::from(right) - self.measure.width(&number, font);
                if at < area.bottom() {
                    grid.label_at(
                        ink,
                        right - cells,
                        at,
                        &number,
                        style,
                        right,
                        PAGE_NUMBER_SIZE,
                    );
                }
            }
            // Xcode shows a heading's level in the margin, beside the caret. Not beside a
            // tall heading waiting to fit, below: there it stood in the status bar.
            let commented = marks.comments.contains(&(row.line + 1));
            let waits = proportional && row.tall && y + 2 >= area.bottom();
            let marked = row.heading > 0 && !commented && !waits;
            if proportional && focused && index == caret_row && marked {
                let dim = cellix_render::Style {
                    fg: theme.gutter.fg,
                    ..theme.text
                };
                self.draw_heading_mark(grid, row, (left - PAGE_MARGIN, left, y), dim.fg);
            }
            if row.rule && proportional {
                // One line across the text's column, as wide as its words are set. Its dashes
                // are the cell tier's; drawn as well, they were a second, darker line over the
                // first, each stopping at a different place short of the column's edge.
                let room = self.page_width(area) as f32;
                let line = Bounds::cells(left as f32, y as f32 + 0.5, room, 0.0);
                grid.hairline(line, theme.popup_border);
            }
            if row.quote {
                // Whole rows, so a block's bar runs on unbroken from row to row.
                let bar = Bounds::cells(left as f32 + 0.1, y as f32, 0.3, 1.0);
                let colour = row.callout.map(|kind| callout_colour(kind, theme));
                grid.panel(bar, 0, Some(colour.unwrap_or(theme.popup_border)), None);
            }
            // A tall heading on the last row would reach into the status bar, which paint
            // can't be clipped by, so it waits until it fits.
            if !(proportional && row.tall && y + 2 >= area.bottom()) {
                let moved = self.row_shift(area, index);
                let cut = self.row_is_cut(area, index);
                // Whether a reviewer's note at this row's end runs on to the next row.
                let runs_on = !row.last
                    && row.glyphs.last().is_some_and(|g| g.tone == Tone::Note)
                    && rows.get(index + 1).is_some_and(|next| {
                        let first = next.glyphs.iter().find(|g| !g.ch.is_whitespace());
                        first.is_some_and(|g| g.tone == Tone::Note)
                    });
                let place = ((left, page_end), y, moved, cut, runs_on);
                self.draw_page_row(grid, row, place, area, bg, theme);
            }
        }
        let (left, page_end) = self.row_edges(area, caret_row);
        let moved = self.row_shift(area, caret_row);
        if focused && primary.is_empty() && caret_row >= self.top && caret_x >= moved {
            let y = area.y as usize + caret_row - self.top;
            let x = left as f32 + caret_x - moved;
            self.draw_preview(grid, area, (x, y as f32), theme);
            if y < area.bottom() as usize && x < page_end as f32 {
                let row = &rows[caret_row];
                let size = row.glyphs.first().map_or(100, |g| g.font.size) as f32 / 100.0;
                grid.set_caret(x, y as u16, (0.62 * size).min(1.6));
                if row.tall
                    && let Some(caret) = &mut grid.caret
                {
                    caret.y += units(TALL_DROP);
                }
            }
        }
    }

    /// Shows what the formula under the caret looks like, just below its line.
    fn draw_preview(&self, grid: &mut Grid, area: Rect, (x, y): (f32, f32), theme: &Theme) {
        let cache = self.page.borrow();
        let Some(page) = cache.as_ref() else {
            return;
        };
        let Some(figure) = page.preview.and_then(|index| page.figures.get(index)) else {
            return;
        };
        const PADDING: (f32, f32) = (1.0, 0.3);
        let (width, height) = (
            figure.width + PADDING.0 * 2.0,
            figure.height + PADDING.1 * 2.0,
        );
        let left = x.min(area.right() as f32 - width - 1.0).max(area.x as f32);
        let top = y + 1.2;
        let clip = Bounds::cells(area.x as f32, area.y as f32, area.w as f32, area.h as f32);
        grid.popup(
            Bounds::cells(left, top, width, height),
            22,
            theme.popup,
            theme.popup_border,
        );
        grid.paint.push(Paint::Image {
            bounds: Bounds::cells(
                left + PADDING.0,
                top + PADDING.1,
                figure.width,
                figure.height,
            ),
            clip,
            bitmap: figure.bitmap.clone(),
            color: theme.text.fg,
        });
        if let Some(Paint::Image { bounds, bitmap, .. }) = grid.paint.last() {
            grid.tag_since(
                grid.painted_so_far() - 1,
                cellix_render::RegionKind::Image { bitmap: bitmap.id },
                *bounds,
                cellix_render::region::key((bitmap.id, bounds.x, bounds.y)),
            );
        }
    }

    /// The small `#` beside a heading, sitting on the heading's baseline.
    fn draw_heading_mark(
        &self,
        grid: &mut Grid,
        row: &Row,
        (x, left, y): (u16, u16, u16),
        color: Rgb,
    ) {
        /// How far a font's baseline sits below the middle of its line, in font sizes.
        const BASELINE: f32 = 0.35;
        const MARK_SIZE: u8 = 85;
        let size = row.glyphs.first().map_or(100, |g| g.font.size);
        let scale = (size as f32 - MARK_SIZE as f32) / 100.0;
        let drop = BASELINE * INTERFACE_SIZE * scale;
        let top = y as f32 + if row.tall { TALL_DROP } else { 0.0 } + drop;
        let font = Font {
            size: MARK_SIZE,
            ..Font::default()
        };
        grid.text_run(
            (x as f32 + 0.7, top),
            left as f32,
            "#",
            (color, false),
            font,
        );
    }

    fn draw_page_row(
        &self,
        grid: &mut Grid,
        row: &Row,
        ((left, page_end), y, moved, cut, runs_on): ((u16, u16), u16, f32, bool, bool),
        area: Rect,
        bg: Rgb,
        theme: &Theme,
    ) {
        let proportional = !self.measure.in_cells();
        // In a row moved sideways, what's left of the page's own edge is out of view, and
        // so is what would touch that edge: about 8 px of air is kept from it.
        const EDGE_AIR: f32 = 0.5;
        let origin = left as f32 - moved;
        // Code, and a table too wide to fit, stop short of their block's edge, which is a
        // column in from the page's.
        let code = row.shaded && row.table.is_none();
        let inset = if code || cut { 1.0 + EDGE_AIR } else { 0.0 };
        let right = page_end as f32 - inset;
        // A letter that would cross where a cut row stops is left out whole: half a letter
        // at the edge reads as a mistake, not as more to come.
        let past = |g: &Glyph| proportional && cut && origin + g.x + g.advance > right;
        // A table's cell whose words the page's left edge cuts shows none of them: its last
        // letters read as a word of their own, "l06" for "col06" (161).
        let cell_of = |x: f32| {
            let columns = row.table.as_ref().map_or(&[][..], |t| &t.columns[..]);
            columns.iter().rposition(|start| *start <= x)
        };
        // So does one its right edge cuts, the pane's or the reading column's: its first
        // letters stood there sliced, "cc", "1.1" (160, 161).
        // On cells, a letter shows up to the column before the "›" that says there's more.
        let shown_to = if proportional {
            right
        } else {
            f32::from(page_end) - 1.0 + 0.01
        };
        let cut_right = |g: &Glyph| cut && origin + g.x + g.advance > shown_to;
        let cut_cells: Vec<usize> = (row.glyphs.iter())
            .filter(|g| row.table.is_some() && !g.ch.is_whitespace())
            .filter(|g| g.tone != Tone::TableLine)
            .filter(|g| (moved > 0.0 && g.x - moved < EDGE_AIR) || cut_right(g))
            .filter_map(|g| cell_of(g.x))
            .collect();
        let cut_cell = |g: &Glyph| {
            !cut_cells.is_empty() && cell_of(g.x).is_some_and(|c| cut_cells.contains(&c))
        };
        let hidden = |g: &Glyph| (moved > 0.0 && g.x - moved < EDGE_AIR) || past(g) || cut_cell(g);
        let fg_of = |tone: Tone| tone_ink(tone, theme);
        let noted = |tone: Tone| matches!(tone, Tone::Note | Tone::NoteMark);
        let found = |at: Option<usize>| {
            at.is_some_and(|at| self.found.iter().any(|f| at >= f.0 && at < f.1))
        };
        let quoted = |at: Option<usize>| {
            at.is_some_and(|at| self.quoted.borrow().iter().any(|q| at >= q.0 && at < q.1))
        };
        // The match Find is on is the selection Find made of it.
        let current = |at: Option<usize>| {
            at.is_some_and(|at| {
                self.selections.iter().any(|s| {
                    at >= s.start() && at < s.end() && self.found.contains(&(s.start(), s.end()))
                })
            })
        };
        // What the words stand on under any selection: Find's matches and a comment's tint,
        // the blue over the page a picked row has.
        let ground = |at: Option<usize>| {
            if current(at) {
                Some(theme.current_match())
            } else if found(at) {
                Some(theme.found)
            } else {
                quoted(at).then_some(theme.tint)
            }
        };
        // What's selected, as a browser shows it: the marks and numbers the words are set
        // with as well as the words.
        let ranges = self.selected_ranges();
        let taken = rendered::taken_in(row, &ranges);
        let mark = |index: usize| {
            let at = row.glyphs[index].at;
            if current(at) {
                Some(theme.current_match())
            } else if taken[index] {
                Some(theme.selection)
            } else {
                ground(at)
            }
        };
        let issues = self.current_issues();
        let flagged = |at: Option<usize>| {
            at.is_some_and(|at| issues.iter().any(|i| at >= i.start && at < i.end))
        };
        // On cells, a coloured cell's ground is its colour, between its lines.
        let shade_at = |x: f32| {
            let table = row.table.as_ref()?;
            let column = table.columns.iter().rposition(|edge| *edge <= x)?;
            (*table.shades.get(column)?).map(|shade| theme.cell_shade(shade))
        };
        if !proportional && let Some(table) = &row.table {
            for (column, shade) in table.shades.iter().enumerate() {
                let (Some(shade), Some(&right)) = (shade, table.columns.get(column + 1)) else {
                    continue;
                };
                let bar = column > 0 && table.bar(column);
                let from = origin + table.columns[column] + if bar { 1.0 } else { 0.0 };
                let to = origin + right;
                let (from, to) = (from.max(left as f32) as u16, (to as u16).min(page_end));
                let whole = Rect::new(from, y, to.saturating_sub(from), 1);
                grid.set_style(whole, |style| cellix_render::Style {
                    bg: theme.cell_shade(*shade),
                    ..style
                });
            }
            // A cell taken whole is selected from its line to the next, as a browser's is.
            for cell in (0..row.cells.len()).filter(|c| row.cell_taken(*c, &ranges)) {
                let Some((first, last)) = table.edges(cell) else {
                    continue;
                };
                let column = table.spans.get(cell).map_or(cell, |span| span.0);
                let from = origin + first + if column > 0 { 1.0 } else { 0.0 };
                let to = origin + last;
                let (from, to) = (from.max(left as f32) as u16, (to as u16).min(page_end));
                let whole = Rect::new(from, y, to.saturating_sub(from), 1);
                grid.set_style(whole, |style| cellix_render::Style {
                    bg: theme.selection,
                    ..style
                });
            }
        }
        // Cells carry the text for the cell tier, and for tests. Pixels come from paint.
        for (index, g) in row.glyphs.iter().enumerate().filter(|(_, g)| !hidden(g)) {
            // A reviewer's note stands on a comment's tint, as a comment's words do: on
            // cells; with pixels its pill is painted.
            let ground = if noted(g.tone) && !proportional {
                theme.tint
            } else if g.tone == Tone::FailedChip && !proportional {
                theme.failed_tint()
            } else if let Some(shade) =
                shade_at(g.x).filter(|_| !proportional && g.tone != Tone::TableLine)
            {
                shade
            } else {
                bg
            };
            let style = cellix_render::Style {
                fg: fg_of(g.tone),
                bg: mark(index).filter(|_| !proportional).unwrap_or(ground),
                bold: g.font.bold,
                italic: g.font.italic,
                underline: g.underline || flagged(g.at),
                painted: proportional
                    || matches!(g.tone, Tone::Check(_))
                    || (g.at.is_none() && g.ch == '↳'),
            };
            let x = left + (g.x - moved) as u16;
            let end = page_end - u16::from(cut);
            grid.put_str(x, y, g.ch.encode_utf8(&mut [0; 4]), style, end);
        }
        // Cells have no thumb to show there's more to either side, so the row says so.
        if cut && !proportional {
            let more = cellix_render::Style {
                fg: theme.gutter.fg,
                bg,
                ..theme.text
            };
            let reach = row
                .glyphs
                .iter()
                .map(|g| g.x + g.advance)
                .fold(0.0, f32::max);
            if moved > 0.0 {
                grid.put_str(left, y, "\u{2039}", more, page_end);
            }
            if reach - moved > f32::from(page_end - left) - 1.0 {
                grid.put_str(page_end - 1, y, "\u{203a}", more, page_end);
            }
        }
        if !proportional {
            return;
        }
        let text_y = y as f32 + if row.tall { TALL_DROP } else { 0.0 } + row.drop;
        // A row's glyphs in runs of one look, each drawn at once so kerning counts. A table's
        // cells are apart, so a run stops at a jump in position.
        let mut runs = Vec::new();
        let mut i = 0;
        while i < row.glyphs.len() {
            let g = row.glyphs[i];
            if hidden(&g) {
                i += 1;
                continue;
            }
            let same = |o: &Glyph| {
                o.font == g.font
                    && o.tone == g.tone
                    && o.underline == g.underline
                    && ground(o.at) == ground(g.at)
                    && (g.tone != Tone::TableLine || o.x == g.x)
            };
            let mut end = i + 1;
            while end < row.glyphs.len() && same(&row.glyphs[end]) {
                let prior = row.glyphs[end - 1];
                if (prior.x + prior.advance - row.glyphs[end].x).abs() > 0.01 {
                    break;
                }
                end += 1;
            }
            runs.push(i..end);
            i = end;
        }
        let width_of = |run: &std::ops::Range<usize>| -> f32 {
            row.glyphs[run.clone()].iter().map(|g| g.advance).sum()
        };
        // First what the words stand on: a match, a comment's tint, inline code's pill and a
        // highlighter's. Then the selection, over all of those as a browser paints it, and
        // last the words, so a selection holes nothing and nothing holes it.
        for run in &runs {
            let g = row.glyphs[run.start];
            let (x, width) = (origin + g.x, width_of(run));
            if let Some(color) = ground(g.at) {
                let bounds = Bounds::cells(x, text_y + 0.06, width, 0.88);
                let ring = current(g.at).then_some(theme.focus);
                grid.panel(bounds, 6, Some(color), ring);
            }
            if matches!(g.tone, Tone::Code | Tone::Source) {
                let pill = Bounds::cells(x - 0.2, text_y + 0.05, width + 0.4, 0.9);
                grid.panel(pill, 14, Some(theme.code_bg), None);
            }
            if g.tone == Tone::Marked {
                // Nine tenths of the row, which holds a tail of words of 13 pt.
                let pill = Bounds::cells(x - 0.1, text_y + 0.05, width + 0.2, 0.9);
                grid.panel(pill, 8, Some(theme.highlighter()), None);
            }
            if g.tone == Tone::FailedChip {
                // The word and 12 px either side of it, in the room its spaces keep.
                let glyphs = &row.glyphs[run.clone()];
                let word = glyphs.iter().filter(|g| g.ch != ' ');
                let (from, to) = word.fold((f32::MAX, f32::MIN), |(from, to), g| {
                    (from.min(g.x), to.max(g.x + g.advance))
                });
                if from < to {
                    let side =
                        crate::measures::columns(FAILED_SIDE, self.measure.as_ref()).unwrap_or(0.7);
                    let (left, right) = (origin + from - side, origin + to + side);
                    let pill = Bounds::cells(left, text_y + 0.05, right - left, 0.9);
                    grid.panel(pill, 8, Some(theme.failed_tint()), None);
                }
            }
        }
        // A reviewer's note, its ◆ and its words, on one pill of a comment's tint.
        let mut index = 0;
        while index < row.glyphs.len() {
            let shown = |g: &Glyph| noted(g.tone) && !hidden(g);
            if !shown(&row.glyphs[index]) {
                index += 1;
                continue;
            }
            let end = (index..row.glyphs.len())
                .find(|at| !shown(&row.glyphs[*at]))
                .unwrap_or(row.glyphs.len());
            // `LINE_AIR` before the ◆ and after the note's last letter, its spaces at either
            // end left out: it had 6 px before the ◆ and 11 after (69 to 71). Where it wraps
            // it's cut flush, as a browser slices an inline box: a row it runs on to starts on
            // the text's column, where air reached 8 px into the margin, and a row it runs on
            // from ends at its last letter.
            let glyphs = &row.glyphs[index..end];
            let ((lead, before), (trail, after)) = spaces_at_ends(glyphs);
            if lead + trail < glyphs.len() {
                let width: f32 = glyphs.iter().map(|g| g.advance).sum();
                let air = (self.measure.cell_pixels()).map_or(0.25, |(wide, _)| {
                    crate::measures::LINE_AIR / wide.max(1) as f32
                });
                let starts = glyphs[lead].tone == Tone::NoteMark;
                let ends = !(runs_on && end == row.glyphs.len());
                let (left_air, right_air) =
                    (if starts { air } else { 0.0 }, if ends { air } else { 0.0 });
                let from = glyphs[0].x + before - left_air;
                let pill = Bounds::cells(
                    origin + from,
                    text_y + 0.05,
                    width - before - after + left_air + right_air,
                    0.9,
                );
                grid.panel(pill, 8, Some(theme.tint), None);
            }
            index = end;
        }
        // A table's selection is drawn under its lines, with its box.
        if row.table.is_none() {
            let (top, tall) = self.selection_rows(row, y);
            // An equation's number is inside its formula's band (`draw_figures`).
            let banded = |g: &Glyph| hidden(g) || matches!(g.tone, Tone::Margin(_));
            for (from, to, shift) in stretches(row, &taken, banded) {
                let bounds = Bounds::cells(origin + from, top + shift, to - from, tall);
                grid.panel(bounds, 0, Some(theme.selection), None);
            }
        }
        for issue in issues {
            let inside = |g: &&Glyph| g.at.is_some_and(|at| at >= issue.start && at < issue.end);
            let mut word = row.glyphs.iter().filter(|g| !hidden(g)).filter(inside);
            let Some(first) = word.next() else {
                continue;
            };
            let last = word.next_back().unwrap_or(first);
            let x = origin + first.x;
            let width = last.x + last.advance - first.x;
            let colour = if issue.spelling {
                theme.deleted()
            } else {
                theme.accent
            };
            // Dots, since a solid line means a link, or text a change added.
            const DOT: f32 = 0.18;
            const STEP: f32 = 0.4;
            const HIGH: f32 = 0.07;
            // In a table's cell, up under its words' tails, inside the cell: at the row's foot
            // they lay on the cell's line under it (160, 161).
            let top = if row.table.is_some() {
                let size = row.glyphs.iter().map(|g| g.font.size).max().unwrap_or(100);
                let (_, down) = self.reach(size);
                (text_y + 0.5 + down - HIGH - 0.01).min(text_y + 0.9)
            } else {
                text_y + 0.9
            };
            for dot in 0..(width / STEP).ceil() as usize {
                let spot = Bounds::cells(x + dot as f32 * STEP, top, DOT, HIGH);
                grid.panel(spot, 0, Some(colour), None);
            }
        }
        // A rule's dashes are its line on cells; with pixels it's drawn as one.
        for run in runs.iter().filter(|_| !row.rule) {
            let g = row.glyphs[run.start];
            let text: String = row.glyphs[run.clone()].iter().map(|g| g.ch).collect();
            let (x, width) = (origin + g.x, width_of(run));
            match g.tone {
                Tone::TableLine => {}
                Tone::Formula { index, .. } => {
                    if let Some(figure) = self.figures().get(index as usize) {
                        // Text sits on a baseline below the row's middle: stand on it.
                        let line = text_y + rendered::words_baseline(self.page_zoom());
                        let top = line - figure.baseline;
                        grid.paint.push(Paint::Image {
                            bounds: Bounds::cells(x, top, figure.width, figure.height),
                            clip: Self::row_clip(area, (left, page_end), moved),
                            bitmap: figure.bitmap.clone(),
                            color: theme.text.fg,
                        });
                        if let Some(Paint::Image { bounds, bitmap, .. }) = grid.paint.last() {
                            grid.tag_since(
                                grid.painted_so_far() - 1,
                                cellix_render::RegionKind::Image { bitmap: bitmap.id },
                                *bounds,
                                cellix_render::region::key((bitmap.id, bounds.x, bounds.y)),
                            );
                        }
                    }
                }
                Tone::Check(checked) => {
                    // As large as the words beside it, zoomed or not, with corners as round
                    // for its size: kept at a row's 22%, a small box read as a circle.
                    let zoom = self.page_zoom();
                    let bounds = check_box_at(x, y, width, zoom, &*self.measure);
                    let (fill, edge) = if checked {
                        (Some(theme.accent), Some(theme.accent))
                    } else {
                        (None, Some(theme.gutter.fg))
                    };
                    let normal = check_box(x, y, f32::MAX, &*self.measure).h.max(1);
                    let radius = (22 * bounds.h / normal).clamp(1, 255) as u8;
                    grid.panel(bounds, radius, fill, edge);
                    if checked {
                        grid.paint.push(cellix_render::Paint::Icon {
                            bounds,
                            icon: Icon::Check,
                            color: theme.button_text,
                        });
                    }
                }
                _ => {
                    let shift = match g.tone {
                        Tone::Raised | Tone::Footnote => -0.2,
                        Tone::Lowered => 0.2,
                        Tone::Margin(moved) => moved as f32 / 64.0,
                        _ => 0.0,
                    };
                    let inked = g.underline || g.tone == Tone::Inserted;
                    let glyphs = &row.glyphs[run.clone()];
                    let ((lead, before), (trail, after)) = spaces_at_ends(glyphs);
                    let letters = lead + trail < glyphs.len();
                    if inked && letters && lead + trail > 0 {
                        // A line under words keeps to their letters, as one through them does:
                        // under a space at an insertion's end it ran on under the next word
                        // ("clearly_improves"). The spaces have no ink of their own to draw.
                        let words: String = (glyphs[lead..glyphs.len() - trail].iter())
                            .map(|g| g.ch)
                            .collect();
                        let color = (fg_of(g.tone), true);
                        grid.text_run((x + before, text_y + shift), right, &words, color, g.font);
                    } else {
                        let color = (fg_of(g.tone), inked);
                        grid.text_run((x, text_y + shift), right, &text, color, g.font);
                    }
                    if matches!(g.tone, Tone::Struck | Tone::Deleted) {
                        // A space at either end isn't struck: struck, the space after a word
                        // read as a hyphen joining it to what was taken out ("baseline-by").
                        let inked = width - before - after;
                        if inked > 0.0 {
                            let line = Bounds::cells(x + before, text_y + 0.5, inked, 0.0);
                            grid.hairline(line, fg_of(g.tone));
                        }
                    }
                }
            }
        }
    }

    /// The ranges selected, start and end, that a selection is drawn for: every one with
    /// something in it but the match Find is on, which shows as that.
    fn selected_ranges(&self) -> Vec<(usize, usize)> {
        let block = self.block_ranges();
        let primary = self.selections.primary();
        (self.selections.iter())
            .filter(|s| !s.is_empty())
            .flat_map(|s| match &block {
                // Across cells of a table, a selection takes them as a sheet does: those
                // between its corners, and no others.
                Some(cells) if *s == primary => cells.clone(),
                _ => vec![(s.start(), s.end())],
            })
            .filter(|range| !self.found.contains(range))
            .collect()
    }

    /// Whether a place is in what's selected, as it's drawn: in a table, in any cell between
    /// the selection's corners.
    pub fn holds(&self, at: usize) -> bool {
        let inside = |(from, to): (usize, usize)| at >= from && at < to;
        // A cell taken whole holds the place just past its last letter too: a press anywhere
        // in the room after a cell's words lands there, and a right click on the cells taken
        // has to keep them for the menu's Merge Cells.
        let in_cell = |(from, to): (usize, usize)| at >= from && at <= to;
        self.selections.iter().any(|s| inside((s.start(), s.end())))
            || self
                .block_ranges()
                .is_some_and(|cells| cells.into_iter().any(in_cell))
    }

    /// The cells of a page's table the selection takes from one corner to the other, each as
    /// the range that holds it whole, when it runs from one cell into another.
    fn block_ranges(&self) -> Option<Vec<(usize, usize)>> {
        let primary = self.selections.primary();
        if !self.rendered || primary.is_empty() {
            return None;
        }
        let cache = self.page.borrow();
        let rows = &cache.as_ref()?.rows;
        let (from, to) = (primary.start(), primary.end());
        let (a, _) = rendered::locate(rows, from);
        let (b, _) = rendered::locate(rows, to);
        let (row_a, row_b) = (rows.get(a)?, rows.get(b)?);
        let (cell_a, cell_b) = (row_a.cell_holding(from)?, row_b.cell_holding(to)?);
        if row_a.line == row_b.line && cell_a == cell_b {
            return None;
        }
        let (low, high) = (a.min(b), a.max(b));
        if rows[low..=high].iter().any(|r| r.table.is_none()) {
            return None;
        }
        let span = |row: &Row, cell: usize| row.table.as_ref()?.spans.get(cell).copied();
        let (span_a, span_b) = (span(row_a, cell_a)?, span(row_b, cell_b)?);
        let (left, right) = (span_a.0.min(span_b.0), span_a.1.max(span_b.1));
        let (top, bottom) = (row_a.line.min(row_b.line), row_a.line.max(row_b.line));
        let mut ranges = Vec::new();
        let mut seen = Vec::new();
        for row in rows
            .iter()
            .filter(|r| r.table.is_some() && (top..=bottom).contains(&r.line))
        {
            if seen.contains(&row.line) {
                continue;
            }
            seen.push(row.line);
            let Some(laid) = &row.table else {
                continue;
            };
            for (cell, start) in row.cells.iter().enumerate() {
                let Some((first, last)) = laid.spans.get(cell).copied() else {
                    continue;
                };
                if first < right && left < last {
                    let end = row.cell_ends.get(cell).copied().unwrap_or(*start);
                    ranges.push((*start, end.max(start + 1)));
                }
            }
        }
        Some(ranges)
    }

    /// Where a selection stands in a row, its top and height in rows: the whole row, so the
    /// lines of a paragraph touch as a browser's do; for words larger than a row, as a big
    /// heading's are, the height of their own line, about its middle.
    fn selection_rows(&self, row: &Row, y: u16) -> (f32, f32) {
        /// A line of words is this many times their size, as a browser sets one.
        const LINE: f32 = 1.25;
        let size = row.glyphs.iter().map(|g| g.font.size).max().unwrap_or(100);
        let line =
            LINE * INTERFACE_SIZE * f32::from(size) / 100.0 / self.measure.row_air().max(1.0);
        if !row.tall && line <= 1.0 {
            return (f32::from(y), 1.0);
        }
        let middle = f32::from(y) + if row.tall { TALL_DROP } else { 0.0 } + row.drop + 0.5;
        let tall = line.max(1.0);
        (middle - tall / 2.0, tall)
    }

    /// How far words of `size` percent reach over and under the middle of their line, in rows:
    /// on cells, the whole of their row.
    fn reach(&self, size: u8) -> (f32, f32) {
        cellix_components::selection::reach(self.measure.as_ref(), size)
    }

    /// Both frame and state pages use the same laid-out rows.
    pub fn selection_bar(
        &self,
        area: Rect,
        labels: cellix_components::selection::Labels,
    ) -> Option<cellix_components::selection::Bar> {
        use cellix_components::selection::{Layout, Rows};
        let primary = self.selections.primary();
        let (start, end) = (primary.start(), primary.end());
        Layout(self.measure.as_ref()).place(
            labels,
            Rows {
                area,
                column: self
                    .text_end_at(area, start)
                    .min(area.right().saturating_sub(1)),
                text: self.text_bounds(area),
                first: self.cell_of(area, start),
                last: self.cell_of(area, end.saturating_sub(1).max(start)),
                start: self.text_start(area),
                inks: &|y| self.row_inks(area, y),
                label: &|y| self.row_is_label(area, y),
            },
        )
    }

    /// The rows of the screen this text is drawn in, in the editor's `full` area.
    pub fn text_bounds(&self, full: Rect) -> Rect {
        self.screen_area(full)
    }

    /// Whether screen row `y` of a page, in the editor's `full` area, holds words that aren't
    /// text the caret stops on: a label such as a paper's "Abstract", or a note under a box.
    /// They're something of their own, not part of the block under or over them, as a code
    /// box's language over its first line and a table's rules are.
    pub fn row_is_label(&self, full: Rect, y: u16) -> bool {
        let area = self.text_area(full);
        if !self.rendered || y < area.y || y >= area.bottom() {
            return false;
        }
        let index = self.top + usize::from(y - area.y);
        let of_a_block = |row: &Row| row.shaded || row.table.is_some();
        (self.page(area).get(index)).is_some_and(|row| {
            !row.stop && !of_a_block(row) && row.glyphs.iter().any(|g| !g.ch.is_whitespace())
        })
    }

    /// What's drawn about screen row `y` of this text, in the editor's `full` area, for a bar
    /// that would stand there: its words, the selection and the blocks it's in (a code box, a
    /// table, a quote's bar, a picture), each as high as it's drawn.
    pub fn row_inks(&self, full: Rect, y: u16) -> Vec<Ink> {
        let area = self.text_area(full);
        if y < area.y || y >= area.bottom() {
            return Vec::new();
        }
        let index = self.top + usize::from(y - area.y);
        let ranges = self.selected_ranges();
        if !self.rendered {
            let mut inks = self.code_inks(area, index, &ranges);
            for ink in &mut inks {
                ink.across = (
                    self.on_screen(area, ink.across.0),
                    self.on_screen(area, ink.across.1),
                );
            }
            return inks;
        }
        let rows = self.page(area);
        let Some(row) = rows.get(index) else {
            return Vec::new();
        };
        let page = f32::from(area.x + self.page_margin(area));
        // The row's own edges: the page's, or a widened table's or code's.
        let (own, end) = self.row_edges(area, index);
        let (own, edge) = (f32::from(own), f32::from(end) - 1.0);
        let left = own - self.row_shift(area, index);
        let mut inks = Vec::new();
        let size = row.glyphs.iter().map(|g| g.font.size).max().unwrap_or(100);
        let (up, down) = self.reach(size);
        let middle = if row.tall { TALL_DROP } else { 0.0 } + row.drop + 0.5;
        let inked = (row.glyphs.iter()).filter(|g| g.tone != Tone::TableLine && g.advance > 0.0);
        let across = inked.fold((f32::MAX, f32::MIN), |(from, to), g| {
            (from.min(g.x), to.max(g.x + g.advance))
        });
        if across.0 < across.1 {
            inks.push(Ink {
                across: (left + across.0, left + across.1),
                down: (middle - up, middle + down),
            });
        }
        if !ranges.is_empty() {
            let (top, tall) = self.selection_rows(row, y);
            let top = top - f32::from(y);
            let taken = rendered::taken_in(row, &ranges);
            for (from, to, shift) in stretches(row, &taken, |_| false) {
                inks.push(Ink {
                    across: (left + from, left + to),
                    down: (top + shift, top + shift + tall),
                });
            }
        }
        // Blocks, each as far as its box reaches past its rows, as `draw_page_blocks` has it.
        let first = |same: fn(&Row) -> bool| index == 0 || !same(&rows[index - 1]);
        let last = |same: fn(&Row) -> bool| rows.get(index + 1).is_none_or(|r| !same(r));
        if row.shaded {
            let (over, under) = (first(|r| r.shaded), last(|r| r.shaded));
            inks.push(Ink {
                across: (own, edge),
                down: (
                    if over { -0.08 } else { 0.0 },
                    if under { 1.12 } else { 1.0 },
                ),
            });
        }
        if let Some(table) = &row.table {
            let reach = table.columns.last().copied().unwrap_or(0.0);
            let (over, under) = (first(|r| r.table.is_some()), last(|r| r.table.is_some()));
            inks.push(Ink {
                across: (left.max(own), (left + reach).min(edge)),
                down: (
                    if over { 0.02 } else { 0.0 },
                    if under { 0.98 } else { 1.0 },
                ),
            });
        }
        if row.quote {
            inks.push(Ink {
                across: (page, page + 0.4),
                down: (0.0, 1.0),
            });
        }
        // A picture covers the rows it stands on, the tallest a few screens of them.
        let figures = self.figures();
        for (at, found) in rows.iter().enumerate().skip(index.saturating_sub(160)) {
            if at > index + 3 {
                break;
            }
            let Some(figure) = found.figure.and_then(|(f, x)| Some((figures.get(f)?, x))) else {
                continue;
            };
            let (figure, x) = figure;
            let top = at as f32 - index as f32 + 0.2 + found.drop;
            if top + figure.height > -3.0 {
                inks.push(Ink {
                    across: (page + x, page + x + figure.width),
                    down: (top, top + figure.height),
                });
            }
        }
        inks
    }

    /// What `row_inks` finds on a row of code: its text, from its first letter to its last,
    /// and what's selected of it, on whole rows as code draws its selection.
    fn code_inks(&self, area: Rect, index: usize, ranges: &[(usize, usize)]) -> Vec<Ink> {
        let rows = self.code_rows(area.w);
        let Some(laid) = rows.get(index) else {
            return Vec::new();
        };
        let y = area.y + (index - self.top) as u16;
        let x = f32::from(area.x + self.gutter_width(area.w));
        let start = self.buffer.rope().line_to_char(laid.line);
        let text = self.buffer.rope().line(laid.line);
        let mut end = laid.end.min(self.line_len(laid.line));
        let mut from = laid.start.min(end);
        if !self.wrap && end > 4096 {
            from = self.row_char_at(laid, self.left()) - start;
            end = self.row_char_at(laid, self.left() + area.w as usize) - start;
        }
        let on_row = |a: usize, b: usize| {
            (self.pieces(area, &rows, a, b).into_iter())
                .filter(move |(row, ..)| *row == y)
                .map(move |(_, f, t)| (x + f as f32, x + t as f32))
        };
        let mut inks = Vec::new();
        let (up, down) = self.reach(100);
        let letters = || (from..end).filter(|i| !text.char(*i).is_whitespace());
        if let (Some(first), Some(last)) = (letters().next(), letters().next_back()) {
            for across in on_row(start + first, start + last + 1) {
                inks.push(Ink {
                    across,
                    down: (0.5 - up, 0.5 + down),
                });
            }
        }
        for (a, b) in ranges {
            let (a, b) = ((*a).max(start + from), (*b).min(start + end));
            if a < b {
                for across in on_row(a, b) {
                    inks.push(Ink {
                        across,
                        down: (0.0, 1.0),
                    });
                }
            }
        }
        inks
    }

    /// Highlights the text as it is now, if it wasn't: here for a small file, and for a
    /// bigger one by asking the worker, whose answer `collect_highlights` takes.
    fn ask_spans(&self, path: &Path, registry: &Registry) {
        let revision = self.buffer.revision();
        let rope = self.buffer.rope();
        let mut cache = self.spans.borrow_mut();
        if cache.as_ref().is_some_and(|(r, _)| *r == revision) {
            return;
        }
        if rope.len_bytes() <= MAX_INLINE_HIGHLIGHT {
            *cache = Some((revision, registry.highlight(path, &self.buffer.text())));
            self.spans_bytes.set(rope.len_bytes());
        } else if self.asked.get().0 != revision {
            self.asked.set((revision, 0));
            (self.worker.get_or_init(Worker::default)).request(path, self.buffer.text(), revision);
        }
    }

    /// The highlighter's spans over line `line` of the text as it is now, cut to the line,
    /// as a state window is sent them (1.31). False while they aren't known: until the worker
    /// answers for a bigger file, and for a large one, until it has the window of the text that
    /// holds the line, as the frame route colours it. A line running past its window's end
    /// waits for none, and a file no highlighter reads has none.
    pub(crate) fn line_spans(&self, line: usize, out: &mut Vec<Span>) -> bool {
        // A file no highlighter reads has no colours to send.
        let Some(path) = self
            .buffer
            .path()
            .filter(|p| Registry::language_name(p).is_some())
        else {
            return false;
        };
        let rope = self.buffer.rope();
        if line >= rope.len_lines() {
            return false;
        }
        let (from, to) = (rope.line_to_byte(line), rope.line_to_byte(line + 1));
        let cut = |spans: &[Span], out: &mut Vec<Span>| {
            let first = spans.partition_point(|s| s.end <= from);
            out.extend(
                (spans[first..].iter())
                    .take_while(|s| s.start < to)
                    .map(|s| Span {
                        start: s.start.max(from),
                        end: s.end.min(to),
                        token: s.token,
                    }),
            );
        };
        if self.large() {
            let Some((start, spans)) = self.colour_window(rope.line_to_char(line), path) else {
                return false;
            };
            let end = rope.char_to_byte(rope.len_chars().min(start + MAX_INLINE_HIGHLIGHT));
            if to > end && end < rope.len_bytes() {
                return false;
            }
            cut(&spans, out);
            return true;
        }
        self.ask_spans(path, &self.registry);
        let revision = self.buffer.revision();
        match self.spans.borrow().as_ref() {
            Some((r, spans)) if *r == revision => {
                cut(spans, out);
                true
            }
            _ => false,
        }
    }

    fn draw_highlights(
        &self,
        grid: &mut Grid,
        area: Rect,
        gutter: u16,
        theme: &Theme,
        registry: &Registry,
    ) {
        let Some(path) = self.buffer.path() else {
            return;
        };
        let rope = self.buffer.rope();
        let rows = self.code_rows(area.w);
        let Some((first_line, last_line)) = self.lines_in_view(&rows, area) else {
            return;
        };
        let revision = self.buffer.revision();
        let window;
        if !self.large() {
            self.ask_spans(path, registry);
        }
        let cache = self.spans.borrow();
        let (cached, spans): (u64, &[Span]) = if self.large() {
            window = self.large_colours(first_line, path);
            (revision, &window)
        } else {
            let Some((cached, spans)) = cache.as_ref() else {
                return;
            };
            (*cached, spans)
        };
        // Until the worker answers, text after the edit keeps its colours by moving with it.
        let moved = rope.len_bytes() as isize - self.spans_bytes.get() as isize;
        let edit = rope.char_to_byte(self.selections.primary().head.min(rope.len_chars()));
        let shifted: Vec<Span>;
        let spans = if cached == revision || moved == 0 {
            spans
        } else {
            let shift = |at: usize| {
                if at >= edit.saturating_sub(moved.max(0) as usize) {
                    at.saturating_add_signed(moved).min(rope.len_bytes())
                } else {
                    at
                }
            };
            shifted = spans
                .iter()
                .map(|s| Span {
                    start: shift(s.start),
                    end: shift(s.end),
                    token: s.token,
                })
                .collect();
            &shifted
        };
        let mut from = rope.line_to_byte(first_line);
        let mut to = rope.line_to_byte(last_line);
        if !self.wrap
            && last_line == first_line + 1
            && to - from > 4096
            && let Some(row) = rows.get(self.top)
        {
            from = rope.char_to_byte(self.row_char_at(row, self.left()));
            to = rope.char_to_byte(self.row_char_at(row, self.left() + area.w as usize));
        }
        let first = spans.partition_point(|s| s.end <= from);
        for span in spans[first..].iter().take_while(|s| s.start < to) {
            let fg = theme.token(span.token);
            let (mut at, end) = (
                rope.byte_to_char(span.start.max(from)),
                rope.byte_to_char(span.end.min(to)),
            );
            while at < end {
                let line = rope.char_to_line(at);
                let line_end = end.min(rope.line_to_char(line) + self.line_len(line));
                if line >= first_line && line < last_line && at < line_end {
                    for (y, x_from, x_to) in self.pieces(area, &rows, at, line_end) {
                        let x = (area.x + gutter).saturating_add(x_from as u16);
                        let w = (x_to - x_from.min(x_to)) as u16;
                        let clipped = Rect::new(x, y, w.min(area.right().saturating_sub(x)), 1);
                        grid.set_style(clipped, |style| cellix_render::Style { fg, ..style });
                    }
                }
                let next = rope.len_lines().min(line + 1);
                if next == line + 1 && next < rope.len_lines() {
                    at = rope.line_to_char(next);
                } else {
                    break;
                }
            }
        }
    }

    /// The bracket pairs in the file, found again only after an edit or once its strings
    /// and comments are known.
    fn pairs_found(&self) -> Rc<Vec<Bracket>> {
        let revision = self.buffer.revision();
        let spans = self.spans.borrow();
        let known = spans.as_ref().is_some_and(|(r, _)| *r == revision);
        let key = (revision, known);
        if let Some((cached, found)) = self.brackets.borrow().as_ref()
            && *cached == key
        {
            return found.clone();
        }
        let rope = self.buffer.rope();
        let found = if rope.len_bytes() > brackets::MAX_BYTES {
            Vec::new()
        } else {
            let skip: Vec<(usize, usize)> = spans
                .as_ref()
                .filter(|_| known)
                .map(|(_, spans)| {
                    spans
                        .iter()
                        .filter(|s| matches!(s.token, Token::String | Token::Comment))
                        .map(|s| (rope.byte_to_char(s.start), rope.byte_to_char(s.end)))
                        .collect()
                })
                .unwrap_or_default();
            brackets::find(rope, &skip)
        };
        let found = Rc::new(found);
        *self.brackets.borrow_mut() = Some((key, found.clone()));
        found
    }

    /// Where a char is drawn in the text, as a cell, if it's in view.
    fn screen_of(&self, area: Rect, (gutter, rows): (u16, &Rows), at: usize) -> Option<(u16, u16)> {
        let line = self.buffer.rope().char_to_line(at);
        if !rows.shows(line) {
            return None;
        }
        let (row, column) = self.place_of(rows, at);
        let row = row.checked_sub(self.top)?;
        let column = column.checked_sub(self.left())?;
        let x = (area.x + gutter) as usize + column;
        let y = area.y as usize + row;
        (x < area.right() as usize && y < area.bottom() as usize).then_some((x as u16, y as u16))
    }

    /// Brackets coloured by how deep they are, and the pair the caret touches marked: a tint
    /// on every tier and a ring where there are pixels.
    fn draw_brackets(
        &self,
        grid: &mut Grid,
        area: Rect,
        gutter: u16,
        theme: &Theme,
        focused: bool,
    ) {
        let found = self.pairs_found();
        let rope = self.buffer.rope();
        let rows = self.code_rows(area.w);
        let Some((first, last)) = self.lines_in_view(&rows, area) else {
            return;
        };
        let from = rope.line_to_char(first);
        let to = rope.line_to_char(last.min(rope.len_lines()));
        let colours = theme.brackets();
        for bracket in brackets::between(&found, from, to) {
            let Some((x, y)) = self.screen_of(area, (gutter, &rows), bracket.at) else {
                continue;
            };
            let fg = if bracket.partner.is_some() {
                colours[bracket.depth % colours.len()]
            } else {
                theme.error
            };
            grid.set_style(Rect::new(x, y, 1, 1), |style| cellix_render::Style {
                fg,
                ..style
            });
        }
        if !focused {
            return;
        }
        let Some((open, close)) = brackets::pair_at(&found, self.selections.primary().head) else {
            return;
        };
        for at in [open, close] {
            let Some((x, y)) = self.screen_of(area, (gutter, &rows), at) else {
                continue;
            };
            if self.measure.in_cells() {
                let bg = theme.bracket_match();
                grid.set_style(Rect::new(x, y, 1, 1), |style| cellix_render::Style {
                    bg,
                    ..style
                });
            } else {
                // One rounded shape, clear of the row's edges: a see-through tint, so the
                // bracket shows through it, and a ring.
                let shape = cellix_render::Bounds::cells(x as f32, y as f32 + 0.11, 1.0, 0.78);
                let tint = (theme.selection, 110);
                grid.wash(shape, 10, tint, Some(theme.bracket_ring()));
            }
        }
    }

    /// Marks a range of the code in `bg`, and on the pixel tiers rings each row's piece of it
    /// in `ring` when there is one.
    fn draw_range(
        &self,
        grid: &mut Grid,
        area: Rect,
        (gutter, rows): (u16, &Rows),
        s: &Selection,
        (bg, ring): (Rgb, Option<Rgb>),
    ) {
        let rope = self.buffer.rope();
        let (first, last) = (rope.char_to_line(s.start()), rope.char_to_line(s.end()));
        let Some((top_line, end_line)) = self.lines_in_view(rows, area) else {
            return;
        };
        for line in first.max(top_line)..=last.min(end_line.saturating_sub(1)) {
            let start = rope.line_to_char(line);
            let line_end = start + self.line_len(line);
            let pieces = self.pieces(area, rows, s.start().max(start), s.end().min(line_end));
            let count = pieces.len();
            for (n, (y, from, to)) in pieces.into_iter().enumerate() {
                // The line's end is selected too, shown as one more cell after its last row.
                let newline = line < last && n + 1 == count;
                let width = (to - from.min(to)).max(usize::from(newline));
                let x = (area.x + gutter) as usize + from;
                let w = width.min((area.right() as usize).saturating_sub(x));
                grid.set_style(Rect::new(x as u16, y, w as u16, 1), |style| {
                    cellix_render::Style { bg, ..style }
                });
                if let Some(ring) = ring.filter(|_| !self.measure.in_cells() && w > 0) {
                    // Round the marked cells, at their edges.
                    let shape = Bounds::cells(x as f32, f32::from(y), w as f32, 1.0);
                    grid.panel(shape, 4, None, Some(ring));
                }
            }
        }
    }

    /// The first line in view, and the line after the last.
    fn lines_in_view(&self, rows: &Rows, area: Rect) -> Option<(usize, usize)> {
        let first = rows.get(self.top)?.line;
        let last = (self.top + area.h as usize)
            .min(rows.len())
            .checked_sub(1)?;
        Some((first, rows.get(last)?.line + 1))
    }
}

/// Where a task's box stands in its marker's room `width` cells wide from `x`, on row `y`:
/// square on screen, at most `CHECK_SIDE` of the line words are sized for, with `CHECK_AIR`
/// left before the words. A shape that short keeps the line's height on a taller row (see
/// `stood`), so its height is counted in lines.
pub(crate) fn check_box(x: f32, y: u16, width: f32, measure: &dyn Measure) -> Bounds {
    check_box_at(x, y, width, 1.0, measure)
}

/// The same for words shown at `zoom` times their size.
fn check_box_at(x: f32, y: u16, width: f32, zoom: f32, measure: &dyn Measure) -> Bounds {
    let cell = measure.cell_pixels().unwrap_or((1, 2));
    let wide = cell.0.max(1) as f32;
    let line = cell.1 as f32 / measure.row_air().max(1.0);
    let room = (width - rendered::CHECK_AIR * zoom).max(0.0) * wide;
    let side = (rendered::CHECK_SIDE * line * zoom).min(room);
    let tall = side / line;
    Bounds::cells(x, f32::from(y) + (1.0 - tall) / 2.0, side / wide, tall)
}

/// How thick a block's sideways thumb is, in rows; how far under a table it stands, about
/// 9 px; and how far its ink stands inside the border of a code box it's in, from the border
/// at its foot and at its sides, in pixels. 4 px from the box's edge put it 2 px from the
/// border (0.12.0's release review, 160, 161, 46-formula-open).
const THUMB_THICK: f32 = 0.12;
const THUMB_UNDER: f32 = 0.25;
const THUMB_INSIDE: f32 = crate::measures::LINE_AIR;

/// Pixels from a code box's edge to a thumb inside it, on rows `row` px tall: `THUMB_INSIDE`
/// clear of the box's border, which the painter draws a thirtieth of a row thick inside it.
fn thumb_clear(row: u32) -> f32 {
    THUMB_INSIDE + (row as f32 / 30.0).max(1.0)
}

/// How many of a run's glyphs are spaces at its start and at its end, each with how far they
/// reach, in cells. A line under or through the run keeps to its letters, from the first to
/// the last; all spaces, the run is all start.
fn spaces_at_ends(glyphs: &[Glyph]) -> ((usize, f32), (usize, f32)) {
    let space = |g: &&Glyph| g.ch.is_whitespace();
    let lead = glyphs.iter().take_while(space).count();
    let trail = glyphs[lead..].iter().rev().take_while(space).count();
    let reach = |glyphs: &[Glyph]| glyphs.iter().map(|g| g.advance).sum::<f32>();
    (
        (lead, reach(&glyphs[..lead])),
        (trail, reach(&glyphs[glyphs.len() - trail..])),
    )
}

/// The stretches of a row a selection covers, from and to across the row and how far down
/// each stands, given which glyphs it takes in: one for each run of them side by side, so a
/// line reads as one shape where each change of look made a seam. An equation's number,
/// which stands moved from its row's middle, is a stretch of its own.
fn stretches(row: &Row, taken: &[bool], hidden: impl Fn(&Glyph) -> bool) -> Vec<(f32, f32, f32)> {
    let mut out: Vec<(f32, f32, f32)> = Vec::new();
    let shown = (row.glyphs.iter().zip(taken)).filter(|(g, taken)| **taken && !hidden(g));
    for (g, _) in shown.filter(|(g, _)| g.advance > 0.0) {
        let shift = match g.tone {
            Tone::Margin(moved) => f32::from(moved) / 64.0,
            _ => 0.0,
        };
        let (from, to) = (g.x, g.x + g.advance);
        match out.last_mut() {
            Some(last) if (last.1 - from).abs() <= 0.01 && last.2 == shift => last.1 = to,
            _ => out.push((from, to, shift)),
        }
    }
    out
}
