//! An editor pane: one document's numbered lines in an area of the window, with this pane's
//! own scroll, caret and selection for each document it has shown. The window gives it the
//! document as the person sees it (the replica with the pending edits on it) to draw and to
//! move in; what changes the workspace goes out through the window.

use std::collections::HashMap;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use cellix_render::{Bounds, Grid, Rect, RegionKind, Style, region};
use cellix_wire::Key;
use cellix_wire::state::{Edited, Lines, Match, ObjectId, Run, Token};

use super::token_colour;
use super::wrapped::{Row, TAB, Wrapped};
use crate::code_rows::width_of;
use crate::diagnostics;
use crate::look::Look;
use crate::margin;
use crate::state::replica::Doc;
use crate::theme::Theme;
use crate::zoom;

/// Columns below which a pane keeps its margin small, as the frame route's editor does.
const NARROW: u16 = 60;

/// A place in a document, by line and column in chars.
pub type Place = (u32, usize);

/// Screens a pane looks ahead at most, scrolling faster than its link answers (#111).
pub const MOST_AHEAD: u32 = 8;

/// Where a pane stands in one document.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DocView {
    pub top: u32,
    /// First source character of the top row when a paragraph wraps.
    pub top_column: usize,
    /// Cells hidden to the left on lines that do not wrap.
    pub left: usize,
    pub caret: Place,
    pub anchor: Option<Place>,
    /// The whole document is selected, as Select All leaves it at this revision: its bytes
    /// are 0 to its end whether or not its last line is held. Once the document has moved
    /// on, the selection is what it highlights, so typing over it takes no one else's text.
    pub whole: Option<u64>,
}

/// Make room once per match and layout. A wheel or drag may then
/// take the match right past the bar without Find pulling it back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ShownMatch {
    id: ObjectId,
    found: Match,
    size: (u16, u16),
    wrapped: bool,
    replacing: bool,
}

#[derive(Debug, Default)]
pub struct Pane {
    /// The document it shows.
    pub doc: Option<ObjectId>,
    views: HashMap<ObjectId, DocView>,
    /// Secondary ranges of this pane's active document, in source order.
    pub(super) additional: Vec<(Place, Place)>,
    /// Where it was last drawn, and where its text starts and ends.
    area: Rect,
    /// Rows temporarily left clear above the file for Find.
    lift: u16,
    shown_match: Option<ShownMatch>,
    text_left: u16,
    text_right: u16,
    /// Its code goes to its last column, with none left for a scrollbar.
    full: bool,
    /// The sizes its documents are asked at, those not at their own.
    zooms: HashMap<ObjectId, u16>,
    /// Cells across one of its code's columns as last drawn, zoomed. `text_left`, `hits`,
    /// `caret` and `ink` are all in those columns, from the area's left edge.
    scale: Option<f32>,
    /// Source character for each painted cell, including wide glyphs.
    hits: Vec<Vec<usize>>,
    pub(super) ink: Vec<super::selection_bar::CodeRow>,
    caret: Option<(u16, u16)>,
    /// The file it showed before the server restarted, by path, and where it stood in it,
    /// while the new server has no tab of that path: renamed or deleted meanwhile, which it
    /// says in its place.
    pub gone: Option<(String, DocView)>,
    /// How far it looks ahead, in the document it last paced (#111).
    pace: Pace,
    wrapped: Option<Wrapped>,
    /// Columns in a level of its document's indentation, and a tab's stop, as its server
    /// says; 0 where it doesn't.
    pub(super) indent: usize,
}

/// The cells `glyph` takes from display column `at`, with a tab's stops every `tab`. Grid
/// shows any other control character as one cell.
fn glyph_width(glyph: &str, at: usize, tab: usize) -> usize {
    if glyph == "\t" {
        width_of('\t', at, tab)
    } else if glyph.as_bytes()[0].is_ascii_control() {
        1
    } else {
        glyph.width()
    }
}

/// Display column of the grapheme at the caret, in cells rather than chars.
fn cell_column(text: &str, column: usize, tab: usize) -> usize {
    let mut at = 0;
    let mut cells = 0;
    for glyph in text.graphemes(true) {
        at += glyph.chars().count();
        if at > column {
            break;
        }
        cells += glyph_width(glyph, cells, tab);
    }
    cells
}

/// How far a pane looks ahead in one document, and what it noted there since it last asked
/// (#111). Another document, or a jump, starts afresh.
#[derive(Clone, Copy, Debug, Default)]
struct Pace {
    doc: Option<ObjectId>,
    /// Screens it looks ahead the way it's going: one, `MOST_AHEAD` when it outruns the
    /// link, and one fewer each time it keeps well ahead of it.
    ahead: u32,
    /// Where it stood when it last asked again, and whether it has gone down since.
    asked_at: Option<u32>,
    down: bool,
    /// The fewest lines past its view the way it's going that were here, since it last asked.
    least: Option<u32>,
}

impl Pane {
    pub fn showing(doc: Option<ObjectId>) -> Self {
        Self {
            doc,
            ..Self::default()
        }
    }

    /// Where it stands in the document it shows.
    pub fn view(&self) -> DocView {
        self.doc
            .and_then(|id| self.views.get(&id).copied())
            .unwrap_or_default()
    }

    pub fn view_mut(&mut self) -> Option<&mut DocView> {
        let id = self.doc?;
        Some(self.views.entry(id).or_default())
    }

