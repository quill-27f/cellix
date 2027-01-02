//! The shared ACP composer. The session owns editing, each window wraps the draft.
use crate::look::Look;
use cellix_render::{Bounds, Font, Grid, Icon, Rect, Style};

const BOX_ROOM: f32 = 0.12;

pub struct Composer<'a> {
    pub name: &'a str,
    pub ended: bool,
    pub text: &'a str,
    pub anchor: usize,
    pub caret: usize,
}

impl Composer<'_> {
    pub fn draw(&self, grid: &mut Grid, field: Rect, keys: bool, look: Look) {
        if field.w < 3 || field.h == 0 {
            return;
        }
        let Look { measure, theme } = look;
        let (name, ended, text) = (self.name, self.ended, self.text);
        let edge = if keys && !ended {
            theme.accent
        } else {
            theme.field_line()
        };
        let tall = f32::from(field.h) + BOX_ROOM * 2.0;
        let outline = Bounds::cells(
            f32::from(field.x),
            f32::from(field.y) - BOX_ROOM,
            f32::from(field.w),
            tall,
        );
        let writing = Style {
            bg: theme.text.bg,
            ..theme.text
        };
        grid.fill(field, writing);
        let from = grid.painted_so_far();
        grid.panel(outline, 22, Some(theme.text.bg), Some(edge));
        grid.tag_since(
            from,
            cellix_render::RegionKind::Field,
            outline,
            cellix_render::region::key(("acp-input", field.x)),
        );

        let words_end = field.right().saturating_sub(1);
        if text.is_empty() {
            let quiet = Style {
                fg: theme.gutter.fg,
                ..writing
            };

            // Ended, nothing typed reaches it until it starts again, and the box says so.
            let hint = if ended {
                "Start again to send".to_string()
            } else {
                format!("Message {name}")
            };
            grid.label(field.x + 1, field.y, &hint, quiet, words_end);
        }
        let rows =
            crate::threads::wrap_spans(text, f32::from(field.w.saturating_sub(2).max(1)), measure);
        let caret = text.floor_char_boundary(self.caret);
        let on = rows
            .iter()
            .rposition(|(start, _)| *start <= caret)
            .unwrap_or(0);
        let shown = (on + 1).saturating_sub(field.h as usize);
        let anchor = text.floor_char_boundary(self.anchor);
        let selection = (keys && anchor != caret).then(|| (anchor.min(caret), anchor.max(caret)));
        let x = field.x + 1;
        for (offset, &(start, end)) in rows.iter().skip(shown).take(field.h as usize).enumerate() {
            let y = field.y + offset as u16;
            let row = &text[start..end];
            let mark = |grid: &mut Grid, drawn| {
                if let Some((a, b)) = selection {
                    let range = (a.clamp(start, end) - start, b.clamp(start, end) - start);
                    crate::palette::box_selection(
                        grid,
                        (f32::from(x), x, y),
                        row,
                        range,
                        (100, words_end, crate::palette::ROWS_SELECTION_INSET),
                        writing.bg,
                        (measure, theme),
                        drawn,
                    );
                }
            };
            mark(grid, false);
            grid.label(x, y, row, writing, words_end);
            mark(grid, true);
        }
        if keys {
            let (start, end) = rows.get(on).copied().unwrap_or_default();
            let before = &text[start..caret.clamp(start, end)];
            let mut at = f32::from(x) + measure.width(before, Font::default());
            if !measure.in_cells() {
                let row = &text[start..end];
                let advances = measure.advances(row, Font::default());
                at += crate::palette::caret_nudge_in(
                    row,
                    &advances,
                    before.chars().count(),
                    selection.is_some(),
                )
                .unwrap_or(-0.2);
            }
            grid.set_caret(at, field.y + (on - shown) as u16, 0.62);
        }
    }
}

/// The mark before a tool call or a step, one meaning each wherever it stands.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// Under way: turning, in the accent.
    Turning,
    /// What's being done now, in a plan: the accent's dot.
    Current,
    /// Not begun, or left: a quiet dot.
    Waiting,
    /// What the card asks the person about: the attention colour's dot.
    Asking,
    Done,
    Failed,
}

impl Mark {
    /// A tool call's or a step's mark in the column before its words, every kind centred on
    /// one line down the column (the ui-expert: the ✓ stood 6 px left of the dots).
    pub fn draw(self, grid: &mut Grid, (x, y): (u16, u16), theme: &crate::theme::Theme) {
        let base = theme.sidebar;
        let size = crate::measures::WAIT_SPIN;
        let at = f32::from(x);
        match self {
            Mark::Turning => grid.spinner(at + 0.45, y, size, theme.accent, base),
            Mark::Current => grid.dot(at + 0.4, y, size, theme.accent, base),
            Mark::Waiting => grid.dot(at + 0.4, y, size, theme.gutter.fg, base),
            Mark::Asking => grid.dot(at + 0.4, y, size, theme.attention, base),
            Mark::Done => grid.glyph(at + 0.22, y, Icon::Check, theme.git_added, "✓", base),
            Mark::Failed => grid.glyph(at + 0.22, y, Icon::CircleX, theme.error, "✗", base),
        }
    }
}

