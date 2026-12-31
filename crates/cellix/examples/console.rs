//! Render a captured CellBackend stream in a plain terminal for harness/x tour.
//! stdin carries PTY output, stdout raw RGB. No Cellix paint or icon lookups.
use cellix_render::{Bounds, CursorShape, Grid, Rasterizer, Rgb, SoftwareRasterizer, Style};
use std::io::{self, Read, Write};
use vt100::Color;

// vt100 keeps the position and visibility but leaves DECSCUSR to callbacks.
// Use the visible part of the blink, as the tour does for a block.
struct Cursor(CursorShape);

impl vt100::Callbacks for Cursor {
    fn unhandled_csi(
        &mut self,
        _: &mut vt100::Screen,
        first: Option<u8>,
        second: Option<u8>,
        params: &[&[u16]],
        last: char,
    ) {
        if (first, second, last) == (Some(b' '), None, 'q') {
            self.0 = match params.first().and_then(|p| p.first()) {
                Some(5 | 6) => CursorShape::Bar,
                Some(3 | 4) => CursorShape::Underline,
                _ => CursorShape::Block,
            };
        }
    }
}

fn rgb(colour: Color, default: Rgb) -> Rgb {
    match colour {
        Color::Rgb(r, g, b) => Rgb(r, g, b),
        // CellBackend always sends true colour. Untouched cells use the
        // terminal's default colours.
        _ => default,
    }
}

fn main() -> io::Result<()> {
    let args: Vec<_> = std::env::args()
        .skip(1)
        .map(|s| s.parse::<u16>().unwrap())
        .collect();
    let [cols, rows, cw, ch, r, g, b] = args[..] else {
        panic!("console COLS ROWS CW CH R G B");
    };
    let mut term = vt100::Parser::new_with_callbacks(rows, cols, 0, Cursor(CursorShape::Block));
    let mut buf = [0; 65536];
    let mut input = io::stdin().lock();
    loop {
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        term.process(&buf[..n]);
    }
    let screen = term.screen();
    let bg = Rgb(r as u8, g as u8, b as u8);
    let mut grid = Grid::new(
        cols,
        rows,
        Style {
            bg,
            ..Default::default()
        },
    );
    // Limit coverage to the unpatched mono face. System fonts, emoji
    // and Nerd Font fallbacks would hide missing glyphs on the test Mac.
    let face = ttf_parser::Face::parse(
        include_bytes!("../../cellix-render/fonts/JetBrainsMonoVariable.ttf"),
        0,
    )
    .unwrap();
    let mut missing = std::collections::BTreeSet::new();
    for y in 0..rows {
        for x in 0..cols {
            let cell = screen.cell(y, x).unwrap();
            if cell.is_wide_continuation() {
                continue;
            }
            let mut style = Style {
                fg: rgb(cell.fgcolor(), Rgb(210, 210, 210)),
                bg: rgb(cell.bgcolor(), bg),
                bold: cell.bold(),
                italic: cell.italic(),
                underline: cell.underline(),
                painted: false,
            };
            let cursor = !screen.hide_cursor() && screen.cursor_position() == (y, x);
            if (cursor && term.callbacks().0 == CursorShape::Block) != cell.inverse() {
                std::mem::swap(&mut style.bg, &mut style.fg);
            }
            let s = if cell.has_contents() {
                cell.contents()
            } else {
                " "
            };
            let shown = if s.chars().all(|c| face.glyph_index(c).is_some()) {
                s
            } else {
                missing.insert(s);
                "?"
            };
            grid.put_str(x, y, shown, style, cols);
            if cursor {
                let (x, y) = (f32::from(x), f32::from(y));
                let h = 2.0 / f32::from(ch);
                let bounds = match term.callbacks().0 {
                    CursorShape::Bar => Bounds::cells(x, y, 2.0 / f32::from(cw), 1.0),
                    CursorShape::Underline => Bounds::cells(x, y + 1.0 - h, 1.0, h),
                    CursorShape::Block => continue,
                };
                grid.exact_fill(bounds, style.fg);
            }
        }
    }
    if !missing.is_empty() {
        eprintln!("Missing in basic font: {missing:?}");
    }
    let mut raster = SoftwareRasterizer::new(cw.into(), ch.into()).unwrap();
    let mut out = io::stdout().lock();
    for y in 0..rows {
        out.write_all(&raster.row(&grid, y).rgb)?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../test_env.rs"]
mod test_env;

#[test]
fn the_console_follows_the_terminal_cursor_shape_across_writes() {
    let mut term = vt100::Parser::new_with_callbacks(2, 8, 0, Cursor(CursorShape::Block));
    for (number, shape) in [
        (5, CursorShape::Bar),
        (4, CursorShape::Underline),
        (2, CursorShape::Block),
        (6, CursorShape::Bar),
        (0, CursorShape::Block),
    ] {
        term.process(format!("\x1b[{number} ").as_bytes());
        term.process(b"q\x1b[?25h");
        assert_eq!(term.callbacks().0, shape);
    }
}
