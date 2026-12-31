//! The card over a program that stopped without finishing, or a browser that couldn't start:
//! why, and what brings it back. Frames and state windows lay it out and draw it here.

use cellix_render::{Bounds, Font, Grid, Measure, Rect, Style, on_large_button};
use cellix_wire::state::program::Stopped;

use crate::ask::Surface;
use crate::measures::BUTTON_GAP;
use crate::{dialog, measures};

/// Its rows besides its detail: an edge, the title, a gap, the buttons and an edge.
const ROWS: u16 = 5;
/// At most this many lines of detail, unless the pane has room for more.
const DETAIL_LINES: usize = 3;
const LAST: measures::DialogLast = measures::DialogLast::Words;

/// Where a card can stand.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    /// The sheet it's on, the whole side pane.
    pub sheet: Rect,
    /// The program's own part of the pane, its strip included.
    pub pane: Rect,
    /// The program's screen.
    pub screen: Rect,
}

/// A card laid out.
#[derive(Clone, Debug)]
pub struct Card {
    pub area: Rect,
    lines: Vec<String>,
    drop: f32,
    /// How far right of their cells its buttons are painted.
    nudge: f32,
    /// Each button's cells and place, and which of the offer's it is, the answer last.
    pub buttons: Vec<(String, u16, u16, usize)>,
}

fn columns(cells: &str) -> u16 {
    cells.chars().count() as u16
}

/// The buttons as (cells, x, row counting from the first, which), the answer, the first of
/// them, last: laid out from the left, onto another row where the card is too narrow for them
/// all, and each row then moved to end where the card's words do.
fn flow(area: Rect, labels: &[String], measure: &dyn Measure) -> Vec<(String, u16, u16, usize)> {
    let start = area.x + 2;
    let end = area.right().saturating_sub(2);
    let (mut x, mut row) = (start, 0);
    let mut placed: Vec<(String, u16, u16, usize)> = Vec::new();
    for (which, label) in labels.iter().enumerate().rev() {
        let cells = measures::button_cells(label, measure);
        let width = columns(&cells);
        // They end inside the card's words, two columns short of its edge.
        if x > start && x + width > end {
            (x, row) = (start, row + 1);
        }
        placed.push((cells, x, row, which));
        x += width + BUTTON_GAP;
    }
    for of in 0..=row {
        let ends = (placed.iter())
            .filter(|(_, _, r, _)| *r == of)
            .map(|(cells, x, ..)| x + columns(cells))
            .max()
            .unwrap_or(end);
        let by = end.saturating_sub(ends);
        for button in placed.iter_mut().filter(|(_, _, r, _)| *r == of) {
            button.1 += by;
        }
    }
    placed
}

impl Card {
    pub fn new(surface: &Surface<'_>, place: Place, offer: &Stopped) -> Self {
        let measure = surface.measure;
        let Place {
            sheet,
            pane,
            screen,
        } = place;
        // A column in from each side of the pane, as every card over it stands (`card_lead`).
        let (x, width) = (pane.x + 1, pane.w.saturating_sub(2));
        let room = f32::from(width.saturating_sub(4));
        let mut lines = measures::wrap_words(&offer.detail, room, &|line: &str| {
            measure.width(line, Font::default())
        });
        // A terminal cell takes more room than a proportional letter.
        // Leave the last line of the setup instructions on the card.
        lines.truncate(DETAIL_LINES.max(usize::from(screen.h.saturating_sub(ROWS + 3))));
        let mut buttons = flow(Rect::new(x, 0, width, 0), &offer.buttons, measure);
        let rows = buttons.iter().map(|b| b.2 + 1).max().unwrap_or(1);
        // Without the gap where a row has room: see `dialog::gap`.
        let fixed = ROWS - 1 + dialog::gap(measure);
        let height = (fixed + lines.len() as u16 + rows - 1).min(screen.h);
        let end = if surface.corner_cards_stand() {
            sheet.bottom()
        } else {
            screen.bottom().saturating_sub(1)
        }
        .min(screen.bottom());
        let area = Rect::new(x, end.saturating_sub(height), width, height);
        let first = area.bottom().saturating_sub(1 + rows);
        for button in &mut buttons {
            button.2 += first;
        }
        Self {
            area,
            lines,
            drop: surface.card_drop(sheet, area, LAST),
            nudge: surface.card_button_nudge(),
            buttons,
        }
    }

    /// The button painted at `at`, in columns and rows with their fractions.
    pub fn at(&self, at: (f32, f32)) -> Option<usize> {
        let at = (at.0 - self.nudge, at.1 - self.drop);
        (self.buttons.iter())
            .find(|(cells, x, y, _)| on_large_button((*x, *y), columns(cells), at))
            .map(|button| button.3)
    }

    pub fn draw(&self, surface: &Surface<'_>, screen: Rect, offer: &Stopped, grid: &mut Grid) {
        let theme = surface.theme;
        let area = self.area;
        // What it last showed stays readable, but dimmed, so it doesn't look alive: as far as
        // the quiet text's colour and no further. At 150 its words were 3 to 1, and they're
        // what's read to see why it stopped.
        let over = Bounds::inset(screen, 0.0, 0.0);
        grid.wash(over, 0, (theme.sidebar.bg, 90), None);
        let lead = surface.card_lead(area);
        surface.draw_card_led(grid, area, (lead, LAST, self.drop));
        let base = Style {
            fg: theme.text.fg,
            bg: theme.popup,
            ..theme.bar
        };
        let strong = Style {
            bold: true,
            fg: theme.heading,
            ..base
        };
        let dim = Style {
            fg: theme.popup_dim,
            ..base
        };
        let right = area.right().saturating_sub(2);
        let words = grid.painted_so_far();
        grid.label(area.x + 2, area.y + 1, &offer.title, strong, right);
        for (y, line) in (area.y + 2..).zip(&self.lines) {
            grid.label(area.x + 2, y, line, dim, right);
        }
        grid.lift_since(words, surface.card_lift(LAST, lead));
        let mut rows: Vec<u16> = self.buttons.iter().map(|b| b.2).collect();
        rows.dedup();
        for y in rows {
            let row: Vec<_> = self.buttons.iter().filter(|b| b.2 == y).collect();
            let spots: Vec<_> = row.iter().map(|b| (b.0.clone(), b.1)).collect();
            let labels: Vec<&str> = row.iter().map(|b| offer.buttons[b.3].as_str()).collect();
            // One that may be running somewhere asks first, and no button is drawn as the
            // one to press, as the card says to look for it first.
            let filled = row.iter().position(|b| b.3 == 0).filter(|_| !offer.asks);
            surface.draw_card_buttons_waiting(grid, (y, self.drop), &spots, (&labels, filled), &[]);
        }
        grid.lift_since(words, -self.drop);
    }
}