    /// Where it stands in each document it has shown.
    pub fn views(&self) -> impl Iterator<Item = (ObjectId, DocView)> + '_ {
        self.views.iter().map(|(id, view)| (*id, *view))
    }

    pub fn set_view(&mut self, id: ObjectId, view: DocView) {
        self.views.insert(id, view);
    }

    pub fn area(&self) -> Rect {
        let a = self.area;
        let lift = self.lift.min(a.h);
        Rect::new(a.x, a.y + lift, a.w, a.h - lift)
    }

    /// Where the window lays it out, before it's drawn there.
    pub fn set_area(&mut self, area: Rect) {
        self.area = area;
    }

    /// Lets go of what it kept for documents no longer open.
    pub fn keep(&mut self, open: &[ObjectId]) {
        self.views.retain(|id, _| open.contains(id));
        self.zooms.retain(|id, _| open.contains(id));
    }

    /// The size `id` is asked at here, in percent of its own.
    pub(super) fn zoom_asked(&self, id: ObjectId) -> u16 {
        self.zooms.get(&id).copied().unwrap_or(zoom::NORMAL)
    }

    pub(super) fn set_zoom(&mut self, id: ObjectId, size: u16) {
        if size == zoom::NORMAL {
            self.zooms.remove(&id);
        } else {
            self.zooms.insert(id, size);
        }
    }

    /// The screen's column, with its fraction, that its code's column `x` is drawn at.
    pub(super) fn on_screen(&self, x: u16) -> f32 {
        let left = f32::from(self.area.x);
        left + (f32::from(x) - left) * self.scale.unwrap_or(1.0)
    }

    /// Its code's column, with its fraction, that the screen's column `x` shows.
    fn in_columns(&self, x: f32) -> f32 {
        let left = f32::from(self.area.x);
        left + (x - left) / self.scale.unwrap_or(1.0)
    }

    /// Rows of text it shows.
    pub fn rows(&self) -> u32 {
        u32::from(self.area().h.max(1))
    }

    /// The lines to hold about its view, a screen either side or more the way it's going,
    /// and those within which it needn't ask again.
    pub fn wanted(&self, lines: u32) -> (Lines, Lines) {
        let (top, rows) = (self.view().top, self.rows());
        let pace = self.pace_here();
        let ahead = pace.ahead.max(1) * rows;
        let (before, after) = if pace.down {
            (rows, ahead)
        } else {
            (ahead, rows)
        };
        let wanted = Lines::new(top.saturating_sub(before), (top + rows + after).min(lines));
        // Normally ask halfway through the extra screen. Once the wheel
        // has outrun the link, leave two thirds of the lead for the next
        // answer to arrive, including the notch that crosses the threshold.
        let reserve = |distance| {
            if distance > rows {
                distance * 2 / 3
            } else {
                distance / 2
            }
        };
        let comfortable = Lines::new(
            top.saturating_sub(reserve(before)),
            (top + rows + reserve(after)).min(lines),
        );
        (wanted, comfortable)
    }

    /// Each time the window looks at what to ask for, where `asked` is what it last asked
    /// for (#111). Between asks it notes how close the view came to lines not here, the way
    /// it's going. When it's about to ask again: a view with lines in it not here yet outran
    /// the link, and looks `MOST_AHEAD` screens ahead, so a spin of the wheel waits a round
    /// trip once, not once for each doubling; one that stayed a screen more than a quarter of
    /// its reach ahead of them all the while can spare that screen, still a quarter ahead
    /// without it, and looks a screen less far; otherwise as far as before. A first ask, or a
    /// jump past all it asked for, as the scrollbar makes, outran nothing, and goes back to a
    /// screen either side; so does another document, which has its own pace. Clockless: a
    /// link that answers before the next notch never comes close, and stays at a screen.
    pub fn pace(&mut self, doc: &Doc, asked: Option<&[Lines]>) -> (Lines, Lines) {
        let (rows, top, lines) = (self.rows(), self.view().top, doc.head.lines);
        self.pace = self.pace_here();
        let pace = &mut self.pace;
        let ahead = pace.ahead.max(1);
        let reach = ahead * rows;
        let margin = if pace.down {
            let from = (top + rows).min(lines);
            let to = (from + reach).min(lines);
            (doc.missing(Lines::new(from, to)).first()).map_or(to - from, |m| m.start - from)
        } else {
            let to = top.min(lines);
            let from = to.saturating_sub(reach);
            (doc.missing(Lines::new(from, to)).last()).map_or(to - from, |m| to - m.end)
        };
        pace.least = Some(pace.least.map_or(margin, |least| least.min(margin)));
        let (wanted, comfortable) = self.wanted(lines);
        let inside = |ranges: &[Lines]| {
            (ranges.iter()).any(|r| r.start <= comfortable.start && comfortable.end <= r.end)
        };
        if asked.is_some_and(inside) {
            return (wanted, comfortable);
        }
        let pace = &mut self.pace;
        // Nothing asked for yet, or a view past all of it: no outrunning to learn from, and a
        // screen either side, however far it looked before.
        let fresh = asked
            .is_none_or(|ranges| !(ranges.iter()).any(|r| r.start < top + rows && top < r.end));
        if fresh {
            *pace = Pace {
                doc: pace.doc,
                asked_at: Some(top),
                ..Pace::default()
            };
            return (self.wanted(lines).0, comfortable);
        }
        if let Some(at) = pace.asked_at
            && at != top
        {
            pace.down = top > at;
        }
        pace.asked_at = Some(top);
        let least = pace.least.take().unwrap_or(0);
        let shown = Lines::new(top, (top + rows).min(lines));
        pace.ahead = if !doc.missing(shown).is_empty() {
            MOST_AHEAD
        } else if least >= rows + reach / 4 {
            (ahead - 1).max(1)
        } else {
            ahead
        };
        // Keep the threshold that triggered this request. Rechecking it
        // with a shorter lead could cancel the request and let the next
        // notch shorten the lead again without ever fetching new lines.
        (self.wanted(lines).0, comfortable)
    }

    /// Its pace in the document it shows: what it noted in another doesn't count here.
    fn pace_here(&self) -> Pace {
        if self.pace.doc == self.doc {
            self.pace
        } else {
            Pace {
                doc: self.doc,
                ..Pace::default()
            }
        }
    }

    pub(super) fn caret_row_visible(&self) -> bool {
        let v = self.view();
        if let Some(w) = &self.wrapped {
            return w
                .index(v.caret)
                .checked_sub(w.first(v))
                .is_some_and(|row| row < self.rows());
        }
        v.caret.0 >= v.top && v.caret.0 < v.top + self.rows()
    }

    pub(super) fn set_wrap(&mut self, wrap: bool, stable: bool) {
        if wrap {
            let new = self.wrapped.is_none();
            let w = self.wrapped.get_or_insert_with(Wrapped::default);
            w.reveal |= new;
            w.stable = stable;
        } else if self.wrapped.take().is_some() {
            if let Some(view) = self.view_mut() {
                view.top_column = 0;
            }
            self.show_caret();
        }
    }

    fn tab_width(&self) -> usize {
        if self.indent == 0 { TAB } else { self.indent }
    }

    pub(super) fn wrapped_rows(&mut self, doc: &Doc) -> Option<&mut Wrapped> {
        let tab = self.tab_width();
        let wrap = self.wrapped.as_mut()?;
        wrap.lay_out(
            self.doc?,
            doc,
            self.text_right.saturating_sub(self.text_left),
            tab,
        );
        Some(wrap)
    }

    /// Keeps the scroll, caret and selection inside the document.
    pub fn clamp(&mut self, doc: &Doc) {
        let rows = if self.wrapped.is_some() {
            1
        } else {
            self.rows()
        };
        let Some(view) = self.view_mut() else {
            return;
        };
        let last = doc.head.lines.saturating_sub(1);
        view.top = view
            .top
            .min(doc.head.lines.saturating_sub(rows.min(doc.head.lines)));
        view.caret.0 = view.caret.0.min(last);
        if let Some(text) = doc.line(view.caret.0) {
            view.caret.1 = view.caret.1.min(text.chars().count());
        }
        if let Some(anchor) = &mut view.anchor {
            anchor.0 = anchor.0.min(last);
            if let Some(text) = doc.line(anchor.0) {
                anchor.1 = anchor.1.min(text.chars().count());
            }
        }
    }

    pub(super) fn reveal_match(&mut self) {
        self.shown_match = None;
    }

    /// The row of the current match hidden by Find, if any. Measure only
    /// the bar's one or two rows, in the same columns that draw them.
    fn under_find(&self, doc: &Doc, top: u32, m: Match, bar: Rect) -> Option<u16> {
        let left = self.view().left;
        let x = |p: Row, c| {
            usize::from(self.text_left) + p.x(doc, c, self.tab_width()).saturating_sub(left)
        };
        // The bar stands in the screen's columns.
        let bar = {
            let (from, to) = (f32::from(bar.x), f32::from(bar.right()));
            let (from, to) = (
                self.in_columns(from) as u16,
                self.in_columns(to).ceil() as u16,
            );
            Rect::new(from, bar.y, to.saturating_sub(from), bar.h)
        };
        for y in bar.y..bar.bottom().min(self.area.bottom()) {
            let row = y - self.area.y;
            let index = top + u32::from(row);
            let part = self.wrapped.as_ref().map_or_else(
                || Row {
                    line: index,
                    end: usize::MAX,
                    ..Default::default()
                },
                |w| w.row(index),
            );
            let (line, start, end) = (part.line, part.start, part.end);
            if line < m.from.0 || line > m.to.0 {
                continue;
            }
            let a = if line == m.from.0 {
                start.max(m.from.1 as usize)
            } else {
                start
            };
            let b = if line == m.to.0 {
                end.min(m.to.1 as usize)
            } else {
                end
            };
            if a < b
                && x(part, a) < usize::from(bar.right().min(self.text_right))
                && x(part, b) > usize::from(bar.x.max(self.text_left))
            {
                return Some(row);
            }
        }
        None
    }

    /// Draws `doc` in `area` in the window's `look`: the caret's line marked if the pane is
    /// the one in use, the caret itself if it has the keyboard too (Find's bar can have it
    /// instead, as on the frame route), and Find's marks: where it found its words and the
    /// match it's on, which stands out from the rest, over the selection it is, as the frame
    /// route marks them.
    pub fn draw(
        &mut self,
        look: Look,
        doc: &Doc,
        area: Rect,
        (focused, keys, finding): (bool, bool, Option<&super::finding::Finding>),
        grid: &mut Grid,
    ) {
        self.area = area;
        let Some(id) = self.doc else {
            return;
        };
        let size = self.zoom_asked(id).min(zoom::code_most(look.measure));
        let zoomed = size != zoom::NORMAL && !look.measure.in_cells();
        self.scale = zoomed.then(|| zoom::code_scale(size, look.measure));
        let from = grid.painted_so_far();
        let Some(scale) = self.scale else {
            let drawn = self.draw_rows(look, doc, area, (focused, keys, finding), grid);
            return self.draw_edge(grid, from, drawn, look.theme, id);
        };
        // Drawn as it would be in code's own columns, as many as fit short of the scrollbar's,
        // then moved onto the screen's, as on frames.
        let edge = 2.min(area.w);
        let wide = (f32::from(area.w - edge) / scale).floor().max(1.0) as u16;
        let mut columns = Grid::new(area.x + wide + edge, grid.height(), look.theme.text);
        (columns.roomy, columns.row_air) = (grid.roomy, grid.row_air);
        let at = Rect {
            w: wide + edge,
            ..area
        };
        let drawn = self.draw_rows(look, doc, at, (focused, keys, finding), &mut columns);
        if focused && keys {
            grid.cursor = None;
        }
        let area = self.area();
        let text = Rect {
            w: area.w - edge,
            ..area
        };
        let letters = zoom::code_size(size, look.measure);
        zoom::blit(grid, &columns, text, (wide, scale), letters);
        // The caret's line is marked under the scrollbar too.
        for y in area.y..area.bottom().min(grid.height()) {
            let bg = columns.cell(at.right() - 1, y).style.bg;
            let ground = Style {
                bg,
                ..look.theme.text
            };
            grid.fill(Rect::new(text.right(), y, edge, 1), ground);
        }
        self.draw_edge(grid, from, drawn, look.theme, id);
    }

    /// What's known of its code once its rows, `total` from `top`, are on the screen: the area
    /// they scroll in, and the scrollbar.
    fn draw_edge(
        &self,
        grid: &mut Grid,
        from: usize,
        (total, top): (u32, u32),
        theme: &Theme,
        id: ObjectId,
    ) {
        let area = self.area();
        grid.tag_since(
            from,
            RegionKind::ScrollArea {
                content_rows: total,
                top,
            },
            Bounds::cells(
                f32::from(area.x),
                f32::from(area.y),
                f32::from(area.w),
                f32::from(area.h),
            ),
            id,
        );
        if let Some(track) = self.track() {
            scrollbar(grid, track, (total, top), theme, id);
        }
    }

    /// Draws its rows in `area`, in its code's own columns, and says how many it has and the
    /// first it shows.
    fn draw_rows(
        &mut self,
        look: Look,
        doc: &Doc,
        area: Rect,
        (focused, keys, finding): (bool, bool, Option<&super::finding::Finding>),
        grid: &mut Grid,
    ) -> (u32, u32) {
        let Some(id) = self.doc else {
            return (0, 0);
        };
        let current = finding.and_then(|f| {
            Some(ShownMatch {
                id,
                found: *f.matches.get(f.current)?,
                size: (area.w, area.h),
                wrapped: self.wrapped.is_some(),
                replacing: f.find.replace.is_some(),
            })
        });
        let reveal = current != self.shown_match;
        if reveal || current.is_none() {
            self.lift = 0;
        }
        self.shown_match = current;
        // As the frame route's: a column, the number, room for the mark of a changed line,
        // and a column before the code; a narrow pane keeps less.
        let (least, room) = if area.w < NARROW { (2, 0) } else { (4, 2) };
        let digits = doc.head.lines.max(1).to_string().len().max(least) as u16;
        let gutter = digits + 2 + room;
        self.text_left = area.x + gutter;
        // The last column is the scrollbar's track, as the frame route's editor keeps it, and
        // the code stops a column short of it, clear of its thumb and of the line or edge
        // beside the pane.
        let right = if area.w > gutter + 3 {
            area.right() - 2
        } else {
            area.right()
        };
        self.text_right = right;
        self.full = right == area.right();
        self.caret = None;
        self.hits.resize_with(usize::from(area.h), Vec::new);
        for row in &mut self.hits {
            row.clear();
        }
        let height = self.rows();
        let tab = self.tab_width();
        let mut view = self.view();
        let (mut top, total) = if let Some(wrap) = self.wrapped_rows(doc) {
            view.left = 0;
            wrap.align(&mut view, doc.head.lines, height);
            let rows = (wrap.first(view), wrap.total(doc.head.lines));
            self.views.insert(id, view);
            rows
        } else {
            let width = usize::from(right.saturating_sub(self.text_left));
            if let Some(text) = doc.line(view.caret.0) {
                let col = cell_column(text, view.caret.1, tab);
                // Leave room for the insertion bar and a little context.
                let margin = 4.min(width / 4);
                if col < view.left {
                    view.left = col.saturating_sub(margin);
                } else if col - view.left >= width {
                    view.left = col.saturating_sub(width.saturating_sub(1 + margin));
                }
                self.views.insert(id, view);
            }
            (view.top, doc.head.lines)
        };
        let marks = finding.map(|f| (f.matches.as_slice(), f.current));
        if let Some(m) = current.filter(|_| reveal) {
            let bar = crate::find::bar_area(area, 1, m.replacing);
            if doc.line(m.found.from.0).is_none() {
                // A match beyond the current watch cannot be measured yet.
                self.reveal_match();
            } else if let Some(row) = self.under_find(doc, top, m.found, bar) {
                let below = bar.bottom() - area.y + 1;
                let by = (below - row).min(area.h.saturating_sub(row + 1));
                if top >= u32::from(by) {
                    top -= u32::from(by);
                    if let Some(w) = &self.wrapped {
                        w.set_top(&mut view, top);
                    } else {
                        view.top = top;
                    }
                    self.views.insert(id, view);
                } else {
                    // As on a terminal, leave a row of air if the match still fits.
                    self.lift = below.min(area.h.saturating_sub(row + 1));
                }
            }
        }
        let area = Rect {
            w: area.w,
            ..self.area()
        };
        // The caret's line, while the pane has the keyboard, as the frame route marks it.
        let current = focused.then_some(view.caret.0);
        // The brackets the caret touches, and where they're drawn.
        let pair = if focused {
            pair_at(doc, view.caret)
        } else {
            [None; 2]
        };
        let mut paired = Vec::new();
        let selection = view.anchor.filter(|a| *a != view.caret).map(|a| {
            if a < view.caret {
                (a, view.caret)
            } else {
                (view.caret, a)
            }
        });
        self.ink.clear();
        if selection.is_some() && focused && self.additional.is_empty() {
            self.ink.resize_with(usize::from(area.h), Default::default);
        }
        let theme = look.theme;
        let text_style = theme.text;
        let chosen_style = Style {
            bg: theme.selection,
            ..text_style
        };
        let missing = Style {
            fg: theme.disabled,
            ..text_style
        };
        let mut marked_line = None;
        let mut spans = Vec::new();
        for row in 0..area.h {
            let visual = top + u32::from(row);
            let part = self.wrapped.as_ref().map(|w| w.row(visual));
            let line = part.map_or(visual, |p| p.line);
            let start = part.map_or(0, |p| p.start);
            let end = part.map_or(usize::MAX, |p| p.end);
            let byte = part.map_or(0, |p| p.byte);
            let indent = part.map_or(0, |p| p.indent);
            let y = area.y + row;
            if line >= doc.head.lines {
                break;
            }
            let active = current == Some(line);
            let ground = if active { theme.line } else { text_style.bg };
            let line_style = Style {
                bg: ground,
                ..text_style
            };
            // Across the whole pane, under the scrollbar too, as VS Code marks it.
            if active {
                grid.fill(Rect::new(area.x, y, area.w, 1), line_style);
            }
            let problems = doc.diagnostics(line);
            let number_style = Style {
                fg: if let Some(worst) = problems.iter().map(|m| m.severity).min() {
                    diagnostics::colour(u64::from(worst), theme)
                } else if active {
                    theme.number_active
                } else {
                    theme.gutter.fg
                },
                bg: if active { ground } else { theme.gutter.bg },
                ..theme.gutter
            };
            if start == 0 {
                let width = usize::from(digits) + 1;
                let number = format!("{:>width$}", line + 1);
                grid.put_str(area.x, y, &number, number_style, self.text_left);
            }
            // Beside each row of a wrapped line; what went above it, over its first alone.
            let how = doc.edited(line).and_then(|how| match how {
                Edited::Added => Some(margin::Edited::Added),
                Edited::Modified => Some(margin::Edited::Modified),
                Edited::DeletedAbove if start == 0 => Some(margin::Edited::DeletedAbove),
                Edited::DeletedAbove | Edited::Unknown => None,
            });
            if let Some(how) = how {
                let x = f32::from(self.text_left) - margin::BEFORE_CODE;
                margin::draw(grid, look.measure, (x, y), how, (number_style, theme));
            }
            let hits = &mut self.hits[row as usize];
            let mut ink = self.ink.get_mut(usize::from(row));
            hits.resize(usize::from(indent), start);
            match doc.line(line) {
                Some(text) => {
                    let mut x = self.text_left + indent;
                    let mut display = part.map_or(0, |p| p.column);
                    let mut after = start;
                    // The server's runs give bytes of the line, in order.
                    let mut runs = doc.colours(line).iter().peekable();
                    let found = marked(marks, line);
                    // The cells of the match Find is on, to ring where there are pixels.
                    let mut ring: Option<(u16, u16)> = None;
                    let mut skip = if part.is_some() { 0 } else { view.left };
                    let mut first_glyph = hits.len();
                    // How far the line's words are indented, for the guides before them.
                    let mut blank = Some(0);
                    let mut level = 0;
                    for (at, glyph) in text[byte..].grapheme_indices(true) {
                        if after >= end {
                            break;
                        }
                        let column = after;
                        let at = byte + at;
                        after += glyph.chars().count();
                        let cells = glyph_width(glyph, display, tab);
                        if matches!(glyph, " " | "\t") {
                            blank = blank.map(|_| display + cells);
                        } else if let Some(columns) = blank.take() {
                            level = columns;
                        }
                        if skip > 0 {
                            display += cells;
                            // Leave a space for a wide glyph cut by the left edge.
                            if cells > skip {
                                x += (cells - skip) as u16;
                                hits.resize(usize::from(x - self.text_left), column);
                            }
                            first_glyph = hits.len();
                            skip = skip.saturating_sub(cells);
                            continue;
                        }
                        let here = (line, column);
                        let extra = self.additional.partition_point(|(start, _)| *start <= here);
                        let secondary = extra.checked_sub(1).map(|i| self.additional[i]);
                        let chosen = selection.is_some_and(|(a, b)| here >= a && here < b)
                            || secondary.is_some_and(|(_, end)| here < end);
                        let mut s = if chosen { chosen_style } else { line_style };
                        let place = (line, column as u32);
                        let on = match found.iter().find(|(m, _)| m.from <= place && place < m.to) {
                            Some((_, true)) => {
                                s.bg = theme.current_match();
                                true
                            }
                            Some(_) if !chosen => {
                                s.bg = theme.found;
                                false
                            }
                            _ => false,
                        };
                        let before = x;
                        let at = at as u32;
                        while runs.next_if(|r| r.end <= at).is_some() {}
                        if let Some(run) = runs.peek().filter(|r| r.start <= at) {
                            s.fg = token_colour(theme, run.token);
                        }
                        if pair.contains(&Some((line, at))) && x < right {
                            paired.push((x, y));
                            if look.measure.in_cells() && s.bg == line_style.bg {
                                s.bg = theme.bracket_match();
                            }
                        }
                        if secondary == Some((here, here)) && focused && keys {
                            s.bg = theme.accent;
                            s.fg = theme.text.bg;
                        }
                        if view.caret.0 == line && (column..after).contains(&view.caret.1) {
                            self.caret = Some((x, y));
                        }
                        if glyph == "\t" {
                            x = grid.put_str(x, y, &" ".repeat(cells), s, right);
                        } else {
                            x = grid.put_str(x, y, glyph, s, right);
                        }
                        display += cells;
                        hits.resize(usize::from(x - self.text_left), column);
                        if let Some(ink) = &mut ink {
                            ink.record(before, x, glyph, chosen);
                        }
                        if on {
                            ring = Some((ring.map_or(before, |r| r.0), x));
                        }
                        if x >= right {
                            break;
                        }
                    }
                    if focused
                        && keys
                        && x < right
                        && end == usize::MAX
                        && self
                            .additional
                            .binary_search(&((line, after), (line, after)))
                            .is_ok()
                    {
                        grid.fill(
                            Rect::new(x, y, 1, 1),
                            Style {
                                bg: theme.accent,
                                ..line_style
                            },
                        );
                    }
                    if view.caret == (line, after) && end == usize::MAX {
                        self.caret = Some((x, y));
                    }
                    if !problems.is_empty() {
                        // Each hit is the logical character at a visible cell. Reuse it for
                        // wrapped rows, wide glyphs and tabs, skipping continuation indents.
                        let visible = &hits[first_glyph..];
                        // Resolve a long wrapped line only once per draw.
                        if marked_line != Some(line) {
                            marked_line = Some(line);
                            spans.clear();
                            let chars: Vec<_> = text.chars().collect();
                            for mark in problems {
                                if let Some((from, to)) =
                                    diagnostics::span(&chars, mark.column as usize)
                                {
                                    spans.push((from, to, mark.severity));
                                }
                            }
                            spans.sort_unstable();
                            spans.dedup_by_key(|s| (s.0, s.1));
                        }
                        for &(from, to, severity) in &spans {
                            let left = visible.partition_point(|&col| col < from);
                            let end = visible.partition_point(|&col| col < to);
                            if left < end {
                                let x = self.text_left + (first_glyph + left) as u16;
                                let cells = Rect::new(x, y, (end - left) as u16, 1);
                                let colour = diagnostics::colour(u64::from(severity), theme);
                                diagnostics::underline(
                                    grid,
                                    cells,
                                    colour,
                                    look.measure.in_cells(),
                                );
                            }
                        }
                    }
                    hits.push(after.min(end.saturating_sub(1)));
                    // A line down each level of indentation, as on frames.
                    let level = if start > 0 {
                        usize::from(indent)
                    } else {
                        blank.unwrap_or(level)
                    };
                    let left = if part.is_some() { 0 } else { view.left };
                    let levels = (0..level).step_by(tab).filter(|at| *at >= left);
                    for at in levels.take_while(|_| self.indent > 0) {
                        let x = self.text_left + (at - left) as u16;
                        if x < right {
                            let guide = Style {
                                fg: theme.guide,
                                ..grid.cell(x, y).style
                            };
                            grid.put_str(x, y, "│", guide, right);
                        }
                    }
                    // Ringed in the focus colour, as the frame route's editor rings it, so
                    // it's told from the other matches and from a selection.
                    if let Some((from, to)) = ring.filter(|_| !look.measure.in_cells()) {
                        let shape =
                            Bounds::cells(f32::from(from), f32::from(y), f32::from(to - from), 1.0);
                        grid.panel(shape, 4, None, Some(theme.focus));
                    }
                }
                None => {
                    let missing = Style {
                        bg: ground,
                        ..missing
                    };
                    grid.put_str(self.text_left, y, "…", missing, right);
                }
            }
        }
        if !look.measure.in_cells() {
            // One rounded shape, clear of the row's edges, as on frames.
            for (x, y) in paired {
                let shape = Bounds::cells(f32::from(x), f32::from(y) + 0.11, 1.0, 0.78);
                let tint = (theme.selection, 110);
                grid.wash(shape, 10, tint, Some(theme.bracket_ring()));
            }
        }
        self.caret = self.caret.filter(|(x, _)| *x < right);
        if focused && keys {
            grid.cursor = self.caret;
        }
        (total, top)
    }

    /// The column its code starts at, as last drawn.
    pub fn code_column(&self) -> u16 {
        self.on_screen(self.text_left).ceil() as u16
    }

    pub(super) fn code_area(&self) -> (Rect, u16) {
        (self.area(), self.code_column().saturating_sub(self.area.x))
    }

    /// The place in the text at a cell of its area, as last drawn. Beside its line numbers
    /// that's where the row starts, as on frames.
    pub fn place_at(&self, x: u16, y: u16) -> Option<Place> {
        // The middle of the cell, where zoomed letters don't keep to cells.
        self.place_near(f32::from(x) + 0.5, y)
    }

    /// As `place_at`, by a spot within the cell.
    pub(super) fn place_near(&self, x: f32, y: u16) -> Option<Place> {
        let area = self.area();
        if !area.contains(x as u16, y) {
            return None;
        }
        let x = self.in_columns(x).max(0.0) as u16;
        if x >= self.text_right {
            return None;
        }
        let at = y - area.y;
        let view = self.view();
        let line = self.wrapped.as_ref().map_or_else(
            || view.top + u32::from(at),
            |wrap| wrap.row(wrap.first(view) + u32::from(at)).line,
        );
        let hits = self.hits.get(at as usize)?;
        let col = usize::from(x.saturating_sub(self.text_left));
        Some((
            line,
            hits.get(col)
                .or_else(|| hits.last())
                .copied()
                .unwrap_or(view.left + col),
        ))
    }

    /// The cell the caret is in, as last drawn, while it's in view.
    pub fn caret_cell(&self) -> Option<(u16, u16)> {
        self.doc?;
        self.caret.map(|(x, y)| (self.on_screen(x) as u16, y))
    }

    pub fn visual_total(&self, lines: u32) -> u32 {
        self.wrapped.as_ref().map_or(lines, |w| w.total(lines))
    }
    pub fn scroll_to(&mut self, total: u32, first: u32) {
        self.lift = 0;
        let first = first.min(self.visual_total(total).saturating_sub(self.rows()));
        if let Some(id) = self.doc {
            let view = self.views.entry(id).or_default();
            if let Some(w) = &mut self.wrapped {
                w.reveal = false;
                w.set_top(view, first);
            } else {
                view.top = first;
            }
        }
    }

    pub fn scroll(&mut self, total: u32, mut lines: i64) {
        // The extra rows above the first line scroll away at the same
        // pace as the text. One notch must not throw all of them away.
        if self.lift != 0 {
            let by = lines.clamp(0, i64::from(self.lift));
            self.lift -= by as u16;
            lines -= by;
            if lines <= 0 {
                return;
            }
        }
        if let Some(w) = &self.wrapped {
            self.scroll_to(
                total,
                (i64::from(w.first(self.view())) + lines).clamp(0, i64::from(u32::MAX)) as u32,
            );
            return;
        }
        let rows = self.rows();
        let most = total.saturating_sub(rows.min(total));
        if let Some(view) = self.view_mut() {
            view.top = (i64::from(view.top) + lines).clamp(0, i64::from(most)) as u32;
        }
    }

    /// Moves the caret by a key, extending the selection with Shift, and scrolls to it.
    /// Whether the line a move measures is here: the one it lands on, which keeps the column
    /// inside it, and for End and Right the caret's own. Home measures none, and Up or Down
    /// only the line it goes to, so a refused line can still be left.
    pub fn can_step(&self, doc: &Doc, key: Key) -> bool {
        let (line, column) = self.view().caret;
        if let Some(w) = &self.wrapped
            && matches!(key, Key::Up | Key::Down)
        {
            let next = w.vertical(doc, w.index((line, column)), key);
            return doc.line(next.line).is_some();
        }
        let last = doc.head.lines.saturating_sub(1);
        let measured = match key {
            Key::Home => return true,
            Key::Left if column == 0 => line.checked_sub(1),
            Key::Up => Some(line.saturating_sub(1)),
            Key::Down => Some((line + 1).min(last)),
            _ => Some(line),
        };
        measured.is_none_or(|line| doc.line(line).is_some())
    }

    pub fn step(&mut self, doc: &Doc, key: Key, extend: bool) {
        let from = self.view().caret;
        if let Some(w) = &mut self.wrapped {
            w.reveal = true;
            if let Some(at) = w.step(doc, from, key) {
                if let Some(view) = self.view_mut() {
                    view.anchor = extend.then_some(view.anchor.unwrap_or(from));
                    view.caret = at;
                    view.whole = None;
                }
                return;
            }
        }
        let rows = self.rows();
        let Some(view) = self.view_mut() else {
            return;
        };
        let (mut line, mut column) = view.caret;
        let len = |line| doc.line(line).map_or(0, |t| t.chars().count());
        let last = doc.head.lines.saturating_sub(1);
        match key {
            Key::Left if column > 0 => column -= 1,
            Key::Left if line > 0 => {
                line -= 1;
                column = len(line);
            }
            Key::Right if column < len(line) => column += 1,
            Key::Right if line < last => {
                line += 1;
                column = 0;
            }
            Key::Up => line = line.saturating_sub(1),
            Key::Down => line = (line + 1).min(last),
            Key::Home => column = 0,
            Key::End => column = len(line),
            _ => {}
        }
        column = column.min(len(line));
        let anchor = view.anchor.unwrap_or(view.caret);
        view.anchor = extend.then_some(anchor);
        view.caret = (line, column);
        view.whole = None;
        if line < view.top {
            view.top = line;
        } else if line >= view.top + rows {
            view.top = line + 1 - rows;
        }
    }

    pub fn select_all(&mut self, doc: &Doc) {
        let last = doc.head.lines.saturating_sub(1);
        // A last line not held yet ends where it ends, once it comes.
        let end = doc.line(last).map_or(usize::MAX, |t| t.chars().count());
        if let Some(view) = self.view_mut() {
            view.anchor = Some((0, 0));
            view.caret = (last, end);
            view.whole = Some(doc.head.revision);
        }
    }

    /// Puts the caret at a place; with `extend`, the selection reaches it.
    pub fn place(&mut self, at: Place, extend: bool) {
        if let Some(w) = &mut self.wrapped {
            w.reset_goal();
            w.reveal = true;
        }
        if let Some(view) = self.view_mut() {
            let anchor = view.anchor.unwrap_or(view.caret);
            view.caret = at;
            view.anchor = extend.then_some(anchor);
            view.whole = None;
        }
    }

    /// Moves the caret and the selection's other end with their words, the view staying.
    pub(super) fn carry(&mut self, caret: Place, anchor: Option<Place>) {
        let view = self.view();
        if (view.caret, view.anchor) == (caret, anchor) {
            return;
        }
        if let Some(w) = &mut self.wrapped {
            w.reset_goal();
        }
        if let Some(view) = self.view_mut() {
            view.caret = caret;
            view.anchor = anchor;
        }
    }

    /// The selection's ends, first first, if there is one.
    pub fn selection(&self) -> Option<(Place, Place)> {
        let view = self.view();
        let anchor = view.anchor.filter(|a| *a != view.caret)?;
        Some((anchor.min(view.caret), anchor.max(view.caret)))
    }

    /// The selection's bytes in `doc`, or the caret's; none while the document isn't known,
    /// its stand-in head being no file's.
    pub fn range(&self, doc: &Doc) -> Option<(u64, u64)> {
        if !doc.known {
            return None;
        }
        let view = self.view();
        if view.whole == Some(doc.head.revision) {
            return Some((0, doc.head.bytes));
        }
        let caret = doc.byte_at(view.caret.0, view.caret.1)?;
        let anchor = match view.anchor {
            Some((line, column)) => doc.byte_at(line, column)?,
            None => caret,
        };
        Some((caret.min(anchor), caret.max(anchor)))
    }

    /// Scrolls so the caret is in view.
    pub fn show_caret(&mut self) {
        if let Some(w) = &mut self.wrapped {
            w.reveal = true;
        }
        let rows = self.rows();
        if let Some(view) = self.view_mut() {
            if view.caret.0 < view.top {
                view.top = view.caret.0;
            } else if view.caret.0 >= view.top + rows {
                view.top = view.caret.0 + 1 - rows;
            }
        }
    }

    /// After an edit: the caret to `at`, the selection gone, and the caret in view.
    pub fn after_edit(&mut self, at: Place) {
        if let Some(w) = &mut self.wrapped {
            // More keys may arrive before the next draw. A predicted edit
            // can move row breaks without changing the server revision.
            w.stable = false;
            w.reset_goal();
            w.reveal = true;
        }
        let rows = self.rows();
        if let Some(view) = self.view_mut() {
            view.caret = at;
            view.anchor = None;
            view.whole = None;
            if at.0 >= view.top + rows {
                view.top = at.0 + 1 - rows;
            }
        }
    }

    /// The scrollbar's column at its right, as it was last drawn, where it shows a file and
    /// is wide enough for one.
    pub fn track(&self) -> Option<Rect> {
        let area = self.area();
        (self.doc.is_some() && !self.full).then(|| Rect::new(area.right() - 1, area.y, 1, area.h))
    }
}

