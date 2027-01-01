//! The buttons next to selected words, on a page or in source.
use crate::{look::Look, measures};
use cellix_input::Command;
use cellix_render::{Bounds, Font, Grid, INTERFACE_SIZE, Measure, Rect, Style};

/// How the buttons by a selection on a page are drawn: lifted this far off the words they
/// stand over, and this much of a row tall.
pub const SELECTION_CHIP: (f32, f32) = (0.2, 0.96);
/// Which side of a bar what it's for is on: under it, as a selection's first line is under
/// the buttons over it, or over it, as its last is over the buttons under it; or neither, where
/// the bar stands past the rest of the block the line is in, a paragraph's other rows or a
/// label over it, which it isn't for.
#[derive(Clone, Copy)]
pub enum Serves {
    Under,
    Over,
    Between,
}

/// How far into its first column a button by a selection starts, so the gap from the one
/// beside it is a quarter of a column.
pub const CHIP_SIDE: f32 = 0.24;
/// Something drawn about a row of the screen, for what would stand beside it: from and to
/// across, in columns, and its top and foot in rows from the top of the row it was asked
/// about, which a big heading's words, a box's edge or a picture can reach past.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ink {
    pub across: (f32, f32),
    pub down: (f32, f32),
}

impl Ink {
    /// The same, measured from a row `rows` further up.
    pub fn lower(self, rows: f32) -> Self {
        Self {
            down: (self.down.0 + rows, self.down.1 + rows),
            ..self
        }
    }
}

/// How far a line of words reaches up from its middle and down from it, in the size of its
/// letters: their tallest letters' tops and their tails, with about a pixel to spare. Capitals
/// start 9 px over the middle of a line of 36, an "l" a pixel higher, and tails end 13 px under
/// it (`measures::CAPS`, `TAILS`); at 0.45 and 0.6, 11 and 15 px, a title's tails were
/// reckoned 4 px past its ink, and the buttons under it stood 9 px over the selection they're
/// for, not 12 (50-comment-glance-open). Both are taken in alike, so a bar in the middle of a
/// gap stays in the middle of its pixels.
pub const ASCENT: f32 = 0.40;
pub const DESCENT: f32 = 0.55;

pub fn reach(measure: &dyn Measure, size: u8) -> (f32, f32) {
    if measure.in_cells() {
        return (0.5, 0.5);
    }
    let letters = INTERFACE_SIZE * f32::from(size) / 100.0 / measure.row_air().max(1.0);
    (ASCENT * letters, DESCENT * letters)
}

pub fn label(keys: &[crate::keys::Shortcut], name: &str, command: Command) -> String {
    let key = keys
        .iter()
        .find(|shortcut| shortcut.command == command)
        .and_then(|shortcut| shortcut.keys.first());
    match key {
        Some(key) => format!("{name} ({key})"),
        None => name.to_string(),
    }
}

#[derive(Clone, Debug)]
pub struct Labels {
    pub comment: String,
    /// Absent when a window cannot ask. It reserves no space or hit.
    pub ask: Option<String>,
}

pub struct Rows<'a> {
    pub area: Rect,
    pub text: Rect,
    pub column: u16,
    pub start: u16,
    pub first: Option<(f32, u16)>,
    pub last: Option<(f32, u16)>,
    pub inks: &'a dyn Fn(u16) -> Vec<Ink>,
    pub label: &'a dyn Fn(u16) -> bool,
}

#[derive(Clone, Debug)]
pub struct Bar {
    labels: Labels,
    pub comment: Rect,
    pub ask: Rect,
    lift: f32,
    along: f32,
    tall: f32,
}

impl Bar {
    /// The pair beside what's picked on a PDF's page, lifted toward its ring by `lift` rows.
    pub fn beside(labels: Labels, comment: Rect, ask: Rect, lift: f32) -> Self {
        Self {
            labels,
            comment,
            ask,
            lift,
            along: 0.0,
            tall: SELECTION_CHIP.1,
        }
    }

