//! Find in a file, a terminal's output or a list, and the bar it's typed in at the top right
//! of what it looks through, drawn here so every route draws the same bar (#115).

use cellix_core::pattern::{Options, SWITCHES, char_ranges};
use cellix_render::{Bounds, Grid, Icon, Measure, Rect, Style};

use crate::field::TextBox;
use crate::icons::draw_icon;
use crate::palette::{Input, input, input_press, raised_bar};
use crate::theme::Theme;

/// Most matches kept, so a one-letter search in a huge file stays quick.
pub const MAX_MATCHES: usize = 10_000;
/// Columns of the bar, where the pane is wide enough.
pub const WIDTH: u16 = 58;
/// Columns of each of its icon buttons.
pub const BUTTON: u16 = 2;
pub const BUTTONS: [Icon; 3] = [Icon::ArrowUp, Icon::ArrowDown, Icon::Close];
/// Columns for the chevron that shows the replace row.
pub const CHEVRON: u16 = 2;
/// Columns kept for the bar's count, "12 of 340" or "No results".
pub const COUNT: u16 = 11;
/// Columns for each of the switches at the field's end.
pub const SWITCH: u16 = 3;
/// The three search switches, three columns each.
pub const SWITCHES_WIDTH: u16 = SWITCH * SWITCHES.len() as u16;
/// What each button is called, in order, since they're only icons and marks.
pub const NAMES: [&str; 6] = [
    "Previous Match (Shift+Enter)",
    "Next Match (Enter)",
    "Close (Escape)",
    "Toggle Replace (Ctrl+R)",
    "Replace (Enter)",
    "Replace All (Alt+Enter)",
];

/// A screen Find looks through that isn't a file or a terminal: everything it lists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Looked {
    /// The list in front of the side pane.
    #[default]
    Pane,
    /// The changes Review shows.
    Review,
    /// The Task page: its timeline and the step beside it.
    Task,
}

/// Find in the current file, and replace when that row is open. Matches are char ranges.
#[derive(Debug, Default)]
pub struct Find {
    /// What's looked for: its caret stands at its end as it opens.
    pub query: TextBox,
    pub matches: Vec<(usize, usize)>,
    pub current: usize,
    pub options: Options,
    /// What matches become, while the replace row shows.
    pub replace: Option<TextBox>,
    /// The replace field has the keyboard.
    pub in_replace: bool,
    /// Why the query can't be searched for, as a regular expression that doesn't parse.
    pub invalid: Option<String>,
    /// It looks through the terminal tab in front of the side pane, not a file. Matches are
    /// char ranges of all its lines joined, the scrollback's first.
    pub pane: bool,
    /// It looks through the list in front of the side pane: comments, the Inbox, problems,
    /// agents or a build's log. Matches are char ranges of `rows` joined.
    pub listed: bool,
    /// Every row that list holds, as it draws them from its top, not only those in view.
    pub rows: Vec<String>,
    /// Which screen `listed` looks through.
    pub looked: Looked,
    /// It only finds: a state window's, whose server finds but doesn't replace (before 1.39).
    pub finds_only: bool,
    /// Neither box has the keyboard: a state window's bar while the file has it.
    pub idle: bool,
    /// How many of `rows` each part of that screen has: a part scrolls on its own, as the
    /// Task page's two columns do.
    pub parts: Vec<usize>,
}

impl Find {
    /// Whether what it looks through can have its matches replaced: a file, not a terminal's
    /// output or a list. Only then does its bar have the chevron that opens the replace row.
    pub fn replaces(&self) -> bool {
        !self.pane && !self.listed && !self.finds_only
    }

    /// Searches again, keeping to the first match at or after `from`.
    pub fn search(&mut self, text: &str, from: usize) {
        self.matches.clear();
        self.invalid = None;
        match self.options.matcher(&self.query) {
            Ok(matcher) => self.matches = char_ranges(&matcher, text, MAX_MATCHES),
            Err(why) if !self.query.is_empty() => self.invalid = Some(why),
            Err(_) => {}
        }
        self.current = self.matches.iter().position(|m| m.0 >= from).unwrap_or(0);
    }

    /// The field that has the keyboard.
    pub fn field_mut(&mut self) -> &mut TextBox {
        match &mut self.replace {
            Some(with) if self.in_replace => with,
            _ => &mut self.query,
        }
    }