/// Find's matches on `line`, each with whether it's the one Find is on. They come in order,
/// so those that may touch the line are found by halving.
fn marked(marks: Option<(&[Match], usize)>, line: u32) -> Vec<(Match, bool)> {
    let Some((matches, current)) = marks else {
        return Vec::new();
    };
    let first = matches.partition_point(|m| m.to.0 < line);
    (matches[first..].iter().enumerate())
        .take_while(|(_, m)| m.from.0 <= line)
        .map(|(i, m)| (*m, first + i == current))
        .collect()
}

/// A thumb in `track` as long against it as the pane is to the file's `lines`, from `top`,
/// as the frame route's editor draws its scrollbar: a block of colour on cells, a slim
/// rounded thumb on the pixel tiers. A file that fits has none.
fn scrollbar(grid: &mut Grid, track: Rect, (lines, top): (u32, u32), theme: &Theme, id: ObjectId) {
    let rows = u32::from(track.h);
    if rows == 0 || lines <= rows {
        return;
    }
    let height = (rows * rows / lines).max(1);
    let at = (u64::from(top) * u64::from(rows) / u64::from(lines)) as u32;
    let at = at.min(rows - height);
    let cells = Rect::new(track.x, track.y + at as u16, 1, height as u16);
    let thumb = Style {
        fg: theme.scrollbar,
        painted: true,
        ..theme.text
    };
    // On the ground it's drawn over, the caret's line's where it crosses it.
    for y in cells.y..cells.bottom() {
        let bg = grid.cell(cells.x, y).style.bg;
        grid.put_str(cells.x, y, "▐", Style { bg, ..thumb }, cells.right());
    }
    // Painted, it stands a quarter of a row inside its cells at each end, clear of the line
    // under the tabs above it and the status row below. It keeps to the left of its column,
    // the code being a column off, so it stands clear of whatever is at the pane's right: its
    // sheet's edge, or the side pane's line.
    let inset = (f32::from(cells.h) - 0.5).clamp(0.0, 0.5) / 2.0;
    let bounds = Bounds::cells(
        f32::from(cells.x),
        f32::from(cells.y) + inset,
        0.4,
        f32::from(cells.h) - 2.0 * inset,
    );
    grid.panel(bounds, 20, Some(theme.scrollbar), None);
    grid.tag_since(
        grid.painted_so_far() - 1,
        RegionKind::ScrollArea {
            content_rows: lines,
            top,
        },
        Bounds::inset(track, 0., 0.),
        region::key(("state scrollbar", id)),
    );
}