    pub fn lift(&self) -> f32 {
        self.lift
    }

    pub fn draw(&self, grid: &mut Grid, chips: Chips<'_>) {
        let lift = (self.lift, SELECTION_CHIP.1);
        let quiet = (false, false);
        chips.draw_chip_along(
            grid,
            self.comment,
            &self.labels.comment,
            lift,
            quiet,
            self.along,
        );
        if let Some(ask) = &self.labels.ask {
            chips.draw_chip_along(grid, self.ask, ask, lift, quiet, self.along);
        }
    }

    /// The lifted part of a button takes a press too. A terminal reporting only
    /// the row gives its middle.
    pub fn hit(&self, x: u16, fine_y: f32) -> Option<Command> {
        let (comment, ask, lift, tall) = (self.comment, self.ask, self.lift, self.tall);
        let middle = f32::from(comment.y) + 0.5 - lift;
        let only_row = fine_y.fract() == 0.5 && fine_y.floor() == f32::from(comment.y);
        if (fine_y - middle).abs() > tall / 2.0 && !only_row {
            return None;
        }
        let across = |chip: Rect| x >= chip.x && x < chip.right();
        across(comment)
            .then_some(Command::AddComment)
            .or_else(|| across(ask).then_some(Command::AskAgent))
    }
}

pub struct Chips<'a> {
    pub look: Look<'a>,
    pub hover: Option<(u16, u16)>,
}

/// How far Reject and Accept lean toward the suggestion they're for, where a row has air to
/// spare: a little nearer it than the line on their other side.
const CHANGE_CHIP_LEAN: f32 = 0.08;

/// Reject and Accept by a suggestion on a page, as Review's stand on a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChangeChips {
    pub reject: Rect,
    pub accept: Rect,
    /// The first and the last row the suggestion is on.
    pub rows: (u16, u16),
}

impl ChangeChips {
    /// Whether a press at a cell accepts. None beside them.
    pub fn hit(&self, x: u16, y: u16) -> Option<bool> {
        let accept = self.accept.contains(x, y);
        (accept || self.reject.contains(x, y)).then_some(accept)
    }

    /// Whether a row is one of theirs, or between them and the suggestion's.
    pub fn between(&self, y: u16) -> bool {
        y >= self.reject.y.min(self.rows.0) && y <= self.reject.y.max(self.rows.1)
    }

    pub fn draw(&self, grid: &mut Grid, chips: Chips<'_>) {
        let toward = if crate::measures::roomy(chips.look.measure) {
            CHANGE_CHIP_LEAN
        } else {
            0.0
        };
        let over = self.reject.y < self.rows.0;
        let lift = (if over { -toward } else { toward }, SELECTION_CHIP.1);
        chips.draw_chip_along(grid, self.reject, "Reject", lift, (false, false), 0.0);
        chips.draw_chip_along(grid, self.accept, "Accept", lift, (true, false), 0.0);
    }
}

impl Layout<'_> {
    /// Over a suggestion's first row from where it starts, or under its last when the first is
    /// the top of the page or out of view. `first` and `last` are where it starts and ends, and
    /// `end` the column the page's words end at, which they keep within.
    pub fn change_chips(
        &self,
        area: Rect,
        [first, last]: [Option<(f32, u16)>; 2],
        end: u16,
    ) -> Option<ChangeChips> {
        let last = last.or(first);
        let rows = (
            first.map_or(area.y, |(_, y)| y),
            last.map_or(area.bottom().saturating_sub(1), |(_, y)| y),
        );
        let (x, y) = match first {
            Some((x, y)) if y > area.y => (x, y - 1),
            _ => {
                let (_, y) = last?;
                let x = first.map_or(f32::from(area.x), |(x, _)| x);
                (x, (y + 1).min(area.bottom().saturating_sub(1)))
            }
        };
        let (reject, accept) = (self.chip_width("Reject"), self.chip_width("Accept"));
        let x = (x as u16)
            .min(end.saturating_sub(reject + accept))
            .max(area.x);
        Some(ChangeChips {
            reject: Rect::new(x, y, reject, 1),
            accept: Rect::new(x + reject, y, accept, 1),
            rows,
        })
    }
}

