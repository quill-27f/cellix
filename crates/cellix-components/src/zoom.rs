//! Zoom for an open file: its words set larger or smaller, per tab, as a browser zooms a
//! page. Rows are the window's and don't grow, so a zoom goes only as far as its words still
//! fit a row. Only the pixel tiers can draw words at another size: on the cell tier the
//! terminal's own zoom sizes everything.

use std::rc::Rc;

use cellix_input::Command;
use cellix_render::{Bounds, Font, Grid, Measure, Paint, Rect, Style, UNIT};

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
pub const FILLS_ROW: f32 = 0.7;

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

/// The first row of the bar's zoom menu.
pub const RESET: &str = "Reset to 100%";
/// What the first step larger than the rows hold says at its end, greyed: why, and where
/// Row height is.
pub const TOO_LARGE: &str = "needs taller rows: Settings";
/// The bar's zoom under the pointer: what a press on it does, and the keys that do the same.
pub const TIP: &str = "Choose a zoom: Ctrl+= in, Ctrl+- out, Ctrl+0 resets";

/// What zooming says on the cell tier, where the terminal's own zoom sizes the letters.
pub fn on_cells(command: Command) -> &'static str {
    match command {
        Command::ZoomOut => "Use the terminal's own zoom. Press Cmd or Ctrl with -",
        Command::ResetZoom => "Use the terminal's own zoom. Press Cmd or Ctrl with 0",
        _ => "Use the terminal's own zoom. Press Cmd or Ctrl with +",
    }
}

/// What a press or a pick past the largest these rows hold says, and where there's room.
pub fn too_large(most: u16) -> String {
    if most <= NORMAL {
        "Words can't be set larger on rows the terminal's height: Settings, Appearance, Row \
         height: Airy gives them room"
            .to_string()
    } else {
        format!(
            "{most}% is as large as these rows hold: taller rows, in Settings, Appearance, \
             give the words more room"
        )
    }
}

/// The size `command` takes a file to, from the one `asked` for and `shown`, its rows holding
/// `most`; or what to say where it changes nothing.
pub fn pressed(command: Command, (asked, shown, most): (u16, u16, u16)) -> Result<u16, String> {
    let next = match command {
        Command::ResetZoom => (shown != NORMAL || asked != NORMAL).then_some(NORMAL),
        _ => step(shown, command == Command::ZoomIn, most),
    };
    next.ok_or_else(|| match command {
        Command::ZoomIn => too_large(most),
        Command::ZoomOut => format!("{shown}% is the smallest. Ctrl+0 resets the zoom"),
        _ => "The file is at its own size".to_string(),
    })
}

/// What's said once a file is at `size`: the bar says the size itself, so how to undo it.
pub fn set_to(size: u16) -> &'static str {
    if size == NORMAL {
        "The file is at its own size again"
    } else {
        "Ctrl+0 resets the zoom"
    }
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

/// How many cells across one of code's letters is when painted for `zoom`: the width of a
/// column of zoomed code.
pub fn code_scale(zoom: u16, measure: &dyn Measure) -> f32 {
    let mono = Font {
        mono: true,
        size: code_size(zoom, measure),
        ..Font::default()
    };
    measure.width("M", mono).max(0.05)
}

