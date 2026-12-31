//! The Explorer's tree, drawn the same on a frame window and a state window (#115 step 4): its
//! header, the folder's name with the branch's picker, and its rows, each a file or folder
//! with its depth, chevron, icon, name and git letter. A window says what each row is and
//! keeps what's chosen and where it's scrolled; this draws them.

use cellix_render::{Bounds, Font, Grid, Icon, Measure, Paint, Rect, RegionKind, Style, region};

use cellix_input::Command;

use crate::look::Look;
use crate::measures;

/// Rows above the tree: the EXPLORER title and the folder name.
pub const HEADER_ROWS: u16 = 1;
const BRANCH_SIZE: u8 = 90;
/// Columns from the branch's chip's edge to its name: the air the bottom bar's branch button
/// keeps, and the branch's mark, as that button has it (to-do 122).
const BRANCH_LEAD: f32 = 0.6 + 1.95;
/// Columns after the name: half a column, the chevron, and the chevron's own air.
const BRANCH_TAIL: f32 = 0.5 + BRANCH_CHEVRON + 0.8;
/// Columns the branch's chip takes besides the name.
const BRANCH_ROOM: f32 = BRANCH_LEAD + BRANCH_TAIL;
const BRANCH_CHEVRON: f32 = 0.9;
/// Columns from the end of the folder's name to the branch's chip.
const BRANCH_GAP: f32 = 1.5;
/// Rows the branch's picker stands higher than its row's middle, so its words, a size over the
/// folder's name's, stand on the name's baseline: a device pixel at 36 and 37 px lines.
const BRANCH_BASELINE: f32 = 0.02;
/// What the branch's picker is called, as a control.
pub const BRANCH_LABEL: &str = "Switch Branch";
/// The folder's letters the header keeps before the branch gives way too, and the fewest it
/// keeps where the branch would otherwise show fewer than `BRANCH_LEAST` letters.
const TITLE_LEAST: usize = 8;
const TITLE_TINY: usize = 4;
/// The branch's letters, "…" among them, the header keeps before the name gives the rest.
const BRANCH_LEAST: usize = 6;

/// What the Explorer's header shows in `area`'s first row: the folder's name, and the branch
/// with where its letters start and where its chip ends, each cut with "…" to fit inside the
/// sidebar. The name gives way first, to eight letters; the branch then, cut in its middle so
/// its end, what tells branches apart, stays; and the name to four letters where the branch
/// would keep fewer than six. A cut branch's chip runs to the header's end. Measured as drawn:
/// by the cells, a long name pushed the branch to its first letter, with its chip still the
/// whole name's width past the sidebar's edge (to-do 122). Four letters of the name read as
/// nothing, and a branch cut at its end lost its distinguishing part (the ui-expert's review).
pub struct Header {
    pub title: String,
    /// The branch as shown, the column its letters start at, and its chip's right edge.
    pub branch: Option<(f32, String, f32)>,
}

impl Header {
    /// Whether column `x` is on the branch's chip, as it's drawn.
    pub fn on_branch(&self, x: f32) -> bool {
        self.branch
            .as_ref()
            .is_some_and(|(at, _, end)| x >= at - BRANCH_LEAD && x < *end)
    }

    /// The cells whose middle is on it, in row `y`.
    pub fn branch_cells(&self, y: u16) -> Option<Rect> {
        let (at, _, end) = self.branch.as_ref()?;
        let from = (at - BRANCH_LEAD).round().max(0.0) as u16;
        let to = end.round() as u16;
        (to > from).then(|| Rect::new(from, y, to - from, 1))
    }
}

