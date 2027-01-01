//! The Problems list: each file with what was found in it, a row to go to, and on the row
//! pointed at a button that asks the agent about it. Both routes draw this one.

use cellix_render::{Bounds, Font, Grid, Measure, Rect, Style};
pub use cellix_wire::problems::{File, Item, List};

use crate::measures;
use crate::theme::{Theme, readable};

const ASK: &str = "Ask Agent";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row<'a> {
    File(&'a str),
    /// A problem, and the file it's in.
    Item(&'a str, &'a Item),
    /// How many more there are than are listed.
    More(u32),
}

pub fn rows(list: &List) -> Vec<Row<'_>> {
    let files = list.files.iter().filter(|file| !file.items.is_empty());
    let mut rows: Vec<Row> = files
        .flat_map(|file| {
            let items = file.items.iter().map(|item| Row::Item(&file.name, item));
            std::iter::once(Row::File(&file.name)).chain(items)
        })
        .collect();
    if list.more > 0 {
        rows.push(Row::More(list.more));
    }
    rows
}

/// The furthest it scrolls in `height` rows: the last of them at the bottom.
pub fn last(list: &List, height: u16) -> usize {
    rows(list).len().saturating_sub(usize::from(height))
}

/// The list on `screen`, in the side pane `pane`.
#[derive(Clone, Copy, Debug)]
pub struct View<'a> {
    pub list: &'a List,
    pub top: usize,
    pub screen: Rect,
    pub pane: Rect,
    /// How far into its first column the pane's sheet starts.
    pub edge: f32,
    /// None where something stands over the list.
    pub hover: Option<(u16, u16)>,
}

impl<'a> View<'a> {
    /// The problem on the row at `y`, and its file.
    pub fn at(&self, y: u16) -> Option<(&'a str, &'a Item)> {
        let row = y
            .checked_sub(self.screen.y)
            .filter(|_| y < self.screen.bottom())?;
        match rows(self.list).get(self.top + usize::from(row))? {
            Row::Item(file, item) => Some((file, item)),
            Row::File(_) | Row::More(_) => None,
        }
    }

    /// The button on the row at `y`, where that's a problem.
    pub fn ask_at(&self, y: u16, measure: &dyn Measure) -> Option<Rect> {
        self.at(y)?;
        // As far from the row's end as the dot is from its start, and as wide as any
        // button with its words.
        let width = measures::button_cells(ASK, measure).chars().count() as u16;
        let left = self.screen.right().saturating_sub(width + 2);
        Some(Rect::new(left, y, width, 1))
    }

    fn pointed(&self) -> Option<u16> {
        let (_, y) = self.hover.filter(|h| self.screen.contains(h.0, h.1))?;
        Some(y)
    }

    pub fn draw(&self, grid: &mut Grid, theme: &Theme, measure: &dyn Measure) {
        let screen = self.screen;
        grid.fill(screen, theme.sidebar);
        let rows = rows(self.list);
        let quiet = Style {
            fg: theme.gutter.fg,
            ..theme.sidebar
        };
        if rows.is_empty() {
            let (x, y) = (screen.x + 2, screen.y + 1);
            grid.label(x, y, "No problems here", quiet, screen.right());
            return;
        }
        let ask = self.pointed().and_then(|y| self.ask_at(y, measure));
        let shown = rows.iter().skip(self.top).take(usize::from(screen.h));
        for (index, row) in shown.enumerate() {
            let y = screen.y + index as u16;
            let line = Rect::new(screen.x, y, screen.w, 1);
            // The message stops two columns short of the button on its row.
            let end = ask
                .filter(|chip| chip.y == y)
                .map_or(screen.right(), |chip| chip.x.saturating_sub(2));
            let pointed = self.hover.is_some_and(|h| line.contains(h.0, h.1));
            let quiet = if pointed {
                // The gutter's grey on the pointed row's wash read 4.63 to 1; the floor is
                // five, as quiet words elsewhere have.
                Style {
                    fg: readable(theme.gutter.fg, theme.row_hover, 5.0),
                    ..theme.sidebar
                }
            } else {
                quiet
            };
            if pointed {
                // From the pane's first column, where its sheet starts, to its last, and the
                // row's whole height, as a row of a list that holds a button is washed (a
                // server's row in Settings too): its button keeps 8 px and more from the
                // band's edges. Set in from the row, the band stood a pixel under Ask Agent
                // once the button went down onto the row's baseline.
                let pane = self.pane;
                let whole = Rect::new(pane.x, y, pane.right().saturating_sub(pane.x), 1);
                let band = measures::band(whole, self.edge, 0.0, measure);
                grid.panel(band, 12, Some(theme.row_hover), None);
            }
            match row {
                Row::File(name) => {
                    let bold = Style {
                        bold: true,
                        ..theme.sidebar
                    };
                    grid.label(screen.x + 1, y, name, bold, screen.right());
                }
                Row::Item(_, problem) => {
                    let colour = if problem.error {
                        theme.deleted()
                    } else {
                        theme.warning()
                    };
                    let mark = Style {
                        fg: colour,
                        ..theme.sidebar
                    };
                    // Severity by shape as well as colour: a circle with an × for an error,
                    // a triangle with a ! for a warning.
                    let glyph = if problem.error { "⊗" } else { "⚠" };
                    grid.label(screen.x + 2, y, glyph, mark, screen.x + 4);
                    // The line named as the status bar names it: a bare number read as a
                    // count beside the dot (the ui-expert, 28 November).
                    let at = format!("Ln {}  ", problem.line + 1);
                    // In pixel mode the painted severity icon fills both columns.
                    let inset = if measure.in_cells() { 4 } else { 5 };
                    let text = grid.label(screen.x + inset, y, &at, quiet, end);
                    // Cut with an ellipsis where it doesn't fit: cut at a letter, a column
                    // from the button, what was left read as a word of its own.
                    let room = f32::from(end.saturating_sub(text));
                    let said = measures::elide(&problem.message, room, measure);
                    grid.label(text, y, &said, theme.sidebar, end);
                }
                Row::More(more) => {
                    let words = format!("{more} more not shown");
                    grid.label(screen.x + 2, y, &words, quiet, screen.right());
                }
            }
        }
        if let Some(chip) = ask {
            // A quiet button on the row's wash, lighter under the pointer, as every button
            // at the end of a row is, and shorter than the wash where a row has room.
            let ground = theme.row_hover;
            let quiet = theme.quiet_button(ground);
            let on_it = self.hover.is_some_and(|h| chip.contains(h.0, h.1));
            let fill = if on_it {
                theme.quiet_button(quiet)
            } else {
                quiet
            };
            let cells = measures::button_cells(ASK, measure);
            // Painted, the cells keep the row's own ground and the chip alone is filled. Given
            // the wash's colour, the button's cells stood a whole row tall behind it, taller
            // than the wash they're on.
            let style = Style {
                fg: theme.text.fg,
                bg: if measure.in_cells() {
                    fill
                } else {
                    theme.sidebar.bg
                },
                ..theme.sidebar
            };
            // On the row's baseline as far as keeps `LINE_AIR` from the band's foot.
            let from = grid.painted_so_far();
            grid.row_button((chip.x, chip.y), &cells, ASK, fill, style);
            grid.lift_since(from, measures::row_button_foot_lift(measure));
        }
    }