/// Moves code drawn in its own columns in `from` onto `grid`'s `text` area, where each of its
/// `columns` is `scale` cells across from the same left edge: its grounds as exact fills, its
/// letters as runs of painted code at `size`, a guide's line as a hairline, and its paint and
/// caret with their places, widths and sizes multiplied. The cells under it keep the row's
/// ground and are left for paint, as painted words' are.
pub fn blit(grid: &mut Grid, from: &Grid, text: Rect, (columns, scale): (u16, f32), size: u8) {
    let left = f32::from(text.x);
    let at = |column: u16| left + f32::from(column - text.x) * scale;
    let end = (text.x + columns).min(from.width());
    for y in text.y..text.bottom().min(from.height()).min(grid.height()) {
        let row = from.row(y);
        let ground = row[text.x as usize].style.bg;
        // The screen's own cells: the row's ground, each with the colour of the letter over
        // it, which a caret standing there takes.
        for x in text.x..text.right().min(grid.width()) {
            let column = (left + (f32::from(x) + 0.5 - left) / scale) as usize;
            let fg = row
                .get(column.min(end as usize - 1))
                .map_or(ground, |c| c.style.fg);
            let style = Style {
                fg,
                bg: ground,
                painted: true,
                ..Style::default()
            };
            grid.fill(Rect::new(x, y, 1, 1), style);
        }
        line(
            grid,
            row,
            text,
            (text.x, end),
            (f32::from(y), 1.),
            (scale, size),
            ground,
        );
    }
    blit_paint(grid, from, text, scale);
    if let Some((x, y)) = from.cursor {
        let x = at(x.max(text.x));
        let height = (0.84 * scale).min(0.84);
        grid.cursor = Some((x as u16, y));
        grid.caret = Some(Bounds::cells(
            x,
            f32::from(y) + (1.0 - height) / 2.0,
            0.0,
            height,
        ));
    }
}

/// A row of code or terminal output. A terminal's rows grow along
/// with its columns, so their centres can fall between grid lines.
fn line(
    grid: &mut Grid,
    row: &[cellix_render::Cell],
    text: Rect,
    (start, end): (u16, u16),
    (y, height): (f32, f32),
    (scale, size): (f32, u8),
    ground: cellix_render::Rgb,
) {
    let left = f32::from(text.x);
    let at = |column: u16| left + f32::from(column - start) * scale;
    let right = f32::from(text.right());
    // Grounds other than the row's: a selection, a match, the caret's bracket.
    let mut column = start;
    while column < end {
        let bg = row[column as usize].style.bg;
        let mut stop = column + 1;
        while stop < end && row[stop as usize].style.bg == bg {
            stop += 1;
        }
        if bg != ground {
            let wide = (at(stop) - at(column)).min(right - at(column));
            grid.exact_fill(Bounds::cells(at(column), y, wide, height), bg);
        }
        column = stop;
    }
    // The letters, a run for each look, spaces going with the run they're in.
    let mut column = start;
    while column < end {
        let cell = &row[column as usize];
        let symbol = cell.symbol.as_str();
        if symbol.is_empty() || symbol == " " || cell.style.painted {
            column += 1;
            continue;
        }
        let x = at(column);
        // A guide's line runs the row's height, as the terminal's box-drawing does.
        if symbol == "│" {
            let line = Bounds::cells(x + scale / 2.0, y, 0.0, height);
            grid.hairline(line, cell.style.fg);
            column += 1;
            continue;
        }
        let look = |c: &cellix_render::Cell| {
            let s = c.style;
            (s.fg, s.bold, s.italic, s.underline)
        };
        let plain = |c: &cellix_render::Cell| {
            c.symbol.len() == 1 && c.symbol.as_bytes()[0].is_ascii_graphic() && !c.style.painted
        };
        let mut run = symbol.to_string();
        let mut stop = column + 1;
        if plain(cell) {
            let mut spaces: u16 = 0;
            while stop < end {
                let next = &row[stop as usize];
                if next.symbol == " " && !next.style.underline {
                    spaces += 1;
                } else if plain(next) && look(next) == look(cell) {
                    run.extend(std::iter::repeat_n(" ", usize::from(spaces)));
                    run.push_str(&next.symbol);
                    spaces = 0;
                } else {
                    break;
                }
                stop += 1;
            }
            stop -= spaces;
        }
        let (fg, bold, italic, underline) = look(cell);
        grid.paint.push(Paint::Text {
            x: cellix_render::units(x),
            y: cellix_render::units(y + (height - 1.) / 2.),
            max_width: cellix_render::units(right - x),
            text: run,
            color: fg,
            font: Font {
                mono: true,
                bold,
                italic,
                size,
            },
            align_right: false,
            centred: false,
            underline,
            span_centred: false,
        });
        column = stop;
    }
}

/// The columns and rows of a program in `cells` of the window, at `percent`.
pub fn program_size((columns, rows): (u16, u16), percent: u16) -> (u16, u16) {
    let fit =
        |n: u16| (u32::from(n) * 100 / u32::from(percent)).clamp(1, u32::from(u16::MAX)) as u16;
    (fit(columns), fit(rows))
}