impl Chips<'_> {
    /// The same, painted `along` columns from where its cells put it.
    pub fn draw_chip_along(
        &self,
        grid: &mut Grid,
        chip: Rect,
        name: &str,
        (lift, height): (f32, f32),
        (main, floating): (bool, bool),
        along: f32,
    ) {
        const SIDE: f32 = CHIP_SIDE;
        let theme = self.look.theme;
        let on_it = self.hover.is_some_and(|h| chip.contains(h.0, h.1));
        let words = if main {
            theme.button_text
        } else {
            theme.text.fg
        };
        // Painted, the cells under the label keep the ground they had, so a chip shorter
        // than its row doesn't show a strip of its colour above or below it.
        let inside = chip.x + 1 < grid.width() && chip.y < grid.height();
        let ground = if inside {
            grid.cell(chip.x + 1, chip.y).style.bg
        } else {
            theme.popup
        };
        let rest = if main { theme.button } else { theme.popup };
        let fill = match (on_it, main) {
            (false, _) => rest,
            (true, true) => theme.quiet_button(theme.button),
            (true, false) => theme.popup_hover,
        };
        let style = Style {
            fg: words,
            bold: self.look.measure.in_cells() && on_it,
            painted: !self.look.measure.in_cells(),
            bg: if self.look.measure.in_cells() {
                fill
            } else {
                ground
            },
            ..theme.bar
        };
        if self.look.measure.in_cells() {
            grid.fill(chip, style);
        } else {
            let edge = if main { fill } else { theme.popup_border };
            let bounds = Bounds::cells(
                chip.x as f32 + SIDE + along,
                chip.y as f32 + (1.0 - height) / 2.0 - lift,
                chip.w as f32 - SIDE * 2.0,
                height,
            );
            if floating {
                grid.popup(bounds, 20, fill, edge);
            } else {
                grid.panel(bounds, 20, Some(fill), Some(edge));
            }
            let font = Font::default();
            let width = self.look.measure.width(name, font);
            let x = chip.x as f32 + (chip.w as f32 - width) / 2.0 + along;
            // Its ink in the chip's middle, as a button's words are, so the tail of "Agent"
            // keeps off its edge and "Comment" doesn't stand high: at 0.04 of a row over the
            // middle its capitals were 9 px under the chip's top and its baseline 12 over its
            // foot.
            let top = chip.y as f32 - lift;
            let painted = grid.painted_so_far();
            grid.text_run((x, top), chip.right() as f32, name, (words, false), font);
            grid.centre_span_since(painted);
        }
        grid.put_str(chip.x + 1, chip.y, name, style, chip.right());
    }
}

pub struct Layout<'a>(pub &'a dyn Measure);

/// The columns of the two buttons by selected output, which name no keys: a key there is the
/// program's.
const OUTPUT_COMMENT: u16 = 10;
const OUTPUT_ASK: u16 = 6;

