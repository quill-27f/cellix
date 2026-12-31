//! The card where an agent asks to start another: who asks, what it starts and with which
//! task, and Deny, Always Allow Here and Allow. Frames and state windows lay it out and draw
//! it here, and each keeps its own rule for which press may answer it.

use cellix_render::{Bounds, Font, Grid, Measure, Rect, Style, on_large_button};
use cellix_wire::consent::Consent;

use crate::ask::Surface;
use crate::{dialog, measures};

/// The card's buttons, the last the one to press.
pub const BUTTONS: [&str; 3] = ["Deny", "Always Allow Here", "Allow"];
/// The widest it stands with no side pane.
const WIDTH: u16 = 64;
/// The fewest columns of a side pane it stands in.
const PANE_LEAST: u16 = 30;
const LAST: measures::DialogLast = measures::DialogLast::Words;

/// What the person is told when they press a button that grants something on a card the
/// window didn't show whole: cut short at its edge, or under something else.
pub const CARD_HIDDEN: &str = "Nothing was done: this question wasn't all in view. Make the window larger, or answer what covers it, then press again";

/// Where it can stand.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    /// The whole side pane, where one shows.
    pub pane: Option<Rect>,
    /// The window's columns and rows.
    pub size: (u16, u16),
}

/// The card laid out.
#[derive(Clone, Debug)]
pub struct Card {
    pub area: Rect,
    /// Its words under the title, and whether each is of the task it quotes.
    lines: Vec<(String, bool)>,
    /// Each button as (cells, x), in the order of `BUTTONS`.
    pub buttons: Vec<(String, u16)>,
}

impl Card {
    /// In the side pane a row under its tabs, a column in from each side, however wide the pane
    /// is, or in the window's corner with no pane.
    pub fn new(surface: &Surface<'_>, place: &Place, ask: &Consent) -> Self {
        let (columns, rows) = place.size;
        let (x, width, top) = match place.pane.filter(|a| a.w >= PANE_LEAST) {
            Some(pane) => (pane.x + 1, pane.w.saturating_sub(2), Some(pane.y + 2)),
            None => {
                let width = WIDTH.min(columns.saturating_sub(4));
                (columns.saturating_sub(width + 2), width, None)
            }
        };
        let lines = lines(surface.measure, ask, width, rows);
        let height = lines.len() as u16 + 4 + dialog::gap(surface.measure);
        let y = top.unwrap_or_else(|| rows.saturating_sub(height + 2));
        let area = Rect::new(x, y, width, height);
        Self {
            area,
            lines,
            buttons: surface.card_buttons_right(area, &BUTTONS),
        }
    }

    /// The row its buttons stand on.
    pub fn row(&self) -> u16 {
        self.area.bottom().saturating_sub(2)
    }

    /// The button at `at`, where it's painted: right of its cells by the card's nudge.
    pub fn button_at(&self, at: (f32, f32), nudge: f32) -> Option<usize> {
        (self.buttons.iter()).position(|(cells, x)| {
            let width = cells.chars().count() as u16;
            on_large_button((*x, self.row()), width, (at.0 - nudge, at.1))
        })
    }

