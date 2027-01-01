//! A PDF or image in a pane. The window owns the view, including selection,
//! scrolling and zoom. Sizes, words and bitmaps can arrive separately.

use crate::selection::{Bar, Labels, Layout};
use cellix_core::pdf::{self, Anchor, Word};
use cellix_render::{Bitmap, Bounds, Grid, Icon, Paint, Rect, Style};

use crate::theme::Theme;

/// Space between pages, and around them, in rows and columns.
const GAP: f32 = 0.6;
const SIDE: f32 = 1.0;
/// Pixels a page or picture keeps from the sheet's lines however far it's zoomed: 16 px of air
/// past a line 2 px wide.
const SIDE_AIR: f32 = 18.0;

/// How much one press of the zoom buttons changes the size.
const ZOOM_STEP: f32 = 0.25;
const ZOOM_RANGE: (f32, f32) = (0.5, 3.0);
/// Columns a notch of the wheel moves sideways. A column is about half as wide as a row is
/// tall, so this keeps pace with the three rows a notch moves down.
pub const SIDEWAYS: f32 = 6.0;
/// How far a picked passage's ring stands over and under the words' own box, in rows: a
/// little more under the words than over them. The chips beside it centre on the ring.
pub const PICK_RING: (f32, f32) = (0.05, 0.33);
/// The scrollbars' thumbs: as thick as the editor's, and as far from the edge.
pub(crate) const THUMB: f32 = 0.5;
const THUMB_INSET: f32 = 0.2;
/// Rows between the bottom thumb and the edge under it.
pub(crate) const BOTTOM_GAP: f32 = 0.25;
/// Columns kept clear at either end of a scrollbar's track.
pub(crate) const END_GAP: f32 = 0.6;

/// A step the keyboard's word caret takes on a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaretMove {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
}

/// What a click in the view lands on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit {
    ZoomOut,
    ZoomIn,
    Fit,
    /// The thumb under the pages, which moves them sideways, and the one at the right, which
    /// moves them up and down.
    Sideways,
    Upright,
    /// A place on a page, in PDF points from its top left.
    Page(usize, f32, f32),
}

/// What a drag on a page picked out: a passage's words, or a region marked as a rectangle.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picked {
    /// Counting from one.
    pub page: usize,
    /// Left, top, right and bottom as fractions of the page, so zoom and window size never
    /// move it.
    pub bounds: [f32; 4],
    /// The words it was made on; empty for a region.
    pub quote: String,
    /// A passage's lines, each the box its picked words stand in, as fractions of the page in
    /// reading order: the selection is drawn the shape text is selected in, from its first
    /// word to its line's end, the lines between whole, and its last line to its last word.
    /// Empty for a region, which is its rectangle.
    pub lines: Vec<[f32; 4]>,
}

#[derive(Debug)]
pub struct Preview {
    /// The state reader has no comment anchors yet.
    pub(crate) read_only: bool,
    pub(crate) notes: std::collections::BTreeMap<usize, String>,
    extra: Vec<Picked>,
    name: String,
    image: bool,
    pages: Vec<Option<(Bitmap, f32, f32)>>,
    sizes: Vec<(f32, f32)>,
    /// 1.0 fits the pane's width.
    zoom: f32,
    /// The size pages were asked for: their width in cells, and a cell's pixels.
    fit: (u16, (u32, u32)),
    /// Rows the pages have under the bar, so they scroll no further than they need to.
    rows: u16,
    pub top: f32,
    /// How far the pages have moved sideways, in columns, when they're wider than the view.
    pub left: f32,
    pub error: Option<String>,
    /// Each page's words from its text layer, in reading order. A scan's page has none.
    words: Vec<Vec<Word>>,
    /// This document's anchors, as last read, with the ones their words can no longer place
    /// marked uncertain.
    anchors: Vec<Anchor>,
    /// The anchor last opened, so it's plain which one a comment went to.
    pub lit: Option<String>,
    /// A rectangle being dragged on a page, in points from its top left: page, then left,
    /// top, right and bottom.
    pub marking: Option<(usize, f32, f32, f32, f32)>,
    /// A page and a place on it to move to as soon as the page has rendered, and whether the
    /// page's own top is what's wanted rather than a place on it.
    pending: Option<(usize, f32, bool)>,
    /// Which pages' text has been read: an empty page is a scan, and a page not read yet is
    /// not one.
    text_read: Vec<bool>,
    /// The passage or region picked in the view, ringed as a selection while its buttons
    /// stand by it.
    pub highlight: Option<Picked>,
    /// The word the keyboard is on, by page and place in the page's text layer, and where a
    /// keyboard selection started.
    pub caret: Option<(usize, usize)>,
    pub caret_anchor: Option<(usize, usize)>,
    /// Whether the rectangle being marked was started from the keyboard, so Enter marks it.
    pub region_keys: bool,
    /// The page in front where pages themselves are drawn as words, as on the cell tier.
    pub page: usize,
    /// How many of the page's rows the cell tier has scrolled past.
    pub text_top: usize,
}

/// Where the zoom controls sit in the bar, as (minus, plus, fit) columns.
fn buttons(area: Rect) -> (u16, u16, u16) {
    let fit = area.right().saturating_sub(5);
    (fit.saturating_sub(10), fit.saturating_sub(3), fit)
}

impl Preview {
    pub fn new(name: String, image: bool) -> Self {
        Self {
            name,
            read_only: false,
            notes: Default::default(),
            extra: Vec::new(),
            image,
            pages: Vec::new(),
            sizes: Vec::new(),
            zoom: 1.0,
            fit: (0, (0, 0)),
            rows: 0,
            top: 0.0,
            left: 0.0,
            error: None,
            words: Vec::new(),
            anchors: Vec::new(),
            lit: None,
            marking: None,
            pending: None,
            text_read: Vec::new(),
            highlight: None,
            caret: None,
            caret_anchor: None,
            region_keys: false,
            page: 0,
            text_top: 0,
        }
    }

    pub fn is_image(&self) -> bool {
        self.image
    }

    pub fn set_viewport(&mut self, width: u16, rows: u16, cell: (u32, u32)) {
        self.fit = (width, cell);
        self.rows = rows;
    }

    /// The pane width in columns and each cell's dimensions in pixels.
    pub fn viewport(&self) -> (u16, (u32, u32)) {
        self.fit
    }

    pub fn rows(&self) -> u16 {
        self.rows
    }

    pub fn pixel_width(&self) -> u32 {
        let (width, cell) = self.fit;
        let columns = (f32::from(width) - SIDE * 2.0).max(1.0) * self.zoom;
        columns as u32 * cell.0
    }

    /// Keep a page's old bitmap until a replacement is ready.
    pub fn set_sizes(&mut self, sizes: Vec<(f32, f32)>) {
        self.pages.resize(sizes.len(), None);
        self.text_read.resize(sizes.len(), false);
        self.words.resize(sizes.len(), Vec::new());
        self.sizes = sizes;
    }

    pub fn clear_words(&mut self) {
        self.words.clear();
        self.text_read.clear();
    }

    pub fn set_words(&mut self, index: usize, words: Vec<Word>) {
        if let Some(slot) = self.words.get_mut(index) {
            *slot = words;
            self.text_read[index] = true;
            self.settle();
        }
    }

    pub fn words(&self, page: usize) -> &[Word] {
        self.words.get(page).map_or(&[], Vec::as_slice)
    }

    pub fn set_bitmap(&mut self, index: usize, bitmap: Bitmap) {
        let cell = self.fit.1;
        if let Some(slot) = self.pages.get_mut(index) {
            let width = bitmap.width as f32 / cell.0.max(1) as f32;
            let height = bitmap.height as f32 / cell.1.max(1) as f32;
            *slot = Some((bitmap, width, height));
        }
    }

    pub fn bitmap(&self, index: usize) -> Option<&Bitmap> {
        self.pages.get(index)?.as_ref().map(|(bitmap, ..)| bitmap)
    }

    pub(crate) fn has_sizes(&self) -> bool {
        !self.sizes.is_empty()
    }

    /// Save a page and an offset within it. A new edition can have
    /// different page sizes, especially when typesetting a paper.
    pub(crate) fn position(&self, cells: bool) -> (usize, f32) {
        let page = self.page_shown(cells);
        if cells {
            return (page, self.text_top as f32);
        }
        let above: f32 = (0..page)
            .filter_map(|i| self.page_height(i))
            .map(|h| h + GAP)
            .sum();
        (page, self.top - above)
    }

