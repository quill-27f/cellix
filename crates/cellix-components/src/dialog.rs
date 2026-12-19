//! The dialog that asks the workspace's question, drawn the same in a frame window and a
//! state window (#115 step 4): a floating panel with its title, its detail wrapped to its
//! width, and its buttons laid out from its right edge, the picked one filled.

use cellix_render::{Bounds, Font, Grid, Measure, Paint, Rect, RegionKind, Style, region};

use crate::look::Look;
use crate::measures::{self, BUTTON_GAP, DialogLast};
use crate::theme::Theme;

/// A dialog's columns, where the window has them.
pub const WIDTH: u16 = 56;

/// A floating panel. Its corner cells keep what's behind them, so rounded corners show the
/// page rather than a square of panel colour.
pub fn popup(grid: &mut Grid, area: Rect, theme: &Theme) {
    let base = Style {
        fg: theme.text.fg,
        bg: theme.popup,
        ..theme.bar
    };
    for y in area.y..area.bottom() {
        let edge = y == area.y || y + 1 == area.bottom();
        let (x, w) = if edge {
            (area.x + 1, area.w.saturating_sub(2))
        } else {
            (area.x, area.w)
        };
        grid.fill(Rect::new(x, y, w, 1), base);
    }
    let bounds = Bounds::inset(area, 0.0, 0.0);
    grid.popup(bounds, 28, theme.popup, theme.popup_border);
}

/// One of a dialog's answers.
#[derive(Clone, Copy, Debug)]
pub struct Button<'a> {
    pub label: &'a str,
    /// It loses work for good, as Discard does: its words are in the error colour.
    pub destructive: bool,
}

/// What a dialog shows.
#[derive(Clone, Copy, Debug)]
pub struct Dialog<'a> {
    pub title: &'a str,
    /// Its detail, a row each, as `lines` breaks it.
    pub lines: &'a [String],
    /// The first is what Enter does until the selection moves.
    pub buttons: &'a [Button<'a>],
    pub selected: usize,
    /// Rows the last two buttons stand under the others, where all of them don't fit one row.
    pub under: u16,
    /// Its buttons' words raised as a field's are, as the quit question's, whose words have
    /// tails.
    pub raised_words: bool,
}

/// The rows a card leaves empty between its words and its buttons: one on the terminal's
/// line, where a button all but fills its row, and none on a row with room, where it
/// stands in air of its own. A whole empty row there was 50 px of nothing in a card.
pub fn gap(measure: &dyn Measure) -> u16 {
    u16::from(!measures::roomy(measure))
}

/// The rows a dialog has from its buttons' row to its foot: that row alone where a row
/// has room, since its parts are raised to share the air round them
/// (`measures::dialog_lifts`), and an empty row under it on the terminal's line.
pub fn foot(measure: &dyn Measure) -> u16 {
    if measures::roomy(measure) && !measure.in_cells() {
        1
    } else {
        2
    }
}

/// A dialog's detail in the rows it takes in a dialog `width` columns wide.
pub fn lines(measure: &dyn Measure, detail: &str, width: u16) -> Vec<String> {
    let room = f32::from(width.saturating_sub(4));
    let font = Font::default();
    measures::wrap_words(detail, room, &|line: &str| measure.width(line, font))
}

/// The row of a dialog's buttons, from its top: the row after its words, as a card's are,
/// with a row between only where a button all but fills its row (`gap`). A detail that
/// doesn't fit one row wraps, and the buttons stand under its last line.
pub fn button_row(measure: &dyn Measure, lines: usize) -> u16 {
    2 + lines as u16 + gap(measure)
}

/// Where a dialog with `lines` rows of detail stands on `screen`: across its middle, a third
/// of the way down where it fits.
pub fn area(measure: &dyn Measure, screen: Rect, lines: usize, under: u16) -> Rect {
    let width = WIDTH.min(screen.w);
    let height = button_row(measure, lines) + under + foot(measure);
    let y = (screen.h / 3).min(screen.h.saturating_sub(height));
    Rect::new(
        screen.x + (screen.w - width) / 2,
        screen.y + y,
        width,
        height,
    )
}

