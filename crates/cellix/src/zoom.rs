//! Zoom for an open file: its words set larger or smaller, per tab, as a browser zooms a
//! page. Rows are the window's and don't grow, so a zoom goes only as far as its words still
//! fit a row. Only the pixel tiers can draw words at another size: on the cell tier the
//! terminal's own zoom sizes everything.

use std::rc::Rc;

use cellix_render::{Font, Measure};

/// The sizes a press steps through, in percent, as browsers and VS Code step.
pub const STEPS: [u16; 11] = [50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200];
/// The size a file opens at.
pub const NORMAL: u16 = 100;
/// The share of a row the words' size may take, their em to the row's height. Interface
/// words are 0.7 of the terminal's line, so a page's go no larger on its own line, to 120%
/// on Comfortable rows and to 139% on Airy ones, and stop at the step under that. At 0.8 a
/// page went to 150% on Airy rows, where an inline formula reached into the next line, a
/// table's words came 3 px from its rules and code's 6 px from the caret's band (the zoom's
/// ui-expert review): a row keeps 8 px of air over and under its ink at 0.7.
pub(crate) const FILLS_ROW: f32 = 0.7;

/// The next size from `zoom` going up or down, kept between the smallest step and `most`,
/// or None where it's already there.
pub fn step(zoom: u16, up: bool, most: u16) -> Option<u16> {
    let next = if up {
        STEPS.iter().copied().find(|s| *s > zoom)?
    } else {
        STEPS.iter().rev().copied().find(|s| *s < zoom)?
    };
    let next = next.min(most.max(NORMAL.min(zoom)));
    (next != zoom).then_some(next)
}

/// The largest step whose words of `em` rows (at 100%) still fit a row.
fn most_for(em: f32, measure: &dyn Measure) -> u16 {
    if measure.in_cells() || em <= 0.0 {
        return NORMAL;
    }
    let room = FILLS_ROW * measure.row_air().max(1.0) / em * 100.0;
    let fits = STEPS
        .iter()
        .copied()
        .filter(|s| f32::from(*s) <= room + 0.5);
    fits.max().unwrap_or(NORMAL).max(NORMAL)
}

/// The largest a page's words go: body text of the interface's size.
pub fn page_most(measure: &dyn Measure) -> u16 {
    most_for(cellix_render::INTERFACE_SIZE, measure)
}

/// The largest code goes: its letters as large as the terminal's own, which are set so one
/// fills a cell across, and so are a little larger than the interface's words.
pub fn code_most(measure: &dyn Measure) -> u16 {
    let size = code_size(NORMAL, measure);
    most_for(
        cellix_render::INTERFACE_SIZE * f32::from(size) / 100.0,
        measure,
    )
}

/// The size, in percent of the interface's, code's letters are painted at for `zoom`: at
/// 100% a letter fills a cell across, as the terminal's own do.
pub fn code_size(zoom: u16, measure: &dyn Measure) -> u8 {
    let mono = Font {
        mono: true,
        ..Font::default()
    };
    let across = measure.width("M", mono).max(0.01);
    (f32::from(zoom) / across).round().clamp(1.0, 255.0) as u8
}

/// The measure a page is laid out with at `zoom`: the same words, in a page `zoom` times
/// narrower, and pictures made for cells `zoom` times wider, so once every place is
/// multiplied by `zoom` the words are that much larger and a picture keeps its own size.
pub struct LaidOut {
    pub inner: Rc<dyn Measure>,
    pub zoom: f32,
}

impl Measure for LaidOut {
    fn advances(&self, text: &str, font: Font) -> Rc<Vec<f32>> {
        self.inner.advances(text, font)
    }

    fn in_cells(&self) -> bool {
        self.inner.in_cells()
    }

    fn cell_pixels(&self) -> Option<(u32, u32)> {
        let (w, h) = self.inner.cell_pixels()?;
        Some((((w as f32) * self.zoom).round().max(1.0) as u32, h))
    }

    fn shows_emoji(&self) -> bool {
        self.inner.shows_emoji()
    }

    fn row_air(&self) -> f32 {
        self.inner.row_air()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cellix_render::{CellMeasure, FontMeasure};

    #[test]
    fn presses_step_through_the_sizes_and_stop_at_the_ends() {
        assert_eq!(step(100, true, 150), Some(110));
        assert_eq!(step(110, true, 150), Some(125));
        assert_eq!(step(150, true, 150), None);
        assert_eq!(step(100, false, 150), Some(90));
        assert_eq!(step(50, false, 150), None);
        // A size past what the rows now allow comes down to it.
        assert_eq!(step(175, true, 150), Some(150));
        // And with no room to grow, a press up does nothing.
        assert_eq!(step(100, true, 100), None);
        assert_eq!(step(90, true, 100), Some(100));
    }

    #[test]
    fn taller_rows_let_words_grow_further() {
        assert_eq!(page_most(&CellMeasure), 100);
        let line = FontMeasure::new(10, 20);
        let airy = FontMeasure::new(10, 28).with_type_row(20);
        assert_eq!(page_most(&line), 100);
        assert_eq!(page_most(&airy), 125);
        assert_eq!(code_most(&line), 100);
    }
}