    /// The field that has the keyboard, to read.
    pub fn field(&self) -> &TextBox {
        match &self.replace {
            Some(with) if self.in_replace => with,
            _ => &self.query,
        }
    }

    /// Where the caret is in the query, in bytes.
    pub fn caret(&self) -> usize {
        self.query.caret()
    }

    /// Where the caret is in what matches become.
    pub fn replace_caret(&self) -> usize {
        self.replace.as_ref().map_or(0, TextBox::caret)
    }

    /// A key for the field that has the keyboard, which edits it as any text box is edited.
    /// Returns whether the query changed, and so is to be looked for again.
    pub fn key(&mut self, key: cellix_input::KeyEvent) -> bool {
        let was = self.query.text().to_string();
        self.field_mut().line_key(key);
        self.query != was
    }

    /// Puts what's pasted in at the caret of the field that has the keyboard.
    pub fn paste(&mut self, pasted: &str) {
        self.field_mut().insert(pasted);
    }

    pub fn step(&mut self, delta: isize) {
        let count = self.matches.len() as isize;
        if count > 0 {
            self.current = (self.current as isize + delta).rem_euclid(count) as usize;
        }
    }

    /// Each match in a list's rows, in order, as (the part it's in, where it starts in its
    /// row, its letters): what tells which of them a match on screen is.
    pub fn listed_matches(&self) -> Vec<(usize, usize, String)> {
        let mut starts = Vec::with_capacity(self.rows.len());
        let mut at = 0;
        for row in &self.rows {
            starts.push(at);
            at += row.chars().count() + 1;
        }
        self.matches
            .iter()
            .map(|&(start, end)| {
                let row = starts.partition_point(|s| *s <= start).saturating_sub(1);
                let from = start - starts.get(row).copied().unwrap_or(0);
                let letters = self.rows.get(row).map_or_else(String::new, |r| {
                    r.chars().skip(from).take(end - start).collect()
                });
                (self.part_of(row), from, letters)
            })
            .collect()
    }

    /// The row of its own part that match `index` starts in.
    pub fn row_in_part(&self, index: usize) -> usize {
        let Some(&(start, _)) = self.matches.get(index) else {
            return 0;
        };
        let mut at = 0;
        let mut row = 0;
        for (n, text) in self.rows.iter().enumerate() {
            let next = at + text.chars().count() + 1;
            if start < next {
                row = n;
                break;
            }
            at = next;
        }
        let part = self.part_of(row);
        row - self.parts.iter().take(part).sum::<usize>()
    }

    /// The part of the screen that row of `rows` is in.
    fn part_of(&self, row: usize) -> usize {
        let mut before = 0;
        for (part, rows) in self.parts.iter().enumerate() {
            before += rows;
            if row < before {
                return part;
            }
        }
        self.parts.len().saturating_sub(1)
    }

    pub fn selected(&self) -> Option<(usize, usize)> {
        self.matches.get(self.current).copied()
    }

    pub fn count_label(&self) -> String {
        count_of(self.current, self.matches.len(), self.invalid.is_some())
    }
}

/// What the bar's count says: which match of how many it's on, or why there are none.
pub fn count_of(current: usize, matches: usize, invalid: bool) -> String {
    if invalid {
        "Invalid".to_string()
    } else if matches == 0 {
        "No results".to_string()
    } else {
        format!("{} of {}", current + 1, matches)
    }
}

/// The bar over `screen`, at its top right `end` columns in from its edge, as wide as it has
/// room for: one row, or two while the replace row shows. Just its rows: the panel is painted
/// around them, so it's no taller than it needs.
pub fn bar_area(screen: Rect, end: u16, replacing: bool) -> Rect {
    let width = WIDTH.min(screen.w.saturating_sub(end * 2));
    let x = screen.right().saturating_sub(width + end).max(screen.x);
    Rect::new(x, screen.y + 1, width, if replacing { 2 } else { 1 })
}

/// Columns beside the bar too few for what's under it to read as anything.
const SLIVER: u16 = 4;