/// Each button as (cells, x, y), laid out from the right edge.
pub fn buttons(measure: &dyn Measure, screen: Rect, dialog: &Dialog) -> Vec<(String, u16, u16)> {
    let area = area(measure, screen, dialog.lines.len(), dialog.under);
    let mut x = area.right().saturating_sub(2);
    let mut placed = Vec::new();
    let y = area.y + button_row(measure, dialog.lines.len());
    let mut extra = dialog.under;
    for button in dialog.buttons.iter().rev() {
        // The same room in each, which only a measured width gives proportional text.
        let cells = measures::button_cells(button.label, measure);
        x = x.saturating_sub(cells.chars().count() as u16);
        placed.push((cells, x, y + extra));
        if extra > 0 && placed.len() == 2 {
            x = area.right().saturating_sub(2);
            extra = 0;
        } else {
            x = x.saturating_sub(BUTTON_GAP);
        }
    }
    placed.reverse();
    placed
}

/// How far a dialog's buttons are painted up their row, in rows, which a pointer's place is
/// taken against.
fn raise(measure: &dyn Measure) -> f32 {
    measures::dialog_lifts(DialogLast::Words, measure).1
}

/// The button a press at `at` (columns and rows, with their fractions) lands on.
pub fn pressed(
    measure: &dyn Measure,
    screen: Rect,
    dialog: &Dialog,
    (x, y): (f32, f32),
) -> Option<usize> {
    let at = (x, y + raise(measure));
    let width = |cells: &String| cells.chars().count() as u16;
    (buttons(measure, screen, dialog).iter())
        .position(|(c, x, y)| cellix_render::on_large_button((*x, *y), width(c), at))
}

/// Draws the dialog over `screen`, its buttons lit under `pointer`, and tags it as a dialog.
pub fn draw(
    look: Look,
    screen: Rect,
    dialog: &Dialog,
    pointer: Option<(f32, f32)>,
    grid: &mut Grid,
) {
    let (theme, measure) = (look.theme, look.measure);
    let start = grid.painted_so_far();
    let area = area(measure, screen, dialog.lines.len(), dialog.under);
    popup(grid, area, theme);
    let (lift, raise) = measures::dialog_lifts(DialogLast::Words, measure);
    let words = grid.painted_so_far();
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
    let right = area.right().saturating_sub(1);
    grid.label(area.x + 2, area.y + 1, dialog.title, strong, right);
    for (i, line) in dialog.lines.iter().enumerate() {
        grid.label(area.x + 2, area.y + 2 + i as u16, line, dim, right);
    }
    grid.lift_since(words, lift);
    let buttons_from = grid.painted_so_far();
    for (i, (cells, x, y)) in buttons(measure, screen, dialog).iter().enumerate() {
        let on = i == dialog.selected;
        let width = cells.chars().count() as u16;
        let hovered = pointer.is_some_and(|(px, py)| {
            cellix_render::on_large_button((*x, *y), width, (px, py + raise))
        });
        // A quiet button stands a step further off what's behind it when pointed at, as
        // every one that isn't the main one does.
        let quiet = theme.quiet_button(theme.popup);
        let fill = match (on, hovered) {
            (true, _) => theme.button,
            (false, true) => theme.quiet_button(quiet),
            (false, false) => quiet,
        };
        // What throws work away for good says so in the error colour, while Cancel is the
        // one picked: it read as one more grey button.
        let fg = match (on, dialog.buttons[i].destructive) {
            (true, _) => theme.button_text,
            (false, true) => theme.error,
            (false, false) => theme.text.fg,
        };
        let style = Style {
            fg,
            bg: fill,
            ..base
        };
        grid.large_button(*x, *y, cells, dialog.buttons[i].label, fill, style);
    }
    // Words with tails, as Keep Running's and Stop and Quit's: the chips and their hit boxes
    // stay in place, and the words' shared baseline is raised by the same fraction of a line
    // as text in a field.
    if measures::roomy(measure) && dialog.raised_words {
        let by = cellix_render::units(measures::FIELD_LIFT / measure.row_air());
        for paint in &mut grid.paint[buttons_from..] {
            if matches!(paint, Paint::Text { .. }) {
                paint.lift(by);
            }
        }
    }
    grid.lift_since(buttons_from, raise);
    grid.tag_since(
        start,
        RegionKind::Dialog,
        Bounds::inset(area, 0., 0.),
        region::key("confirmation"),
    );
}
