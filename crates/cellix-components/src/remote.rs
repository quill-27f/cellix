//! Where docs read from elsewhere (a Google Doc, a Notion page) are kept in a project, and
//! what a card says of one. The app's `remote` reads and posts them.

/// Where a project keeps the docs read from elsewhere, a folder each.
pub const FOLDER: &str = ".cellix/remote";
/// The doc as Markdown, and what it is, in its folder.
pub const DOC: &str = "doc.md";

/// The slug of a remote doc's path in the project, if it's one.
pub fn slug_of(file: &str) -> Option<&str> {
    let rest = file.strip_prefix(FOLDER)?.strip_prefix('/')?;
    let (slug, doc) = rest.split_once('/')?;
    (doc == DOC && !slug.is_empty()).then_some(slug)
}

/// How many words a text has, as Polish counts them.
pub fn words(text: &str) -> usize {
    text.split_whitespace().count()
}

use crate::measures::{self, BUTTON_GAP};
use crate::theme::Theme;
use cellix_render::{Bounds, Grid, Icon, Measure, Rect, Style};

pub const SYNC: &str = "Sync";
pub const OPEN_IN_BROWSER: &str = "Open in Browser";
pub const STRIP_MENU: &str = "\u{22ef}";

/// The controls fit the available tab strip, including in split windows.
/// A control that cannot fit never spills into the tree or the next pane.
pub fn buttons(main: Rect, measure: &dyn Measure) -> Vec<(&'static str, String, u16)> {
    let mut end = main.right().saturating_sub(1);
    let mut placed = Vec::new();
    for label in [STRIP_MENU, OPEN_IN_BROWSER, SYNC] {
        let cells = measures::button_cells(label, measure);
        let width = cells.chars().count() as u16;
        if end.saturating_sub(main.x) < width {
            continue;
        }
        let x = end - width;
        placed.push((label, cells, x));
        end = x.saturating_sub(BUTTON_GAP);
    }
    placed.reverse();
    placed
}

pub struct Strip<'a> {
    pub server: &'a str,
    pub reader: &'a str,
    pub version: &'a str,
    pub synced: u64,
    pub others: usize,
    pub syncing: bool,
}