/// Clears the column or two a pane narrower than the bar leaves of what's under it either side:
/// the ends of a terminal's line stuck out of it. Before the bar, what's painted there is covered
/// too, as a list's words are. After it the sheet's line stands in the last column, which a cover
/// would take away with them.
pub fn clear_beside(grid: &mut Grid, screen: Rect, area: Rect, theme: &Theme) {
    let left = area.x.saturating_sub(screen.x);
    let right = screen.right().saturating_sub(area.right());
    for y in area.y..area.bottom() {
        if left > 0 && left < SLIVER {
            grid.fill(Rect::new(screen.x, y, left, 1), theme.sidebar);
            let (x, w) = (f32::from(screen.x), f32::from(left));
            let ground = Bounds::cells(x, f32::from(y), w, 1.0);
            grid.panel(ground, 0, Some(theme.sidebar.bg), None);
        }
        if right > 0 && right < SLIVER {
            grid.fill(Rect::new(area.right(), y, right, 1), theme.sidebar);
            // A list's button under the bar stuck out of it: covered, but for the sheet's line.
            let (x, w) = (f32::from(area.right()), f32::from(right) - 0.25);
            let ground = Bounds::cells(x, f32::from(y), w, 1.0);
            grid.panel(ground, 0, Some(theme.sidebar.bg), None);
        }
    }
}

/// Rows a terminal in `screen` is drawn lower while the match Find is on, in the program's `row`
/// at `zoom` percent, would be under the `bar`: the rows down to the bar's foot and one of air.
/// Its program keeps its size, so its last rows are out of sight until Find moves on. Where that
/// would put the match out of sight too, only as much as keeps it in sight.
pub fn lift(screen: Rect, bar: Rect, row: i32, zoom: u16) -> u16 {
    // The bar stands a row under the screen's top, which it leaves in sight.
    let covered = bar.bottom().saturating_sub(screen.y);
    // Where the match's row is drawn, in the window's rows: zoomed, a program's rows are smaller
    // or larger than the window's, and compared row for row, one drawn under the bar was taken
    // to be clear of it (Codex, batch 7's review, 9).
    let scale = f32::from(zoom) / 100.0;
    let (top, foot) = (row as f32 * scale, (row + 1) as f32 * scale);
    let under = foot > f32::from(bar.y.saturating_sub(screen.y)) && top < f32::from(covered);
    if !under {
        return 0;
    }
    // Drawn that much lower, whether the match's row is still drawn: on a terminal four rows
    // high the bar and its air left one row, and the match on the second was cut off.
    let fits = |lift: u16| {
        let room = (screen.w, screen.h.saturating_sub(lift));
        lift < screen.h && row < i32::from(crate::zoom::program_size(room, zoom).1)
    };
    // Lower by as much as clears the bar with `air` rows under it.
    let clear = |air: u16| (f32::from(covered + air) - top).ceil().max(0.0) as u16;
    // The whole screen under the bar and a row of air: right under, the panel's foot was 7 px
    // over a "$" (ui-expert, 108-terminal-find-first). Else just the match, with its air, or,
    // where even that doesn't fit, right under the bar.
    [covered + 1, clear(1), clear(0)]
        .into_iter()
        .find(|&lift| fits(lift))
        .unwrap_or(0)
}

/// The bar's parts: the field, where the switches start inside it, and where the count and
/// then the buttons start. A chevron stands before the field where there's something to
/// replace, and the replace row's field is as wide, with its two buttons straight after.
/// Without one, in a terminal or a list, the field starts where the chevron would: its empty
/// slot was 54 px before the field.
pub fn layout(area: Rect, chevron: bool) -> (Rect, u16, u16, u16) {
    let first = area.right() - BUTTON * BUTTONS.len() as u16 - 1;
    let count = first.saturating_sub(COUNT);
    let left = area.x + 1 + if chevron { CHEVRON } else { 0 };
    let field = Rect::new(left, area.y, count.saturating_sub(left + 1), 1);
    let switches = field.right().saturating_sub(SWITCHES_WIDTH + 1);
    (field, switches, count, first)
}

/// What the bar's query box shows on its `line`. The switches stand inside its end, from
/// `switches`, and its words and caret stop short of them.
pub fn query_input<'a>(find: &'a Find, line: Rect, switches: u16, theme: &Theme) -> Input<'a> {
    Input {
        text: &find.query,
        hint: "Find",
        focused: !find.in_replace && !find.idle,
        behind: theme.popup,
        caret: find.caret(),
        kept: line.right().saturating_sub(switches),
        selection: find.query.selection(),
    }
}