    pub(crate) fn restore_position(&mut self, (page, offset): (usize, f32), cells: bool) {
        let page = page.min(self.page_count() - 1);
        self.page = page;
        if cells {
            self.text_top = offset.max(0.) as usize;
            return;
        }
        let above: f32 = (0..page)
            .filter_map(|i| self.page_height(i))
            .map(|h| h + GAP)
            .sum();
        self.top = above + offset.min(self.page_height(page).unwrap_or_default());
        self.pan(0., 0.);
    }

    pub(crate) fn release(&mut self) {
        self.notes.clear();
        self.cancel_keys();
        self.pending = None;
        self.error = None;
        self.pages = vec![];
        self.sizes = vec![];
        self.words = vec![];
        self.text_read = vec![];
    }

    pub(crate) fn forget_page(&mut self, index: usize) {
        self.notes.remove(&index);
        self.words[index] = vec![];
        self.text_read[index] = false;
        self.pages[index] = None;
        if self.caret.is_some_and(|(p, _)| p == index) {
            self.cancel_keys();
        }
    }

    /// The ledger fills just the pixels. Hit testing uses the size
    /// painted here even while the old bitmap is being scaled.
    pub(crate) fn reference(&mut self, index: usize, id: Option<u64>) {
        self.pages[index] = id.map(|id| {
            (
                Bitmap {
                    id,
                    width: 0,
                    height: 0,
                    pixels: Default::default(),
                    kind: cellix_render::Pixels::Rgba,
                },
                0.,
                0.,
            )
        });
    }

    /// Never piece a quote together around a missing sheet.
    pub(crate) fn select(&mut self, mut a: (usize, f32, f32), mut b: (usize, f32, f32)) -> bool {
        self.cancel_keys();
        if a.0 > b.0 {
            std::mem::swap(&mut a, &mut b);
        }
        if (a.0..=b.0).any(|p| {
            !self.text_ready(p) || (self.notes.contains_key(&p) && self.words(p).is_empty())
        }) {
            return false;
        }
        for page in a.0..=b.0 {
            let from = if page == a.0 { (a.1, a.2) } else { (0., 0.) };
            let to = if page == b.0 {
                (b.1, b.2)
            } else {
                self.sizes[page]
            };
            if let Some(pick) = self.passage(page, from, to) {
                if self.highlight.is_none() {
                    self.highlight = Some(pick);
                } else {
                    self.extra.push(pick);
                }
            }
        }
        true
    }

    pub(crate) fn selected(&self) -> impl Iterator<Item = &Picked> {
        self.highlight.iter().chain(&self.extra)
    }

    /// The frame reader asks for words on screen and pixels up to one page away.
    pub fn nearby(&self) -> impl Iterator<Item = (usize, bool)> {
        let rows = if self.rows > 0 {
            f32::from(self.rows)
        } else {
            20.0
        };
        let (top, bottom) = (self.top, self.top + rows);
        let mut y = 0.0;
        (0..self.page_count())
            .map_while(move |index| {
                let height = self.page_height(index)?;
                let in_view = y + height >= top && y <= bottom;
                let near = y + height >= top - height && y <= bottom + height;
                y += height + GAP;
                Some(near.then_some((index, in_view)))
            })
            .flatten()
    }

