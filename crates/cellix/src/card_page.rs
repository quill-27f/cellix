//! Markdown on a card, as a page shows it: an agent's answer under Ask, and a comment's or an
//! answer's words on its card. Agents answer in Markdown, and a table shown as written was rows
//! of pipes and dashes nobody could read. The words are laid out by the page's own layout
//! (`rendered::layout_with`), at the card's width and the size the card sets them at, so a
//! table's cells wrap to the card as they do to a page, and its rows, headings, lists, code,
//! quotes and links are the page's. They're painted in the page's colours, a table's box and
//! lines by the page's own drawing (`editor::draw_table_box`), on the card's ground.
//!
//! On the cell tier the rows are the page's cells: a table's columns stand between box
//! characters.

use cellix_lang::Registry;
use cellix_render::{Bounds, Grid, Icon, Measure, Paint, Rgb, Style};

use crate::rendered::{self, Extras, Glyph, Row, Tone};
use crate::theme::Theme;

use std::rc::Rc;

use cellix_components::markdown::{self, Markdown, PageRow};
pub use cellix_components::markdown::{char_spans, link_span};

thread_local! {
    /// The languages a fenced block of code is coloured by, compiled the first time one is.
    static REGISTRY: Registry = Registry::default();
}

/// Whether words hold Markdown that a page shows otherwise than as written: a heading, a list,
/// a quote, a table, a rule, a block of code, or marks for bold, italic, code, struck words or a
/// link. Words without any are laid out as a card always laid them out, broken where its rows
/// end, so a comment of plain words reads as it did.
pub fn is_markdown(text: &str) -> bool {
    let lines: Vec<&str> = text.lines().collect();
    let block = |line: &str| {
        let line = line.trim_start();
        let numbered = {
            let digits = line.bytes().take_while(u8::is_ascii_digit).count();
            digits > 0 && (line[digits..].starts_with(". ") || line[digits..].starts_with(") "))
        };
        let heading = {
            let hashes = line.bytes().take_while(|b| *b == b'#').count();
            (1..=6).contains(&hashes) && line[hashes..].starts_with(' ')
        };
        heading
            || numbered
            || ["- ", "* ", "+ ", "> ", "```", "~~~", "$$"]
                .iter()
                .any(|mark| line.starts_with(mark))
            || is_rule(line)
    };
    // A table: a row of cells over a row that rules them.
    let table = lines
        .windows(2)
        .any(|pair| pair[0].contains('|') && rendered_table_rule(pair[1]));
    let inline = ["**", "__", "`", "](", "~~", "=="]
        .iter()
        .any(|mark| text.contains(mark))
        || emphasis(text);
    table || inline || lines.iter().any(|line| block(line))
}

/// A line that's only three or more of `-`, `*` or `_`, a rule across the page.
fn is_rule(line: &str) -> bool {
    let line: String = line.chars().filter(|c| !c.is_whitespace()).collect();
    line.len() >= 3
        && ['-', '*', '_']
            .iter()
            .any(|mark| line.chars().all(|c| c == *mark))
}

/// A table's rule under its head: cells of dashes, with colons for alignment.
fn rendered_table_rule(line: &str) -> bool {
    let line = line.trim();
    let cells: Vec<&str> = line.trim_matches('|').split('|').collect();
    line.contains('-')
        && line.contains('|')
        && cells.iter().all(|cell| {
            let cell = cell.trim();
            !cell.is_empty() && cell.chars().all(|c| matches!(c, '-' | ':'))
        })
}

/// Words between single `*` or `_`, as italic: the mark against the word's first letter and
/// again against its last, and a `_` not inside a word, so snake_case isn't italic.
fn emphasis(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    for (at, mark) in chars.iter().enumerate() {
        if !matches!(mark, '*' | '_') {
            continue;
        }
        let before = at.checked_sub(1).map(|i| chars[i]);
        let after = chars.get(at + 1);
        let opens = after.is_some_and(|c| !c.is_whitespace() && c != mark)
            && before.is_none_or(|c| !c.is_alphanumeric() && c != *mark);
        if !opens {
            continue;
        }
        let close = (at + 2..chars.len()).find(|&i| {
            chars[i] == *mark
                && !chars[i - 1].is_whitespace()
                && chars
                    .get(i + 1)
                    .is_none_or(|c| !c.is_alphanumeric() && c != mark)
        });
        let line_end = (at..chars.len()).find(|&i| chars[i] == '\n');
        if close.is_some_and(|close| line_end.is_none_or(|end| close < end)) {
            return true;
        }
    }
    false
}