impl Layout<'_> {
    /// The columns a button by a selection takes for its words: a column either side where
    /// every letter is a cell, and the room every button has where they're measured.
    pub fn chip_width(&self, label: &str) -> u16 {
        if self.0.in_cells() {
            return label.chars().count() as u16 + 2;
        }
        let wide = self.0.width(label, Font::default()) + measures::BUTTON_ROOM * 2.0;
        // Its letters' room, and the column its edge takes, at the least, so no chip drops
        // its last letter from the screen's text; the paint itself has the whole label.
        (wide.ceil() as u16).max(label.chars().count() as u16 + 1)
    }

    /// The bar's height on these rows and the air it keeps, in rows and columns: `LINE_AIR`
    /// where there are pixels, none on cells, where a row is the least anything moves.
    pub fn bar_room(&self) -> (f32, (f32, f32)) {
        let Some((wide, row)) = self.0.cell_pixels().filter(|_| !self.0.in_cells()) else {
            return (1.0, (0.0, 0.0));
        };
        let (wide, row) = (wide.max(1) as f32, row.max(1) as f32);
        let line = row / self.0.row_air().max(1.0);
        let (_, tall) = cellix_render::stood(0, cellix_render::units(SELECTION_CHIP.1), row, line);
        let air = measures::LINE_AIR;
        (tall / row, (air / wide, air / row))
    }

    /// `SELECTION_BAR_AIR` in rows, where there are pixels; none on cells.
    pub fn bar_air(&self) -> f32 {
        (self.0.cell_pixels())
            .filter(|_| !self.0.in_cells())
            .map_or(0.0, |(_, row)| {
                measures::SELECTION_BAR_AIR / row.max(1) as f32
            })
    }

    /// Where a bar across `span` (columns) stands in its row, given what's drawn about that
    /// row (`inks`, measured from its top): its top, in rows from the row's top, keeping
    /// `LINE_AIR` from every word, line and selection it would stand over or under. None where
    /// something is in its way. A bar for what `serves` it, on one side, stands
    /// `SELECTION_BAR_AIR` from that, or in the middle of the gap where that would leave less
    /// than `LINE_AIR` on the other side, reaching into the row by its own if it must
    /// (`Bar::hit` takes a click where it's painted). Any other stands as near its
    /// row's middle as the air allows, leaning no further from it than `SELECTION_CHIP.0`.
    pub fn bar_top(&self, inks: &[Ink], span: (f32, f32), serves: Option<Serves>) -> Option<f32> {
        let (tall, (air_x, air_y)) = self.bar_room();
        let middle = (1.0 - tall) / 2.0;
        let (lean, near) = (SELECTION_CHIP.0, |ink: &&Ink| {
            ink.across.0 < span.1 + air_x && ink.across.1 > span.0 - air_x
        });
        // The nearest ink over the bar's place and under it.
        let far = 1.0 + lean + air_y;
        let (mut above, mut below) = (middle - far, middle + far + tall);
        for ink in inks.iter().filter(near) {
            // Something across the row's middle is in the bar's way.
            if ink.down.0 < 0.5 && ink.down.1 > 0.5 {
                return None;
            }
            if ink.down.1 <= 0.5 {
                above = above.max(ink.down.1);
            } else {
                below = below.min(ink.down.0);
            }
        }
        let (over, under) = (above + air_y, below - air_y - tall);
        if over > under + 0.001 {
            return None;
        }
        let top = match serves.filter(|_| air_y > 0.0) {
            None => ((over + under) / 2.0).clamp(middle - lean, middle + lean),
            Some(side) => {
                // `SELECTION_BAR_AIR` from what it serves wherever that keeps `LINE_AIR` from
                // what's on its other side; only where it doesn't, in the gap's middle. In the
                // middle of any gap too small for 12 px both sides, it stood 9 px over its
                // selection with 13 under a heading (50-comment-glance-open).
                let centred = (above + below - tall) / 2.0;
                let air = self.bar_air();
                let wanted = match side {
                    Serves::Under if below - air - tall >= over => below - air - tall,
                    Serves::Over if above + air <= under => above + air,
                    _ => centred,
                };
                // Some of it on its own row, whatever's asked.
                wanted.clamp(0.2 - tall, 0.8)
            }
        };
        Some(top.clamp(over, under.max(over)))
    }

    /// What's drawn about screen row `y` of an editor and the two rows either side of it, all
    /// measured from row `y`'s top.
    fn inks_near(&self, rows: &Rows<'_>, y: u16) -> Vec<Ink> {
        let mut all = (rows.inks)(y);
        for near in [-2i32, -1, 1, 2] {
            let Ok(row) = u16::try_from(i32::from(y) + near) else {
                continue;
            };
            let inks = (rows.inks)(row);
            all.extend(inks.into_iter().map(|ink| ink.lower(near as f32)));
        }
        // The text's own edges are lines too: the bar under the toolbar, the status bar.
        let text = rows.text;
        let edge = |at: f32| Ink {
            across: (f32::MIN, f32::MAX),
            down: (at, at),
        };
        all.push(edge(f32::from(text.y) - f32::from(y)));
        all.push(edge(f32::from(text.bottom()) - f32::from(y)));
        all
    }

    /// Where the buttons by a selection on a page or in code stand, and how far they're lifted
    /// in their row: one rule, as the final review of 0.11.0 asked (s1-*, 73, 108). They stand
    /// in a row of their own over the first selected line, clear by `LINE_AIR` of words, lines
    /// and the selection; over a block, a table or front matter or the paragraph the line is
    /// in, that's above it. With no such row over it in view, its start scrolled out of view
    /// or nothing but blocks over it, the same under the last selected line; failing both,
    /// beside the end of that line, and then over it. Until then they stood on the row over
    /// the first line whatever was there, lifted toward words over it, or under the last when
    /// the first was out of view, on a table's lines or over their own selection. Where a label
    /// of something else stands over the first line, a paper's "Abstract", they stand right
    /// under the last line, or beside its end, before anywhere past what's in the way.
    pub fn place(&self, labels: Labels, rows: Rows<'_>) -> Option<Bar> {
        let comment = self.chip_width(&labels.comment);
        let ask = labels.ask.as_ref().map_or(0, |name| self.chip_width(name));
        let width = comment + ask;
        let Rows {
            area,
            column,
            text,
            first,
            last,
            start,
            ..
        } = rows;
        let place = |x: f32| (x as u16).min(column.saturating_sub(width)).max(area.x);
        // Their left edge at the selection's start, or the text column's with that out of
        // view: at the caret's column they stood 123 px into the text (s1-page-drag-scroll).
        // Painted from there, not from its cell, where they stood 4 to 9 px off it.
        let wanted = first.map_or(f32::from(start), |(x, _)| x);
        let left = place(wanted);
        let along = if left == wanted as u16 {
            wanted - f32::from(left) - CHIP_SIDE
        } else {
            0.0
        };
        let fits = |x: u16, y: u16, serves: Option<Serves>| {
            let span = (f32::from(x), f32::from(x + width));
            Some((x, y, self.bar_top(&self.inks_near(&rows, y), span, serves)?))
        };
        // Past the rest of the block the line is in to the gap after it, and no further:
        // past that gap, what stands there is something else (s1-page-shift-select-scrolled
        // had them under the table after the selection's paragraph, 11 px over the next).
        let span = (f32::from(left), f32::from(left + width));
        let words_across = |row: u16| {
            ((rows.inks)(row).iter()).any(|ink| {
                ink.down.0 < 0.5
                    && ink.down.1 > 0.5
                    && ink.across.0 < span.1
                    && ink.across.1 > span.0
            })
        };
        // Past the rest of the block, they're for neither what's over them nor what's under,
        // and stand in the middle of the gap: 12 px over what's past it, they read as its own.
        // Next to it, `strict`, they stand in a gap right by its line or not at all.
        let in_the_gap = |rows: &mut dyn Iterator<Item = u16>, serves: Serves, strict: bool| {
            let (mut gap, mut past) = (false, false);
            for row in rows {
                if words_across(row) {
                    if gap || strict {
                        return None;
                    }
                    past = true;
                    continue;
                }
                gap = true;
                let serves = if past { Serves::Between } else { serves };
                if let Some(found) = fits(left, row, Some(serves)) {
                    return Some(found);
                }
            }
            None
        };
        let over = || {
            let (_, y) = first?;
            in_the_gap(&mut (text.y..y).rev(), Serves::Under, false)
        };
        let under = || {
            let (_, y) = last?;
            in_the_gap(&mut (y + 1..text.bottom()), Serves::Over, false)
        };
        let right_under = || {
            let (_, y) = last?;
            in_the_gap(&mut (y + 1..text.bottom()), Serves::Over, true)
        };
        // Words of something else between the first line and the gap over it, a paper's
        // "Abstract" over its first line: there they read as that's, 54 px from what they're
        // for (0.12.0's release review, finding 10, s1-paper-shift-select).
        let something_else_over = || {
            let Some((_, y)) = first else {
                return false;
            };
            ((text.y..y).rev())
                .take_while(|row| words_across(*row))
                .any(|row| (rows.label)(row))
        };
        // After the end of the last line's words, or of the block it's in.
        let beside = || {
            let (x, y) = last?;
            let (_, (air, _)) = self.bar_room();
            let inks = (rows.inks)(y);
            let across = inks
                .iter()
                .filter(|ink| ink.down.0 < 1.0 && ink.down.1 > 0.0);
            let end = across.map(|ink| ink.across.1).fold(x, f32::max);
            let x = (end + air).ceil() as u16 + 1;
            (x + width <= column).then(|| fits(x, y, None)).flatten()
        };
        // With the first line out of view and no room by the last, over the last, which
        // keeps them by what's selected.
        let over_last = || {
            let (_, y) = last?;
            in_the_gap(&mut (text.y..y).rev(), Serves::Under, false)
        };
        let (tall, _) = self.bar_room();
        let lift = |top: f32| (1.0 - tall) / 2.0 - top;
        let found = if something_else_over() {
            // Under the last line, 12 px from it, as on a page with the page's end under it;
            // with words right under that too, beside its end; and only then past what's in
            // the way.
            (right_under())
                .or_else(beside)
                .or_else(under)
                .or_else(over)
                .or_else(over_last)
        } else {
            over().or_else(under).or_else(beside).or_else(over_last)
        };
        let (x, y, lift) = match found {
            Some((x, y, top)) => (x, y, lift(top)),
            // Nowhere clear in view: over the first line in view, as before.
            None => {
                let (x, y) = first.or(last)?;
                (place(x), y.saturating_sub(1).max(text.y), SELECTION_CHIP.0)
            }
        };
        let along = if x == left { along } else { 0.0 };
        Some(Bar {
            labels,
            comment: Rect::new(x, y, comment, 1),
            ask: Rect::new(x + comment, y, ask, 1),
            lift,
            along,
            tall,
        })
    }
}