    /// Draws it. Says whether all it asks stands in the grid, whole or marked where it's cut,
    /// read back from its cells: a card that doesn't grants nothing.
    pub fn draw(&self, surface: &Surface<'_>, ask: &Consent, grid: &mut Grid) -> bool {
        let (area, theme, measure) = (self.area, surface.theme, surface.measure);
        // Its words 24 px in from its edge, as every card's.
        let lead = surface.card_lead(area);
        surface.draw_card_led(grid, area, (lead, LAST, 0.0));
        // Its words raised over its buttons as a dialog's are.
        let words = grid.painted_so_far();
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
        let icon = crate::icons::program_icon(crate::agents::display_name(&ask.like), false, false);
        let colour = crate::icons::icon_colour(icon, theme);
        let title_from = grid.painted_so_far();
        grid.glyph(
            f32::from(area.x + 2),
            area.y + 1,
            icon,
            colour,
            crate::icons::fallback(icon),
            base,
        );
        let bold = Font {
            bold: true,
            ..Font::default()
        };
        // Cut, where it must be, with "…" on cells and pixels alike.
        let title = card_title(&ask.title, right.saturating_sub(area.x + 4), measure, bold);
        let mut cell = grid.label(area.x + 4, area.y + 1, &title.line, strong, right);
        let mut x = f32::from(area.x + 4) + measure.width(&title.line, bold);
        // The count of its further lines, quietly: apart from the words it asks, so a command
        // whose own words end the same way doesn't read as counted.
        let line_end = cell;
        if !title.mark.is_empty() {
            cell = grid.label_at(x, cell, area.y + 1, &title.mark, dim, right, 100);
            x += measure.width(&title.mark, Font::default());
        }
        // Which agent asked, by its tab's name, quietly after the sentence, where there's room
        // for some of it: cut short at a letter with "…", never mid-letter, on either tier.
        if let Some(tab) = &ask.tab {
            let room = (f32::from(right) - x).min(f32::from(right.saturating_sub(cell)));
            let width =
                |words: &str| (measure.width(words, Font::default())).max(grid_cells(words));
            let which = format!(" · {tab}");
            let tail = crate::agent_task::fit(&which, room, width);
            if tail.chars().count() > " · …".chars().count() + 2 {
                grid.label_at(x, cell, area.y + 1, &tail, dim, right, 100);
            }
        }
        let mut whole = title.whole
            && stands_in(grid, (area.x + 4, area.y + 1), &title.line)
            && stands_in(grid, (line_end, area.y + 1), &title.mark);
        // The agent's mark stands taller than the title's capitals: down 4 px, so the mark is
        // as far under the card's top as the buttons are over its foot. It stood 20 px under it.
        let down = measures::rows(4.0, measure).unwrap_or(0.0);
        grid.lift_since(title_from, -down);
        for (i, (line, quoted)) in self.lines.iter().enumerate() {
            let y = area.y + 2 + i as u16;
            let from = if *quoted { area.x + 4 } else { area.x + 2 };
            if *quoted {
                // A quote, with the accent's bar before it.
                let bar = Style {
                    fg: theme.accent,
                    painted: true,
                    ..base
                };
                grid.put_str(area.x + 2, y, "▎", bar, right);
                let bounds =
                    Bounds::cells(f32::from(area.x) + 2.3, f32::from(y) + 0.12, 0.14, 0.76);
                grid.panel(bounds, 0, Some(theme.accent), None);
            }
            let line = card_words(line, right.saturating_sub(from), measure, Font::default());
            grid.label(from, y, &line, if *quoted { base } else { dim }, right);
            whole &= stands_in(grid, (from, y), &line);
        }
        grid.lift_since(words, surface.card_lift(LAST, lead));
        // As far in from the card's right edge as its words are from its left. They ended
        // 33 px from the edge where the words start 24 in.
        let nudge = surface.card_button_nudge();
        let on = surface.pointer.and_then(|at| self.button_at(at, nudge));
        let buttons = grid.painted_so_far();
        for (i, (cells, x)) in self.buttons.iter().enumerate() {
            // Allow is the answer; Always Allow Here and Deny are the one quiet kind every
            // other action is. Deny was only its words, a third kind beside them.
            let (fill, fg) = if i + 1 == BUTTONS.len() {
                (theme.button, theme.button_text)
            } else {
                (theme.secondary(theme.popup, on == Some(i)), theme.text.fg)
            };
            let style = Style {
                fg,
                bg: fill,
                ..base
            };
            grid.large_button(*x, self.row(), cells, BUTTONS[i], fill, style);
        }
        grid.nudge_since(buttons, nudge);
        whole
    }
}

/// `line` in pieces that fit `room`, where it's one word, such as a path, that doesn't.
fn broken(line: String, room: f32, wide: &dyn Fn(&str) -> f32) -> Vec<String> {
    if wide(&line) <= room {
        return vec![line];
    }
    let mut pieces = vec![String::new()];
    for letter in line.chars() {
        let last = pieces.last_mut().expect("a piece");
        last.push(letter);
        if last.chars().count() > 1 && wide(last) > room {
            last.pop();
            pieces.push(letter.to_string());
        }
    }
    pieces
}