pub fn header_layout(
    area: Rect,
    root_name: &str,
    branch: Option<&str>,
    measure: &dyn Measure,
) -> Header {
    use crate::measures::clip_as;
    let title_font = crate::sidebar::title_font();
    let small = Font {
        size: BRANCH_SIZE,
        ..Font::default()
    };
    let left = f32::from(area.x) + 2.0;
    // A column of air before the sidebar's edge.
    let room = (f32::from(area.right()) - 1.0 - left).max(0.0);
    let end = left + room;
    let name = root_name.to_uppercase();
    let alone = |name: &str| Header {
        title: clip_as(name, room, title_font, measure),
        branch: None,
    };
    let Some(branch) = branch else {
        return alone(&name);
    };
    let title_wide = |title: &str| measure.width(title, title_font);
    let branch_takes = |shown: &str| BRANCH_GAP + measure.width(shown, small) + BRANCH_ROOM;
    let kept = |letters: usize| -> String {
        if name.chars().count() > letters {
            format!("{}…", name.chars().take(letters).collect::<String>())
        } else {
            name.clone()
        }
    };
    let starts = |title: &str| left + title_wide(title) + BRANCH_GAP + BRANCH_LEAD;
    // Both whole, or the name cut to make room for the whole branch.
    let whole = branch_takes(branch);
    if title_wide(&kept(TITLE_LEAST)) + whole <= room {
        let title = clip_as(&name, room - whole, title_font, measure);
        let x = starts(&title);
        let chip = x + measure.width(branch, small) + BRANCH_TAIL;
        return Header {
            branch: Some((x, branch.to_string(), chip)),
            title,
        };
    }
    // The branch cut in its middle, beside eight letters of the name, or four.
    let least = BRANCH_LEAST.min(branch.chars().count());
    for letters in [TITLE_LEAST, TITLE_TINY] {
        let title = kept(letters);
        let left_over = room - title_wide(&title) - branch_takes("");
        let shown = clip_branch(branch, left_over, small, measure);
        let fits = measure.width(&shown, small) <= left_over;
        if fits && (shown.chars().count() >= least || letters == TITLE_TINY) && shown != "…" {
            return Header {
                branch: Some((starts(&title), shown, end)),
                title,
            };
        }
    }
    // No room even for a letter of the branch: the name has the row.
    alone(&name)
}

/// A header whose title is a fixed label, as Source Control's, which doesn't give way as a
/// folder's name does: the label stays whole, and the branch takes what's left of the row,
/// whole, cut in its middle to no fewer than six letters, or not shown. Cut for the branch,
/// "SOURCE CONTROL" read as "SOURCE CON…" in a narrow sidebar (to-do 155's review).
pub fn label_header(
    area: Rect,
    label: &str,
    branch: Option<&str>,
    measure: &dyn Measure,
) -> Header {
    let title_font = crate::sidebar::title_font();
    let small = Font {
        size: BRANCH_SIZE,
        ..Font::default()
    };
    let left = f32::from(area.x) + 2.0;
    let room = (f32::from(area.right()) - 1.0 - left).max(0.0);
    let label = label.to_uppercase();
    let title = crate::measures::clip_as(&label, room, title_font, measure);
    let (Some(branch), true) = (branch, title == label) else {
        return Header {
            title,
            branch: None,
        };
    };
    let wide = measure.width(&title, title_font);
    let x = left + wide + BRANCH_GAP + BRANCH_LEAD;
    let left_over = room - wide - BRANCH_GAP - BRANCH_ROOM;
    let branch = if measure.width(branch, small) <= left_over {
        let chip = x + measure.width(branch, small) + BRANCH_TAIL;
        Some((x, branch.to_string(), chip))
    } else {
        let shown = clip_branch(branch, left_over.max(0.0), small, measure);
        let least = BRANCH_LEAST.min(branch.chars().count());
        let fits = measure.width(&shown, small) <= left_over;
        let kept = fits && shown.chars().count() >= least && shown != "…";
        kept.then_some((x, shown, left + room))
    };
    Header { title, branch }
}