/// `text` laid out as a page lays out Markdown, its words `width` columns wide when set at
/// `size` percent of the interface's, without the blank rows a page has over its first words
/// and under its last. A card's answer is set smaller than its comment: it's laid out at the
/// width the smaller words take as many letters of, and drawn that much smaller.
pub fn lay_out(text: &str, width: f32, size: u8, measure: &dyn Measure) -> Vec<Row> {
    let scale = if measure.in_cells() {
        1.0
    } else {
        f32::from(size) / 100.0
    };
    let columns = ((width / scale).floor() as usize).max(1);
    let extras = Extras::default();
    let mut rows =
        REGISTRY.with(|registry| rendered::layout_with(text, columns, measure, registry, &extras));
    let blank = |row: &Row| row.glyphs.iter().all(|g| g.ch.is_whitespace()) && row.table.is_none();
    while rows.first().is_some_and(|row| blank(row) && !row.tall) {
        rows.remove(0);
    }
    while rows.last().is_some_and(blank) {
        rows.pop();
    }
    let mut rows = headings_as_lead_ins(rows, measure);
    if scale != 1.0 {
        for row in &mut rows {
            rendered::scale_row(row, scale);
        }
    }
    rows
}

/// A card's headings at its words' size, bold, with a row of air over them (none at the top of
/// the words, under the card's head) and none under: a page's sizes made an answer's heading
/// louder than the question at the card's head, and its row of air under it cut it off from
/// the words it leads into (the ui-expert's review).
fn headings_as_lead_ins(rows: Vec<Row>, measure: &dyn Measure) -> Vec<Row> {
    let blank = |row: &Row| row.glyphs.iter().all(|g| g.ch.is_whitespace()) && row.table.is_none();
    let mut out: Vec<Row> = Vec::new();
    let mut after_heading = false;
    for mut row in rows {
        if row.heading == 0 {
            if after_heading && blank(&row) {
                continue;
            }
            after_heading = false;
            out.push(row);
            continue;
        }
        // Its spacer row, under a tall one, goes with the air under it.
        if !row.stop && blank(&row) {
            continue;
        }
        for g in &mut row.glyphs {
            g.font.size = 100;
            g.font.bold = true;
        }
        let text: String = row.glyphs.iter().map(|g| g.ch).collect();
        let font = row.glyphs.first().map(|g| g.font).unwrap_or_default();
        let advances = measure.advances(&text, font);
        let mut x = row.glyphs.first().map_or(0.0, |g| g.x);
        for (g, advance) in row.glyphs.iter_mut().zip(advances.iter()) {
            g.x = x;
            g.advance = *advance;
            x += *advance;
        }
        row.tall = false;
        if out.last().is_some_and(|last| !blank(last)) {
            out.push(Row {
                glyphs: Vec::new(),
                stop: false,
                heading: 0,
                tall: false,
                table: None,
                ..row.clone()
            });
        }
        after_heading = true;
        out.push(row);
    }
    out
}

/// What a row shows, letter by letter: a letter for each of its glyphs, a table's lines
/// included, so a place in it is a glyph's.
pub fn letters(row: &Row) -> String {
    row.glyphs.iter().map(|g| g.ch).collect()
}

/// How many of a row's glyphs stand before `x`, in columns from where the row starts: up to
/// the one whose middle is past it.
pub fn glyphs_before(row: &Row, x: f32) -> usize {
    (row.glyphs.iter())
        .position(|g| x < g.x + g.advance / 2.0)
        .unwrap_or(row.glyphs.len())
}