/// What the bar's replace box shows, while its row is open.
pub fn replacement_input<'a>(find: &'a Find, theme: &Theme) -> Option<Input<'a>> {
    Some(Input {
        text: find.replace.as_deref()?,
        hint: "Replace",
        focused: find.in_replace && !find.idle,
        behind: theme.popup,
        caret: find.replace_caret(),
        kept: 0,
        selection: find.replace.as_ref().and_then(TextBox::selection),
    })
}

/// One of the bar's icon buttons, with a wash under the pointer and a lit chip when on.
fn button(
    grid: &mut Grid,
    cell: Rect,
    (icon, lit): (Icon, bool),
    hover: Option<(u16, u16)>,
    theme: &Theme,
) {
    let hovered = hover.is_some_and(|h| cell.contains(h.0, h.1));
    let chip = Bounds::inset(cell, 0.1, 0.1);
    if lit {
        grid.panel(chip, 14, Some(theme.pick), Some(theme.focus));
    } else if hovered {
        grid.panel(chip, 14, Some(theme.popup_hover), None);
    }
    let base = Style {
        fg: theme.text.fg,
        bg: if lit { theme.pick } else { theme.popup },
        ..theme.bar
    };
    // An arrow, a chevron or a × fills half its box, so it takes the box of an icon beside a
    // name, as the two replace icons take a chip icon's.
    draw_icon(
        grid,
        (icon, cellix_render::GLYPH),
        cell,
        theme.text.fg,
        base,
    );
}

/// Draws the bar in `area`, as `bar_area` places it, with `count` beside the field:
/// `Find::count_label`, or where something else found the matches, its own.
pub fn draw_bar(
    grid: &mut Grid,
    area: Rect,
    (find, count): (&Find, &str),
    hover: Option<(u16, u16)>,
    (measure, theme): (&dyn Measure, &Theme),
) {
    raised_bar(grid, area, theme);
    let (line, switches, count_x, first) = layout(area, find.replaces());
    let chevron = if find.replace.is_some() {
        Icon::ChevronDown
    } else {
        Icon::ChevronRight
    };
    let toggle = Rect::new(area.x + 1, area.y, CHEVRON, 1);
    // Nothing to replace in a terminal's output, so no chevron to open that row.
    if find.replaces() {
        button(grid, toggle, (chevron, false), hover, theme);
    }
    input(
        grid,
        line,
        &query_input(find, line, switches, theme),
        measure,
        theme,
    );
    let base = Style {
        fg: theme.popup_dim,
        bg: theme.popup,
        ..theme.bar
    };
    // Inside the field's end, as VS Code has them.
    draw_switches(
        grid,
        (switches, area.y),
        find.options,
        hover,
        Style {
            bg: theme.input,
            ..base
        },
        theme,
        measure,
    );
    grid.label(count_x + 1, area.y, count, base, first);
    // On the line of the words in the box beside it, which are raised.
    grid.drop_last(-crate::measures::field_lift(measure));
    let mut x = first;
    for icon in BUTTONS {
        button(
            grid,
            Rect::new(x, area.y, BUTTON, 1),
            (icon, false),
            hover,
            theme,
        );
        x += BUTTON;
    }
    if let Some(text) = replacement_input(find, theme) {
        let row = Rect::new(line.x, area.y + 1, line.w, 1);
        input(grid, row, &text, measure, theme);
        let mut x = row.right() + 1;
        for icon in [Icon::Replace, Icon::ReplaceAll] {
            button(
                grid,
                Rect::new(x, area.y + 1, BUTTON, 1),
                (icon, false),
                hover,
                theme,
            );
            x += BUTTON;
        }
    }
}

/// What a press on the bar lands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The query box, at the letter pressed: where its caret goes.
    Query(usize),
    /// The replace box, at the letter pressed.
    Replacement(usize),
    /// The chevron that shows or hides the replace row.
    Toggle,
    /// One of the three switches.
    Switch(usize),
    Previous,
    Next,
    Close,
    /// Replace, or Replace All, on the replace row.
    Replace(bool),
    /// Elsewhere on the bar, which takes the press and does nothing with it.
    Bar,
}

