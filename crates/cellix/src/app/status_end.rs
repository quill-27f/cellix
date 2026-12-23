//! The status bar's items at its right end, placed where there are pixels: from the power
//! mark leftward, Settings, the bell, Compass's item and the Workspaces button, each chip
//! fitted to its ink with `LINE_AIR` round it and all one height, and one gap between each
//! one's ink and the next's (`STATUS_ITEM_GAP`). By their cells they stood 38 to 58 px apart,
//! and the bell's and Workspaces' chips were 39 px tall with 13 or 14 px of air where
//! Compass's was 42 with 8 (the ui-expert's review of the bar). On the cell tier they keep
//! their cells.

use super::*;
use crate::measures::{LINE_AIR, STATUS_ITEM_GAP};

/// Columns an icon's ink starts in from its box, as the power mark's, the bell's and the
/// marks of Compass, Settings and Workspaces are drawn: 1.5 px at 16 px a column.
pub(super) const ICON_BEARING: f32 = 0.09;
/// Columns words' ink ends short of their advance, which a chip's air allows for: between
/// the 2.25 px the tests' font leaves at 16 px a column and the under 1 px the tour's leaves
/// at 19.
pub(super) const WORDS_END_BEARING: f32 = 0.07;
/// Where the item chips stand in their row, as fractions of it, on a row with room.
const ITEM_CHIP: (f32, f32) = crate::measures::FOOT_CHIP;

/// The items' chips, each as (from, to) in columns, the line before the power mark, and
/// where the words before them end.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct EndItems {
    pub(crate) workspaces: Option<(f32, f32)>,
    pub(crate) compass: Option<(f32, f32)>,
    pub(crate) bell: Option<(f32, f32)>,
    pub(crate) settings: Option<(f32, f32)>,
    pub(crate) quit: Option<(f32, f32)>,
    pub(crate) line: Option<f32>,
    pub(crate) words_end: f32,
}

/// The rows an item's chip spans, on every tier: one height for them all, and the foot's
/// one-row height where the status bar's row is the window's last (`foot_chip`).
pub(crate) fn item_chip(measure: &dyn Measure, one_row: bool) -> (f32, f32) {
    if crate::measures::roomy(measure) && !one_row {
        ITEM_CHIP
    } else if crate::measures::roomy(measure) {
        crate::measures::ONE_ROW_CHIP
    } else {
        status_chip(measure)
    }
}

/// A chip's columns as the cells a press on it finds, ending short of the next one's.
pub(super) fn cells_of((from, to): (f32, f32)) -> (u16, u16) {
    let at = from.max(0.0).floor() as u16;
    (at, (to.ceil() as u16).max(at + 1))
}

impl App {
    /// Columns an icon's ink reaches either side of its middle.
    pub(super) fn icon_half(&self) -> f32 {
        status_icon(self.view.measure.as_ref()) - ICON_BEARING
    }

    /// The bell's count as drawn, and whether it wears the dot of what needs the person.
    pub(super) fn bell_parts(&self) -> (Option<String>, bool) {
        let rows = self.inbox_listed();
        let count = crate::inbox::count(&rows);
        let showing = self.view.above.get() == Some(crate::above::Tab::Notifications);
        let theme = &self.view.theme;
        let lit = crate::inbox::bell_colour(&rows, theme).filter(|_| !showing);
        (
            (count > 0).then(|| count.to_string()),
            lit == Some(theme.attention),
        )
    }

    /// Where the bell's count starts, from the bell's `middle`: 8 px clear of the bell's ink,
    /// and with the dot, of the dot's.
    pub(super) fn bell_count_at(&self, middle: f32, dotted: bool) -> f32 {
        let measure = self.view.measure.as_ref();
        let icon = status_icon(measure);
        let across = measure.cell_pixels().map_or(2.0, |(wide, tall)| {
            tall as f32 / measure.row_air().max(1.0) / wide.max(1) as f32
        });
        let px = measure
            .cell_pixels()
            .map_or(0.0, |(wide, _)| 1.0 / wide.max(1) as f32);
        let dot_x = middle + icon * 0.6 + 3.0 * px;
        let air = if px > 0.0 {
            (LINE_AIR + 1.0) * px
        } else {
            0.35
        };
        let mut count_at = middle + icon * 0.85 + air;
        if dotted && px > 0.0 {
            count_at = count_at.max(dot_x + BELL_DOT * across / 2.0 + air);
        }
        count_at
    }