/// Where in the words, in letters, the glyphs from `from` to `to` come from: the first that
/// has a place and just past the last. None where none of them has one, as a table's line.
pub fn source_of(row: &Row, (from, to): (usize, usize)) -> Option<(usize, usize)> {
    let taken = row.glyphs.get(from..to.min(row.glyphs.len()))?;
    let first = taken.iter().find_map(|g| g.at)?;
    let last = taken.iter().rev().find_map(|g| g.at)?;
    Some((first, last + 1))
}

/// The glyph at `x`, in columns from where the row starts, if one is there.
pub fn glyph_at(row: &Row, x: f32) -> Option<&Glyph> {
    row.glyphs.iter().find(|g| x >= g.x && x < g.x + g.advance)
}

/// How far toward the words' colour from the card's ground a table's head, its lines and
/// code's ground stand. The page's own colours are for the page's sheet: on a card a table's head
/// was a near-black bar in the dark theme and gone in the light one, and on a lit card its
/// lines were 1.1 to 1 (the ui-expert's review).
const HEAD_INK: f32 = 0.05;
const LINE_INK: f32 = 0.14;
const CODE_INK: f32 = 0.07;

/// The card's ground `amount` of the way to its words' colour.
fn inked(theme: &Theme, ground: Rgb, amount: f32) -> Rgb {
    let words = theme.text.fg;
    let channel =
        |a: u8, b: u8| (f32::from(a) * amount + f32::from(b) * (1.0 - amount)).round() as u8;
    Rgb(
        channel(words.0, ground.0),
        channel(words.1, ground.1),
        channel(words.2, ground.2),
    )
}

/// What the words of a run of rows stand on, from `tops[i]`, the row each is on (in rows):
/// code's box, a table's head, lines and box, a quote's bar and a rule, between `x` and
/// `right`, the card's columns for words. Drawn before the words, as a page draws them.
pub fn draw_blocks(
    grid: &mut Grid,
    rows: &[(&Row, f32)],
    (x, right, ground): (f32, f32, Rgb),
    (measure, theme): (&dyn Measure, &Theme),
) {
    if measure.in_cells() {
        return;
    }
    let mut index = 0;
    while index < rows.len() {
        let (row, top) = rows[index];
        let shaded = row.shaded && row.table.is_none();
        let group = |r: &Row| {
            (shaded && r.shaded && r.table.is_none()) || (row.table.is_some() && r.table.is_some())
        };
        if !group(row) {
            if row.quote {
                let bar = Bounds::cells(x + 0.1, top, 0.3, 1.0);
                let colour = row
                    .callout
                    .map(|kind| crate::editor::callout_colour(kind, theme));
                grid.panel(bar, 0, Some(colour.unwrap_or(theme.popup_border)), None);
            }
            if row.rule {
                let line = Bounds::cells(x, top + 0.5, right - x, 0.0);
                grid.hairline(line, theme.popup_border);
            }
            index += 1;
            continue;
        }
        let end = (index..rows.len())
            .find(|i| !group(rows[*i].0))
            .unwrap_or(rows.len());
        let height = (end - index) as f32;
        if shaded {
            let room = if rows[end - 1].0.thumb_room {
                rendered::THUMB_ROOM
            } else {
                0.0
            };
            let foot = top + height + rendered::BOX_UNDER + room;
            let bounds = Bounds::cells(x, top - 0.08, right - x, foot - top + 0.08);
            grid.panel(
                bounds,
                22,
                Some(inked(theme, ground, CODE_INK)),
                Some(inked(theme, ground, LINE_INK)),
            );
        } else {
            let table: Vec<Row> = rows[index..end].iter().map(|(r, _)| (*r).clone()).collect();
            let inks = (
                inked(theme, ground, HEAD_INK),
                inked(theme, ground, LINE_INK),
            );
            crate::editor::draw_table_box(grid, &table, top, (x, x, right), &[], (theme, inks));
        }
        index = end;
    }
}