/// The card's words under its title: the task quoted, then what starting it means.
fn lines(measure: &dyn Measure, ask: &Consent, width: u16, rows: u16) -> Vec<(String, bool)> {
    // From after the bar to two columns short of the card's edge.
    let room = f32::from(width.saturating_sub(6));
    let mut lines = Vec::new();
    // Keep the filename visible on an ordinary task. Leave room for
    // the cost and buttons even when an agent sends a whole prompt.
    let limit = rows.saturating_sub(12).clamp(1, 5) as usize;
    // As wide as `card_words` takes it: a line that fits by its font alone lost words from its
    // middle, though the card had rows to spare for them.
    let font = Font::default();
    let wide = |line: &str| measure.width(line, font).max(grid_cells(line));
    let quote: Vec<String> = (measures::wrap_words(&ask.quoted, room, &wide).into_iter())
        .flat_map(|line| broken(line, room, &wide))
        .collect();
    for (i, line) in quote.iter().take(limit).enumerate() {
        if i + 1 == limit && quote.len() > limit {
            lines.push((cut_to(&quote[i..=i + 1].join(" "), room, measure), true));
        } else {
            lines.push((line.clone(), true));
        }
    }
    let note = measures::wrap_words(&ask.note, f32::from(width.saturating_sub(4)), &wide);
    lines.extend(note.into_iter().map(|line| (line, false)));
    lines
}

/// How many cells `text` takes in the grid, as `Grid::put_str` lays it: grapheme by grapheme,
/// so words the grid shapes otherwise than their letters count, as Arabic's لا, are counted
/// as it draws them.
pub fn grid_cells(text: &str) -> f32 {
    use unicode_segmentation::UnicodeSegmentation;
    use unicode_width::UnicodeWidthStr;
    text.graphemes(true)
        .map(UnicodeWidthStr::width)
        .sum::<usize>() as f32
}

/// What a card asks, as the grid can show it: a tab as "⇥", and every other control character
/// by its picture ("␛" for escape), as the grid draws them, so the card lays out, paints and
/// reads back the same words; a tab the grid drew as a space refused every approval (claude-1
/// and codex-106, for 0.39.2).
pub fn card_visible(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\t' => '⇥',
            '\0'..='\u{1f}' => char::from_u32(0x2400 + c as u32).unwrap_or('\u{fffd}'),
            '\u{7f}' => '\u{2421}',
            c if c.is_control() => '\u{fffd}',
            c => c,
        })
        .collect()
}

/// `text` as a card shows it in `room` cells from where it starts, on cells and on pixels
/// alike: made visible (`card_visible`), whole where it fits both, else cut in the middle with
/// "…", so its start and its end (a command's last flag, a path's file) both show and no cut
/// goes unmarked (claude-1 and codex-106, for 0.39.2).
pub fn card_words(text: &str, room: u16, measure: &dyn Measure, font: Font) -> String {
    let text = card_visible(text);
    let width = |words: &str| measure.width(words, font).max(grid_cells(words));
    let room = f32::from(room);
    if width(&text) <= room {
        return text;
    }
    let letters: Vec<char> = text.chars().collect();
    let mut keep = (letters.len().saturating_sub(1)).min(room.ceil() as usize);
    while keep > 0 {
        let head: String = letters[..keep.div_ceil(2)].iter().collect();
        let tail: String = letters[letters.len() - keep / 2..].iter().collect();
        let line = format!("{}…{}", head.trim_end(), tail.trim_start());
        if width(&line) <= room {
            return line;
        }
        keep -= 1;
    }
    if width("…") <= room {
        "…".to_string()
    } else {
        String::new()
    }
}

/// The fewest cells a card's title may have and the card still grant: in fewer, too little of
/// what it asks shows to be read, and the card says to make the window larger (claude-1's floor
/// for 0.39.2).
pub const TITLE_FLOOR: u16 = 24;