    /// Where the bell's dot's ink ends, from the bell's `middle`, as `draw_status_bell`
    /// places it on the bell's top right corner.
    fn bell_dot_end(&self, middle: f32) -> f32 {
        let measure = self.view.measure.as_ref();
        let icon = status_icon(measure);
        let (across, px) = measure.cell_pixels().map_or((2.0, 0.0), |(wide, tall)| {
            let wide = wide.max(1) as f32;
            (tall as f32 / measure.row_air().max(1.0) / wide, 1.0 / wide)
        });
        middle + icon * 0.6 + 3.0 * px + BELL_DOT * across / 2.0
    }

    /// The items placed, where there are pixels; None on the cell tier.
    pub(crate) fn end_items(&self) -> Option<EndItems> {
        let measure = self.view.measure.as_ref();
        let air = crate::measures::columns(LINE_AIR, measure)?;
        let gap = crate::measures::columns(STATUS_ITEM_GAP, measure)?;
        let half = self.icon_half();
        let icon_chip = 2.0 * (half + air);
        let mut end = EndItems::default();
        let mut right = f32::from(self.status_last());
        if self.quit_button().is_some() {
            // The last ink ends where the bar's words do at its end, a column in: in the
            // middle of its cell the power mark ended 42 px in, where words end 19 (the
            // ui-expert's review of 0.39). Its cell, which a press finds, is as it was.
            let middle = f32::from(self.view.size.0) - 1.0 - half;
            end.quit = Some((middle - half - air, middle + half + air));
            // The line is drawn from its place rightward, as thick as the rasterizer makes a
            // hairline (a 24th of the type's row, in whole pixels): it stood 38 px from the
            // power mark and 40 from the sliders (the ui-expert's review).
            let thick = measure.cell_pixels().map_or(0.0, |(wide, tall)| {
                let row = tall as f32 / measure.row_air().max(1.0);
                (row / 24.0).ceil().max(1.0) / wide.max(1) as f32
            });
            let line = middle - half - gap - thick;
            end.line = Some(line);
            right = line - gap + air;
            end.settings = Some((right - icon_chip, right));
            right -= icon_chip + gap - 2.0 * air;
        }
        let framed = !self.view.desktop && !self.view.in_pane;
        if framed {
            let (digits, dotted) = self.bell_parts();
            let ink = match &digits {
                Some(d) => {
                    let count_at = self.bell_count_at(half, dotted);
                    count_at + measure.width(d, STATUS_FONT) - WORDS_END_BEARING
                }
                // With no count, the dot on the bell's corner is the ink's end where it shows:
                // the chip's air is kept from it.
                None if dotted => self.bell_dot_end(half).max(2.0 * half),
                None => 2.0 * half,
            };
            let wide = ink + 2.0 * air;
            end.bell = Some((right - wide, right));
            right -= wide + gap - 2.0 * air;
            if !self.compass.tracking.tracked.is_empty()
                && let Some((from, to)) = self.compass_chip(0.0)
            {
                end.compass = Some((right - (to - from), right));
                right -= to - from + gap - 2.0 * air;
            }
            end.workspaces = Some((right - icon_chip, right));
            right -= icon_chip + gap - 2.0 * air;
        }
        let placed = [end.workspaces, end.compass, end.bell, end.settings]
            .into_iter()
            .flatten()
            .next();
        end.words_end = placed.map_or(right, |(from, _)| from + air - gap);
        Some(end)
    }
}
