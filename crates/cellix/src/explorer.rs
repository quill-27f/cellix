use std::collections::HashMap;
use std::path::PathBuf;

use cellix_core::{Entry, Workspace};
use cellix_render::{Bounds, Grid, Measure, Rect, Style};

use cellix_components::look::Look;
use cellix_components::tree;

use crate::theme::Theme;

#[cfg(test)]
pub(crate) use cellix_components::tree::BRANCH_LABEL;
pub(crate) use cellix_components::tree::{HEADER_ROWS, header_layout};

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
    /// Counts the changes to those letters, for a window that holds listings with them.
    pub marked: u64,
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
        let look = Look { theme, measure };
        tree::draw_header(look, area, (root_name, branch), (hover, desktop), grid);
        if self.entries.is_empty() {
            self.draw_empty(grid, area, hover, theme, new_keys);
        }
        let many = !self.chosen.is_empty();
        let shown = usize::from(area.h.saturating_sub(HEADER_ROWS));
        let rows: Vec<tree::Row> = (self.entries.iter().enumerate())
            .skip(self.top)
            .take(shown)
            .map(|(i, entry)| tree::Row {
                name: &entry.name,
                depth: entry.depth as u16,
                dir: entry.is_dir,
                open: entry.expanded,
                ignored: entry.ignored,
                status: self.status.get(&entry.path).copied(),
                chosen: self.is_chosen(i),
                ringed: many && self.selected == Some(i),
                key: cellix_render::region::key(("explorer", &entry.path)),
            })
            .collect();
        tree::draw_rows(look, area, &rows, hover, grid);
    }
}

pub use cellix_components::icons::{file_color, file_icon, folder_color};
