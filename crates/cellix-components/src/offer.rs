//! The card in a window's corner that offers to install a language's support, or the browser.
//! Frames and state windows lay it out and draw it here.

use cellix_render::{Bounds, Font, Grid, Measure, Rect, Style, on_large_button};
pub use cellix_wire::offer::Offer;

use crate::ask::Surface;
use crate::theme::Theme;
use crate::{dialog, measures};

/// How wide it is, where there's room.
pub const WIDTH: u16 = 46;
/// What the card holds last: a command's pill is as tall as a control, and by the words' own
/// foot it stood 16 px over the buttons where a card keeps 24.
fn last_of(lines: &[String]) -> measures::DialogLast {
    match lines.last() {
        Some(line) if line.contains('`') => measures::DialogLast::Control,
        _ => measures::DialogLast::Words,
    }
}
/// The pixels a command's pill keeps inside its ends, and after it before the next word.
const CODE_PILL: (f32, f32) = (8.0, 4.0);
/// Stands for a space inside a command while its line is wrapped, so it's never broken.
const HELD_SPACE: char = '\u{1f}';

/// Where a card in the corner goes.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub x: u16,
    pub width: u16,
    /// The row it ends before.
    pub end: u16,
    /// The sheet it stands on.
    pub sheet: Rect,
}

impl Place {
    /// The corner of a window of `size`: over the side pane where one stands at the right with
    /// room for it, and beside a narrower one, so it never lies across the line between two.
    /// `main` is the files' sheet.
    pub fn corner(
        surface: &Surface<'_>,
        wide: u16,
        size: (u16, u16),
        (pane, main): (Option<Rect>, Rect),
    ) -> Self {
        let (x, width) = frame(wide, size.0, pane);
        let last = size.1.saturating_sub(3);
        let sheet = pane.filter(|pane| pane.contains(x, last)).unwrap_or(main);
        let end = if surface.corner_cards_stand() {
            sheet.bottom()
        } else {
            size.1.saturating_sub(2)
        };
        Self {
            x,
            width,
            end,
            sheet,
        }
    }
}

/// The column a corner card starts at and how wide it is, in a window of `columns` with the side
/// pane `pane` at its right.
pub fn frame(wide: u16, columns: u16, pane: Option<Rect>) -> (u16, u16) {
    let width = wide.min(columns.saturating_sub(4));
    let x = columns.saturating_sub(width + 2);
    match pane {
        Some(pane) if x + width > pane.x => {
            if pane.w >= 40 {
                (pane.x + 1, pane.w.saturating_sub(2))
            } else {
                (pane.x.saturating_sub(width + 2), width)
            }
        }
        _ => (x, width),
    }
}

/// The card laid out.
#[derive(Clone, Debug)]
pub struct Card {
    pub area: Rect,
    lines: Vec<String>,
    /// How far under its rows it's painted, and right of their cells its buttons are.
    pub drop: f32,
    nudge: f32,
    /// Each button as (label, cells, x), the answer last.
    pub buttons: Vec<(String, String, u16)>,
}

impl Card {
    /// As tall while it installs as it was when it asked, so it doesn't jump under the pointer.
    pub fn new(surface: &Surface<'_>, place: Place, offer: &Offer) -> Self {
        let measure = surface.measure;
        let lines = wrapped(&offer.words, place.width, measure);
        let height = (lines.len() as u16).max(1) + 4 + dialog::gap(measure);
        let area = Rect::new(
            place.x,
            place.end.saturating_sub(height),
            place.width,
            height,
        );
        let mut labels: Vec<&str> = offer.buttons.iter().map(String::as_str).collect();
        // The answer last, at the right (`card_buttons_right`).
        labels.reverse();
        let placed = surface.card_buttons_right(area, &labels);
        let last = last_of(&lines);
        Self {
            area,
            lines,
            drop: surface.card_drop(place.sheet, area, last),
            nudge: surface.card_button_nudge(),
            buttons: (labels.iter().zip(placed))
                .map(|(label, (cells, x))| (label.to_string(), cells, x))
                .collect(),
        }
    }

    /// The row its buttons stand on.
    pub fn row(&self) -> u16 {
        self.area.bottom().saturating_sub(2)
    }

    /// The button painted at `at`, in columns and rows with their fractions.
    pub fn at(&self, at: (f32, f32)) -> Option<&str> {
        let at = (at.0 - self.nudge, at.1 - self.drop);
        (self.buttons.iter())
            .find(|(_, cells, x)| {
                on_large_button((*x, self.row()), cells.chars().count() as u16, at)
            })
            .map(|(label, ..)| label.as_str())
    }