/// What a press at `(x, y)`, `fine_x` columns across, lands on in the bar in `area`.
pub fn part_at(
    area: Rect,
    find: &Find,
    (x, y, fine_x): (u16, u16, f32),
    (measure, theme): (&dyn Measure, &Theme),
) -> Option<Part> {
    if !area.contains(x, y) {
        return None;
    }
    let (field, switches, _, first) = layout(area, find.replaces());
    if y == area.y + 1 {
        let row = Rect::new(field.x, y, field.w, 1);
        let buttons = field.right() + 1;
        return Some(match replacement_input(find, theme) {
            Some(text) if row.contains(x, y) => {
                Part::Replacement(input_press(row, &text, fine_x, measure))
            }
            Some(_) if x >= buttons && x < buttons + 2 * BUTTON => {
                Part::Replace(x >= buttons + BUTTON)
            }
            _ => Part::Bar,
        });
    }
    let toggle = Rect::new(area.x + 1, area.y, CHEVRON, 1);
    Some(if find.replaces() && toggle.contains(x, y) {
        Part::Toggle
    } else if field.contains(x, y) && x < switches {
        let query = query_input(find, field, switches, theme);
        Part::Query(input_press(field, &query, fine_x, measure))
    } else if x >= switches && x < switches + SWITCHES_WIDTH {
        Part::Switch(usize::from((x - switches) / SWITCH))
    } else if x >= first {
        match (x - first) / BUTTON {
            0 => Part::Previous,
            1 => Part::Next,
            _ => Part::Close,
        }
    } else {
        Part::Bar
    })
}

/// The three switches from `at`, each lit while it's on. The search panel draws them too.
pub fn draw_switches(
    grid: &mut Grid,
    at: (u16, u16),
    options: Options,
    hover: Option<(u16, u16)>,
    base: Style,
    theme: &Theme,
    measure: &dyn Measure,
) {
    let (x, y) = at;
    for (index, label) in SWITCHES.iter().enumerate() {
        let left = x + index as u16 * SWITCH;
        let cell = Rect::new(left, y, SWITCH, 1);
        let on = options.is_on(index);
        let hovered = hover.is_some_and(|h| cell.contains(h.0, h.1));
        // Off has no chip, hover a quiet one, and on the selection's colour with a focus edge,
        // so the three states never read alike.
        // Inside the field's box, 3 px from its edges. Its letters are in its middle from
        // side to side, where two letters of 13 pt stood against its right edge, and on the
        // line of the words typed in the box, which are raised.
        let lift = crate::measures::field_lift(measure);
        // Under the 0.7 of a row at which a chip grows with the row: grown, on a taller row,
        // it stood on the box's own line top and bottom.
        let chip = Bounds::inset(cell, 0.15, 0.155);
        let chip = Bounds {
            y: chip.y - cellix_render::units(lift / 2.0),
            ..chip
        };
        if on {
            grid.panel(chip, 14, Some(theme.pick), Some(theme.focus));
        } else if hovered {
            grid.panel(chip, 14, Some(theme.popup_hover), None);
        }
        let style = Style {
            fg: if on { theme.text.fg } else { theme.gutter.fg },
            bg: if on { theme.pick } else { base.bg },
            painted: true,
            ..base
        };
        grid.put_str(left + 1, y, label, style, left + SWITCH);
        let middle = f32::from(left) + f32::from(SWITCH) / 2.0;
        grid.centred_text(middle, f32::from(y) - lift, label, style.fg, 100);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(query: &str, text: &str, from: usize) -> Find {
        let mut find = Find {
            query: query.into(),
            ..Find::default()
        };
        find.search(text, from);
        find
    }

    #[test]
    fn matches_ignore_case_and_count_in_chars() {
        let found = find("cafÉ", "é café CAFÉ", 0);
        assert_eq!(found.matches, vec![(2, 6), (7, 11)]);
    }

    #[test]
    fn stepping_wraps_around() {
        let mut found = find("a", "a a a", 3);
        assert_eq!(found.current, 2);
        found.step(1);
        assert_eq!(found.current, 0);
        found.step(-1);
        assert_eq!(found.count_label(), "3 of 3");
    }

    #[test]
    fn nothing_found_says_so() {
        assert_eq!(find("z", "a", 0).count_label(), "No results");
        assert_eq!(find("", "a", 0).selected(), None);
    }
}
