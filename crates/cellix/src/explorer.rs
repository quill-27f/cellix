use std::collections::HashMap;
use std::path::PathBuf;

use cellix_core::{Entry, Workspace};
use cellix_render::{Bounds, Font, Grid, Icon, Measure, Paint, Rect, Rgb, Style};

use crate::theme::Theme;

/// Rows above the tree: the EXPLORER title and the folder name.
const HEADER_ROWS: u16 = 1;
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
pub(crate) const BRANCH_LABEL: &str = "Switch Branch";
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
pub(crate) struct Header {
    pub title: String,
    /// The branch as shown, the column its letters start at, and its chip's right edge.
    pub branch: Option<(f32, String, f32)>,
}

impl Header {
    /// Whether column `x` is on the branch's chip, as it's drawn.
    pub(crate) fn on_branch(&self, x: f32) -> bool {
        self.branch
            .as_ref()
            .is_some_and(|(at, _, end)| x >= at - BRANCH_LEAD && x < *end)
    }
}

pub(crate) fn header_layout(
    area: Rect,
    root_name: &str,
    branch: Option<&str>,
    measure: &dyn Measure,
) -> Header {
    use crate::source::clip_as;
    let title_font = crate::palette::title_font();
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

/// The branch cut in its middle to fit `room`, the cut moved to a "/" or "-" within three
/// letters, so neither end is a piece of a word: "feature/…-block", not "featu…ard-block"
/// (the ui-expert's review of to-do 122).
fn clip_branch(branch: &str, room: f32, font: Font, measure: &dyn Measure) -> String {
    let cut = crate::source::clip_middle_as(branch, room, font, measure);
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
/// What an empty folder offers under its name: what to press next, each a row that does it.
const EMPTY_ACTIONS: [&str; 2] = ["New Document", "Start an Agent"];

/// The file tree sidebar.
#[derive(Default)]
pub struct Explorer {
    pub entries: Vec<Entry>,
    pub top: usize,
    /// The row in focus: the one a plain press chose, or the last one Ctrl or Shift pressed.
    pub selected: Option<usize>,
    /// The rows chosen together with Ctrl and Shift, as VS Code's tree has them, by path so a
    /// refresh keeps them. Empty while the selection is the focused row alone.
    pub chosen: Vec<PathBuf>,
    /// Where a Shift press's range starts: the row last pressed without Shift.
    pub anchor: Option<PathBuf>,
    /// Git status letters by absolute path, with directories marked for what they hold.
    pub status: HashMap<PathBuf, char>,
}

impl Explorer {
    pub fn refresh(&mut self, workspace: &Workspace) {
        self.show(workspace.entries());
    }

    /// Shows a fresh list, keeping the selection on the same file.
    pub fn show(&mut self, entries: Vec<Entry>) {
        let selected = self
            .selected
            .and_then(|i| self.entries.get(i))
            .map(|e| e.path.clone());
        self.entries = entries;
        self.selected = selected.and_then(|p| self.entries.iter().position(|e| e.path == p));
        // A chosen row that's gone, deleted or in a folder now closed, is chosen no longer.
        let listed: std::collections::HashSet<&PathBuf> =
            self.entries.iter().map(|e| &e.path).collect();
        self.chosen.retain(|path| listed.contains(path));
    }

    /// What the selection is, in the tree's order: the rows chosen together, or the focused
    /// row alone.
    pub fn selection(&self) -> Vec<PathBuf> {
        if self.chosen.is_empty() {
            return self
                .selected
                .and_then(|i| self.entries.get(i))
                .map(|e| vec![e.path.clone()])
                .unwrap_or_default();
        }
        self.entries
            .iter()
            .filter(|e| self.chosen.contains(&e.path))
            .map(|e| e.path.clone())
            .collect()
    }

    /// Whether row `index` is in the selection, and so drawn with its wash.
    pub fn is_chosen(&self, index: usize) -> bool {
        if self.chosen.is_empty() {
            return self.selected == Some(index);
        }
        self.entries
            .get(index)
            .is_some_and(|e| self.chosen.contains(&e.path))
    }

    /// A plain press: row `index` alone is the selection, and where a Shift range starts.
    pub fn choose_one(&mut self, index: usize) {
        self.selected = Some(index);
        self.chosen.clear();
        self.anchor = self.entries.get(index).map(|e| e.path.clone());
    }

    /// Ctrl with a press: row `index` goes into the selection, or out of it if it's there, and
    /// has the focus either way.
    pub fn toggle(&mut self, index: usize) {
        let Some(path) = self.entries.get(index).map(|e| e.path.clone()) else {
            return;
        };
        if self.chosen.is_empty() {
            self.chosen = self.selection();
        }
        if let Some(at) = self.chosen.iter().position(|p| *p == path) {
            self.chosen.remove(at);
        } else {
            self.chosen.push(path.clone());
        }
        // Ctrl on the last row chosen leaves nothing chosen, as in VS Code.
        self.selected = (!self.chosen.is_empty()).then_some(index);
        self.anchor = Some(path);
    }

    /// Shift with a press: the rows from the anchor to row `index`, both in, are the selection.
    pub fn extend_to(&mut self, index: usize) {
        if index >= self.entries.len() {
            return;
        }
        let from = self
            .anchor
            .as_ref()
            .and_then(|a| self.entries.iter().position(|e| e.path == *a))
            .or(self.selected)
            .unwrap_or(index);
        if self.anchor.is_none() {
            self.anchor = Some(self.entries[from].path.clone());
        }
        let (start, end) = (from.min(index), from.max(index));
        self.chosen = self.entries[start..=end]
            .iter()
            .map(|e| e.path.clone())
            .collect();
        self.selected = Some(index);
    }

    /// Esc: the rows chosen together let go, leaving the focused one.
    pub fn clear_chosen(&mut self) {
        self.chosen.clear();
        if let Some(i) = self.selected {
            self.anchor = self.entries.get(i).map(|e| e.path.clone());
        }
    }

    pub fn entry_at(&self, area: Rect, y: u16) -> Option<usize> {
        let row = self.top + y.checked_sub(area.y + HEADER_ROWS)? as usize;
        (row < self.entries.len()).then_some(row)
    }

    /// A folder with nothing in it says so, and offers what to press next.
    fn draw_empty(
        &self,
        grid: &mut Grid,
        area: Rect,
        hover: Option<(u16, u16)>,
        theme: &Theme,
        new_keys: Option<&str>,
    ) {
        let quiet = Style {
            fg: theme.status.fg,
            ..theme.sidebar
        };
        let link = Style {
            fg: theme.accent,
            ..theme.sidebar
        };
        let x = area.x + 2;
        let first = area.y + HEADER_ROWS;
        grid.label_at(
            x as f32,
            x,
            first,
            "This folder is empty.",
            quiet,
            area.right(),
            95,
        );
        for (i, name) in EMPTY_ACTIONS.iter().enumerate() {
            let y = first + 2 + i as u16;
            if y >= area.bottom() {
                break;
            }
            if hover.is_some_and(|h| h.1 == y && area.contains(h.0, h.1)) {
                let line = Rect::new(area.x, y, area.w, 1);
                grid.panel(
                    Bounds::inset(line, 0.4, 0.055),
                    18,
                    Some(theme.row_hover),
                    None,
                );
            }
            grid.label_at(x as f32, x, y, name, link, area.right(), 95);
            if i == 0
                && let Some(keys) = new_keys
                && name.len() + keys.len() + 5 <= usize::from(area.w)
            {
                grid.label_right(area.right().saturating_sub(1), y, keys, quiet, 90);
            }
        }
    }

    /// Which of `EMPTY_ACTIONS` is on row `y`, in a folder with nothing in it.
    pub fn empty_action_at(&self, area: Rect, y: u16) -> Option<usize> {
        if !self.entries.is_empty() {
            return None;
        }
        let first = area.y + HEADER_ROWS + 2;
        let at = usize::from(y.checked_sub(first)?);
        (at < EMPTY_ACTIONS.len() && y < area.bottom()).then_some(at)
    }

    pub fn scroll_by(&mut self, delta: isize) {
        let last = self.entries.len().saturating_sub(1) as isize;
        self.top = (self.top as isize + delta).clamp(0, last.max(0)) as usize;
    }

    pub fn draw(
        &self,
        grid: &mut Grid,
        area: Rect,
        (root_name, branch, new_keys): (&str, Option<&str>, Option<&str>),
        (measure, desktop): (&dyn Measure, bool),
        hover: Option<(u16, u16)>,
        theme: &Theme,
    ) {
        grid.fill(area, theme.sidebar);
        let header = header_layout(area, root_name, branch, measure);
        // The folder's name, as every sidebar's title is, cut to the room the header gives it.
        let end = crate::palette::sidebar_title(grid, area, &header.title, theme);
        if let Some((x, shown, chip_end)) = &header.branch {
            use cellix_render::{RegionKind, region};
            // The bottom bar's branch button, with a chevron as it opens a list: the branch's
            // mark and its name, lit under the pointer, and no fill at rest, which read as a
            // chosen row in the light theme (to-do 122).
            let first = grid.painted_so_far();
            let (x, chip_end) = (*x, *chip_end);
            let from = x - BRANCH_LEAD;
            // As tall as the bar's branch chip: the same control.
            let (top, bottom) = crate::app::status_chip(measure);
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
            let icon = crate::app::status_icon(measure);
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
        if self.entries.is_empty() {
            self.draw_empty(grid, area, hover, theme, new_keys);
        }
        // The selection's wash, joined across rows chosen side by side, as VS Code's tree
        // joins them, so they read as one block and not a stack of chips. Each row is the
        // chip a lone row is, so a run's ends stand where a lone chip's do and the focused
        // row's line fits them, and a band from one row's middle to the next fills the air
        // between two chips: a shape over several rows isn't stood as a row's control is, and
        // drawn so its ends were 3 px from the row's edges where a chip's are 6.
        let first = area.y + HEADER_ROWS;
        let rows = usize::from(area.bottom().saturating_sub(first));
        for row in 0..rows {
            if !self.is_chosen(self.top + row) {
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
            if row + 1 < rows && self.is_chosen(self.top + row + 1) {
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
        let many = !self.chosen.is_empty();
        for (row, entry) in self.entries.iter().skip(self.top).enumerate() {
            let y = area.y + HEADER_ROWS + row as u16;
            if y >= area.bottom() {
                break;
            }
            use cellix_render::{RegionKind, region};
            let start = grid.painted_so_far();
            let selected = self.is_chosen(self.top + row);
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
            if many && self.selected == Some(self.top + row) {
                grid.panel(
                    Bounds::inset(line, 0.4, 0.055),
                    18,
                    None,
                    Some(theme.accent),
                );
            }
            let status = self.status.get(&entry.path).copied();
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
            let x = area.x + entry.depth as u16 * 2 + lead;
            let end = area.right().saturating_sub(2);
            // A line down from each folder the row is inside, under that folder's chevron,
            // so what's in a long folder is plainly its own.
            for level in 0..entry.depth as u16 {
                let under = f32::from(area.x + level * 2 + lead) + GUIDE;
                let line = Bounds::cells(under, f32::from(y), 0.0, 1.0);
                grid.hairline(line, theme.guide);
            }
            // A folder's chevron says whether it's open, so its icon needn't. A file's icon
            // says what kind it is.
            let (fallback, chevron, icon) = match (entry.is_dir, entry.expanded) {
                (true, true) => ("▾", Some(Icon::ChevronDown), Icon::FolderFilled),
                (true, false) => ("▸", Some(Icon::ChevronRight), Icon::FolderFilled),
                (false, _) => ("▪", None, file_icon(&entry.name)),
            };
            let color = if entry.is_dir {
                folder_color(&entry.name)
            } else {
                file_color(&entry.name)
            };
            // The name's colour, so the icon fades as much as the name does.
            let color = if entry.ignored { theme.ignored } else { color };
            if let Some(chevron) = chevron {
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
            grid.label_at(x as f32 + 2.0, x + 2, y, &entry.name, style, end, 100);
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
                region::key(("explorer", &entry.path)),
                state,
                Some(&entry.name),
            );
        }
    }
}

/// The column a row's icon starts in where there are pictures, from the sidebar's edge:
/// one for air, and one and a half for the chevron.
const ICONS_FROM: u16 = 3;
/// Where a folder's chevron is drawn from the column its icon starts in, and where its
/// guide stands: under the chevron's middle.
const CHEVRON: f32 = -2.15;
const GUIDE: f32 = -1.3;

/// A folder's colour, for the names that mean something, as VS Code's icon themes do.
pub fn folder_color(name: &str) -> Rgb {
    match name {
        "src" | "lib" | "app" | "crates" | "packages" => Rgb(120, 170, 240),
        "test" | "tests" | "spec" | "__tests__" => Rgb(120, 200, 150),
        "docs" | "doc" => Rgb(110, 190, 220),
        ".github" | ".git" | ".gitlab" => Rgb(235, 130, 110),
        ".claude" | ".codex" | ".cursor" => Rgb(230, 150, 110),
        "target" | "dist" | "build" | "out" | "node_modules" | ".venv" => Rgb(135, 135, 155),
        "scripts" | "harness" | "bin" | "tools" => Rgb(170, 200, 110),
        "terraform" | "infra" | "deploy" | "k8s" => Rgb(165, 140, 235),
        "assets" | "public" | "static" | "images" => Rgb(230, 190, 100),
        _ => Rgb(143, 168, 205),
    }
}

pub use cellix_components::icons::file_icon;

/// A file's colour, standing in for the logo a full icon theme would draw.
pub fn file_color(name: &str) -> Rgb {
    let lower = name.to_lowercase();
    if lower == "cargo.toml" || lower == "cargo.lock" {
        return Rgb(235, 140, 90);
    }
    if lower.starts_with(".env") {
        return Rgb(235, 200, 90);
    }
    if lower.starts_with("dockerfile") {
        return Rgb(90, 170, 235);
    }
    if lower.starts_with("license") {
        return Rgb(220, 190, 110);
    }
    match lower.rsplit('.').next().unwrap_or("") {
        "rs" => Rgb(235, 140, 90),
        "md" | "markdown" | "mdx" => Rgb(100, 170, 240),
        "json" | "jsonc" => Rgb(235, 200, 90),
        "toml" | "ini" | "cfg" | "conf" => Rgb(170, 170, 190),
        "yml" | "yaml" => Rgb(225, 110, 130),
        "tf" | "tfvars" | "hcl" => Rgb(165, 140, 235),
        "py" => Rgb(90, 165, 225),
        "ts" | "tsx" => Rgb(80, 150, 235),
        "js" | "jsx" | "mjs" => Rgb(240, 215, 100),
        "go" => Rgb(90, 200, 225),
        "sh" | "bash" | "zsh" => Rgb(140, 205, 110),
        "html" | "htm" => Rgb(235, 120, 80),
        "css" | "scss" => Rgb(110, 150, 240),
        "c" | "h" | "cpp" | "cc" | "hpp" => Rgb(110, 160, 220),
        "java" => Rgb(225, 120, 90),
        "rb" => Rgb(225, 90, 90),
        "sql" => Rgb(235, 180, 110),
        "lock" => Rgb(135, 135, 155),
        "gitignore" | "dockerignore" => Rgb(235, 130, 110),
        _ => Rgb(150, 150, 172),
    }
}