    /// The full words of the problem pointed at, in a card beside the list, drawn over
    /// everything else in a window of `size` as a tip is. Its row is cut short of the button,
    /// so this is where the whole message is read; the card never covers the pointed row or
    /// its button. True when there was one, so no other tip stands over it.
    pub fn draw_tip(
        &self,
        grid: &mut Grid,
        window: (u16, u16),
        theme: &Theme,
        measure: &dyn Measure,
    ) -> bool {
        let screen = self.screen;
        let Some(y) = self.pointed() else {
            return false;
        };
        let Some((file, problem)) = self.at(y) else {
            return false;
        };
        // As wide as the message needs, not a fixed 72 cells that left 300 px of empty card
        // and covered the panel it was meant to stand beside.
        let most = 72.min(window.0.saturating_sub(4));
        let wrap = |wide: u16| {
            let room = f32::from(wide.saturating_sub(3));
            crate::threads::wrap(&problem.message, room, measure)
        };
        let first = wrap(most);
        let longest = first
            .iter()
            .map(|line| measure.width(line, Font::default()))
            .fold(0.0, f32::max);
        let cells = if measure.in_cells() {
            first.iter().map(|l| l.chars().count()).max().unwrap_or(0) as u16 + 4
        } else {
            let cell = measure.cell_pixels().map_or(1, |(cell, _)| cell.max(1)) as f32;
            (longest / cell).ceil() as u16 + 4
        };
        let wide = cells.max(18).min(most);
        // Beside the panel: over the file where the panel is on the left, and to its left
        // where it's on the right; inside only where neither has room.
        let left = if screen.right() + 2 + wide <= window.0 {
            screen.right() + 2
        } else if screen.x > wide + 1 {
            screen.x - wide - 1
        } else {
            (screen.x + 1).min(window.0.saturating_sub(wide + 1))
        };
        let body = wrap(wide);
        if body.is_empty() {
            return true;
        }
        let tall = (body.len() as u16 + 2).min(window.1);
        // Under the row where it fits, else over it: never over the pointed row.
        let mut top = y + 1;
        if top + tall > window.1 {
            top = y.saturating_sub(tall);
        }
        let area = Rect::new(left, top, wide, tall);
        let bounds = Bounds::cells(
            f32::from(area.x),
            f32::from(area.y),
            f32::from(area.w),
            f32::from(area.h),
        );
        // On cells a panel is a ground, not a cover: the words under it are cleared first,
        // or they stand between the message's.
        let said = Style {
            fg: theme.text.fg,
            bg: theme.popup,
            ..theme.sidebar
        };
        grid.fill(area, said);
        grid.popup(bounds, 22, theme.popup, theme.popup_border);
        let dim = Style {
            fg: theme.popup_dim,
            ..said
        };
        let place = format!("{file}:{}", problem.line + 1);
        grid.label(area.x + 1, area.y + 1, &place, dim, area.right());
        for (n, line) in body.iter().enumerate() {
            let y = area.y + 2 + n as u16;
            if y >= area.bottom() {
                break;
            }
            grid.label(area.x + 2, y, line, said, area.right());
        }
        true
    }
}