impl Strip<'_> {
    pub fn draw(
        &self,
        grid: &mut Grid,
        main: Rect,
        hover: Option<(u16, u16)>,
        measure: &dyn Measure,
        theme: &Theme,
    ) {
        if main.w == 0 || main.y >= grid.height() {
            return;
        }
        let style = theme.breadcrumb;
        let y = main.y;
        grid.fill(Rect::new(main.x, y, main.w, 1), style);
        let buttons = buttons(main, measure);
        let end = buttons
            .first()
            .map_or(main.right(), |(_, _, x)| x.saturating_sub(2))
            .max(main.x);
        // The cloud's left edge under the tab's.
        let mut x = main.x as f32 + 1.05;
        if !measure.in_cells() && end >= main.x.saturating_add(4) {
            let size = 0.62;
            let across = size * 2.0;
            grid.paint.push(cellix_render::Paint::Icon {
                bounds: Bounds::cells(x, f32::from(y) + (1.0 - size) / 2.0, across, size),
                icon: Icon::Cloud,
                color: theme.status.fg,
            });
            x += across + 0.6;
        } else {
            x += 0.45;
        }
        let from = format!("From {}, read by {}", self.server, self.reader);
        let strong = Style {
            fg: theme.text.fg,
            ..style
        };
        let after = grid.label_at(x, x.floor() as u16, y, &from, strong, end, 90);
        let ago = crate::threads::age(self.synced, cellix_wire::review::threads::now());
        let version = (!self.version.is_empty()).then(|| format!("version {}", self.version));
        let synced = ago.map(|ago| {
            if ago == "now" {
                "synced just now".to_string()
            } else {
                format!("synced {ago} ago")
            }
        });
        let others = Some(match self.others {
            1 => "1 comment from others".to_string(),
            n => format!("{n} comments from others"),
        });
        let quiet = Style {
            fg: theme.status.fg,
            ..style
        };
        let font = cellix_render::Font {
            size: 90,
            ..cellix_render::Font::default()
        };
        // Two columns after the words as they're painted, which are narrower than their
        // cells: placed by the cells, the rest had no room beside Sync.
        let at = x + measure.width(&from, font) + 2.0;
        let cell = (after + 2).min(end);
        // As many of them as fit whole: the version goes first, then the count of others'
        // comments, which the Comments pane says too; when it was synced, beside Sync, stays.
        // Cut, "version 12" read "vers".
        let room = f32::from(end) - at;
        let mut parts = [version, synced, others];
        let joined = |parts: &[Option<String>; 3]| {
            parts
                .iter()
                .flatten()
                .cloned()
                .collect::<Vec<_>>()
                .join(" \u{b7} ")
        };
        for drop in [0, 2, 1] {
            if measure.width(&joined(&parts), font) <= room {
                break;
            }
            parts[drop] = None;
        }
        grid.label_at(at, cell, y, &joined(&parts), quiet, end, 90);
        // Its buttons quiet words, as a card's are, washed only under the pointer; the menu
        // its mark, as the toolbar's are.
        for (label, cells, x) in buttons {
            let width = cells.chars().count() as u16;
            let behind = grid.cell(x, y).style.bg;
            let on_it = hover.is_some_and(|h| h.1 == y && h.0 >= x && h.0 < x + width);
            let fill = if on_it {
                theme.secondary(behind, false)
            } else {
                behind
            };
            let words = Style {
                fg: theme.text.fg,
                bg: fill,
                ..style
            };
            let busy = label == SYNC && self.syncing;
            let label = if busy { "Syncing" } else { label };
            if label == STRIP_MENU && !measure.in_cells() {
                grid.button(x, y, &cells, "", fill, words);
                let spot = Rect::new(x, y, width, 1);
                crate::toolbar::draw_icon(grid, (Icon::More, 0.6), spot, theme.text.fg, words);
            } else {
                grid.button(x, y, &cells, label, fill, words);
            }
        }
        // A line under it, as under the tabs, where rows have room for one.
        if !measure.in_cells() {
            let line = Bounds::cells(
                f32::from(main.x),
                f32::from(y) + 1.0,
                f32::from(main.w),
                0.0,
            );
            grid.hairline(line, theme.border);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cellix_render::CellMeasure;

    #[test]
    fn the_remote_strip_keeps_every_button_inside_its_pane_at_each_width() {
        let theme = Theme::default();
        for width in 0..=170 {
            let main = Rect::new(12, 1, width, 1);
            let strip = Strip {
                server: "team-docs",
                reader: "Claude Code",
                version: "12",
                synced: cellix_wire::review::threads::now(),
                others: 1,
                syncing: false,
            };
            let mut grid = Grid::new(196, 3, Style::default());
            let border = "#".repeat(196);
            grid.put_str(0, 1, &border, Style::default(), 196);
            strip.draw(&mut grid, main, None, &CellMeasure, &theme);
            let row = grid.row_text(1);
            assert!(
                row.starts_with("############")
                    && row.ends_with(&"#".repeat(usize::from(196 - main.right()))),
                "{width}: {row}"
            );
            for (label, cells, x) in buttons(main, &CellMeasure) {
                assert!(
                    x >= main.x
                        && usize::from(x) + cells.chars().count() <= usize::from(main.right())
                );
                assert_eq!(
                    row.chars()
                        .skip(usize::from(x))
                        .take(cells.chars().count())
                        .collect::<String>(),
                    cells,
                    "{width}: {label}"
                );
            }
            if width == 170 {
                for part in [
                    "From team-docs, read by Claude Code",
                    "version 12",
                    "synced just now",
                    "1 comment from others",
                    "[Sync]",
                    "[Open in Browser]",
                ] {
                    assert!(row.contains(part), "{part}: {row}");
                }
            }
        }
    }
}