    /// What to call what's shown, in what the view says.
    fn noun(&self) -> &'static str {
        if self.is_image() { "image" } else { "PDF" }
    }

    /// How many pages the document has.
    pub fn page_count(&self) -> usize {
        self.sizes.len().max(self.pages.len()).max(1)
    }

    /// Turns to the page `by` from this one, as the arrows do where pages are words.
    pub fn turn(&mut self, by: isize) {
        let count = self.page_count() as isize;
        let page = (self.page as isize + by).clamp(0, count - 1) as usize;
        if page != self.page {
            self.page = page;
            self.text_top = 0;
            self.lit = None;
        }
    }

    /// Scrolls the cell tier's words by rows.
    pub fn scroll_text(&mut self, rows: isize) {
        self.text_top = self.text_top.saturating_add_signed(rows);
    }

    /// A page's words as rows of `width` columns, a line of the page to a row: where a page
    /// is read as words, as on the cell tier.
    fn page_rows(&self, page: usize, width: usize) -> Vec<String> {
        let Some(words) = self.words.get(page) else {
            return Vec::new();
        };
        let width = width.max(8);
        let mut lines: Vec<String> = Vec::new();
        let mut line = String::new();
        let mut baseline: Option<f32> = None;
        for word in words {
            let same_line = baseline.is_some_and(|base| (word.bounds[3] - base).abs() <= 2.0);
            if !same_line && !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            let wide = line.chars().count() + 1 + word.text.chars().count();
            if !line.is_empty() && wide > width {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(&word.text);
            baseline = Some(word.bounds[3]);
        }
        if !line.is_empty() {
            lines.push(line);
        }
        lines
    }

    /// The anchor last opened, if it's still here.
    fn lit_anchor(&self) -> Option<&Anchor> {
        let id = self.lit.as_deref()?;
        self.anchors.iter().find(|anchor| anchor.id == id)
    }

    /// A page's width in the view, in columns: its own once drawn, and the width every page
    /// is asked for until then.
    fn page_width(&self, index: usize) -> Option<f32> {
        // The width the fit asks for, not the width of a page drawn for an older fit: a pane
        // that narrows, as the Comments pane opens, re-lays the page out at once.
        let (cells, cell) = self.fit;
        if cells > 0 {
            let pixels = self.pixel_width();
            return Some(pixels as f32 / cell.0.max(1) as f32);
        }
        self.pages
            .get(index)
            .and_then(Option::as_ref)
            .map(|(_, width, _)| *width)
    }

    /// A page's height in the view, in rows: its own once drawn, and what it will be until
    /// then, from its own points.
    fn page_height(&self, index: usize) -> Option<f32> {
        if let Some((wide, high)) = self.sizes.get(index).copied() {
            let (cells, cell) = self.fit;
            if cells > 0 && wide > 0.0 {
                let width_cells = (f32::from(cells) - SIDE * 2.0).max(1.0) * self.zoom;
                return Some((high / wide) * width_cells * cell.0 as f32 / cell.1.max(1) as f32);
            }
        }
        self.pages
            .get(index)
            .and_then(Option::as_ref)
            .map(|(_, _, height)| *height)
    }

    /// A page's rectangle in the view, in cells: left, top, width and height.
    pub fn page_rect(&self, page: usize, area: Rect) -> Option<(f32, f32, f32, f32)> {
        let mut top = area.y as f32 + 1.0 + GAP - self.top;
        for index in 0..self.page_count() {
            let height = self.page_height(index)?;
            let width = self.page_width(index)?;
            if index == page {
                return Some((self.page_x(area, width), top, width, height));
            }
            top += height + GAP;
        }
        None
    }

    /// Whether a row of the view, over a span of columns, is clear of a page's words: where
    /// buttons by a picked passage may stand without covering any.
    pub fn row_clear(&self, page: usize, area: Rect, row: u16, left: u16, width: u16) -> bool {
        let Some((x, y, w, h)) = self.page_rect(page, area) else {
            return true;
        };
        let Some((points_x, points_y)) = self.sizes.get(page).copied() else {
            return true;
        };
        if h <= 0.0 || w <= 0.0 {
            return true;
        }
        let top = ((f32::from(row) - y) / h * points_y).max(0.0);
        let bottom = ((f32::from(row + 1) - y) / h * points_y).max(0.0);
        let from = ((f32::from(left) - x) / w * points_x).max(0.0);
        let to = ((f32::from(left + width) - x) / w * points_x).max(0.0);
        !self.words.get(page).is_some_and(|words| {
            words.iter().any(|word| {
                word.bounds[1] < bottom
                    && word.bounds[3] > top
                    && word.bounds[0] < to
                    && word.bounds[2] > from
            })
        })
    }

    /// A place in the view as a point on the page it started on, counting from zero, with
    /// the point kept on it: a region dragged past the page's edge stops at the edge.
    pub fn point_on(&self, page: usize, area: Rect, fine_x: f32, y: u16) -> Option<(f32, f32)> {
        let mut top = area.y as f32 + 1.0 + GAP - self.top;
        for index in 0..self.page_count() {
            let height = self.page_height(index)?;
            let width = self.page_width(index)?;
            if index == page {
                let left = self.page_x(area, width);
                let (points_x, points_y) = self.sizes.get(index).copied()?;
                let across = ((fine_x - left) / width * points_x).clamp(0.0, points_x);
                let down = ((y as f32 + 0.5 - top) / height * points_y).clamp(0.0, points_y);
                return Some((across, down));
            }
            top += height + GAP;
        }
        None
    }

    /// The word at a place on a page, if there is one. A row is taller than a line of small
    /// print, so half a cell of air is kept around a word: a press on the row its letters
    /// stand on reaches them, as a person pointing at the line means to.
    pub fn word_at(&self, page: usize, x: f32, y: f32) -> Option<&Word> {
        let (across, down) = self.cell_points(page);
        self.words.get(page)?.iter().find(|word| {
            x >= word.bounds[0] - across * 0.5
                && x <= word.bounds[2] + across * 0.5
                && y >= word.bounds[1] - down * 0.5
                && y <= word.bounds[3] + down * 0.5
        })
    }

    /// How many points a column and a row of the view stand for on a page, as it's drawn.
    fn cell_points(&self, page: usize) -> (f32, f32) {
        let (wide, high) = self.sizes.get(page).copied().unwrap_or((1.0, 1.0));
        if self.read_only {
            return (
                wide / self.page_width(page).unwrap_or(1.).max(1.),
                high / self.page_height(page).unwrap_or(1.).max(1.),
            );
        }
        let Some((_, width, height)) = self.pages.get(page).and_then(Option::as_ref) else {
            return (0.0, 0.0);
        };
        (wide / width.max(1.0), high / height.max(1.0))
    }

    /// The words a passage drag runs over, in reading order as text is selected: from the
    /// word nearest where it started to the word nearest where it is, every word between
    /// them, whole lines included, however the drag goes sideways. None on a page with no
    /// text layer.
    pub fn passage(&self, page: usize, from: (f32, f32), to: (f32, f32)) -> Option<Picked> {
        let first = self.word_near(page, from)?;
        let last = self.word_near(page, to)?;
        self.words_picked(page, first.min(last), first.max(last))
    }

    /// The word of a page nearest a point, by its line first and then along it: a point in
    /// a line's margin or past its end is that line's first or last word, as a press there
    /// is in a reader. A row is taller than a line of small print, so half a cell of air
    /// counts as on the line.
    fn word_near(&self, page: usize, (x, y): (f32, f32)) -> Option<usize> {
        let (_, down) = self.cell_points(page);
        let air = (down * 0.5).max(2.0);
        let words = self.words.get(page)?;
        let apart = |low: f32, high: f32, at: f32| {
            if at < low {
                low - at
            } else if at > high {
                at - high
            } else {
                0.0
            }
        };
        words
            .iter()
            .enumerate()
            .map(|(index, word)| {
                let off_line = apart(word.bounds[1] - air, word.bounds[3] + air, y);
                let along = apart(word.bounds[0], word.bounds[2], x);
                (index, off_line, along)
            })
            .min_by(|a, b| a.1.total_cmp(&b.1).then(a.2.total_cmp(&b.2)))
            .map(|(index, _, _)| index)
    }

    /// A rectangle marked on a page, as fractions of it. A scan has no words to select, so
    /// this is how a place on one is commented on.
    pub fn region(&self, page: usize, from: (f32, f32), to: (f32, f32)) -> Option<Picked> {
        let (wide, high) = self.sizes.get(page).copied()?;
        let rectangle = [
            from.0.min(to.0).clamp(0.0, wide),
            from.1.min(to.1).clamp(0.0, high),
            from.0.max(to.0).clamp(0.0, wide),
            from.1.max(to.1).clamp(0.0, high),
        ];
        if rectangle[2] - rectangle[0] < 1.0 || rectangle[3] - rectangle[1] < 1.0 {
            return None;
        }
        Some(Picked {
            page: page + 1,
            bounds: fraction(rectangle, wide, high),
            quote: String::new(),
            lines: Vec::new(),
        })
    }

    /// A small box around a place on a page, as fractions of it: where a page's comment sits
    /// when the page is pointed at rather than a passage selected.
    pub fn spot(&self, page: usize, x: f32, y: f32) -> Option<Picked> {
        let (wide, high) = self.sizes.get(page).copied()?;
        const ACROSS: f32 = 24.0;
        const DOWN: f32 = 6.0;
        let rectangle = [
            (x - ACROSS).clamp(0.0, wide),
            (y - DOWN).clamp(0.0, high),
            (x + ACROSS).clamp(0.0, wide),
            (y + DOWN).clamp(0.0, high),
        ];
        Some(Picked {
            page: page + 1,
            bounds: fraction(rectangle, wide, high),
            quote: String::new(),
            lines: Vec::new(),
        })
    }

    /// Puts the keyboard's word caret on a page, at the word it last stood on or the page's
    /// first. False on a page with no text layer, where only a region can be marked.
    pub fn start_caret(&mut self, page: usize) -> bool {
        let Some(words) = self.words.get(page) else {
            return false;
        };
        if words.is_empty() {
            return false;
        }
        let index = self
            .caret
            .filter(|(was, index)| *was == page && *index < words.len())
            .map_or(0, |(_, index)| index);
        self.caret = Some((page, index));
        self.caret_anchor = None;
        self.region_keys = false;
        self.marking = None;
        self.highlight = self.words_picked(page, index, index);
        true
    }

    /// Moves the caret one word, line end or line, extending a selection from where it
    /// started when `extend`. The picked passage when one is selected; None for a bare caret.
    pub fn caret_move(&mut self, by: CaretMove, extend: bool) -> Option<Picked> {
        let (page, index) = self.caret?;
        let words = self.words.get(page)?;
        if words.is_empty() {
            return None;
        }
        let index = index.min(words.len() - 1);
        let next = match by {
            CaretMove::Left => index.saturating_sub(1),
            CaretMove::Right => (index + 1).min(words.len() - 1),
            CaretMove::Home => line_ends(words, index).0,
            CaretMove::End => line_ends(words, index).1,
            CaretMove::Up => nearest_line(words, index, true).unwrap_or(index),
            CaretMove::Down => nearest_line(words, index, false).unwrap_or(index),
        };
        if extend {
            self.caret_anchor.get_or_insert((page, index));
        }
        self.caret = Some((page, next));
        if !extend {
            self.caret_anchor = None;
            self.highlight = self.words_picked(page, next, next);
            return None;
        }
        let anchor = self.caret_anchor.unwrap_or((page, index));
        let picked = self.words_picked(page, anchor.1.min(next), anchor.1.max(next));
        self.highlight = picked.clone();
        picked
    }

    /// Starts marking a region from the keyboard: a rectangle in the middle of the page, for
    /// a figure or a scan with no words to select.
    pub fn start_region(&mut self, page: usize) -> bool {
        let Some((wide, high)) = self.sizes.get(page).copied() else {
            return false;
        };
        if wide <= 0.0 || high <= 0.0 {
            return false;
        }
        let (across, down) = (wide * 0.3, high * 0.2);
        let (left, top) = ((wide - across) / 2.0, (high - down) / 2.0);
        self.marking = Some((page, left, top, left + across, top + down));
        self.region_keys = true;
        self.caret = None;
        self.caret_anchor = None;
        self.highlight = None;
        true
    }

    /// Moves or resizes the keyboard's region by a fortieth of the page. Moving shifts it;
    /// resizing moves its right and bottom edges.
    pub fn region_step(&mut self, across: f32, down: f32, resize: bool) {
        let Some((page, a, b, c, d)) = self.marking else {
            return;
        };
        let Some((wide, high)) = self.sizes.get(page).copied() else {
            return;
        };
        let (dx, dy) = (wide / 40.0 * across, high / 40.0 * down);
        self.marking = Some(if resize {
            (
                page,
                a,
                b,
                (c + dx).clamp(a + 2.0, wide),
                (d + dy).clamp(b + 2.0, high),
            )
        } else {
            let (width, height) = (c - a, d - b);
            let left = (a + dx).clamp(0.0, (wide - width).max(0.0));
            let top = (b + dy).clamp(0.0, (high - height).max(0.0));
            (page, left, top, left + width, top + height)
        });
    }

    /// Marks the keyboard's region as the selection, as a drag's release does.
    pub fn confirm_region(&mut self) -> Option<Picked> {
        let (page, a, b, c, d) = self.marking?;
        self.marking = None;
        self.region_keys = false;
        let picked = self.region(page, (a, b), (c, d))?;
        self.highlight = Some(picked.clone());
        Some(picked)
    }

    /// Lets go of the keyboard's caret and region, and the ring with them.
    pub fn cancel_keys(&mut self) {
        self.extra.clear();
        self.caret = None;
        self.caret_anchor = None;
        self.highlight = None;
        if self.region_keys {
            self.marking = None;
            self.region_keys = false;
        }
    }

    /// The words from one place in a page's text layer to another, as one passage: the union
    /// of their boxes, and their words in reading order.
    fn words_picked(&self, page: usize, from: usize, to: usize) -> Option<Picked> {
        let (wide, high) = self.sizes.get(page).copied()?;
        let words = self.words.get(page)?;
        let words = words.get(from..=to)?;
        if words.is_empty() {
            return None;
        }
        let quote = pdf::quote_of(words);
        let bounds = words
            .iter()
            .fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |bounds, word| {
                [
                    bounds[0].min(word.bounds[0]),
                    bounds[1].min(word.bounds[1]),
                    bounds[2].max(word.bounds[2]),
                    bounds[3].max(word.bounds[3]),
                ]
            });
        Some(Picked {
            page: page + 1,
            bounds: fraction(bounds, wide, high),
            quote,
            lines: text_lines(words)
                .into_iter()
                .map(|line| fraction(line, wide, high))
                .collect(),
        })
    }

    /// A page's words as the text layer holds them, in reading order.
    pub fn text(&self, page: usize) -> String {
        self.words(page)
            .iter()
            .map(|word| word.text.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Whether a page's text has been read: an empty page that's been read is a scan, one
    /// that hasn't is only not read yet.
    pub fn text_ready(&self, page: usize) -> bool {
        self.text_read.get(page).copied().unwrap_or(false)
    }

    /// The document's anchors, with those the text layer can no longer place marked
    /// uncertain. A passage whose words are gone is kept and flagged, never dropped.
    pub fn set_anchors(&mut self, anchors: Vec<Anchor>) {
        self.anchors = anchors;
        self.settle();
    }

    pub fn anchors(&self) -> &[Anchor] {
        &self.anchors
    }

    /// The anchor a comment was made with, if it has one.
    pub fn anchor_for_thread(&self, id: u32) -> Option<Anchor> {
        self.anchors
            .iter()
            .find(|anchor| anchor.thread == Some(id))
            .cloned()
    }

    fn settle(&mut self) {
        if self.anchors.is_empty() {
            return;
        }
        let pages = (0..self.page_count())
            .map(|page| self.text_ready(page).then(|| self.text(page)))
            .collect::<Vec<_>>();
        self.anchors = pdf::placed(&self.anchors, &pages);
    }

    /// Moves the pages so an anchor's place stands in view, once its page has rendered, and
    /// rings it.
    pub fn show_anchor(&mut self, anchor: &Anchor) {
        self.lit = Some(anchor.id.clone());
        self.page = anchor.page.saturating_sub(1);
        self.text_top = 0;
        self.pending = Some((
            anchor.page.saturating_sub(1),
            anchor.bounds[1].clamp(0.0, 1.0),
            false,
        ));
        self.reveal();
    }

    /// The buttons by what's picked on a page, lifted from their row's top toward it.
    pub fn pick_bar(
        &self,
        picked: &Picked,
        area: Rect,
        layout: &Layout<'_>,
        labels: Labels,
    ) -> Option<Bar> {
        let page = picked.page.saturating_sub(1);
        let (x, y, width, height) = self.page_rect(page, area)?;
        let comment_wide = layout.chip_width(&labels.comment);
        let ask_wide = (labels.ask.as_ref()).map_or(0, |ask| layout.chip_width(ask));
        let width_cells = comment_wide + ask_wide;
        let top = y + picked.bounds[1].clamp(0.0, 1.0) * height;
        let foot = y + picked.bounds[3].clamp(0.0, 1.0) * height;
        let start = x + picked.bounds[0].clamp(0.0, 1.0) * width;
        let end = x + picked.bounds[2].clamp(0.0, 1.0) * width;
        let furthest = area.right().saturating_sub(width_cells + 1).max(area.x + 1);
        let clamped = |left: f32| (left.max(f32::from(area.x + 1)).floor() as u16).min(furthest);
        let low = area.y + 1;
        let high = area.bottom().saturating_sub(1).max(low);
        let row_of = |at: f32| (at.floor() as i32).clamp(i32::from(low), i32::from(high)) as u16;
        // As the app's selection buttons are placed: beside what's picked at its end, then
        // in a clear row under it, over it, or, only where nothing is clear, at the top.
        let beside = clamped(end + 1.0);
        let under = clamped(start);
        // The ring's middle, in rows: beside the words the pair centres on it, and stands in
        // a row of its own anywhere else. Lifted by no more than a third of a row, so it
        // never reaches the words under the picked line.
        let middle = (top + foot) / 2.0 + (PICK_RING.0 + PICK_RING.1) / 2.0;
        let lift = |row: u16| (f32::from(row) + 0.5 - middle).clamp(-0.3, 0.3);
        let row = row_of(foot);
        let candidates = [
            (beside, row, lift(row)),
            (under, row_of(foot + 1.0), 0.0),
            (under, row_of(top - 1.0), 0.0),
            (under, low, 0.0),
        ];
        let (left, row, lift) = candidates
            .iter()
            .copied()
            .find(|(left, row, _)| self.row_clear(page, area, *row, *left, width_cells))
            .unwrap_or((under, row_of(foot + 1.0), 0.0));
        Some(Bar::beside(
            labels,
            Rect::new(left, row, comment_wide, 1),
            Rect::new(left + comment_wide, row, ask_wide, 1),
            lift,
        ))
    }

    /// Goes to the next or previous comment's place, wrapping at the ends, and gives what it
    /// says; none where there are no comments.
    pub fn step_anchor(&mut self, forward: bool, cells: bool) -> Option<String> {
        if self.anchors.is_empty() {
            return None;
        }
        self.highlight = None;
        let mut places = self.anchors.clone();
        places.sort_by(|a, b| {
            a.page
                .cmp(&b.page)
                .then(a.bounds[1].total_cmp(&b.bounds[1]))
        });
        let lit = self
            .lit
            .clone()
            .and_then(|id| places.iter().position(|place| place.id == id));
        let index = match lit {
            Some(at) if forward => (at + 1) % places.len(),
            Some(at) => (at + places.len() - 1) % places.len(),
            None => {
                let page = if cells {
                    self.page + 1
                } else {
                    self.page_in_view()
                };
                if forward {
                    places
                        .iter()
                        .position(|place| place.page >= page)
                        .unwrap_or(0)
                } else {
                    places
                        .iter()
                        .rposition(|place| place.page <= page)
                        .unwrap_or(places.len() - 1)
                }
            }
        };
        let anchor = places[index].clone();
        self.show_anchor(&anchor);
        let first = anchor.comment.lines().next().unwrap_or("").trim();
        let said = if first.is_empty() {
            &anchor.quote
        } else {
            first
        };
        let count = self.page_count();
        Some(format!("Page {} of {count}: {said}", anchor.page))
    }

    /// A page number is one based, like a line number in the editor.
    pub fn jump_to_page(&mut self, typed: &str) {
        if let Ok(number) = typed.trim().parse::<usize>() {
            self.cancel_keys();
            self.show_page(number.clamp(1, self.page_count()));
        }
    }

    /// Keep two rows of context under the reader's one-row bar.
    pub fn move_by_view(&mut self, area: Rect, cells: bool, down: bool) {
        let rows = area.h.saturating_sub(3).max(1) as isize;
        let by = if down { rows } else { -rows };
        if cells {
            self.scroll_text(by);
        } else {
            self.pan(0., by as f32);
        }
    }

    /// Moves the pages to the top of a page, counting from one, as an older comment's page
    /// number asks.
    pub fn show_page(&mut self, page: usize) {
        self.page = page.saturating_sub(1);
        self.text_top = 0;
        self.pending = Some((page.saturating_sub(1), 0.0, true));
        self.reveal();
    }

    /// Takes a page to the place asked for as soon as it can be measured.
    pub fn reveal(&mut self) {
        let Some((page, down, from_top)) = self.pending else {
            return;
        };
        let Some(height) = self.page_height(page) else {
            return;
        };
        let above: f32 = (0..page.min(self.page_count()))
            .filter_map(|index| self.page_height(index))
            .map(|height| height + GAP)
            .sum();
        let rows = if self.rows > 0 {
            f32::from(self.rows)
        } else {
            20.0
        };
        let lead = if from_top { 0.0 } else { rows / 3.0 };
        self.top = (above + GAP + down * height - lead).max(0.0);
        self.pan(0.0, 0.0);
        self.pending = None;
    }

    /// Changes the size immediately, including pages still held at an older resolution.
    pub fn zoom(&mut self, hit: Hit) {
        let before = self.zoom;
        self.zoom = match hit {
            Hit::ZoomIn => self.zoom + ZOOM_STEP,
            Hit::ZoomOut => self.zoom - ZOOM_STEP,
            _ => 1.0,
        }
        .clamp(ZOOM_RANGE.0, ZOOM_RANGE.1);
        // The same part of the page stays in the middle of the view as it grows.
        let grown = self.zoom / before;
        let (width, content) = (f32::from(self.fit.0), self.content_width());
        let middle = if self.wide(self.fit.0) {
            (self.left + width / 2.0) / content
        } else {
            0.5
        };
        self.left = (middle * content * grown - width / 2.0).max(0.0);
        self.top *= grown;
    }

    /// Scroll to a source position given in PDF points.
    pub fn show_point(&mut self, page: usize, y: f32) {
        let above: f32 = (0..page.min(self.page_count()))
            .filter_map(|index| self.page_height(index))
            .map(|height| height + GAP)
            .sum();
        let within = match (self.page_height(page), self.sizes.get(page)) {
            (Some(height), Some((_, points))) => y / points * height,
            _ => 0.0,
        };
        self.top = (above + within - 6.0).max(0.0);
    }

    /// The page the keyboard acts on: the one showing where pages are words, else the one at
    /// the top of the view. Counting from zero.
    pub fn page_shown(&self, cells: bool) -> usize {
        if cells {
            self.page.min(self.page_count().saturating_sub(1))
        } else {
            self.page_in_view().saturating_sub(1)
        }
    }

    /// The page at the top of the view, counting from one.
    pub fn page_in_view(&self) -> usize {
        let mut y = 0.0;
        for index in 0..self.page_count() {
            let Some(height) = self.page_height(index) else {
                break;
            };
            y += height + GAP;
            if y > self.top + 1.0 {
                return index + 1;
            }
        }
        self.page_count()
    }

    /// How wide the pages stand, with room either side, in columns.
    fn content_width(&self) -> f32 {
        self.page_width(0).unwrap_or(0.0) + SIDE * 2.0
    }

    /// How tall the pages stand, with the gaps between them, in rows.
    fn content_height(&self) -> f32 {
        (0..self.page_count())
            .filter_map(|index| self.page_height(index))
            .map(|height| height + GAP)
            .sum::<f32>()
            + GAP
    }

    /// Whether the pages are wider than a view `width` columns wide, so they move sideways.
    pub fn wide(&self, width: u16) -> bool {
        self.content_width() > f32::from(width) + 0.01
    }

    /// Whether the pages are taller than a view `rows` high.
    fn tall(&self, rows: u16) -> bool {
        self.content_height() > f32::from(rows)
    }

    /// Where a page `width` columns wide starts: in the middle while the pages fit, and
    /// moved by `left` once they don't.
    fn page_x(&self, area: Rect, width: f32) -> f32 {
        let room = f32::from(area.w);
        if !self.wide(area.w) {
            return f32::from(area.x) + (room - width) / 2.0;
        }
        f32::from(area.x) + (self.content_width() - width) / 2.0 - self.left
    }

    /// Moves the pages by columns and rows, as far as they go.
    pub fn pan(&mut self, columns: f32, rows: f32) {
        let most = (self.content_width() - f32::from(self.fit.0)).max(0.0);
        self.left = (self.left + columns).clamp(0.0, most);
        self.scroll(rows);
    }

    /// Puts the pages where a drag that started at `left` and `top` has taken them.
    pub fn place(&mut self, left: f32, top: f32) {
        self.left = left;
        self.top = top;
        self.pan(0.0, 0.0);
    }

    /// Follows the pointer along a scrollbar's track, keeping the thumb's middle under it.
    pub fn follow_bar(&mut self, bar: Hit, area: Rect, x: f32, y: u16) {
        let view = Rect::new(area.x, area.y + 1, area.w, area.h.saturating_sub(1));
        if bar == Hit::Sideways {
            let along = (x - f32::from(view.x)) / f32::from(view.w.max(1));
            let content = self.content_width();
            self.left = along * content - f32::from(view.w) / 2.0;
        } else {
            let along = (f32::from(y) + 0.5 - f32::from(view.y)) / f32::from(view.h.max(1));
            self.top = along * self.content_height() - f32::from(view.h) / 2.0;
        }
        self.pan(0.0, 0.0);
    }

    /// What's at a place in the view.
    pub fn hit(&self, area: Rect, x: u16, y: u16) -> Option<Hit> {
        if y == area.y {
            let (minus, plus, fit) = buttons(area);
            // Two cells at least under each mark, as a press aims at a glyph.
            return if x <= minus && x + 1 >= minus {
                Some(Hit::ZoomOut)
            } else if x >= plus && x <= plus + 1 {
                Some(Hit::ZoomIn)
            } else if x >= fit && x < fit + 3 {
                Some(Hit::Fit)
            } else {
                None
            };
        }
        // The scrollbars stand over the pages' edges, as the editor's do over its text.
        if self.wide(area.w) && y + 1 == area.bottom() {
            return Some(Hit::Sideways);
        }
        if self.tall(area.h.saturating_sub(1)) && x + 1 == area.right() && y > area.y {
            return Some(Hit::Upright);
        }
        let mut top = area.y as f32 + 1.0 + GAP - self.top;
        for index in 0..self.page_count() {
            let Some(height) = self.page_height(index) else {
                break;
            };
            let Some(width) = self.page_width(index) else {
                break;
            };
            if (y as f32) >= top && (y as f32) < top + height {
                let left = self.page_x(area, width);
                let (points_x, points_y) = self.sizes.get(index).copied()?;
                // From the middle of the cell clicked, not its top left: the top of a row is
                // already most of a line of text above where the pointer was.
                let across = (x as f32 + 0.5 - left).max(0.0) / width * points_x;
                let down = (y as f32 + 0.5 - top) / height * points_y;
                return Some(Hit::Page(index, across, down));
            }
            top += height + GAP;
        }
        None
    }

    /// Scrolls down the pages, until the last one's bottom is in view. Pages that fit don't
    /// move at all.
    pub fn scroll(&mut self, rows: f32) {
        let most = if self.rows > 0 {
            self.content_height() - f32::from(self.rows)
        } else {
            self.content_height() - 4.0
        };
        self.top = (self.top + rows).clamp(0.0, most.max(0.0));
    }

    pub fn draw(&self, grid: &mut Grid, area: Rect, cell_tier: bool, theme: &Theme) {
        grid.fill(area, theme.sidebar);
        let quiet = Style {
            fg: theme.gutter.fg,
            ..theme.sidebar
        };
        let left = area.x + 2;
        if let Some(error) = &self.error {
            let said = format!("This {} can't be shown.", self.noun());
            grid.label(left, area.y + 1, &said, theme.sidebar, area.right());
            grid.label(left, area.y + 2, error, quiet, area.right());
            return;
        }
        if cell_tier {
            if self.is_image() {
                let name = &self.name;
                grid.label(
                    left,
                    area.y + 1,
                    "Image ready:",
                    theme.sidebar,
                    area.right(),
                );
                grid.label(left, area.y + 2, name, quiet, area.right());
                if let Some((w, h)) = self.sizes.first() {
                    let dimensions = format!("{w} x {h} pixels");
                    grid.label(left, area.y + 3, &dimensions, quiet, area.right());
                }
                use crate::support::{Client, Feature, Support};
                if let Support::Unavailable(note) = Feature::Pictures.support(Client::Cell) {
                    grid.label(left, area.y + 4, note, quiet, area.right());
                }
                return;
            }
            if self.words.is_empty() && self.sizes.is_empty() {
                grid.label(left, area.y + 1, "Reading the PDF…", quiet, area.right());
                return;
            }
            // Pages as words: a bar with the page, the comment a place was opened on when
            // there is one, and the page's words wrapped to the pane.
            let bar = Rect::new(area.x, area.y, area.w, 1);
            grid.fill(bar, theme.tab);
            let quiet_bar = Style {
                fg: theme.status.fg,
                ..theme.tab
            };
            let page = self.page.min(self.page_count().saturating_sub(1));
            let mut count = format!("Page {} of {}", page + 1, self.page_count());
            if area.w >= count.len() as u16 + 20 {
                count.push_str(" · Text preview");
            }
            grid.label_at(
                area.x as f32 + 1.5,
                left,
                area.y,
                &count,
                quiet_bar,
                area.right(),
                100,
            );
            let mut y = area.y + 1;
            if let Some(note) = self.notes.get(&page) {
                grid.label(left, y, note, quiet, area.right());
                y += 1;
                if self.words(page).is_empty() || y >= area.bottom() {
                    return;
                }
            }
            if let Some(anchor) = self.lit_anchor().filter(|anchor| anchor.page == page + 1) {
                let said = anchor
                    .comment
                    .lines()
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let said = if said.is_empty() {
                    format!("▸ the place on p. {}", anchor.page)
                } else {
                    format!("▸ {said}")
                };
                grid.label(left, y, &said, theme.text, area.right());
                y += 1;
            }
            if self.region_keys {
                if let Some((_, a, b, c, d)) = self.marking.filter(|(p, ..)| *p == page)
                    && let Some((wide, high)) = self.sizes.get(page).copied()
                {
                    let said = format!(
                        "◆ Marking a region: {:.0}% × {:.0}% · arrows move, Shift+arrows resize, Enter marks it, Esc cancels",
                        (c - a) / wide.max(1.0) * 100.0,
                        (d - b) / high.max(1.0) * 100.0
                    );
                    let marked = Style {
                        fg: theme.attention,
                        ..theme.text
                    };
                    grid.label(left, y, &said, marked, area.right());
                    y += 1;
                }
            } else if let Some(high) = self.highlight.as_ref().filter(|high| high.page == page + 1)
            {
                let words = if high.quote.chars().count() > 60 {
                    let cut: String = high.quote.chars().take(60).collect();
                    format!("{cut}…")
                } else {
                    high.quote.clone()
                };
                let said = if self.read_only {
                    if self.caret.is_some() && self.caret_anchor.is_none() {
                        format!("◆ {words} · Shift+arrows select, Esc leaves")
                    } else {
                        format!("◆ Selected: {words} · Copy")
                    }
                } else if high.quote.is_empty() {
                    format!(
                        "◆ A region on page {} · Alt+C comments · Alt+A asks",
                        high.page
                    )
                } else if self.caret.is_some() && self.caret_anchor.is_none() {
                    format!("◆ {words} · Shift+arrows select, Alt+R marks a region, Esc leaves")
                } else {
                    format!("◆ Selected: {words} · Alt+C comments · Alt+A asks")
                };
                let marked = Style {
                    fg: theme.attention,
                    ..theme.text
                };
                grid.label(left, y, &said, marked, area.right());
                y += 1;
            }
            let width = area.w.saturating_sub(4) as usize;
            let rows = self.page_rows(page, width);
            if rows.is_empty() {
                let said = if self.text_ready(page) {
                    "This page has no text layer."
                } else {
                    "Reading the page…"
                };
                grid.label(left, y, said, quiet, area.right());
                return;
            }
            let top = self.text_top.min(rows.len().saturating_sub(1));
            let tall = area.bottom().saturating_sub(y) as usize;
            for line in rows.iter().skip(top).take(tall) {
                grid.label(left, y, line, theme.text, area.right());
                y += 1;
            }
            return;
        }
        if self.pages.is_empty() {
            let said = format!("Reading the {}…", self.noun());
            grid.label(left, area.y + 1, &said, quiet, area.right());
            return;
        }
        let bar = Rect::new(area.x, area.y, area.w, 1);
        grid.fill(bar, theme.tab);
        let (minus, plus, fit) = buttons(area);
        let quiet_bar = Style {
            fg: theme.status.fg,
            ..theme.tab
        };
        // An image has no pages to count, so the bar names it instead; a PDF names itself
        // first, so a reviewer knows which document is in front.
        let count = if self.is_image() {
            self.name.clone()
        } else {
            format!(
                "{} · Page {} of {}",
                self.name,
                self.page_in_view(),
                self.page_count()
            )
        };
        // Under the tab's own name, which starts half a cell in.
        let under_tab = area.x as f32 + 1.5;
        let end = minus.saturating_sub(1);
        grid.label_at(under_tab, left, area.y, &count, quiet_bar, end, 100);
        // The marks as quiet buttons, each two cells wide; Fit is filled while the pages
        // are fitted, which is the state it names.
        let chip =
            |x: u16, wide: f32| Bounds::cells(f32::from(x) - 0.5, area.y as f32 + 0.12, wide, 0.76);
        for x in [minus, plus] {
            grid.panel(
                chip(x, 2.0),
                30,
                Some(theme.tab_active.bg),
                Some(theme.border),
            );
        }
        let fitting = (self.zoom - 1.0).abs() < 0.001;
        let (fit_fill, fit_edge) = if fitting {
            (theme.tint, theme.accent)
        } else {
            (theme.tab_active.bg, theme.border)
        };
        grid.panel(chip(fit, 3.5), 30, Some(fit_fill), Some(fit_edge));
        grid.label(minus, area.y, "−", quiet_bar, minus + 2);
        // While fit is on, the chip alone says Fit, filled and edged in the accent: a chip
        // with its word hidden read as a blank button (the third look's a3-pdf-picked).
        let size = if fitting {
            String::new()
        } else {
            format!("{:.0}%", self.zoom * 100.0)
        };
        grid.label(minus + 2, area.y, &size, quiet_bar, plus);
        grid.label(plus, area.y, "+", quiet_bar, plus + 1);
        // The chip's panel is the fill. Its word keeps the bar's own ground: a cell's
        // ground is the whole row's height, so filling it ran past the rounded chip above
        // and below. While fit is on, the word is in the accent, which the cell tier
        // shows too, where no panel is drawn.
        let fit_style = if fitting {
            Style {
                fg: theme.accent,
                ..quiet_bar
            }
        } else {
            quiet_bar
        };
        // Its word in the middle of the chip, which starts half a cell before it: the cells
        // hold the letters for the cell tier, and the pixel tiers paint them centred.
        grid.put_str(
            fit,
            area.y,
            "Fit",
            Style {
                painted: true,
                ..fit_style
            },
            area.right(),
        );
        grid.button_label(
            f32::from(fit) + 1.25,
            f32::from(area.y),
            "Fit",
            fit_style.fg,
            100,
        );
        let area = Rect::new(area.x, area.y + 1, area.w, area.h.saturating_sub(1));
        // Pages scroll under the bar's own margin, not up against its text, and keep
        // `SIDE_AIR` from the sheet's lines: zoomed past them, a picture ran to the line on
        // its right and stood 8 px from the one on its left (91). The sheet's left line is
        // half a column before its first, and its right one at its end.
        let side = match self.fit.1 {
            (wide, _) if wide > 0 => SIDE_AIR / wide as f32,
            _ => 0.0,
        };
        let (from, to) = (
            area.x as f32 + (side - 0.5).max(0.0),
            area.right() as f32 - side,
        );
        let clip = Bounds::cells(from, area.y as f32 + GAP, to - from, area.h as f32 - GAP);
        // The sheet's own edges reach the pane's, while what's painted on it keeps its air.
        let edges = (
            from,
            f32::from(area.y),
            f32::from(area.right()),
            f32::from(area.bottom()),
        );
        let mut y = area.y as f32 + GAP - self.top;
        for index in 0..self.page_count() {
            let Some(height) = self.page_height(index) else {
                break;
            };
            let Some(width) = self.page_width(index) else {
                break;
            };
            let x = self.page_x(area, width);
            if let Some((bitmap, _, _)) = self.pages.get(index).and_then(Option::as_ref)
                && y + height > area.y as f32
                && y < area.bottom() as f32
            {
                let bounds = Bounds::cells(x, y, width, height);
                grid.paint.push(Paint::Image {
                    bounds,
                    clip,
                    bitmap: bitmap.clone(),
                    color: theme.text.fg,
                });
                draw_edge(grid, (x, y, width, height), edges, theme);
            } else if self.read_only
                && (!self.image || self.notes.contains_key(&index))
                && y + height > f32::from(area.y)
                && y < f32::from(area.bottom())
            {
                // A slow link leaves the paper in place beneath its bar.
                let left = x.max(from);
                let top = y.max(area.y as f32 + GAP);
                let right = (x + width).min(to);
                let bottom = (y + height).min(area.bottom() as f32);
                if left < right && top < bottom {
                    if let Some(note) = self.notes.get(&index) {
                        let text_left = left.ceil() as u16 + 1;
                        let text_right = (right.floor() as u16).saturating_sub(1);
                        let text_top = top.ceil() as u16;
                        let text_bottom = bottom.floor() as u16;
                        if text_top < text_bottom && text_left < text_right {
                            let width = (text_right - text_left) as usize;
                            let skip = (top - y).floor().max(0.) as usize;
                            for (line, row) in std::iter::once(note.as_str())
                                .chain(self.page_rows(index, width).iter().map(String::as_str))
                                .enumerate()
                                .skip(skip)
                                .zip(text_top..text_bottom)
                            {
                                let (i, words) = line;
                                grid.label(
                                    text_left,
                                    row,
                                    words,
                                    if i == 0 { quiet } else { theme.text },
                                    text_right,
                                );
                            }
                        }
                    } else {
                        grid.panel(
                            Bounds::cells(left, top, right - left, bottom - top),
                            0,
                            Some(cellix_render::Rgb(255, 255, 255)),
                            None,
                        );
                    }
                    draw_edge(grid, (x, y, width, height), edges, theme);
                }
            }
            // The picked words ringed as a selection, on any page, drawn or not. A ring of
            // the line's box rather than a wash over it: a page's words are pixels, and a
            // tint over them left the selected line the faintest on the page.
            if let Some(high) = self.selected().find(|high| high.page == index + 1) {
                let on_screen = |b: &[f32; 4]| {
                    [
                        x + b[0] * width - 0.15,
                        y + b[1] * height + PICK_RING.0,
                        x + b[2] * width + 0.15,
                        y + b[3] * height + PICK_RING.1,
                    ]
                };
                let unit = cellix_render::UNIT as f32;
                let clip = (
                    clip.x as f32 / unit,
                    clip.y as f32 / unit,
                    (clip.x + clip.w) as f32 / unit,
                    (clip.y + clip.h) as f32 / unit,
                );
                if high.lines.is_empty() {
                    ring_rect(grid, on_screen(&high.bounds), clip, theme.accent);
                } else {
                    let lines: Vec<[f32; 4]> = high.lines.iter().map(on_screen).collect();
                    ring_flow(grid, &lines, clip, theme.accent);
                }
            }
            self.draw_marks(grid, index, (x, y, width, height), edges, theme);
            y += height + GAP;
        }
        self.draw_thumbs(grid, area, theme);
    }

    /// The rings of the anchors on a page, and the rectangle being dragged on it: as far as
    /// the view has the page, so a ring never draws over what stands beside the view.
    fn draw_marks(
        &self,
        grid: &mut Grid,
        index: usize,
        (x, y, width, height): (f32, f32, f32, f32),
        view: (f32, f32, f32, f32),
        theme: &Theme,
    ) {
        for anchor in self.anchors.iter().filter(|a| a.page == index + 1) {
            // Air round the words' own box, so no edge crosses a letter's descenders; and a
            // comment's mark in the margin, in the same colour as the ring.
            const ACROSS: f32 = 0.4;
            // A little more under the words than over them: the ring was 14 px over the ink
            // and 6 under it, inside the 8 px air floor at the bottom.
            const OVER: f32 = 0.08;
            const UNDER: f32 = 0.24;
            let ring = [
                x + anchor.bounds[0].clamp(0.0, 1.0) * width - ACROSS,
                y + anchor.bounds[1].clamp(0.0, 1.0) * height - OVER,
                x + anchor.bounds[2].clamp(0.0, 1.0) * width + ACROSS,
                y + anchor.bounds[3].clamp(0.0, 1.0) * height + UNDER,
            ];
            let colour = if anchor.uncertain {
                theme.warning()
            } else {
                // The lit one is the accent, as its card's edge is: one colour for the
                // comment across the page, its margin mark and the pane.
                theme.accent
            };
            ring_rect(grid, ring, view, colour);
            let row = ring[1].floor();
            if row >= view.1 && row < view.3 && ring[0] - 1.4 >= view.0 {
                let style = Style {
                    fg: colour,
                    ..theme.sidebar
                };
                grid.glyph(ring[0] - 1.4, row as u16, Icon::Comment, colour, "◆", style);
            }
        }
        if let Some((page, a, b, c, d)) = self.marking
            && page == index
        {
            let (points_x, points_y) = self.sizes.get(index).copied().unwrap_or((1.0, 1.0));
            let ring = [
                x + a.min(c) / points_x.max(1.0) * width,
                y + b.min(d) / points_y.max(1.0) * height,
                x + a.max(c) / points_x.max(1.0) * width,
                y + b.max(d) / points_y.max(1.0) * height,
            ];
            ring_rect(grid, ring, view, theme.selection);
        }
    }

    /// Thin thumbs over the pages' bottom and right edges, while there's more to see.
    fn draw_thumbs(&self, grid: &mut Grid, area: Rect, theme: &Theme) {
        let (cw, ch) = self.fit.1;
        // A column is narrower than a row is tall, so the bottom thumb is thinner in rows.
        let aspect = if ch > 0 { cw as f32 / ch as f32 } else { 0.5 };
        let (x, y) = (f32::from(area.x), f32::from(area.y));
        let (w, h) = (f32::from(area.w), f32::from(area.h));
        if self.wide(area.w) {
            let content = self.content_width();
            let thick = THUMB * aspect;
            // Its track stops short of the view's corners, clear of the edges.
            let track = w - 2.0 * END_GAP;
            let long = (track * w / content).max(2.0);
            let start = x + END_GAP + self.left / content * track;
            // Clear of the status bar under it by a quarter of a row.
            let top = y + h - BOTTOM_GAP - thick;
            let bounds = Bounds::cells(start, top, long, thick);
            grid.panel(bounds, (thick * 50.0) as u8, Some(theme.scrollbar), None);
        }
        if self.tall(area.h) && area.h > 0 {
            let content = self.content_height();
            let track = h - 2.0 * END_GAP * aspect;
            let long = (track * h / content).max(1.0);
            let start = y + END_GAP * aspect + (self.top / content * track).min(track - long);
            let left = x + w - THUMB_INSET - THUMB;
            let bounds = Bounds::cells(left, start, THUMB, long);
            grid.panel(
                bounds,
                (THUMB * aspect * 50.0) as u8,
                Some(theme.scrollbar),
                None,
            );
        }
    }
}

/// A page's outline, as far as it shows: a page moved past the view's edge mustn't draw its
/// outline over what stands beside the view.
fn draw_edge(
    grid: &mut Grid,
    (x, y, w, h): (f32, f32, f32, f32),
    (left, top, right, bottom): (f32, f32, f32, f32),
    theme: &Theme,
) {
    let (x0, x1) = (x.max(left), (x + w).min(right));
    let (y0, y1) = (y.max(top), (y + h).min(bottom));
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let colour = theme.page_edge;
    if y >= top {
        grid.hairline(Bounds::cells(x0, y, x1 - x0, 0.0), colour);
    }
    if y + h <= bottom {
        grid.hairline(Bounds::cells(x0, y + h, x1 - x0, 0.0), colour);
    }
    if x >= left {
        grid.hairline(Bounds::cells(x, y0, 0.0, y1 - y0), colour);
    }
    if x + w <= right {
        grid.hairline(Bounds::cells(x + w, y0, 0.0, y1 - y0), colour);
    }
}

/// A rectangle's four edges, each only as far as the view has it.
/// The first and last word on the line `index` stands on, as places in reading order.
fn line_ends(words: &[Word], index: usize) -> (usize, usize) {
    let base = words[index].bounds[3];
    let same = |word: &Word| (word.bounds[3] - base).abs() <= 2.0;
    let mut first = index;
    while first > 0 && same(&words[first - 1]) {
        first -= 1;
    }
    let mut last = index;
    while last + 1 < words.len() && same(&words[last + 1]) {
        last += 1;
    }
    (first, last)
}

/// The word nearest `index` on the closest line above or below it, and nearest its column
/// where a line has several.
fn nearest_line(words: &[Word], index: usize, up: bool) -> Option<usize> {
    let current = &words[index];
    let middle = |word: &Word| (word.bounds[1] + word.bounds[3]) / 2.0;
    let centre_x = (current.bounds[0] + current.bounds[2]) / 2.0;
    let centre_y = middle(current);
    let mut best: Option<(f32, f32, usize)> = None;
    for (at, word) in words.iter().enumerate() {
        let y = middle(word);
        if (up && y >= centre_y - 1.0) || (!up && y <= centre_y + 1.0) {
            continue;
        }
        let x = (word.bounds[0] + word.bounds[2]) / 2.0;
        let (dy, dx) = ((y - centre_y).abs(), (x - centre_x).abs());
        let better = match best {
            None => true,
            Some((best_y, best_x, _)) => dy < best_y || (dy == best_y && dx < best_x),
        };
        if better {
            best = Some((dy, dx, at));
        }
    }
    best.map(|(_, _, at)| at)
}

fn ring_rect(
    grid: &mut Grid,
    [x0, y0, x1, y1]: [f32; 4],
    (left, top, right, bottom): (f32, f32, f32, f32),
    colour: cellix_render::Rgb,
) {
    let (xa, xb) = (x0.max(left), x1.min(right));
    let (ya, yb) = (y0.max(top), y1.min(bottom));
    if xb <= xa || yb <= ya {
        return;
    }
    if y0 >= top {
        grid.hairline(Bounds::cells(xa, y0, xb - xa, 0.0), colour);
    }
    if y1 <= bottom {
        grid.hairline(Bounds::cells(xa, y1, xb - xa, 0.0), colour);
    }
    if x0 >= left {
        grid.hairline(Bounds::cells(x0, ya, 0.0, yb - ya), colour);
    }
    if x1 <= right {
        grid.hairline(Bounds::cells(x1, ya, 0.0, yb - ya), colour);
    }
}

/// The lines a run of words in reading order stands on, each the box of its words: a word
/// starts a new line when its foot isn't its neighbour's, as `page_rows` reads them.
fn text_lines(words: &[Word]) -> Vec<[f32; 4]> {
    let mut lines: Vec<[f32; 4]> = Vec::new();
    let mut foot: Option<f32> = None;
    for word in words {
        let same = foot.is_some_and(|foot| (word.bounds[3] - foot).abs() <= 2.0);
        match lines.last_mut() {
            Some(line) if same => {
                line[0] = line[0].min(word.bounds[0]);
                line[1] = line[1].min(word.bounds[1]);
                line[2] = line[2].max(word.bounds[2]);
                line[3] = line[3].max(word.bounds[3]);
            }
            _ => lines.push(word.bounds),
        }
        foot = Some(word.bounds[3]);
    }
    lines
}

/// The shape a passage is selected in, from its lines' boxes on the screen, outlined: its
/// first line from its first word to the column's right edge, the lines between whole, and
/// its last line from the column's left edge to its last word, with no seams between the
/// lines. A passage that goes on at the top of the next column is drawn a shape a column.
fn ring_flow(
    grid: &mut Grid,
    lines: &[[f32; 4]],
    clip: (f32, f32, f32, f32),
    colour: cellix_render::Rgb,
) {
    // A line above the one before it starts the next column's part.
    let mut parts: Vec<&[[f32; 4]]> = Vec::new();
    let mut from = 0;
    for at in 1..lines.len() {
        if lines[at][1] < lines[at - 1][1] {
            parts.push(&lines[from..at]);
            from = at;
        }
    }
    if from < lines.len() {
        parts.push(&lines[from..]);
    }
    for part in parts {
        let left = part.iter().map(|l| l[0]).fold(f32::MAX, f32::min);
        let right = part.iter().map(|l| l[2]).fold(f32::MIN, f32::max);
        let last = part.len() - 1;
        let mut shape: Vec<[f32; 4]> = part
            .iter()
            .enumerate()
            .map(|(at, line)| {
                let x0 = if at == 0 { line[0] } else { left };
                let x1 = if at == last { line[2] } else { right };
                [x0, line[1], x1, line[3]]
            })
            .collect();
        // Seamless: each line meets the next halfway between them.
        for at in 1..shape.len() {
            let meet = (shape[at - 1][3] + shape[at][1]) / 2.0;
            shape[at - 1][3] = meet;
            shape[at][1] = meet;
        }
        outline(grid, &shape, clip, colour);
    }
}

/// The outline of boxes stacked edge to edge: each one's sides, and the parts of its top and
/// foot the box over or under it doesn't share.
fn outline(
    grid: &mut Grid,
    shape: &[[f32; 4]],
    (left, top, right, bottom): (f32, f32, f32, f32),
    colour: cellix_render::Rgb,
) {
    let across = |grid: &mut Grid, x0: f32, x1: f32, y: f32| {
        let (xa, xb) = (x0.max(left), x1.min(right));
        if xb > xa && y >= top && y <= bottom {
            grid.hairline(Bounds::cells(xa, y, xb - xa, 0.0), colour);
        }
    };
    let upright = |grid: &mut Grid, x: f32, y0: f32, y1: f32| {
        let (ya, yb) = (y0.max(top), y1.min(bottom));
        if yb > ya && x >= left && x <= right {
            grid.hairline(Bounds::cells(x, ya, 0.0, yb - ya), colour);
        }
    };
    // The parts of `[x0, x1]` outside `[o0, o1]`.
    let unshared = |x0: f32, x1: f32, other: Option<&[f32; 4]>| -> Vec<(f32, f32)> {
        let Some(o) = other else {
            return vec![(x0, x1)];
        };
        let mut out = Vec::new();
        if x0 < o[0] {
            out.push((x0, x1.min(o[0])));
        }
        if x1 > o[2] {
            out.push((x0.max(o[2]), x1));
        }
        out
    };
    for (at, b) in shape.iter().enumerate() {
        upright(grid, b[0], b[1], b[3]);
        upright(grid, b[2], b[1], b[3]);
        let over = at.checked_sub(1).and_then(|i| shape.get(i));
        for (x0, x1) in unshared(b[0], b[2], over) {
            across(grid, x0, x1, b[1]);
        }
        for (x0, x1) in unshared(b[0], b[2], shape.get(at + 1)) {
            across(grid, x0, x1, b[3]);
        }
    }
}

/// A box in points on a page, as fractions of it: the same place at any zoom.
fn fraction(bounds: [f32; 4], wide: f32, high: f32) -> [f32; 4] {
    [
        (bounds[0] / wide.max(1.0)).clamp(0.0, 1.0),
        (bounds[1] / high.max(1.0)).clamp(0.0, 1.0),
        (bounds[2] / wide.max(1.0)).clamp(0.0, 1.0),
        (bounds[3] / high.max(1.0)).clamp(0.0, 1.0),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use cellix_render::Pixels;

    fn paper() -> Preview {
        let mut view = Preview::new("paper.pdf".into(), false);
        view.set_sizes(vec![(600.0, 800.0); 2]);
        view.set_words(
            0,
            vec![
                Word {
                    text: "First".into(),
                    bounds: [180., 80., 240., 120.],
                },
                Word {
                    text: "page".into(),
                    bounds: [250., 80., 310., 120.],
                },
            ],
        );
        view
    }

    #[test]
    fn preview_hits_follow_the_painted_page_while_zoom_waits_for_new_pixels() {
        let theme = Theme::named(None);
        let mut view = paper();
        let area = Rect::new(4, 1, 62, 22);
        view.set_viewport(area.w, area.h - 1, (10, 20));
        view.set_bitmap(
            0,
            Bitmap {
                id: 8,
                width: 60,
                height: 80,
                kind: Pixels::Rgba,
                pixels: std::sync::Arc::new(vec![255; 60 * 80 * 4]),
            },
        );
        for columns in [60., 75.] {
            let mut grid = Grid::new(80, 26, theme.text);
            view.draw(&mut grid, area, false, &theme);
            let (left, top, width, height) = view.page_rect(0, area).unwrap();
            assert_eq!(width, columns);
            let painted = Bounds::cells(left, top, width, height);
            assert!(grid.paint.iter().any(|paint| matches!(paint,
                Paint::Image { bounds, bitmap, .. } if *bounds == painted && bitmap.id == 8
            )));
            let point = |x: f32| {
                let col = (left + x * width / 600.) as u16;
                let row = (top + height / 8.) as u16;
                let Some(Hit::Page(0, a, b)) = view.hit(area, col, row) else {
                    panic!("missed the page")
                };
                (a, b)
            };
            let (a, b) = point(210.);
            assert_eq!(view.word_at(0, a, b).unwrap().text, "First");
            assert_eq!(
                view.passage(0, (a, b), point(280.)).unwrap().quote,
                "First page"
            );
            let hit = view.hit(area, area.right() - 8, area.y).unwrap();
            assert_eq!(hit, Hit::ZoomIn);
            view.zoom(hit);
        }
    }

    #[test]
    fn preview_a_failed_sheet_shows_its_words_below_the_note_on_both_tiers() {
        let mut view = paper();
        let theme = Theme::named(None);
        let area = Rect::new(0, 0, 80, 24);
        view.read_only = true;
        view.notes.insert(0, "This page can't be drawn.".into());
        view.set_viewport(area.w, area.h - 1, (10, 20));
        for cells in [false, true] {
            let mut grid = Grid::new(area.w, area.h, theme.text);
            view.draw(&mut grid, area, cells, &theme);
            let line = |needle: &str| {
                (0..area.h)
                    .find(|row| grid.row_text(*row).contains(needle))
                    .unwrap_or_else(|| panic!("missing {needle} in {}", grid.text()))
            };
            assert!(line("First page") > line("can't be drawn."));
        }
    }

    #[test]
    fn preview_cells_distinguish_a_page_still_on_its_way_from_a_scan() {
        let mut view = paper();
        let theme = Theme::named(None);
        let read = |view: &Preview| {
            let mut grid = Grid::new(80, 20, theme.text);
            view.draw(&mut grid, Rect::new(0, 0, 80, 20), true, &theme);
            grid.text()
        };
        assert!(view.start_caret(0));
        view.caret_move(CaretMove::Right, true);
        assert!(read(&view).contains("Selected: First page"));
        view.turn(1);
        assert!(read(&view).contains("Reading the page…"));
        view.set_words(1, vec![]);
        assert!(read(&view).contains("This page has no text layer."));
    }
}