/// A card's title as it shows it: its first line, and the count of the lines past it, drawn
/// quietly after it, apart from the words it asks.
pub struct CardTitle {
    pub line: String,
    /// " … 2 more lines", or nothing for a title of one line.
    pub mark: String,
    /// All of it shows, its first line whole or marked where cut and every further line
    /// counted, in at least `TITLE_FLOOR` cells: a card whose title isn't grants nothing.
    pub whole: bool,
}

/// A card's title as it shows it in `room` cells: its first line, cut as `card_words` cuts,
/// and the lines past it counted ("… 2 more lines"), laid out first so the count is never
/// cut, so a command of several lines never reads as its first. Whether all of it shows is
/// said, never guessed from the words: a command's own "+2" counts nothing.
pub fn card_title(title: &str, room: u16, measure: &dyn Measure, font: Font) -> CardTitle {
    let mut lines = title.lines();
    let first = lines.next().unwrap_or("");
    let more = lines.count();
    let floor = room >= TITLE_FLOOR;
    if more == 0 {
        let line = card_words(first, room, measure, font);
        return CardTitle {
            line,
            mark: String::new(),
            whole: floor,
        };
    }
    let mark = format!(" … {more} more line{}", if more == 1 { "" } else { "s" });
    let marked = measure.width(&mark, font).max(grid_cells(&mark)).ceil() as u16;
    if floor && room >= marked + 4 {
        return CardTitle {
            line: card_words(first, room - marked, measure, font),
            mark,
            whole: true,
        };
    }
    CardTitle {
        line: card_words(first, room, measure, font),
        mark: String::new(),
        whole: false,
    }
}

/// Whether row `y` of `grid` shows `line` whole from column `x`: what a card drew there, read
/// back from its cells. Where it doesn't, the card wasn't shown whole (claude-1's rule for
/// 0.39.2).
pub fn stands_in(grid: &Grid, (x, y): (u16, u16), line: &str) -> bool {
    if y >= grid.height() {
        return false;
    }
    let mut shown = String::new();
    for column in x..grid.width() {
        shown.push_str(&grid.cell(column, y).symbol);
    }
    shown.starts_with(line.trim_end())
}

/// `text` cut with an ellipsis to fit `room` cells, its closing quote kept.
fn cut_to(text: &str, room: f32, measure: &dyn Measure) -> String {
    let font = Font::default();
    let wide = |words: &str| measure.width(words, font).max(grid_cells(words));
    if wide(text) <= room {
        return text.to_string();
    }
    let mut cut: String = text.to_string();
    while !cut.is_empty() && wide(&format!("{cut}…\"")) > room {
        cut.pop();
    }
    let cut = cut.trim_end().trim_end_matches(['.', ',', ';', ':']);
    format!("{cut}…\"")
}

#[cfg(test)]
mod tests {
    use super::*;
    use cellix_render::FontMeasure;

    /// With room for more rows, no word of the task or of what it means is cut out, whatever
    /// the font: a line that fitted by its letters and not by its cells lost its middle.
    #[test]
    fn a_card_that_asks_to_start_an_agent_shows_every_word_it_has_room_for() {
        let measure = FontMeasure::new(19, 56).with_type_row(40);
        let path = "crates/a_very_long_folder_name/with_a_very_long_file_name_in_it.rs";
        let ask = Consent {
            quoted: format!("as reviewer: \"Review the changes in {path}. Say what is wrong.\""),
            note: "It runs as you do, in this folder, and costs its own tokens.".into(),
            ..Default::default()
        };
        for width in [36u16, 44, 52, 64] {
            let lines = lines(&measure, &ask, width, 60);
            let said = |of: bool| -> String {
                (lines.iter().filter(|(_, quoted)| *quoted == of))
                    .map(|(line, quoted)| {
                        let room = width - if *quoted { 6 } else { 4 };
                        let shown = card_words(line, room, &measure, Font::default());
                        assert_eq!(shown, *line, "{width} columns");
                        shown.replace(' ', "")
                    })
                    .collect()
            };
            assert_eq!(said(false), ask.note.replace(' ', ""), "{width} columns");
            let quoted = said(true);
            let whole = quoted == ask.quoted.replace(' ', "");
            assert!(
                whole || quoted.ends_with("…\""),
                "{width} columns: {quoted}"
            );
        }
    }
}