/// How a row of words is drawn: where it starts and where it's cut, what it stands on and
/// the colour of its plain words, which of its glyphs are selected, and which are on a link.
pub struct Look<'a> {
    pub x: f32,
    pub y: u16,
    pub right: f32,
    pub ground: Rgb,
    pub words: Rgb,
    pub selected: Option<(usize, usize)>,
    pub linked: &'a dyn Fn(&Glyph) -> bool,
}

/// A glyph's colour, as a page's: a card's plain words in the card's colour.
fn ink(g: &Glyph, look: &Look, theme: &Theme) -> Rgb {
    if (look.linked)(g) {
        return theme.accent;
    }
    match g.tone {
        Tone::Text | Tone::Block(None) | Tone::Note => look.words,
        tone => crate::editor::tone_ink(tone, theme),
    }
}

/// Draws a row of words laid out by `lay_out` on a card: in its cells, and where there are
/// pictures, painted as a page's are, inline code on its pill and a task's box drawn. What's
/// selected stands on the selection's band, its words deepened where they wouldn't read on it.
pub fn draw_row(grid: &mut Grid, row: &Row, look: &Look, (measure, theme): (&dyn Measure, &Theme)) {
    let proportional = !measure.in_cells();
    let band = theme.selection_on(look.ground);
    let picked = |index: usize| look.selected.is_some_and(|(a, b)| index >= a && index < b);
    let cell = look.x.floor() as u16;
    let right_cell = look.right.ceil().max(0.0) as u16;
    let ground = if row.shaded && !proportional {
        theme.code_bg
    } else {
        look.ground
    };
    // Where there are pictures the cells hold the words for reading and for tests, a letter a
    // cell from where the row starts as a label's are, each going no further left than where
    // its glyph stands: letters narrower than a cell, placed where they're painted, fell on
    // each other's cells.
    let mut cursor = cell;
    for (index, g) in row.glyphs.iter().enumerate() {
        let fg = ink(g, look, theme);
        let (fg, bg) = if picked(index) && !proportional {
            (theme.on_selection(fg, band), band)
        } else {
            (fg, ground)
        };
        let style = Style {
            fg,
            bg,
            bold: g.font.bold,
            italic: g.font.italic,
            underline: g.underline || (look.linked)(g),
            painted: proportional || matches!(g.tone, Tone::Check(_)),
        };
        let placed = cell + (g.x + look.x - f32::from(cell)).max(0.0) as u16;
        let at = if proportional {
            placed.max(cursor)
        } else {
            placed
        };
        cursor = grid.put_str(at, look.y, g.ch.encode_utf8(&mut [0; 4]), style, right_cell);
    }
    if !proportional {
        return;
    }
    let y = f32::from(look.y) + if row.tall { TALL_DROP } else { 0.0 } + row.drop;
    // Runs of one look, each painted at once so kerning counts; a table's cells are apart, so a
    // run stops where the next glyph doesn't follow on.
    let mut runs: Vec<std::ops::Range<usize>> = Vec::new();
    let mut i = 0;
    while i < row.glyphs.len() {
        let g = row.glyphs[i];
        let same = |o: &Glyph, at: usize| {
            o.font == g.font
                && o.tone == g.tone
                && o.underline == g.underline
                && (look.linked)(o) == (look.linked)(&g)
                && picked(at) == picked(i)
                && g.tone != Tone::TableLine
        };
        let mut end = i + 1;
        while end < row.glyphs.len() && same(&row.glyphs[end], end) {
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
    // What the words stand on: inline code's pill, a highlighter's, and the selection's band.
    for run in &runs {
        let g = row.glyphs[run.start];
        let (x, width) = (look.x + g.x, width_of(run));
        if matches!(g.tone, Tone::Code | Tone::Source) {
            let pill = Bounds::cells(x - 0.2, y + 0.05, width + 0.4, 0.9);
            grid.panel(pill, 14, Some(inked(theme, look.ground, CODE_INK)), None);
        }
        if g.tone == Tone::Marked {
            let pill = Bounds::cells(x - 0.1, y + 0.05, width + 0.2, 0.9);
            grid.panel(pill, 8, Some(theme.highlighter()), None);
        }
    }
    if let Some((a, b)) = look.selected {
        let taken = (a.min(row.glyphs.len()))..(b.min(row.glyphs.len()));
        let shown = row.glyphs[taken]
            .iter()
            .filter(|g| g.tone != Tone::TableLine);
        let (from, to) = shown.fold((f32::MAX, f32::MIN), |(from, to), g| {
            (from.min(g.x), to.max(g.x + g.advance))
        });
        if from < to {
            let band_bounds = Bounds::cells(look.x + from, y + 0.06, to - from, 0.88);
            grid.panel(band_bounds, 0, Some(band), None);
        }
    }
    for run in &runs {
        let g = row.glyphs[run.start];
        let text: String = row.glyphs[run.clone()].iter().map(|g| g.ch).collect();
        let (x, width) = (look.x + g.x, width_of(run));
        match g.tone {
            Tone::TableLine => {}
            Tone::Check(checked) => {
                let bounds = crate::editor::check_box(x, look.y, width, measure);
                let (fill, edge) = if checked {
                    (Some(theme.accent), Some(theme.accent))
                } else {
                    (None, Some(theme.gutter.fg))
                };
                grid.panel(bounds, 22, fill, edge);
                if checked {
                    grid.paint.push(Paint::Icon {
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
                    _ => 0.0,
                };
                let fg = ink(&g, look, theme);
                let fg = if picked(run.start) {
                    theme.on_selection(fg, band)
                } else {
                    fg
                };
                let underline = g.underline || (look.linked)(&g);
                grid.text_run((x, y + shift), look.right, &text, (fg, underline), g.font);
                if matches!(g.tone, Tone::Struck | Tone::Deleted) && width > 0.0 {
                    let line = Bounds::cells(x, y + 0.5, width, 0.0);
                    grid.hairline(line, fg);
                }
            }
        }
    }
}

/// How far a tall heading's words stand down into the spacer row under it, as a page's do.
const TALL_DROP: f32 = crate::editor::TALL_DROP;

/// A row's words, as plain words: its letters without a table's lines, cells apart by a
/// space. What a glance at a card shows of the words, and a test reads.
pub fn plain_row(row: &Row) -> String {
    let mut out = String::new();
    let mut reach = 0.0;
    for g in &row.glyphs {
        if g.tone == Tone::TableLine {
            continue;
        }
        if !out.is_empty() && g.x - reach > 0.6 && !out.ends_with(' ') {
            out.push(' ');
        }
        out.push(g.ch);
        reach = g.x + g.advance;
    }
    out.trim_end().to_string()
}

/// Markdown as plain words, as wide as there's room for: each row of the page it lays out to,
/// without its marks or a table's lines. A glance at a comment shows its first rows so.
pub fn plain(text: &str, measure: &dyn Measure) -> String {
    let rows = lay_out(text, 400.0, 100, measure);
    let rows: Vec<String> = rows.iter().map(plain_row).collect();
    rows.join("\n")
}

/// The terminal's and the frame route's Markdown on a card: laid out and drawn as a page is,
/// by the functions above.
#[derive(Debug, Default, Clone, Copy)]
pub struct Pages;

impl PageRow for Row {
    fn letters(&self) -> String {
        letters(self)
    }

    fn count(&self) -> usize {
        self.glyphs.len()
    }

    fn glyphs_before(&self, x: f32) -> usize {
        glyphs_before(self, x)
    }

    fn source_of(&self, range: (usize, usize)) -> Option<(usize, usize)> {
        source_of(self, range)
    }

    fn source_at(&self, x: f32) -> Option<usize> {
        glyph_at(self, x).and_then(|g| g.at)
    }

    fn boxed(&self) -> bool {
        self.table.is_some() || self.shaded
    }

    fn line(&self) -> usize {
        self.line
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The page's row a card's row is: every row `Pages` lays out is one.
fn row_of(row: &dyn PageRow) -> Option<&Row> {
    row.as_any().downcast_ref::<Row>()
}

impl Markdown for Pages {
    fn formula(&self, words: &str, em: u32) -> Option<cellix_render::Bitmap> {
        let formula = cellix_doc::math::render(words, false, em).ok()?;
        Some(cellix_render::Bitmap {
            id: formula.id,
            width: formula.width,
            height: formula.height,
            kind: cellix_render::Pixels::Coverage,
            pixels: formula.alpha.clone(),
        })
    }

    fn is_markdown(&self, words: &str) -> bool {
        is_markdown(words)
    }

    fn lay_out(
        &self,
        words: &str,
        width: f32,
        size: u8,
        measure: &dyn Measure,
    ) -> Vec<Rc<dyn PageRow>> {
        (lay_out(words, width, size, measure).into_iter())
            .map(|row| Rc::new(row) as Rc<dyn PageRow>)
            .collect()
    }

    fn plain(&self, words: &str, measure: &dyn Measure) -> String {
        plain(words, measure)
    }

    fn draw_blocks(
        &self,
        grid: &mut Grid,
        rows: &[(&dyn PageRow, f32)],
        place: (f32, f32, Rgb),
        pair: (&dyn Measure, &Theme),
    ) {
        let rows: Vec<(&Row, f32)> = (rows.iter())
            .filter_map(|(row, top)| Some((row_of(*row)?, *top)))
            .collect();
        draw_blocks(grid, &rows, place, pair);
    }

    fn draw_row(
        &self,
        grid: &mut Grid,
        row: &dyn PageRow,
        look: &markdown::Look,
        pair: (&dyn Measure, &Theme),
    ) {
        let Some(row) = row_of(row) else {
            return;
        };
        let linked = |g: &Glyph| g.tone == Tone::Link || (look.linked)(g.at);
        let page = Look {
            x: look.x,
            y: look.y,
            right: look.right,
            ground: look.ground,
            words: look.words,
            selected: look.selected,
            linked: &linked,
        };
        draw_row(grid, row, &page, pair);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cellix_render::CellMeasure;

    /// Plain words, a name with underscores and a sum with stars stay plain; a heading, a list,
    /// a table, bold, code, a link, italic, a quote and a block of code are Markdown.
    #[test]
    fn markdown_is_told_from_plain_words() {
        for plain in [
            "Why first?",
            "Rename snake_case_name here",
            "2 * 3 * 4 is 24",
            "See https://example.com/a_b_c for more",
            "Line one\nLine two",
        ] {
            assert!(!is_markdown(plain), "{plain:?}");
        }
        for marked in [
            "## Why",
            "- one\n- two",
            "1. one\n2. two",
            "| a | b |\n|---|---|\n| 1 | 2 |",
            "It is **bold**",
            "Call `run()`",
            "[docs](https://example.com)",
            "It is *really* so",
            "> quoted",
            "```\ncode\n```",
        ] {
            assert!(is_markdown(marked), "{marked:?}");
        }
    }

    /// A press on a Markdown link's words finds the address after them; on a bare address,
    /// the address itself; elsewhere, none.
    #[test]
    fn a_links_words_find_its_address() {
        let words = "Read [the docs](https://example.com/d) or https://x.org/y now";
        let spans = vec![(16, 37), (42, 57)];
        assert_eq!(&words[16..37], "https://example.com/d");
        assert_eq!(&words[42..57], "https://x.org/y");
        let docs = words.find("docs").unwrap();
        assert_eq!(link_span(words, docs, &spans), Some((16, 37)));
        assert_eq!(link_span(words, 45, &spans), Some((42, 57)));
        assert_eq!(link_span(words, 1, &spans), None);
    }

    /// A table laid out for a card stands in columns, its rows without the source's pipes.
    #[test]
    fn a_table_is_laid_out_in_columns() {
        let rows = lay_out(
            "| a | bb |\n|---|---|\n| ccc | d |",
            30.0,
            100,
            &CellMeasure,
        );
        let shown: Vec<String> = rows.iter().map(plain_row).collect();
        assert_eq!(shown, vec!["a bb", "ccc d"], "{rows:?}");
        assert!(rows.iter().all(|row| row.table.is_some()));
    }
}