    pub fn draw(&self, surface: &Surface<'_>, offer: &Offer, grid: &mut Grid) {
        let (area, theme, measure) = (self.area, surface.theme, surface.measure);
        let (lead, last) = (surface.card_lead(area), last_of(&self.lines));
        surface.draw_card_led(grid, area, (lead, last, self.drop));
        // What it holds goes down with its panel.
        let held = grid.painted_so_far();
        let base = Style {
            fg: theme.text.fg,
            bg: theme.popup,
            ..theme.bar
        };
        let strong = Style { bold: true, ..base };
        let dim = Style {
            fg: theme.popup_dim,
            ..base
        };
        let right = area.right().saturating_sub(2);
        if let Some((title, words)) = &offer.busy {
            // Nothing to press while it installs, so its words stand in the card's middle.
            let inside = area.h.saturating_sub(2);
            let lines = wrapped(words, area.w, measure);
            let lines = &lines[..lines.len().min(usize::from(inside.saturating_sub(1)))];
            let top = area.y + 1 + (inside.saturating_sub(lines.len() as u16 + 1)) / 2;
            grid.label(area.x + 2, top, title, strong, right);
            for (y, line) in (top + 1..).zip(lines) {
                grid.label(area.x + 2, y, line, dim, right);
            }
            grid.lift_since(held, -self.drop);
            return;
        }
        let words = grid.painted_so_far();
        grid.label(area.x + 2, area.y + 1, &offer.title, strong, right);
        for (y, line) in (area.y + 2..).zip(&self.lines) {
            draw_words(grid, (area.x + 2, y), line, (dim, right), (measure, theme));
        }
        grid.lift_since(words, surface.card_lift(last, lead));
        let labels: Vec<&str> = self.buttons.iter().map(|(l, ..)| l.as_str()).collect();
        let placed: Vec<(String, u16)> = (self.buttons.iter())
            .map(|(_, cells, x)| (cells.clone(), *x))
            .collect();
        // The last is the answer, unless all there is to do is put it off.
        let answer = labels.last() != Some(&"Not Now");
        let filled = answer.then(|| labels.len().saturating_sub(1));
        let at = (self.row(), self.drop);
        surface.draw_card_buttons_waiting(grid, at, &placed, (&labels, filled), &[]);
        grid.lift_since(held, -self.drop);
    }
}

/// A corner card's words as the lines they take in a card `width` wide, two cells in from
/// either edge. A command between backticks is never broken, and it and a path never stand
/// alone on a line: the word before goes with it ("into ~/.local/bin").
pub fn wrapped(words: &str, width: u16, measure: &dyn Measure) -> Vec<String> {
    let width = f32::from(width.saturating_sub(4));
    // A command's spaces held till it's set, so it wraps as one word.
    let mut code = false;
    let held: String = (words.chars())
        .map(|c| {
            code ^= c == '`';
            if code && c == ' ' { HELD_SPACE } else { c }
        })
        .collect();
    let wide = |line: &str| words_width(&line.replace(HELD_SPACE, " "), measure);
    let mut lines = measures::wrap_words(&held, width, &wide);
    let alone = |line: &str| {
        let path = line.trim_end_matches('.');
        let set = path.starts_with("~/") || path.starts_with('/') || path.starts_with('`');
        !line.contains(' ') && set
    };
    for at in 1..lines.len() {
        if !alone(&lines[at]) {
            continue;
        }
        let Some((kept, moved)) = lines[at - 1].rsplit_once(' ') else {
            continue;
        };
        let joined = format!("{moved} {}", lines[at]);
        if wide(&joined) <= width {
            lines[at - 1] = kept.to_string();
            lines[at] = joined;
        }
    }
    (lines.into_iter())
        .map(|line| line.replace(HELD_SPACE, " "))
        .collect()
}

/// How wide a line of a card's words is, in columns, its commands between backticks in the code
/// font (`draw_words`).
fn words_width(line: &str, measure: &dyn Measure) -> f32 {
    let (inside, outside) = pill_room(measure);
    (line.split('`').enumerate())
        .map(|(n, part)| {
            let code = n % 2 == 1;
            let font = Font {
                mono: code,
                ..Font::default()
            };
            let room = if code { inside * 2.0 + outside } else { 0.0 };
            measure.width(part, font) + room
        })
        .sum()
}

/// The room a command's pill on a card keeps round it, in columns: `CODE_PILL.0` inside it
/// either side of the command, and `CODE_PILL.1` after it before the next word, which a space
/// keeps before it. At a page's fifth of a column, the pill held its command 5 px from its ends
/// and a stop after it touched it (the release review of 0.12.0, 108-install-card-needs).
/// Nothing on cells.
fn pill_room(measure: &dyn Measure) -> (f32, f32) {
    let columns = |pixels: f32| measures::columns(pixels, measure).unwrap_or(0.0);
    (columns(CODE_PILL.0), columns(CODE_PILL.1))
}

/// A line of a card's words from column `x`, a command between backticks in the code font on a
/// pill of the code's ground, as a page draws inline code: "Copies brew install jdtls." read the
/// command as words of the sentence (the release review of 0.12.0, 108-install-card-needs). On
/// cells, the words without their backticks.
fn draw_words(
    grid: &mut Grid,
    (x, y): (u16, u16),
    line: &str,
    (style, right): (Style, u16),
    (measure, theme): (&dyn Measure, &Theme),
) {
    let plain = line.replace('`', "");
    if !line.contains('`') || measure.in_cells() {
        grid.label(x, y, &plain, style, right);
        return;
    }
    let hidden = Style {
        painted: true,
        ..style
    };
    grid.put_str(x, y, &plain, hidden, right);
    let (mut at, row, end) = (f32::from(x), f32::from(y), f32::from(right));
    let (inside, outside) = pill_room(measure);
    for (n, part) in line.split('`').enumerate() {
        let code = n % 2 == 1;
        let font = Font {
            mono: code,
            ..Font::default()
        };
        if part.is_empty() {
            continue;
        }
        let wide = measure.width(part, font);
        let color = if code {
            let pill = Bounds::cells(at, row + 0.05, wide + inside * 2.0, 0.9);
            grid.panel(pill, 14, Some(theme.code_bg), None);
            at += inside;
            theme.string
        } else {
            style.fg
        };
        grid.text_run((at, row), end, part, (color, false), font);
        at += wide;
        if code {
            at += inside + outside;
        }
    }
}