/// The bracket the caret touches, just after it or else just before it, and its partner, each
/// by line and byte. A partner on a line whose colours haven't come isn't known.
fn pair_at(doc: &Doc, (line, column): (u32, usize)) -> [Option<(u32, u32)>; 2] {
    let bracket = |run: &Run| match run.token {
        Token::Bracket(depth) => Some((run.start, depth)),
        _ => None,
    };
    let Some((text, runs)) = doc.line(line).zip(doc.coloured(line)) else {
        return [None; 2];
    };
    let byte = (text.char_indices().nth(column)).map_or(text.len(), |(at, _)| at) as u32;
    let mut touched = runs.iter().filter_map(bracket);
    let mut before = None;
    let found = loop {
        match touched.next() {
            Some((at, depth)) if at == byte => break Some((at, depth)),
            Some((at, depth)) if at + 1 == byte => before = Some((at, depth)),
            Some((at, _)) if at < byte => {}
            _ => break before,
        }
    };
    let Some((at, depth)) = found else {
        return [None; 2];
    };
    // Pairs nest, so the partner is the next bracket as deep, on the side it opens to.
    let same = |run: &Run| bracket(run).filter(|b| b.1 == depth).map(|b| b.0);
    let opens = matches!(text.as_bytes().get(at as usize), Some(b'(' | b'[' | b'{'));
    let partner = if opens {
        (line..doc.head.lines)
            .map_while(|l| Some((l, doc.coloured(l)?)))
            .find_map(|(l, runs)| {
                let after = |b: &u32| l > line || *b > at;
                runs.iter().filter_map(same).find(after).map(|b| (l, b))
            })
    } else {
        (0..=line)
            .rev()
            .map_while(|l| Some((l, doc.coloured(l)?)))
            .find_map(|(l, runs)| {
                let earlier = |b: &u32| l < line || *b < at;
                let mut runs = runs.iter().rev().filter_map(same);
                runs.find(earlier).map(|b| (l, b))
            })
    };
    [Some((line, at)), partner]
}