impl Layout<'_> {
    /// How far a line of a program's words reaches over and under its row's middle, in rows:
    /// on cells, the whole row.
    fn output_reach(&self) -> (f32, f32) {
        if self.0.in_cells() {
            return (0.5, 0.5);
        }
        let letters = cellix_render::INTERFACE_SIZE / self.0.row_air().max(1.0);
        (ASCENT * letters, DESCENT * letters)
    }

    /// The pair by what's selected of a program's output, `rows` of it on `screen`, from
    /// `from` to `to` there: over the selection's first row or under its last where the row
    /// is clear, or past the end of that row's text; failing both, after the end of the
    /// selection's own last row. Only output that leaves no such room has them over the end
    /// of the row above.
    pub fn output_bar(
        &self,
        (screen, rows): (Rect, &[String]),
        (from, to): ((u16, u16), (u16, u16)),
        asks: bool,
    ) -> Bar {
        let width = OUTPUT_COMMENT + OUTPUT_ASK;
        // Whole rows are selected to the pane's edge, and part of one row ends where it ends.
        let furthest = screen.right().saturating_sub(width + 1).max(screen.x);
        let wanted = if from.1 == to.1 {
            (screen.x + to.0 + 1)
                .saturating_sub(width)
                .clamp(screen.x, furthest)
        } else {
            furthest
        };
        // Where on a row the buttons stand clear of its text, with a cell of air before them.
        let clear = |row: u16| -> Option<u16> {
            let text: Vec<char> = rows.get(row as usize)?.chars().collect();
            let before = (wanted - screen.x).saturating_sub(1) as usize;
            let mut under = text.iter().skip(before).take(width as usize + 1);
            if under.all(|c| *c == ' ') {
                return Some(wanted);
            }
            let after = screen.x + text.len() as u16 + 1;
            (after <= furthest).then_some(after)
        };
        // What's drawn about a row of the output and the rows by it: its words, and the
        // selection, whole rows between its first and last.
        let (up, down) = self.output_reach();
        let inks_near = |row: u16| -> Vec<Ink> {
            let mut inks = Vec::new();
            for near in -2i32..=2 {
                let Ok(at) = u16::try_from(i32::from(row) + near) else {
                    continue;
                };
                let lower = |ink: Ink| ink.lower(near as f32);
                // Each word on its own, as `clear` looks between them.
                let text: Vec<char> =
                    (rows.get(usize::from(at))).map_or_else(Vec::new, |r| r.chars().collect());
                let x = f32::from(screen.x);
                let mut column = 0;
                while column < text.len() {
                    if text[column].is_whitespace() {
                        column += 1;
                        continue;
                    }
                    let end = (column..text.len())
                        .find(|c| text[*c].is_whitespace())
                        .unwrap_or(text.len());
                    inks.push(lower(Ink {
                        across: (x + column as f32, x + end as f32),
                        down: (0.5 - up, 0.5 + down),
                    }));
                    column = end;
                }
                if (from.1..=to.1).contains(&at) {
                    let start = if at == from.1 { from.0 } else { 0 };
                    let end = if at == to.1 { to.0 + 1 } else { screen.w };
                    let x = f32::from(screen.x);
                    inks.push(lower(Ink {
                        across: (x + f32::from(start), x + f32::from(end)),
                        down: (0.0, 1.0),
                    }));
                }
            }
            inks
        };
        let width_cells = f32::from(width);
        // As a page's: their foot 12 px over the selection, or their top 12 px under it, where
        // the rows by it are clear, and in the middle of a gap too small for that.
        let serves = |row: u16| match row {
            row if row < from.1 => Some(Serves::Under),
            row if row > to.1 => Some(Serves::Over),
            _ => None,
        };
        let lifted = |(x, row): (u16, u16)| {
            let span = (f32::from(x), f32::from(x) + width_cells);
            Some((x, row, self.bar_top(&inks_near(row), span, serves(row))?))
        };
        let above = from.1.checked_sub(1);
        let below = Some(to.1 + 1).filter(|row| *row < screen.h);
        let candidates: Vec<(u16, u16)> = [above, below, Some(to.1)]
            .into_iter()
            .flatten()
            .filter_map(|row| Some((clear(row)?, row)))
            .collect();
        let (tall, _) = self.bar_room();
        let (x, row, lift) = match candidates.iter().copied().find_map(lifted) {
            Some((x, row, top)) => (x, row, (1.0 - tall) / 2.0 - top),
            None => {
                let (x, row) = candidates
                    .first()
                    .copied()
                    .unwrap_or((wanted, above.or(below).unwrap_or(to.1)));
                // Over output with no room anywhere, still 12 px from the selection: in its
                // row's middle it stood 6 px over it (108-terminal-ask).
                let air = self.bar_air();
                let top = match serves(row) {
                    Some(Serves::Under) if air > 0.0 => 1.0 - air - tall,
                    Some(Serves::Over) if air > 0.0 => air,
                    _ => (1.0 - tall) / 2.0,
                };
                (x, row, (1.0 - tall) / 2.0 - top)
            }
        };
        let y = screen.y + row;
        // At the selection's end, the box's edge is the end of its cells, where the
        // selection's is, and not the chip's side inside them.
        let at_end = x == wanted && (from.1 != to.1 || wanted > screen.x);
        let along = if at_end && !self.0.in_cells() {
            CHIP_SIDE
        } else {
            0.0
        };
        Bar {
            labels: Labels {
                comment: "Comment".into(),
                ask: asks.then(|| "Ask".into()),
            },
            comment: Rect::new(x, y, OUTPUT_COMMENT, 1),
            ask: Rect::new(x + OUTPUT_COMMENT, y, OUTPUT_ASK, 1),
            lift,
            along,
            tall: SELECTION_CHIP.1,
        }
    }
}
