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
    /// How many of its first lines name who asks, as a site's origin: drawn in the words'
    /// colour, where the rest are the dialog's grey (#162).
    pub origin: usize,
    /// The first is what Enter does until the selection moves.
    pub buttons: &'a [Button<'a>],
    pub selected: usize,
    /// Rows the last two buttons stand under the others, where all of them don't fit one row.
    pub under: u16,
    /// Its buttons' words raised as a field's are, as the quit question's, whose words have
    /// tails.
    pub raised_words: bool,
    /// The answer that loses nothing and allows nothing, as Cancel or Don't allow: where a
    /// row is too narrow for every button, it's kept and the others go from the left. With
    /// none known, a row too narrow shows no button at all, so a press can never land on an
    /// answer it doesn't show.
    pub safe: Option<usize>,
    /// A button pressed before the dialog would take it, which the server's frame route
    /// arms after its buttons have stood still a moment: drawn quiet and dim until then.
    pub dimmed: Option<usize>,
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

/// A dialog's detail in the rows it takes in a dialog `width` columns wide. A line break in
/// it starts a row, and two together leave an empty row between, as before a list. A part
/// that starts with two spaces is a list's item: it keeps its spaces and its row, cut short
/// where it's too long (#194). Other parts wrap, never leaving a word alone on their last row.
pub fn lines(measure: &dyn Measure, detail: &str, width: u16) -> Vec<String> {
    let room = f32::from(width.saturating_sub(4));
    let font = Font::default();
    let wide = |line: &str| measure.width(line, font);
    let mut lines = Vec::new();
    for part in detail.split('\n') {
        if part.starts_with("  ") {
            lines.push(measures::elide(part, room, measure));
            continue;
        }
        if part.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut wrapped = measures::wrap_words(part, room, &wide);
        // A word alone on the last row takes the one before it along, where that fits.
        if let [.., before, last] = wrapped.as_mut_slice()
            && !last.contains(' ')
            && before.matches(' ').count() >= 2
            && let Some((kept, moved)) = before.rsplit_once(' ')
            && wide(&format!("{moved} {last}")) <= room
        {
            *last = format!("{moved} {last}");
            *before = kept.to_string();
        }
        lines.extend(wrapped);
    }
    lines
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

/// Each button shown, as (index, cells, x, y), laid out from the right edge inside the
/// dialog's two columns of air: the last two on a row `under` the others where the dialog
/// has one. Where a row can't hold all of its buttons, the leftmost that aren't `safe` go
/// until it can, so no two ever overlap and what's pressed is what's drawn.
pub fn buttons(
    measure: &dyn Measure,
    screen: Rect,
    dialog: &Dialog,
) -> Vec<(usize, String, u16, u16)> {
    let area = area(measure, screen, dialog.lines.len(), dialog.under);
    let y = area.y + button_row(measure, dialog.lines.len());
    let room = area.w.saturating_sub(4);
    // The same room in each, which only a measured width gives proportional text.
    let cells: Vec<String> = (dialog.buttons.iter())
        .map(|b| measures::button_cells(b.label, measure))
        .collect();
    let n = dialog.buttons.len();
    let split = if dialog.under > 0 {
        n.saturating_sub(2)
    } else {
        n
    };
    let mut placed = Vec::new();
    for (row, extra) in [(0..split, 0), (split..n, dialog.under)] {
        // A row below the window is drawn nowhere, and none of its buttons answers.
        if y + extra >= screen.y + screen.h {
            continue;
        }
        let mut shown: Vec<usize> = row.collect();
        let width = |shown: &[usize]| -> usize {
            let words: usize = shown.iter().map(|i| cells[*i].chars().count()).sum();
            words + shown.len().saturating_sub(1) * usize::from(BUTTON_GAP)
        };
        if dialog.safe.is_none() && width(&shown) > usize::from(room) {
            shown.clear();
        }
        while width(&shown) > usize::from(room) {
            match shown.iter().position(|i| Some(*i) != dialog.safe) {
                // The safe one alone, though it's wider than the row: nothing to overlap.
                Some(_) if shown.len() == 1 => break,
                Some(at) => {
                    shown.remove(at);
                }
                None => break,
            }
        }
        if width(&shown) > usize::from(room) && shown.iter().any(|i| Some(*i) != dialog.safe) {
            shown.clear();
        }
        let mut x = area.right().saturating_sub(2);
        for i in shown.into_iter().rev() {
            x = x.saturating_sub(cells[i].chars().count() as u16);
            placed.push((i, cells[i].clone(), x, y + extra));
            x = x.saturating_sub(BUTTON_GAP);
        }
    }
    placed.sort_by_key(|(i, ..)| *i);
    placed
}

/// The buttons shown, by index, as `buttons` lays them out: the ones keys and presses can
/// answer with.
pub fn shown(measure: &dyn Measure, screen: Rect, dialog: &Dialog) -> Vec<usize> {
    (buttons(measure, screen, dialog).into_iter())
        .map(|(i, ..)| i)
        .collect()
}

/// The pick as it's drawn and as Enter takes it: the one selected while it's shown, else
/// the safe one, else none.
pub fn picked(shown: &[usize], dialog: &Dialog) -> Option<usize> {
    Some(dialog.selected)
        .filter(|i| shown.contains(i))
        .or(dialog.safe.filter(|i| shown.contains(i)))
}

/// How far a dialog's first row of buttons comes down toward its second, in rows: half a row
/// where a row has room, so half a row stands between them, not a whole one (#162). Its words
/// and its last row stay where every dialog has them, so its frame keeps the air a dialog has
/// over its title and under its buttons, and its words stand further from its buttons than
/// the rows do from each other. None with one row of buttons, or on the terminal's line, where
/// rows are whole.
fn closer(measure: &dyn Measure, dialog: &Dialog) -> f32 {
    if dialog.under > 0 && measures::roomy(measure) && !measure.in_cells() {
        0.5
    } else {
        0.0
    }
}

/// How far a button on `row` is painted up its row, in rows, which a pointer's place is taken
/// against: the dialog's raise, less what brings a first row of two toward the second.
pub fn button_raise(measure: &dyn Measure, screen: Rect, dialog: &Dialog, row: u16) -> f32 {
    let raise = measures::dialog_lifts(DialogLast::Words, measure).1;
    let area = area(measure, screen, dialog.lines.len(), dialog.under);
    let first = area.y + button_row(measure, dialog.lines.len());
    if row > first {
        raise
    } else {
        raise - closer(measure, dialog)
    }
}

/// The button a press at `at` (columns and rows, with their fractions) lands on.
pub fn pressed(
    measure: &dyn Measure,
    screen: Rect,
    dialog: &Dialog,
    (x, y): (f32, f32),
) -> Option<usize> {
    let width = |cells: &String| cells.chars().count() as u16;
    (buttons(measure, screen, dialog).iter())
        .find(|(_, c, bx, by)| {
            let at = (x, y + button_raise(measure, screen, dialog, *by));
            cellix_render::on_large_button((*bx, *by), width(c), at)
        })
        .map(|(i, ..)| *i)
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
        let style = if i < dialog.origin { base } else { dim };
        grid.label(area.x + 2, area.y + 2 + i as u16, line, style, right);
    }
    grid.lift_since(words, lift);
    let buttons_from = grid.painted_so_far();
    let placed = buttons(measure, screen, dialog);
    let shown: Vec<usize> = placed.iter().map(|(i, ..)| *i).collect();
    let pick = picked(&shown, dialog);
    let mut rows_raised = Vec::new();
    for (i, cells, x, y) in &placed {
        let i = *i;
        let on = Some(i) == pick;
        let width = cells.chars().count() as u16;
        let raised = button_raise(measure, screen, dialog, *y);
        let hovered = pointer.is_some_and(|(px, py)| {
            cellix_render::on_large_button((*x, *y), width, (px, py + raised))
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
        let (fill, fg) = if dialog.dimmed == Some(i) {
            (quiet, theme.popup_dim)
        } else {
            (fill, fg)
        };
        let style = Style {
            fg,
            bg: fill,
            ..base
        };
        let from = grid.painted_so_far();
        grid.large_button(*x, *y, cells, dialog.buttons[i].label, fill, style);
        rows_raised.push((from, grid.painted_so_far(), raised - raise));
    }
    // A row's own share of the raise, past the one every button takes below.
    for (from, to, more) in rows_raised {
        for paint in &mut grid.paint[from..to] {
            paint.lift(cellix_render::units(more));
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use cellix_render::CellMeasure;

    fn dialog<'a>(buttons: &'a [Button<'a>], under: u16, safe: Option<usize>) -> Dialog<'a> {
        Dialog {
            title: "Save changes to notes.txt?",
            lines: &[],
            origin: 0,
            buttons,
            selected: 0,
            under,
            raised_words: false,
            safe,
            dimmed: None,
        }
    }

    fn button(label: &str) -> Button<'_> {
        Button {
            label,
            destructive: false,
        }
    }

    /// At every width, from one too narrow for a button to one with room for all, the
    /// buttons shown stand apart inside the dialog, the safe one among them, and a press on
    /// any cell of the screen lands on the button drawn there or on none. With no safe
    /// answer known, a row too narrow shows no button rather than whichever fit (Codex's
    /// batch 8 review, 2).
    #[test]
    fn buttons_never_overlap_and_a_press_lands_on_the_one_drawn() {
        let save = [button("Save"), button("Don't Save"), button("Cancel")];
        let site = [
            button("Allow once"),
            button("Don’t allow"),
            button("Allow for this project"),
            button("Always allow"),
        ];
        let cases = [
            (&save[..], 0, Some(2)),
            (&save[..], 0, None),
            (&site[..], 2, Some(1)),
        ];
        for (buttons, under, safe) in cases {
            for w in 10..=60u16 {
                let screen = Rect::new(0, 0, w, 30);
                let d = dialog(buttons, under, safe);
                let area = area(&CellMeasure, screen, 0, under);
                let placed = super::buttons(&CellMeasure, screen, &d);
                let all_fit = placed.len() == buttons.len();
                match safe {
                    Some(safe) => assert!(
                        placed.iter().any(|(i, ..)| *i == safe),
                        "the safe one at {w}: {placed:?}"
                    ),
                    None if !all_fit => assert!(placed.is_empty(), "none at {w}: {placed:?}"),
                    None => {}
                }
                let mut grid = Grid::new(w, 30, Style::default());
                let look = Look {
                    theme: &Theme::default(),
                    measure: &CellMeasure,
                };
                draw(look, screen, &d, None, &mut grid);
                for (n, (i, cells, x, y)) in placed.iter().enumerate() {
                    let wide = cells.chars().count() as u16;
                    if placed.len() > 1 || area.w >= wide + 4 {
                        assert!(
                            *x >= area.x + 2 && x + wide <= area.right() - 2,
                            "{w}: {placed:?}"
                        );
                    }
                    for (j, _, x2, y2) in &placed[n + 1..] {
                        let other = placed.iter().find(|p| p.0 == *j).unwrap();
                        let wide2 = other.1.chars().count() as u16;
                        assert!(
                            y != y2 || x + wide <= *x2 || x2 + wide2 <= *x,
                            "{i} and {j} overlap at {w}: {placed:?}"
                        );
                    }
                    // The safe one alone, wider than a dialog the screen's width, runs to
                    // the screen's edge: what's on the screen is what's drawn.
                    let end = (x + wide).min(w);
                    let drawn: String = (*x..end)
                        .map(|c| grid.cell(c, *y).symbol.to_string())
                        .collect();
                    let whole: String = cells.chars().take(usize::from(end - x)).collect();
                    assert_eq!(drawn, whole, "button {i} drawn at {w}");
                }
                for y in 0..30u16 {
                    for x in 0..w {
                        let at = (f32::from(x) + 0.5, f32::from(y) + 0.5);
                        let Some(i) = pressed(&CellMeasure, screen, &d, at) else {
                            continue;
                        };
                        let (_, cells, bx, by) = placed.iter().find(|p| p.0 == i).unwrap();
                        let wide = cells.chars().count() as u16;
                        assert!(
                            *by == y && x >= *bx && x < bx + wide,
                            "a press at ({x}, {y}) took {i}, drawn at ({bx}, {by}), at {w}"
                        );
                    }
                }
            }
        }
    }
}