/// The branch cut in its middle to fit `room`, the cut moved to a "/" or "-" within three
/// letters, so neither end is a piece of a word: "feature/…-block", not "featu…ard-block"
/// (the ui-expert's review of to-do 122).
fn clip_branch(branch: &str, room: f32, font: Font, measure: &dyn Measure) -> String {
    let cut = crate::measures::clip_middle_as(branch, room, font, measure);
    let Some((head, tail)) = cut.split_once('…') else {
        return cut;
    };
    let fits = |text: &str| measure.width(text, font) <= room;
    let separator = |c: char| c == '/' || c == '-';
    // Back to the separator before the cut in the head, keeping it; on from the cut in the
    // tail to just after one.
    let head_chars: Vec<char> = head.chars().collect();
    let tail_chars: Vec<char> = tail.chars().collect();
    let head_end = (0..=3.min(head_chars.len().saturating_sub(1)))
        .map(|back| head_chars.len() - back)
        .find(|end| *end > 0 && separator(head_chars[end - 1]))
        .unwrap_or(head_chars.len());
    let tail_start = (0..=3.min(tail_chars.len().saturating_sub(1)))
        .find(|on| *on > 0 && separator(tail_chars[on - 1]))
        .unwrap_or(0);
    let snapped = format!(
        "{}…{}",
        head_chars[..head_end].iter().collect::<String>(),
        tail_chars[tail_start..].iter().collect::<String>()
    );
    if fits(&snapped) && snapped.chars().count() > 3 {
        snapped
    } else {
        cut
    }
}
/// The sidebar's columns where a quarter of the window is more, and the fewest it has.
pub const WIDTH: u16 = 29;
pub const LEAST_WIDTH: u16 = 26;
/// How far a sidebar's heading is raised into the row of air under the views, in rows: a
/// little over a third, which leaves the same air between the views' line and its capitals as
/// between it and the capitals of the first row of its list. At half a row it was 39 px to 58.
pub const HEADING_RAISE: f32 = 0.34;

/// Raises what was painted since `from` on the first row of `area`, a sidebar's heading, into
/// the air over it. Only paint and its regions move: its cells are its row's.
pub fn raise_heading(grid: &mut Grid, from: usize, area: Rect) {
    if area.h == 0 {
        return;
    }
    let unit = cellix_render::UNIT;
    let row = i32::from(area.y) * unit;
    // What's on the heading's row starts in it or a little over it, where its words are
    // raised in a chip. What's on the next row starts no more than a quarter over that one.
    let on_it = row - unit / 4..row + unit * 3 / 4;
    let by = cellix_render::units(HEADING_RAISE);
    for paint in grid.paint.iter_mut().skip(from) {
        if on_it.contains(&paint.top()) {
            paint.lift(by);
        }
    }
    // Its controls with it: Desktop lights the branch's picker over its region.
    grid.lift_regions(from, on_it, by);
}
/// Below this width a window is a side pane, as beside an agent: the sidebar isn't beside
/// the file.
pub const COMPACT_WIDTH: u16 = 70;
/// Reading pages give the space beside them back to the page below this width.
pub const PAGE_COMPACT_WIDTH: u16 = 90;

/// One row of the tree as a window has it, shown from the tree's first row.
#[derive(Clone, Copy, Debug)]
pub struct Row<'a> {
    pub name: &'a str,
    /// Folders it's inside, below the tree's top.
    pub depth: u16,
    pub dir: bool,
    /// A folder that is open.
    pub open: bool,
    /// Named by `.gitignore`: drawn dimmed.
    pub ignored: bool,
    /// Git's letter for it, or for what a folder holds.
    pub status: Option<char>,
    /// Chosen, alone or with others.
    pub chosen: bool,
    /// The row in focus among several chosen, with a line round it.
    pub ringed: bool,
    /// Its region's key, the same from one draw to the next.
    pub key: u64,
}

/// What an empty folder offers under its name: what to press next, each a row that does it.
const EMPTY_ACTIONS: [(&str, Command); 2] = [
    ("New Document", Command::NewDocument),
    ("Start an Agent", Command::ShowAgents),
];