pub fn panel(grid: &mut Grid, talk: Rect, tool: bool, theme: &crate::theme::Theme) {
    panel_with_top(grid, talk, tool, theme, 0.18);
}

/// A request flush with the program strip, as one that fills its `space` is, must leave the
/// strip's underline clear. Inset just the paint so a one-row command still fits on both tiers.
pub(crate) fn request_panel(grid: &mut Grid, talk: Rect, space: Rect, theme: &crate::theme::Theme) {
    let pad = if talk.y <= space.y { -0.18 } else { 0.18 };
    panel_with_top(grid, talk, false, theme, pad);
}

fn panel_with_top(grid: &mut Grid, talk: Rect, tool: bool, theme: &crate::theme::Theme, pad: f32) {
    let from = f32::from(talk.y);
    let inset = if tool { -0.75 } else { 0. };
    let block = Bounds::cells(
        f32::from(talk.x) + inset,
        from - pad,
        f32::from(talk.w) - 2. * inset,
        f32::from(talk.h) + (0.18 + pad),
    );
    let start = grid.painted_so_far();
    let fill = if tool {
        theme.quiet_button(theme.sidebar.bg)
    } else {
        theme.popup
    };
    grid.panel(block, 12, Some(fill), None);
    grid.tag_since(
        start,
        cellix_render::RegionKind::Card,
        block,
        cellix_render::region::key(("acp", block, tool)),
    );
    if !tool {
        let bar = Bounds::cells(
            f32::from(talk.x),
            from - pad,
            0.14,
            f32::from(talk.h) + (0.18 + pad),
        );
        grid.panel(bar, 0, Some(theme.accent), None);
    }
}

/// Position of the visible request rows within a longer tool call.
pub fn scroll_bar(
    grid: &mut cellix_render::Grid,
    well: cellix_render::Rect,
    top: usize,
    count: usize,
    painted: bool,
    theme: &crate::theme::Theme,
) {
    use cellix_render::{Bounds, Style};
    let y = well.y;
    // The bar: where the rows in view stand among them all.
    let track = f32::from(well.h);
    let total = count as f32;
    let thumb = (track * track / total).max(1.0);
    let start = (track - thumb) * top as f32 / (total - track).max(1.0);
    let column = well.right().saturating_sub(1);
    if painted {
        let bounds = Bounds::cells(f32::from(column) + 0.35, f32::from(y) + start, 0.3, thumb);
        grid.panel(bounds, 2, Some(theme.scrollbar), None);
    } else {
        let style = Style {
            fg: theme.scrollbar,
            bg: theme.well,
            ..theme.bar
        };
        let from = start.round() as u16;
        for row in from..(from + thumb.round().max(1.0) as u16).min(well.h) {
            grid.put_str(column, y + row, "▐", style, column + 1);
        }
    }
}

pub const CARD_READY: &str = "Nothing was done: Allow wasn't lit yet. Press it again";

/// Lets a prompt go that waits for its turn's checkpoint.
pub const SEND_WITHOUT: &str = "Send Without It";
/// What the status line says of such a prompt, the longest that fits.
pub const SAVING: [&str; 3] = [
    "Saving a checkpoint before it's sent",
    "Saving a checkpoint",
    "Saving\u{2026}",
];

pub fn saving(room: f32, measure: &dyn cellix_render::Measure) -> &'static str {
    SAVING
        .into_iter()
        .find(|s| {
            measure
                .width(s, cellix_render::Font::default())
                .max(s.chars().count() as f32)
                <= room
        })
        .unwrap_or(SAVING[2])
}

pub const CARD_CHANGED: &str = "Nothing was done: the question changed just before the press";

pub const CARD_JUST_CAME: &str =
    "Nothing was done: that question just came up. Press again once you've read it";

/// Whether a permission card's heading says it's about a command.
pub fn asks_command(heading: &str) -> bool {
    heading.ends_with(" asks to run a command")
}

/// What a card folded up to one row says.
pub fn folded_words(command: bool) -> &'static str {
    if command {
        "Make room to read the command"
    } else {
        "Make room to read what it asks"
    }
}

/// Where the permission card has no room for even one row.
pub fn cramped_words(command: bool, maxed: bool) -> &'static str {
    match (command, maxed) {
        (true, false) => "Make this pane taller to read the command",
        (true, true) => "Make the window taller to read the command",
        (false, false) => "Make this pane taller to read what it asks",
        (false, true) => "Make the window taller to read what it asks",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A card that fills the pane starts under its tab row's line, beside the file or under it;
    /// one with talk above it stands out a little into the row above.
    #[test]
    fn a_request_that_fills_the_pane_stays_off_the_tab_rows_line() {
        let theme = crate::theme::Theme::default();
        for top in [1, 24] {
            let space = Rect::new(0, top, 60, 12);
            for (down, over) in [(0, false), (3, true)] {
                let mut grid = Grid::new(60, 40, theme.bar);
                let talk = Rect::new(0, top + down, 60, 12 - down);
                request_panel(&mut grid, talk, space, &theme);
                let card = grid.regions()[0].bounds;
                let row = Bounds::cells(0., f32::from(talk.y), 1., 1.);
                assert_eq!(card.y < row.y, over, "{top} {down}: {card:?}");
            }
        }
    }
}
