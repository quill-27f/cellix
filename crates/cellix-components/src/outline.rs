//! A document's headings, to see its shape and move around it.

use cellix_render::{Bounds, Grid, Measure, Rect, Style};

use crate::theme::Theme;

const HEADER_ROWS: u16 = 2;
const INDENT: u16 = 2;
const LEFT: u16 = 2;

/// One heading, at a line counting from zero.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading<F> {
    pub level: u8,
    pub title: String,
    pub line: usize,
    /// The file it's in, when that's an `\\input` file and not the one in view.
    pub file: Option<F>,
}

/// The heading a line comes under.
pub fn current<F>(headings: &[Heading<F>], line: usize) -> Option<usize> {
    headings
        .iter()
        .rposition(|h| h.file.is_none() && h.line <= line)
}

/// The panel in the sidebar.
#[derive(Debug, Default)]
pub struct Outline<F> {
    pub headings: Vec<Heading<F>>,
    pub(crate) top: usize,
    /// Whether the heading has air round it already, where the views are across the
    /// sidebar's top: the list is then straight under it, with no empty row between.
    pub aired: bool,
}

impl<F> Outline<F> {
    /// The rows the heading takes before the list: itself, and an empty row where it has no
    /// air of its own.
    pub(crate) fn header_rows(&self) -> u16 {
        if self.aired { 1 } else { HEADER_ROWS }
    }

    pub fn scroll_by(&mut self, delta: isize) {
        let last = self.headings.len().saturating_sub(1);
        self.top = self.top.saturating_add_signed(delta).min(last);
    }

    /// The heading at a row of the panel.
    pub fn at(&self, area: Rect, y: u16) -> Option<&Heading<F>> {
        let row = y.checked_sub(area.y + self.header_rows())? as usize;
        self.headings.get(self.top + row)
    }

    pub fn draw(
        &self,
        grid: &mut Grid,
        area: Rect,
        (here, opened): (Option<usize>, bool),
        hover: Option<(u16, u16)>,
        (theme, measure): (&Theme, &dyn Measure),
    ) {
        grid.fill(area, theme.sidebar);
        crate::sidebar::title(grid, area, "Outline", theme);
        let quiet = Style {
            fg: theme.gutter.fg,
            ..theme.sidebar
        };
        if self.headings.is_empty() {
            let y = area.y + self.header_rows();
            let note = if opened {
                "No headings here yet"
            } else {
                "Open a document to see its headings"
            };
            // On as many lines as it takes, with the air at the sidebar's far edge that it
            // has at the near one: on one line it ran to the edge and was cut there.
            let right = area.right().saturating_sub(LEFT);
            let room = f32::from(right.saturating_sub(area.x + LEFT));
            let lines = crate::threads::wrap(note, room, measure);
            for (line, y) in lines.iter().zip(y..area.bottom()) {
                grid.label(area.x + LEFT, y, line, quiet, right);
            }
            return;
        }
        let first = self.headings.iter().map(|h| h.level).min().unwrap_or(1);
        let rows = area.h.saturating_sub(self.header_rows()) as usize;
        for (row, (index, heading)) in self
            .headings
            .iter()
            .enumerate()
            .skip(self.top)
            .take(rows)
            .enumerate()
        {
            let y = area.y + self.header_rows() + row as u16;
            let line = Rect::new(area.x, y, area.w, 1);
            let hovered = hover.is_some_and(|h| line.contains(h.0, h.1));
            let chosen = here == Some(index);
            let mut style = Style {
                bold: heading.level == first,
                ..theme.sidebar
            };
            if chosen || hovered {
                let fill = if chosen {
                    theme.selection
                } else {
                    theme.row_hover
                };
                if measure.in_cells() {
                    style.bg = fill;
                    grid.fill(line, style);
                } else {
                    grid.panel(Bounds::inset(line, 0.5, 0.0), 12, Some(fill), None);
                }
            }
            let x = area.x + LEFT + (heading.level - first) as u16 * INDENT;
            grid.label(x, y, &heading.title, style, area.right().saturating_sub(1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the Outline says with nothing to list is on as many lines as it takes in a
    /// narrow sidebar, with the air at the far edge it has at the near one. On one line it
    /// ran to the sidebar's edge and was cut there: "Open a document to see its heading".
    #[test]
    fn what_an_empty_outline_says_wraps_inside_the_sidebar() {
        let theme = Theme::default();
        let measure = cellix_render::CellMeasure;
        let area = Rect::new(0, 0, 26, 8);
        let mut grid = Grid::new(40, 8, theme.sidebar);
        Outline::<()>::default().draw(&mut grid, area, (None, false), None, (&theme, &measure));
        let rows: Vec<String> = (0..8)
            .map(|y| grid.row_text(y).trim_end().to_string())
            .collect();
        assert_eq!(rows[2].trim(), "Open a document to see");
        assert_eq!(rows[3].trim(), "its headings");
        for row in &rows {
            assert!(
                row.chars().count() <= 24,
                "two columns clear at the far edge: {row:?}"
            );
        }
        // In a sidebar wide enough it's one line, as it was.
        let mut grid = Grid::new(60, 8, theme.sidebar);
        let wide = Rect::new(0, 0, 50, 8);
        Outline::<()>::default().draw(&mut grid, wide, (None, false), None, (&theme, &measure));
        assert_eq!(
            grid.row_text(2).trim(),
            "Open a document to see its headings"
        );
        assert_eq!(grid.row_text(3).trim(), "");
    }
}
