//! The dialog that asks the workspace's question, drawn the same in a frame window and a
//! state window (#115 step 4): a floating panel with its title, its detail wrapped to its
//! width, and its buttons laid out from its right edge, the picked one filled.

use cellix_render::{Bounds, Font, Grid, Measure, Paint, Rect, RegionKind, Rgb, Style, region};

use crate::look::Look;
use crate::measures::{self, BUTTON_GAP, DialogLast};
use crate::theme::Theme;

/// Name a button before filtering for available space. Hiding an earlier
/// button must never let a letter grant a different permission. Only N can
/// choose Don't Save. Other irreversible answers require an explicit pick.
pub fn letter<'a>(
    buttons: impl Iterator<Item = (&'a str, bool)>,
    safe: Option<usize>,
    c: char,
) -> Option<usize> {
    let c = c.to_lowercase().next()?;
    for (index, (label, waits)) in buttons.enumerate() {
        let label = label.to_lowercase();
        if c == 'n' {
            if label.starts_with("don't") || label.starts_with("don’t") {
                return Some(index);
            }
        } else if c == 'y' || label.starts_with(c) {
            return (!waits).then_some(index);
        }
    }
    (c == 'n').then_some(safe).flatten()
}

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

/// A dialog's frame over `area` that ends `short` of a row before its last row's foot. What
/// that row had is blanked on its own ground, so no line stands cut in half under the frame.
fn popup_short(grid: &mut Grid, area: Rect, theme: &Theme, short: f32) {
    if short <= 0.0 || area.h < 3 {
        popup(grid, area, theme);
        return;
    }
    let base = Style {
        fg: theme.text.fg,
        bg: theme.popup,
        ..theme.bar
    };
    let last = area.bottom() - 1;
    for y in area.y..last {
        let (x, w) = if y == area.y {
            (area.x + 1, area.w.saturating_sub(2))
        } else {
            (area.x, area.w)
        };
        grid.fill(Rect::new(x, y, w, 1), base);
    }
    // The last row's cells and paint under the frame, blanked and covered on the ground each
    // cell had, run by run, so its lower half holds nothing cut in half by the frame's foot.
    if last < grid.height() {
        let right = area.right().min(grid.width());
        let mut runs: Vec<(u16, u16, Rgb)> = Vec::new();
        for x in area.x..right {
            let style = grid.cell(x, last).style;
            grid.put_str(x, last, " ", style, x + 1);
            match runs.last_mut() {
                Some((_, end, bg)) if *bg == style.bg && *end == x => *end = x + 1,
                _ => runs.push((x, x + 1, style.bg)),
            }
        }
        for (from, to, color) in runs {
            let bounds = Bounds::cells(f32::from(from), f32::from(last), f32::from(to - from), 1.0);
            grid.paint.push(Paint::Wash {
                bounds,
                radius: 0,
                color,
                alpha: 255,
                border: None,
            });
        }
    }
    let mut bounds = Bounds::inset(area, 0.0, 0.0);
    let exposed = cellix_render::units(short);
    bounds.h -= exposed;
    // The wash removes clipped letters, but also covers the sheet's
    // left edge. Continue that edge in the exposed part of this row,
    // under the dialog shadow. Short, local borders end where they were.
    let foot = bounds.y + bounds.h;
    for i in 0..grid.paint.len() {
        if let Paint::Panel {
            bounds: sheet,
            fill: None,
            border: Some(line),
            shadow: false,
            ..
        } = grid.paint[i]
            && line == theme.border
            && sheet.y <= bounds.y
            && sheet.y + sheet.h > foot + exposed
            && (bounds.x..bounds.x + bounds.w).contains(&sheet.x)
        {
            grid.hairline(
                Bounds {
                    x: sheet.x,
                    y: foot,
                    w: 0,
                    h: exposed,
                },
                line,
            );
        }
    }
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

/// Where a dialog with `lines` of detail stands on `screen`: across its middle, a third of the
/// way down where it fits.
pub fn area(measure: &dyn Measure, screen: Rect, lines: &[String], under: u16) -> Rect {
    let width = WIDTH.min(screen.w);
    let settled = settle(measure, lines, under);
    let height = (button_row(measure, lines.len()) + settled.spare + under + foot(measure))
        .saturating_sub(settled.drop);
    // A third of the way down, or centred where that's higher: in an 80 by 24 window a
    // question stood 2.5 rows below the middle, and a longer one ran to 2 rows over the
    // status bar (ui-expert, #190).
    let y = (screen.h / 3).min(screen.h.saturating_sub(height) / 2);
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
    let area = area(measure, screen, dialog.lines, dialog.under);
    let y = first_row(measure, area, dialog);
    let room = area.w.saturating_sub(4);
    // The same room in each, which only a measured width gives proportional text.
    let mut cells: Vec<String> = (dialog.buttons.iter())
        .map(|b| measures::button_cells(b.label, measure))
        .collect();
    let n = dialog.buttons.len();
    let split = if dialog.under > 0 {
        n.saturating_sub(2)
    } else {
        n
    };
    // Two rows stand as columns from the right, and a column with a gap on its left in both
    // takes its widest button's width, so those gaps line up: "Don't allow" was a cell
    // narrower than "Always allow" under it and the gap jogged 19 px (#190). A first column
    // keeps its own width: "Allow once" isn't stretched to "Allow for this project".
    if !measure.in_cells() && split > 0 && split < n {
        let (top, bottom) = (0..split, split..n);
        for k in 0.. {
            let (Some(a), Some(b)) = (top.clone().rev().nth(k), bottom.clone().rev().nth(k)) else {
                break;
            };
            if top.clone().rev().nth(k + 1).is_none() || bottom.clone().rev().nth(k + 1).is_none() {
                break;
            }
            let wide = cells[a].chars().count().max(cells[b].chars().count());
            for i in [a, b] {
                cells[i] = format!("{:^wide$}", cells[i]);
            }
        }
    }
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

/// How a dialog's rows settle where a row has room, past the whole rows the terminal's line
/// has. Every dialog has half a row more over its first row of buttons than a card has, and
/// half a row, not a whole one, at a paragraph's break: a row of buttons stood 22 px under a
/// paragraph, against 35 round the frame, and read as part of it, while a site's origin stood
/// 85 px over what it said (#190). A line after a break is raised half a row for each break
/// over it; the buttons come up with the last line, less the half row they keep over them;
/// with two rows of buttons, the first comes down half a row toward the second (#162). Where
/// that leaves less than nothing, a dialog without a break, a row is spared under the words;
/// where it leaves a whole row empty under the frame, the row goes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Settled {
    /// Rows more than the cells' layout, under the words.
    spare: u16,
    /// Rows fewer, at the foot.
    drop: u16,
    /// How far up the first row of buttons is painted, past the dialog's raise, in rows.
    first: f32,
    /// The same for the last row of buttons, which the frame's foot ends that much short by.
    last: f32,
}

fn settle(measure: &dyn Measure, lines: &[String], under: u16) -> Settled {
    if !measures::roomy(measure) || measure.in_cells() {
        return Settled::default();
    }
    let up = breaks_over(lines, lines.len());
    let spare = u16::from(under == 0 && up == 0.0);
    // Words that end on an empty row, as a list does, have their break over the buttons
    // already: half a row, as any break is, and the buttons keep no more. Kept as well, a
    // worktree's list of what goes for good stood a row and a half over its buttons, where
    // another dialog's words stand half a row over theirs (ui-expert, #190).
    let air = if lines.last().is_some_and(|line| line.is_empty()) {
        0.0
    } else {
        0.5
    };
    let (first, last) = if under == 0 {
        let lift = f32::from(spare) + up - air;
        (lift, lift)
    } else {
        (up - air, up + 0.5 - air)
    };
    let drop = last.max(0.0).floor();
    Settled {
        spare,
        drop: drop as u16,
        first: first - drop,
        last: last - drop,
    }
}

/// How far a dialog's line `at` is raised where a row has room, in rows: half a row for each
/// break over it.
fn breaks_over(lines: &[String], at: usize) -> f32 {
    lines[..at.min(lines.len())]
        .iter()
        .filter(|line| line.is_empty())
        .count() as f32
        / 2.0
}

/// The row of a dialog's first row of buttons.
fn first_row(measure: &dyn Measure, area: Rect, dialog: &Dialog) -> u16 {
    let settled = settle(measure, dialog.lines, dialog.under);
    (area.y + button_row(measure, dialog.lines.len()) + settled.spare).saturating_sub(settled.drop)
}

/// How far a button on `row` is painted up its row, in rows, which a pointer's place is taken
/// against: the dialog's raise, less what brings a first row of two toward the second.
pub fn button_raise(measure: &dyn Measure, screen: Rect, dialog: &Dialog, row: u16) -> f32 {
    let raise = measures::dialog_lifts(DialogLast::Words, measure).1;
    let area = area(measure, screen, dialog.lines, dialog.under);
    let settled = settle(measure, dialog.lines, dialog.under);
    if row > first_row(measure, area, dialog) {
        raise + settled.last
    } else {
        raise + settled.first
    }
}

/// Where the ring round a button painted since `from` goes, and its corners: a board's pixel
/// of the dialog's ground off the chip all round, then a panel's line, as the boards' `.btn.fc`
/// has 1 px of the sheet and 1 of the accent. None on the terminal's line, which has no pixels
/// to put it in.
fn focus_ring(grid: &Grid, from: usize, measure: &dyn Measure) -> Option<(Bounds, u8)> {
    let (wide, tall) = measure.cell_pixels().filter(|_| !measure.in_cells())?;
    let (bounds, radius) = grid.paint[from..].iter().find_map(|p| match p {
        Paint::Panel { bounds, radius, .. } => Some((*bounds, *radius)),
        _ => None,
    })?;
    // The chip is stood at a control's height on a tall row (`cellix_render::stood`); the
    // ring stands at its own (`Grid::ring`) and, having a line, on whole pixels, where the
    // chip doesn't. A unit is most of a pixel of a row, so its top and height are picked
    // together for both its edges to land as near `out` from the chip as painted, and never
    // nearer: rounded apart, or to the nearest pixel, it stood a pixel nearer the chip under
    // it than over it, with no pixel of the ground between.
    let (row, line) = (tall as f32, tall as f32 / measure.row_air());
    let out = ring_out(line);
    let (top, chip) = cellix_render::stood(bounds.y, bounds.h, row, line);
    let (over, under) = (top - out, top + chip + out);
    let unit = cellix_render::UNIT as f32;
    let high = ((under - over) * unit / line).round() as i32;
    let spare = |h: i32| h as f32 * (row - line) / unit / 2.0;
    let y = ((over - spare(high)) * unit / row).round() as i32;
    let edges = |(y, h): (i32, i32)| {
        let (t, k) = cellix_render::inset(y, h, row, line);
        (t.round(), (t + k).round())
    };
    let miss = |at: (i32, i32)| {
        let (t, b) = edges(at);
        (over - t).max(b - under)
    };
    let (y, high) = (-3..=3)
        .flat_map(|dy| (-3..=3).map(move |dh| (y + dy, high + dh)))
        .filter(|at| at.1 > 0 && edges(*at).0 <= over && edges(*at).1 >= under)
        .min_by(|a, b| miss(*a).total_cmp(&miss(*b)))?;
    let dx = cellix_render::units(out / wide as f32);
    let ring = Bounds {
        x: bounds.x - dx,
        y,
        w: bounds.w + 2 * dx,
        h: high,
    };
    // Its corners round the chip's, as far further out.
    let more = (out * 100.0 / line).round() as u8;
    Some((ring, radius.saturating_add(more)))
}

/// How far out of its chip a focus ring stands at least, in pixels, on a type row of `line`:
/// a board's pixel of ground, a twentieth of the row as the boards' 18 px of air are 36 here,
/// and never under 2, then the line a panel's border is drawn with (`raster`'s stroke, a
/// thirtieth of the row) inside that. At 2 px out the line filled the gap, and on an accent
/// chip the ring and the chip ran together into one outline (ui-expert, #190).
fn ring_out(line: f32) -> f32 {
    (line / 20.0).max(2.0) + (line / 30.0).max(1.0)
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
    let area = area(measure, screen, dialog.lines, dialog.under);
    let settled = settle(measure, dialog.lines, dialog.under);
    popup_short(grid, area, theme, settled.last.max(0.0));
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
    let roomy = measures::roomy(measure) && !measure.in_cells();
    for (i, line) in dialog.lines.iter().enumerate() {
        let style = if i < dialog.origin { base } else { dim };
        let from = grid.painted_so_far();
        grid.label(area.x + 2, area.y + 2 + i as u16, line, style, right);
        let up = breaks_over(dialog.lines, i);
        if roomy && up > 0.0 {
            grid.lift_since(from, up);
        }
    }
    grid.lift_since(words, lift);
    let buttons_from = grid.painted_so_far();
    let placed = buttons(measure, screen, dialog);
    let shown: Vec<usize> = placed.iter().map(|(i, ..)| *i).collect();
    let pick = picked(&shown, dialog);
    let mut rows_raised = Vec::new();
    let mut picked = None;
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
        // one picked: it read as one more grey button. Held to 4.5 to 1 on the button's own
        // fill, at rest and under the pointer: the theme's red stood 4.3 to 1 (#197).
        let fg = match (on, dialog.buttons[i].destructive) {
            (true, _) => theme.button_text,
            (false, true) => crate::theme::readable(theme.error, fill, 4.5),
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
        if on {
            picked = Some(from);
        }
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
    // The picked one, which Enter answers, has a ring in the focus colour, the dialog's ground
    // between, as the canvas's boards have it: by its fill alone nothing said the key would
    // press it (ui-expert, #190). Placed round its chip where the chip has come to stand, as
    // the ring's on whole pixels and the chip isn't: lifted with it by a share of a row, the
    // ring came out a pixel off its fit.
    if let Some(from) = picked
        && let Some(ring) = focus_ring(grid, from, measure)
    {
        grid.ring(ring.0, ring.1, theme.focus);
    }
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

    /// A button that throws work away says so in the error colour, and it reads at 4.5 to 1
    /// on its fill, at rest and under the pointer, in both themes (#197).
    #[test]
    fn a_destructive_buttons_words_read_on_its_fill() {
        let buttons = [
            Button {
                label: "Discard",
                destructive: true,
            },
            button("Cancel"),
        ];
        let measure = cellix_render::FontMeasure::new(17, 54).with_type_row(36);
        let screen = Rect::new(0, 0, 120, 40);
        for theme in [Theme::default(), Theme::named(Some("light"))] {
            let d = dialog(&buttons, 0, Some(1));
            let d = Dialog { selected: 1, ..d };
            let placed = super::buttons(&measure, screen, &d);
            let (_, cells, x, y) = placed.iter().find(|p| p.0 == 0).unwrap().clone();
            let middle = (
                f32::from(x) + cells.chars().count() as f32 / 2.0,
                f32::from(y) + 0.5,
            );
            for pointer in [None, Some(middle)] {
                let mut grid = Grid::new(120, 40, Style::default());
                let look = Look {
                    theme: &theme,
                    measure: &measure,
                };
                // The pointer as the dialog takes it, against its buttons' raise.
                let pointer =
                    pointer.map(|(px, py)| (px, py - button_raise(&measure, screen, &d, y)));
                draw(look, screen, &d, pointer, &mut grid);
                let words = (grid.paint.iter())
                    .find_map(|p| match p {
                        Paint::Text { text, color, .. } if text == "Discard" => Some(*color),
                        _ => None,
                    })
                    .expect("Discard's words");
                let fill = (grid.paint.iter())
                    .filter_map(|p| match p {
                        Paint::Panel {
                            bounds,
                            fill: Some(fill),
                            radius: 22,
                            ..
                        } if bounds.x <= cellix_render::units(middle.0)
                            && cellix_render::units(middle.0) < bounds.x + bounds.w =>
                        {
                            Some(*fill)
                        }
                        _ => None,
                    })
                    .next_back()
                    .expect("Discard's chip");
                let ratio = crate::theme::contrast(words, fill);
                assert!(ratio >= 4.5, "{pointer:?}: {ratio:.2} to 1 on {fill:?}");
                assert!(words.0 > words.2, "still red: {words:?}");
            }
        }
    }

    #[test]
    fn the_sheet_edge_resumes_at_the_dialog_foot() {
        let theme = Theme::default();
        let mut grid = Grid::new(80, 24, Style::default());
        let sheet = Bounds::cells(26.0, 0.0, 54.0, 23.0);
        grid.panel(sheet, 28, None, Some(theme.border));
        grid.panel(
            Bounds::cells(32.0, 7.0, 8.0, 3.0),
            0,
            None,
            Some(theme.border),
        );
        popup_short(&mut grid, Rect::new(12, 6, 56, 6), &theme, 0.5);
        let lines: Vec<_> = grid
            .paint
            .iter()
            .filter_map(|paint| match paint {
                Paint::Hairline { bounds, color } => Some((*bounds, *color)),
                _ => None,
            })
            .collect();
        assert_eq!(lines, [(Bounds::cells(26.0, 11.5, 0.0, 0.5), theme.border)]);
    }

    /// Every dialog has the same air where a row has room: over its title, between its words
    /// and its first row of buttons, and under its last row, with one row of buttons or two.
    /// One row stood 22 px under its paragraph, against 50 for two (#190). Its frame ends
    /// half a row short of its last row, which holds nothing but its own ground.
    #[test]
    fn one_row_of_buttons_or_two_have_the_same_air() {
        let measure = cellix_render::FontMeasure::new(17, 54).with_type_row(36);
        let theme = Theme::default();
        let lines = ["An agent wants to open a tab.".to_string()];
        let one = [
            button("Allow once"),
            button("Don’t allow"),
            button("Always allow"),
        ];
        let two = [
            button("Allow once"),
            button("Don’t allow"),
            button("Allow for this project"),
            button("Always allow"),
        ];
        let screen = Rect::new(0, 0, 150, 44);
        let air = |buttons: &[Button], under: u16| {
            let d = Dialog {
                lines: &lines,
                ..dialog(buttons, under, Some(1))
            };
            let mut grid = Grid::new(150, 44, Style::default());
            // Words behind the dialog's last row, as a pane's header can have there.
            let area = area(&measure, screen, &lines, under);
            let last = area.bottom() - 1;
            grid.button_words(f32::from(area.x + 10), last, "behind", Rgb(1, 2, 3));
            let behind = grid.paint.len() - 1;
            draw(
                Look {
                    theme: &theme,
                    measure: &measure,
                },
                screen,
                &d,
                None,
                &mut grid,
            );
            let frame = (grid.paint.iter())
                .find_map(|p| match p {
                    Paint::Panel {
                        bounds,
                        shadow: true,
                        ..
                    } => Some(*bounds),
                    _ => None,
                })
                .expect("the frame");
            let text_y = |words: &str| {
                (grid.paint.iter())
                    .find_map(|p| match p {
                        Paint::Text { y, text, .. } if text == words => Some(*y),
                        _ => None,
                    })
                    .expect(words)
            };
            let chips: Vec<Bounds> = (grid.paint.iter())
                .filter_map(|p| match p {
                    Paint::Panel {
                        bounds, radius: 22, ..
                    } => Some(*bounds),
                    _ => None,
                })
                .collect();
            let first = chips.iter().map(|b| b.y).min().unwrap();
            let foot = chips.iter().map(|b| b.y + b.h).max().unwrap();
            // Covered by its own ground after it was drawn, where the frame doesn't reach.
            let (wx, wy) = match &grid.paint[behind] {
                Paint::Text { x, y, .. } => (*x, *y),
                _ => unreachable!(),
            };
            let covered = grid.paint[behind + 1..].iter().any(|p| {
                matches!(p, Paint::Wash { bounds, alpha: 255, .. }
                    if bounds.x <= wx && wx < bounds.x + bounds.w
                        && bounds.y <= wy && wy < bounds.y + bounds.h)
            });
            let left = usize::from(under == 0 && !covered);
            (
                text_y(d.title) - frame.y,
                first - text_y(&lines[0]),
                frame.y + frame.h - foot,
                left,
            )
        };
        let (one, two) = (air(&one, 0), air(&two, 2));
        assert_eq!(one.0, two.0, "over the title: {one:?} {two:?}");
        assert_eq!(one.1, two.1, "words to the first row: {one:?} {two:?}");
        assert_eq!(one.2, two.2, "under the last row: {one:?} {two:?}");
        assert_eq!(one.3, 0, "nothing under the frame's foot: {one:?}");
    }

    /// A paragraph's break is half a row where a row has room, a whole one on the terminal's
    /// line, and a dialog with one keeps the same air over its buttons and under them as one
    /// without (#190).
    #[test]
    fn a_paragraphs_break_is_half_a_row() {
        let measure = cellix_render::FontMeasure::new(17, 54).with_type_row(36);
        let theme = Theme::default();
        let screen = Rect::new(0, 0, 150, 44);
        let buttons = [button("Cancel"), button("Save")];
        let split: Vec<String> = ["First paragraph.", "", "Second paragraph."]
            .map(String::from)
            .to_vec();
        let one: Vec<String> = ["First paragraph.", "Second paragraph."]
            .map(String::from)
            .to_vec();
        let draw_it = |lines: &[String], measure: &dyn Measure| {
            let d = Dialog {
                lines,
                ..dialog(&buttons, 0, Some(0))
            };
            let mut grid = Grid::new(150, 44, Style::default());
            let look = Look {
                theme: &theme,
                measure,
            };
            draw(look, screen, &d, None, &mut grid);
            grid
        };
        let text_y = |grid: &Grid, words: &str| {
            (grid.paint.iter())
                .find_map(|p| match p {
                    Paint::Text { y, text, .. } if text == words => Some(*y),
                    _ => None,
                })
                .expect(words)
        };
        let frame = |grid: &Grid| {
            (grid.paint.iter())
                .find_map(|p| match p {
                    Paint::Panel {
                        bounds,
                        shadow: true,
                        ..
                    } => Some(*bounds),
                    _ => None,
                })
                .expect("the frame")
        };
        let chip_top = |grid: &Grid| {
            (grid.paint.iter())
                .filter_map(|p| match p {
                    Paint::Panel {
                        bounds, radius: 22, ..
                    } => Some(bounds.y),
                    _ => None,
                })
                .min()
                .expect("a button")
        };
        let (with, without) = (draw_it(&split, &measure), draw_it(&one, &measure));
        let half = cellix_render::units(0.5);
        let row = cellix_render::units(1.0);
        let apart = text_y(&with, "Second paragraph.") - text_y(&with, "First paragraph.");
        assert_eq!(apart, row + half, "half a row at the break");
        let over = |grid: &Grid| chip_top(grid) - text_y(grid, "Second paragraph.");
        assert_eq!(over(&with), over(&without), "the same air over the buttons");
        let under = |grid: &Grid| {
            let f = frame(grid);
            f.y + f.h - chip_top(grid)
        };
        assert_eq!(under(&with), under(&without), "the same air under them");
        let over_title = |grid: &Grid| text_y(grid, "Save changes to notes.txt?") - frame(grid).y;
        assert_eq!(
            over_title(&with),
            over_title(&without),
            "and over the title"
        );
        // On the terminal's line the break is a whole row.
        let cells = draw_it(&split, &CellMeasure);
        let row_of = |words: &str| {
            (0..cells.height())
                .find(|y| cells.row_text(*y).contains(words))
                .expect(words)
        };
        assert_eq!(row_of("Second") - row_of("First"), 2);
    }

    /// Words that end on an empty row, as a worktree's list of what goes for good does, have
    /// the same air over their buttons and under them as the same words without it: kept as a
    /// row with half a row more, it stood a row and a half over the buttons where another
    /// dialog's words stand half a row (ui-expert, #190).
    #[test]
    fn an_empty_last_row_is_the_break_over_the_buttons() {
        let measure = cellix_render::FontMeasure::new(17, 54).with_type_row(36);
        let theme = Theme::default();
        let screen = Rect::new(0, 0, 150, 44);
        let buttons = [button("Cancel"), button("Remove")];
        let words = ["Its folder is deleted.", "", "Git can't bring these back:"];
        let listed: Vec<String> = (words.iter().copied())
            .chain(["  target/  22 MB, 12 files", ""])
            .map(String::from)
            .collect();
        let bare = listed[..listed.len() - 1].to_vec();
        let draw_it = |lines: &[String]| {
            let d = Dialog {
                lines,
                ..dialog(&buttons, 0, Some(0))
            };
            let mut grid = Grid::new(150, 44, Style::default());
            let look = Look {
                theme: &theme,
                measure: &measure,
            };
            draw(look, screen, &d, None, &mut grid);
            grid
        };
        let text_y = |grid: &Grid, words: &str| {
            (grid.paint.iter())
                .find_map(|p| match p {
                    Paint::Text { y, text, .. } if text.contains(words) => Some(*y),
                    _ => None,
                })
                .expect(words)
        };
        let frame = |grid: &Grid| {
            (grid.paint.iter())
                .find_map(|p| match p {
                    Paint::Panel {
                        bounds,
                        shadow: true,
                        ..
                    } => Some(*bounds),
                    _ => None,
                })
                .expect("the frame")
        };
        let chip_top = |grid: &Grid| {
            (grid.paint.iter())
                .filter_map(|p| match p {
                    Paint::Panel {
                        bounds, radius: 22, ..
                    } => Some(bounds.y),
                    _ => None,
                })
                .min()
                .expect("a button")
        };
        let (with, without) = (draw_it(&listed), draw_it(&bare));
        let over = |grid: &Grid| chip_top(grid) - text_y(grid, "target/");
        assert_eq!(over(&with), over(&without), "the same air over the buttons");
        // As a paragraph of one line stands over its own.
        let plain = draw_it(&["Its folder is deleted.".to_string()]);
        assert_eq!(
            over(&with),
            chip_top(&plain) - text_y(&plain, "deleted"),
            "as much as a plain question's words"
        );
        let under = |grid: &Grid| {
            let f = frame(grid);
            f.y + f.h - chip_top(grid)
        };
        assert_eq!(under(&with), under(&without), "the same air under them");
        let over_title = |grid: &Grid| text_y(grid, "Save changes") - frame(grid).y;
        assert_eq!(
            over_title(&with),
            over_title(&without),
            "and over the title"
        );
    }

    /// In two rows of buttons, the gap left of the last column stands at one place in both,
    /// as wide as the widest of the column's buttons, and a first column keeps its own width
    /// (#190).
    #[test]
    fn two_rows_of_buttons_line_their_gaps_up() {
        let site = [
            button("Allow once"),
            button("Don’t allow"),
            button("Allow for this project"),
            button("Always allow"),
        ];
        let measure = cellix_render::FontMeasure::new(10, 20);
        let screen = Rect::new(0, 0, 120, 40);
        let placed = super::buttons(&measure, screen, &dialog(&site, 2, Some(1)));
        let at = |i: usize| placed.iter().find(|p| p.0 == i).unwrap();
        let wide = |i: usize| at(i).1.chars().count();
        assert_eq!(at(1).2, at(3).2, "the gaps line up: {placed:?}");
        assert_eq!(wide(1), wide(3), "{placed:?}");
        let alone = measures::button_cells("Allow once", &measure)
            .chars()
            .count();
        assert_eq!(
            wide(0),
            alone,
            "a first column keeps its own width: {placed:?}"
        );
        assert_eq!(at(0).3 + 2, at(2).3, "two rows");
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
                let area = area(&CellMeasure, screen, &[], under);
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

    /// A question stands a third of the way down a tall window, and centred where that's
    /// higher: in an 80 by 24 window a long one stood 2.5 rows below the middle, with 2 rows
    /// left over the status bar (ui-expert, #190).
    #[test]
    fn a_tall_question_in_a_short_window_is_centred() {
        let measure = cellix_render::FontMeasure::new(17, 54).with_type_row(36);
        let lines: Vec<String> = (0..9)
            .map(|i| format!("Line {i} of what it asks"))
            .collect();
        for m in [&measure as &dyn Measure, &CellMeasure] {
            let short = Rect::new(0, 0, 80, 24);
            let at = area(m, short, &lines, 0);
            let above = at.y;
            let below = short.h - at.bottom();
            assert!(
                above.abs_diff(below) <= 1,
                "centred: {above} rows above, {below} below, {at:?}"
            );
            let tall = Rect::new(0, 0, 200, 60);
            let at = area(m, tall, &lines, 0);
            assert_eq!(at.y, 20, "a third of the way down a tall window: {at:?}");
            let few = area(m, short, &lines[..1], 0);
            assert_eq!(few.y, 8, "a short one a third down a short window: {few:?}");
        }
    }

    /// The picked button, which Enter answers, has a ring in the focus colour a board's pixel
    /// out from its chip, as the canvas's boards have it, and no other button has one; the
    /// terminal's line has no pixels for it (ui-expert, #190).
    #[test]
    fn the_picked_button_has_a_focus_ring() {
        let buttons = [button("Keep Aside"), button("Put Back")];
        let measure = cellix_render::FontMeasure::new(17, 54).with_type_row(36);
        let screen = Rect::new(0, 0, 120, 40);
        for theme in [Theme::default(), Theme::named(Some("light"))] {
            for picked in [0, 1] {
                let d = Dialog {
                    selected: picked,
                    ..dialog(&buttons, 0, None)
                };
                let mut grid = Grid::new(120, 40, Style::default());
                let look = Look {
                    theme: &theme,
                    measure: &measure,
                };
                draw(look, screen, &d, None, &mut grid);
                let rings: Vec<Bounds> = (grid.paint.iter())
                    .filter_map(|p| match p {
                        Paint::Panel {
                            bounds,
                            fill: None,
                            border: Some(b),
                            inset: true,
                            ..
                        } if *b == theme.focus => Some(*bounds),
                        _ => None,
                    })
                    .collect();
                assert_eq!(rings.len(), 1, "one ring: {rings:?}");
                let ring = rings[0];
                let chip = (grid.paint.iter())
                    .find_map(|p| match p {
                        Paint::Panel {
                            bounds,
                            fill: Some(f),
                            ..
                        } if *f == theme.button => Some(*bounds),
                        _ => None,
                    })
                    .expect("the picked button's chip");
                // 3.2 px out on each side as it's painted on a 36 px row, 2 of ground and then
                // the line's 1.2, and up to a pixel more over and under, where it stands on
                // whole pixels: the panels stand at a control's height on a tall row
                // (`stood`), which once made the ring as tall as the chip, so it showed at
                // the sides alone.
                let (ring_top, ring_tall) = cellix_render::inset(ring.y, ring.h, 54.0, 36.0);
                let (chip_top, chip_tall) = cellix_render::stood(chip.y, chip.h, 54.0, 36.0);
                let across = |b: Bounds| (b.x as f32 * 17.0 / 64.0, b.w as f32 * 17.0 / 64.0);
                let ((ring_x, ring_w), (chip_x, chip_w)) = (across(ring), across(chip));
                for (what, got, want) in [
                    ("above", chip_top - ring_top, 3.2),
                    (
                        "below",
                        (ring_top + ring_tall) - (chip_top + chip_tall),
                        3.2,
                    ),
                    ("left", chip_x - ring_x, 3.2),
                    ("right", (ring_x + ring_w) - (chip_x + chip_w), 3.2),
                ] {
                    assert!(
                        got >= want - 0.6 && got <= want + 1.5,
                        "{what} the picked chip, {picked}: {got:.2} px out"
                    );
                }
            }
            let mut grid = Grid::new(120, 40, Style::default());
            let look = Look {
                theme: &theme,
                measure: &CellMeasure,
            };
            draw(look, screen, &dialog(&buttons, 0, None), None, &mut grid);
            assert!(
                !grid.paint.iter().any(|p| matches!(p,
                    Paint::Panel { fill: None, border: Some(b), .. } if *b == theme.focus)),
                "no ring on the terminal's line"
            );
        }
    }

    /// As painted, the picked button's ring is there above and below it as well as at its
    /// sides: a pixel of the dialog's own ground off the chip, then the line. The chip
    /// stands at a control's height on a tall row and the ring did too, as tall as the chip,
    /// so it showed at the sides alone (#190's tour).
    #[test]
    fn the_focus_ring_is_painted_all_round() {
        use cellix_render::{Rasterizer, SoftwareRasterizer};
        let buttons = [button("Keep Aside"), button("Put Back")];
        let measure = cellix_render::FontMeasure::new(17, 50).with_type_row(36);
        let mut raster = SoftwareRasterizer::new(17, 50)
            .expect("fonts are in the binary")
            .with_type_row(36);
        let screen = Rect::new(0, 0, 120, 40);
        for theme in [Theme::default(), Theme::named(Some("light"))] {
            let d = Dialog {
                selected: 1,
                ..dialog(&buttons, 0, None)
            };
            let mut grid = Grid::new(120, 40, Style::default());
            let look = Look {
                theme: &theme,
                measure: &measure,
            };
            draw(look, screen, &d, None, &mut grid);
            let (_, cells, x, y) = super::buttons(&measure, screen, &d)
                .into_iter()
                .find(|b| b.0 == 1)
                .unwrap();
            // A column inside the chip clear of its corners and its words, down the two rows
            // over it, as it's raised into the one over it, its own and the one under it, one
            // picture.
            let column = usize::from(x) * 17 + 8;
            let _ = cells;
            let mut down = Vec::new();
            for row in y - 2..=y + 1 {
                let image = raster.row(&grid, row);
                for line in 0..image.height {
                    let at = (line * image.width + column) * 3;
                    down.push(Rgb(image.rgb[at], image.rgb[at + 1], image.rgb[at + 2]));
                }
            }
            let far = |a: Rgb, b: Rgb| {
                (i32::from(a.0) - i32::from(b.0)).abs()
                    + (i32::from(a.1) - i32::from(b.1)).abs()
                    + (i32::from(a.2) - i32::from(b.2)).abs()
            };
            // The chip's middle: the middle of its longest run of the button's colour.
            let (mut best, mut run) = ((0, 0), 0);
            for (i, c) in down.iter().enumerate() {
                run = if far(*c, theme.button) < 12 {
                    run + 1
                } else {
                    0
                };
                if run > best.1 {
                    best = (i + 1 - run, run);
                }
            }
            assert!(best.1 >= 20, "the chip: {} px", best.1);
            let middle = best.0 + best.1 / 2;
            let top = (0..middle)
                .rev()
                .find(|i| far(down[*i], theme.button) >= 12)
                .unwrap();
            let foot = (middle..down.len())
                .find(|i| far(down[*i], theme.button) >= 12)
                .unwrap();
            // Off the chip's soft edge, within 3 px: a pixel of the dialog's own ground, not a
            // mix of the chip and the line, then within 3 px more, one nearer the focus colour.
            // At 2 px out the only pixel between them was a mix, and on an accent chip the
            // ring and the chip read as one outline (ui-expert, #190).
            let bare = |i: usize| far(down[i], theme.popup) <= 30;
            let ground = |i: usize| far(down[i], theme.popup) < far(down[i], theme.focus);
            let over = (top.saturating_sub(3)..=top).rev().find(|i| bare(*i));
            let ring_over = over.and_then(|g| (g.saturating_sub(3)..g).rev().find(|i| !ground(*i)));
            let under = (foot..(foot + 4).min(down.len())).find(|i| bare(*i));
            let ring_under =
                under.and_then(|g| (g + 1..(g + 4).min(down.len())).find(|i| !ground(*i)));
            assert!(
                ring_over.is_some() && ring_under.is_some(),
                "a ring over and under the chip: {:?} ... {:?}",
                &down[top.saturating_sub(5)..=top],
                &down[foot..(foot + 6).min(down.len())]
            );
        }
    }
}