/// The largest a program is set.
pub const PROGRAM_MOST: u16 = 200;

/// The PTY's own lattice, including pictures and the Find ring. All coordinates
/// here are in terminal cells until they are placed on the enclosing grid.
pub fn program(
    grid: &mut Grid,
    from: &Grid,
    area: Rect,
    percent: u16,
    measure: &dyn Measure,
    ground: cellix_render::Rgb,
) {
    let scale = f32::from(percent) / 100.;
    let size = code_size(percent, measure);
    for y in 0..from.height() {
        let top = f32::from(area.y) + f32::from(y) * scale;
        line(
            grid,
            from.row(y),
            area,
            (0, from.width()),
            (top, scale),
            (scale, size),
            ground,
        );
    }
    let place = |b: &mut Bounds| {
        let at = |v: i32| (v as f32 * scale).round() as i32;
        b.x = i32::from(area.x) * UNIT + at(b.x);
        b.y = i32::from(area.y) * UNIT + at(b.y);
        b.w = at(b.w);
        b.h = at(b.h);
    };
    for mut item in from.paint.iter().cloned() {
        match &mut item {
            Paint::Image { bounds, clip, .. } => {
                place(bounds);
                place(clip);
            }
            Paint::Panel { bounds, .. } => place(bounds),
            _ => continue,
        }
        grid.paint.push(item);
    }
}

/// Moves what was painted in `from`, in code's own columns from `text`'s left edge, onto
/// `grid`, each column `scale` cells across: places and widths multiplied, words that much
/// larger, and a mark or an icon grown with them as far as its row has room.
pub fn blit_paint(grid: &mut Grid, from: &Grid, text: Rect, scale: f32) {
    let left = i32::from(text.x) * UNIT;
    let across = |x: i32| left + ((x - left) as f32 * scale).round() as i32;
    let wide = |w: i32| (w as f32 * scale).round() as i32;
    // Shorter than its row, it grows about its middle, up to most of the row.
    let taller = |bounds: &mut Bounds| {
        if bounds.h <= 0 || bounds.h >= UNIT {
            return;
        }
        let most = bounds.h.max(UNIT * 9 / 10);
        let h = ((bounds.h as f32 * scale).round() as i32).min(most);
        bounds.y -= (h - bounds.h) / 2;
        bounds.h = h;
    };
    for paint in &from.paint {
        let mut paint = paint.clone();
        match &mut paint {
            Paint::Text {
                x, max_width, font, ..
            } => {
                *x = across(*x);
                *max_width = wide(*max_width);
                font.size = (f32::from(font.size) * scale).round().clamp(1.0, 255.0) as u8;
            }
            Paint::Panel { bounds, .. } | Paint::Corners { bounds, .. } => {
                let middle = across(bounds.x + bounds.w / 2);
                bounds.w = wide(bounds.w);
                bounds.x = middle - bounds.w / 2;
                taller(bounds);
            }
            Paint::Wash { bounds, .. }
            | Paint::Hairline { bounds, .. }
            | Paint::Strips { bounds, .. } => {
                let end = across(bounds.x + bounds.w);
                bounds.x = across(bounds.x);
                bounds.w = end - bounds.x;
            }
            Paint::Icon { bounds, .. }
            | Paint::Monogram { bounds, .. }
            | Paint::Spinner { bounds, .. } => {
                let middle = across(bounds.x + bounds.w / 2);
                let side = bounds.h;
                taller(bounds);
                bounds.w = (bounds.w as f32 * bounds.h as f32 / side.max(1) as f32).round() as i32;
                bounds.x = middle - bounds.w / 2;
            }
            Paint::Image { bounds, clip, .. } => {
                for b in [bounds, clip] {
                    let end = across(b.x + b.w);
                    b.x = across(b.x);
                    b.w = end - b.x;
                }
            }
        }
        grid.paint.push(paint);
    }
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
        assert_eq!(code_most(&airy), 110);
        assert_eq!(code_most(&line), 100);
    }
}