/// Where those rows are.
pub fn empty_rows(area: Rect) -> impl Iterator<Item = (Rect, (&'static str, Command))> {
    let first = area.y + HEADER_ROWS + 2;
    (EMPTY_ACTIONS.into_iter().enumerate())
        .map(move |(i, action)| (Rect::new(area.x, first + i as u16, area.w, 1), action))
        .filter(move |(row, _)| row.y < area.bottom())
}

/// A folder with nothing in it says so, and offers what to press next, the first with its
/// keys where they fit.
pub fn draw_empty(
    look: Look,
    area: Rect,
    new_keys: Option<&str>,
    hover: Option<(u16, u16)>,
    grid: &mut Grid,
) {
    let theme = look.theme;
    let quiet = Style {
        fg: theme.status.fg,
        ..theme.sidebar
    };
    let link = Style {
        fg: theme.accent,
        ..theme.sidebar
    };
    let x = area.x + 2;
    let (at, first) = (x as f32, area.y + HEADER_ROWS);
    let words = "This folder is empty.";
    grid.label_at(at, x, first, words, quiet, area.right(), 95);
    for (row, (name, command)) in empty_rows(area) {
        if hover.is_some_and(|h| row.contains(h.0, h.1)) {
            let lit = Bounds::inset(row, 0.4, 0.055);
            grid.panel(lit, 18, Some(theme.row_hover), None);
        }
        grid.label_at(at, x, row.y, name, link, area.right(), 95);
        if command == Command::NewDocument
            && let Some(keys) = new_keys
            && name.len() + keys.len() + 5 <= usize::from(area.w)
        {
            grid.label_right(area.right().saturating_sub(1), row.y, keys, quiet, 90);
        }
    }
}

/// The tree's header on `area`'s first row, after filling `area` with the sidebar's colour:
/// the folder's name, and the branch's picker, lit under the pointer except on Desktop, which
/// lights what's under its own pointer.
pub fn draw_header(
    look: Look,
    area: Rect,
    (root_name, branch): (&str, Option<&str>),
    (hover, desktop): (Option<(u16, u16)>, bool),
    grid: &mut Grid,
) {
    let header = header_layout(area, root_name, branch, look.measure);
    draw_laid_header(look, area, &header, (hover, desktop), grid);
}

/// A header laid out already, as `header_layout` or `label_header` lays it, drawn as
/// `draw_header` draws the Explorer's.
pub fn draw_laid_header(
    look: Look,
    area: Rect,
    header: &Header,
    (hover, desktop): (Option<(u16, u16)>, bool),
    grid: &mut Grid,
) {
    let (theme, measure) = (look.theme, look.measure);
    grid.fill(area, theme.sidebar);
    // The folder's name, as every sidebar's title is, cut to the room the header gives it.
    let end = crate::sidebar::title(grid, area, &header.title, theme);
    if let Some((x, shown, chip_end)) = &header.branch {
        // The bottom bar's branch button, with a chevron as it opens a list: the branch's
        // mark and its name, lit under the pointer, and no fill at rest, which read as a
        // chosen row in the light theme (to-do 122).
        let first = grid.painted_so_far();
        let (x, chip_end) = (*x, *chip_end);
        let from = x - BRANCH_LEAD;
        // As tall as the bar's branch chip: the same control.
        let (top, bottom) = measures::status_chip(measure);
        let chip = Bounds::cells(from, area.y as f32 + top, chip_end - from, bottom - top);
        let hovered = hover.is_some_and(|(hx, hy)| {
            let middle = f32::from(hx) + 0.5;
            hy == area.y && middle >= from && middle < chip_end
        });
        // Desktop lights what's under its own pointer over the region.
        if hovered && !desktop {
            grid.panel(chip, 22, Some(theme.row_hover), None);
        }
        let color = if hovered {
            theme.text.fg
        } else {
            theme.status.fg
        };
        let dim = Style {
            fg: color,
            ..theme.sidebar
        };
        // On cells: two columns after the name, the mark, a column, the branch and "▾",
        // so the name and the picker don't read as one string.
        let mark_cell = ((from + 0.6).floor() as u16).max(end + 2);
        let words_cell = (x.floor() as u16).max(mark_cell + 2);
        grid.glyph_in(
            (from + 0.6, mark_cell),
            area.y,
            (Icon::Git, color),
            "⎇",
            dim,
        );
        // The bottom bar's branch mark's size, so the two read as one control.
        let icon = measures::status_icon(measure);
        let level = area.y as f32 + 0.5;
        if let Some(Paint::Icon { bounds, .. }) = grid.paint.last_mut() {
            let unit = cellix_render::UNIT as f32;
            let middle = (bounds.x as f32 + bounds.w as f32 / 2.0) / unit;
            *bounds = Bounds::cells(middle - icon, level - icon / 2.0, icon * 2.0, icon);
        }
        let last = chip_end.floor() as u16;
        let after = grid.label_at(x, words_cell, area.y, shown, dim, last, BRANCH_SIZE);
        if measure.in_cells() && after + 1 < area.right() {
            grid.put_str(after + 1, area.y, "▾", dim, area.right());
        }
        grid.paint.push(Paint::Icon {
            bounds: Bounds::cells(
                chip_end - BRANCH_CHEVRON - 0.95,
                area.y as f32 + 0.225,
                0.8,
                0.55,
            ),
            icon: Icon::ChevronDown,
            color,
        });
        grid.tag(
            first,
            RegionKind::StatusItem,
            chip,
            region::key(BRANCH_LABEL),
            if hovered { region::HOVER } else { 0 },
            Some(BRANCH_LABEL),
        );
        // Its words on the name's baseline: centred on the row each by its own size, the
        // branch's stood a pixel under the name's capitals. The chip, mark and chevron go
        // up with them, so the words stay in the chip's middle.
        let lift = cellix_render::units(BRANCH_BASELINE);
        let on_row = grid.paint.len();
        for paint in &mut grid.paint[first..on_row] {
            paint.lift(lift);
        }
        let row = i32::from(area.y) * cellix_render::UNIT;
        grid.lift_regions(first, row..row + cellix_render::UNIT, lift);
    }
}

/// The tree's rows under its header, `rows[0]` on the first.
pub fn draw_rows(look: Look, area: Rect, rows: &[Row], hover: Option<(u16, u16)>, grid: &mut Grid) {
    let (theme, measure) = (look.theme, look.measure);
    // The selection's wash, joined across rows chosen side by side, as VS Code's tree
    // joins them, so they read as one block and not a stack of chips. Each row is the
    // chip a lone row is, so a run's ends stand where a lone chip's do and the focused
    // row's line fits them, and a band from one row's middle to the next fills the air
    // between two chips: a shape over several rows isn't stood as a row's control is, and
    // drawn so its ends were 3 px from the row's edges where a chip's are 6.
    let first = area.y + HEADER_ROWS;
    let shown = usize::from(area.bottom().saturating_sub(first)).min(rows.len());
    for row in 0..shown {
        if !rows[row].chosen {
            continue;
        }
        let y = first + row as u16;
        let line = Rect::new(area.x, y, area.w, 1);
        grid.panel(
            Bounds::inset(line, 0.4, 0.055),
            18,
            Some(theme.row_active),
            None,
        );
        if row + 1 < shown && rows[row + 1].chosen {
            let bridge = Bounds::cells(
                area.x as f32 + 0.4,
                y as f32 + 0.5,
                area.w as f32 - 0.8,
                1.0,
            );
            grid.panel(bridge, 0, Some(theme.row_active), None);
        }
    }
    // With rows chosen together, the focused one has a line round it, as in VS Code, so
    // it's plain where a Shift press ranges to and which row Ctrl last pressed.
    for (row, entry) in rows.iter().enumerate() {
        let y = area.y + HEADER_ROWS + row as u16;
        if y >= area.bottom() {
            break;
        }
        let start = grid.painted_so_far();
        let selected = entry.chosen;
        let hovered = hover.is_some_and(|h| h.1 == y && area.contains(h.0, h.1));
        let line = Rect::new(area.x, y, area.w, 1);
        if hovered && !selected {
            grid.panel(
                Bounds::inset(line, 0.4, 0.055),
                18,
                Some(theme.row_hover),
                None,
            );
        }
        if entry.ringed {
            grid.panel(
                Bounds::inset(line, 0.4, 0.055),
                18,
                None,
                Some(theme.accent),
            );
        }
        let status = entry.status;
        let style = match status {
            Some('?' | 'A') => Style {
                fg: theme.git_added,
                ..theme.sidebar
            },
            Some('•' | 'M') => Style {
                fg: theme.git_modified,
                ..theme.sidebar
            },
            Some(_) => Style {
                fg: theme.error,
                ..theme.sidebar
            },
            // Ignored, it's half there, as in VS Code: still listed, but quiet.
            None if entry.ignored => Style {
                fg: theme.ignored,
                ..theme.sidebar
            },
            None => theme.sidebar,
        };
        // The column a row's icon starts in: after a column for the chevrons, which
        // only pictures draw, and two more for each folder the row is inside.
        let lead = if measure.in_cells() { 2 } else { ICONS_FROM };
        let x = area.x + entry.depth * 2 + lead;
        let end = area.right().saturating_sub(2);
        // A line down from each folder the row is inside, under that folder's chevron,
        // so what's in a long folder is plainly its own.
        for level in 0..entry.depth {
            let under = f32::from(area.x + level * 2 + lead) + GUIDE;
            let line = Bounds::cells(under, f32::from(y), 0.0, 1.0);
            grid.hairline(line, theme.guide);
        }
        // A folder's chevron says whether it's open, so its icon needn't. A file's icon
        // says what kind it is.
        let (fallback, chevron, icon) = match (entry.dir, entry.open) {
            (true, true) => ("▾", Some(Icon::ChevronDown), Icon::FolderFilled),
            (true, false) => ("▸", Some(Icon::ChevronRight), Icon::FolderFilled),
            (false, _) => ("▪", None, crate::icons::file_icon(entry.name)),
        };
        let color = if entry.dir {
            crate::icons::folder_color(entry.name)
        } else {
            crate::icons::file_color(entry.name)
        };
        // The name's colour, so the icon fades as much as the name does.
        let color = if entry.ignored { theme.ignored } else { color };
        // On cells the folder glyph itself shows open or closed. A blank
        // fallback at the pixel offset would overwrite the preceding rail.
        if let Some(chevron) = chevron
            && !measure.in_cells()
        {
            // Far enough before the icon that 7 px stay between them, the open
            // chevron's too, which is the wider, and as far from the sidebar's edge.
            grid.glyph(
                x as f32 + CHEVRON,
                y,
                chevron,
                if entry.ignored {
                    theme.ignored
                } else {
                    theme.sidebar.fg
                },
                " ",
                theme.sidebar,
            );
        }
        grid.glyph(x as f32, y, icon, color, fallback, theme.sidebar);
        grid.label_at(x as f32 + 2.0, x + 2, y, entry.name, style, end, 100);
        if let Some(status) = status {
            let shown = if status == '?' { 'U' } else { status };
            grid.label_right(
                area.right().saturating_sub(1),
                y,
                &shown.to_string(),
                style,
                90,
            );
        }
        // The cell tier has no shapes: a chosen row's cells take the wash themselves.
        if selected && measure.in_cells() {
            grid.set_style(line, |cell| Style {
                bg: theme.row_active,
                ..cell
            });
        }
        let state = if selected {
            region::SELECTED
        } else if hovered {
            region::HOVER
        } else {
            0
        };
        grid.tag(
            start,
            RegionKind::ListRow,
            Bounds::inset(line, 0.4, 0.055),
            entry.key,
            state,
            Some(entry.name),
        );
    }
}

/// The column a row's icon starts in where there are pictures, from the sidebar's edge:
/// one for air, and one and a half for the chevron.
pub const ICONS_FROM: u16 = 3;
/// Where a folder's chevron is drawn from the column its icon starts in, and where its
/// guide stands: under the chevron's middle.
pub const CHEVRON: f32 = -2.15;
pub const GUIDE: f32 = -1.3;
