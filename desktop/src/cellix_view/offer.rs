//! A newer Cellix offered on an older server's bar (#109). Desktop installs Cellix at its own
//! version on a workspace's machine, but the server already running there may have been started
//! by an older one, and an older server's bar has nothing to offer: #116's offer watches only the
//! program the server was started from, and a server from before #116 hasn't one. So Desktop
//! puts the offer on the bar itself, as #116 draws its own: what's ready, and Restart Server in
//! the accent, a press restarting the workspace's server through Desktop's Restart Workspace
//! Server. It stands only on what the server left blank, just left of the bar's own items at its
//! right end, so it never covers what the server draws; where there's no room, or the bar offers
//! a restart already, there's none.

use cellix_render::{Bounds, Font, Grid, Measure, Paint, RegionKind, Rgb, Style, UNIT, region};

/// What a press does, as the bar says it (#116).
pub(crate) const PRESS: &str = "Restart Server";

/// The status bar's words, as the app sets them (`STATUS_FONT`).
const STATUS_FONT: Font = Font {
    mono: false,
    bold: false,
    italic: false,
    size: 90,
};
/// A status item's chip, its top and foot in the row: on rows of Cellix's own, and on a
/// terminal's line (the app's `STATUS_CHIP` and `BELL_CHIP`).
const STATUS_CHIP: (f32, f32) = (0.12, 0.88);
const BELL_CHIP: (f32, f32) = (0.23, 0.86);
/// The most blank columns between two of the bar's items at its right end: past that, what's
/// to the left is the bar's own words.
const ITEM_GAP: u16 = 3;

/// Where the offer stands on the bar: its row, the columns it takes, and the words before
/// Restart Server that fit there.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Placed {
    pub y: u16,
    pub at: u16,
    pub end: u16,
    pub said: String,
}

/// The offer's words before Restart Server, the fullest first: where Cellix `mine` is ready,
/// on `machine` or on this one, and in a narrow bar only the version, as #116 shortens its own.
pub(crate) fn words(mine: &str, machine: Option<&str>) -> [String; 2] {
    let full = match machine {
        Some(machine) => format!("Cellix {mine} is ready on {machine} · "),
        None => format!("Cellix {mine} is ready · "),
    };
    [full, format!("{mine} · ")]
}

/// Where on `grid`'s status bar the offer fits, with the fullest of `words` that does: none
/// where the bar already offers a restart, or has no blank room for it.
pub(crate) fn place(grid: &Grid, measure: &dyn Measure, words: &[String]) -> Option<Placed> {
    let y = grid.height().checked_sub(grid.foot.max(1))?;
    if grid.row_text(y).contains(PRESS) {
        return None;
    }
    let used = used(grid, measure, y);
    let width = grid.width();
    // Up to the items at the bar's right end, as #116's stands.
    // Items at the right end reach it, but for its padding: what stands further in is the
    // bar's words at its left, and the right end is free.
    let end = match (0..width)
        .rev()
        .find(|&x| used[x as usize])
        .filter(|&last| last + 1 + ITEM_GAP >= width)
    {
        None => width.saturating_sub(1),
        Some(last) => {
            let (mut first, mut gap) = (last, 0);
            for x in (0..last).rev() {
                if used[x as usize] {
                    first = x;
                    gap = 0;
                } else {
                    gap += 1;
                    if gap > ITEM_GAP {
                        break;
                    }
                }
            }
            first
        }
    };
    words.iter().find_map(|said| {
        // Measured as one, as it's painted: a column before the words, as #116's chip has,
        // and after them its 0.7 of air and 8 px more before the first item, so it stands about
        // as far from it as the bar's items stand from each other.
        let wide = (measure.width(&format!("{said}{PRESS}"), STATUS_FONT) + 2.15).ceil() as u16;
        let at = end.checked_sub(wide)?;
        // A blank column before it too, so it doesn't run into the bar's words.
        (at >= 1 && (at - 1..end).all(|x| !used[x as usize])).then(|| Placed {
            y,
            at,
            end,
            said: said.clone(),
        })
    })
}

/// What `place` sees on `grid`, for a test that finds no offer: the row, its columns taken
/// (`#`) and blank, and how wide each of `words` measures.
#[cfg(all(test, unix, feature = "cli-smoke"))]
pub(crate) fn explain(grid: &Grid, measure: &dyn Measure, words: &[String]) -> String {
    let y = grid.height().saturating_sub(grid.foot.max(1));
    let used: String = used(grid, measure, y)
        .iter()
        .map(|&u| if u { '#' } else { '.' })
        .collect();
    let wide: Vec<f32> = words
        .iter()
        .map(|w| measure.width(&format!("{w}{PRESS}"), STATUS_FONT))
        .collect();
    format!(
        "row {y} of {} (foot {}): {:?}\n{used}\nwidths {wide:?}",
        grid.height(),
        grid.foot,
        grid.row_text(y)
    )
}

/// The columns of row `y` that something stands in: a letter or mark in a cell, or what's
/// painted over the row, but the bar's own ground and the line over it. Words painted over
/// their letters take the room they're drawn in, not the cells.
fn used(grid: &Grid, measure: &dyn Measure, y: u16) -> Vec<bool> {
    let width = grid.width();
    let mut used: Vec<bool> = (0..width)
        .map(|x| {
            // A letter the pixel tiers leave out, its words painted, takes the room the paint
            // does, which is marked below.
            let cell = grid.cell(x, y);
            !cell.style.painted && !cell.symbol.trim().is_empty()
        })
        .collect();
    let mut mark = |from: f32, to: f32| {
        let from = from.floor().max(0.) as usize;
        let to = (to.ceil().max(0.) as usize).min(width as usize);
        for column in used.iter_mut().take(to).skip(from) {
            *column = true;
        }
    };
    let unit = UNIT as f32;
    let span = |b: &Bounds| (b.x as f32 / unit, (b.x + b.w) as f32 / unit);
    for paint in grid.paint_on_row(y) {
        match paint {
            // The bar's ground, and the line over it: wider than any item.
            Paint::Panel { bounds, .. } | Paint::Wash { bounds, .. }
                if bounds.w >= i32::from(width) * UNIT / 2 => {}
            Paint::Hairline { .. } => {}
            Paint::Text {
                x,
                text,
                font,
                align_right,
                centred,
                ..
            } => {
                let at = *x as f32 / unit;
                let wide = measure.width(text, *font);
                if *align_right {
                    mark(at - wide, at);
                } else if *centred {
                    mark(at - wide / 2., at + wide / 2.);
                } else {
                    mark(at, at + wide);
                }
            }
            Paint::Panel { bounds, .. }
            | Paint::Wash { bounds, .. }
            | Paint::Icon { bounds, .. }
            | Paint::Monogram { bounds, .. }
            | Paint::Spinner { bounds, .. }
            | Paint::Strips { bounds, .. }
            | Paint::Corners { bounds, .. }
            | Paint::Image { bounds, .. } => {
                let (from, to) = span(bounds);
                mark(from, to);
            }
        }
    }
    used
}

/// Draws the offer where `place` put it, as #116 draws its own: the words in the bar's colour,
/// the brighter text's while it's pointed at, Restart Server in the accent, and a status item's
/// region round them, which Desktop lights under the pointer. Returns its chip.
pub(crate) fn draw(
    grid: &mut Grid,
    measure: &dyn Measure,
    placed: &Placed,
    (text, accent): (Rgb, Rgb),
    hovered: bool,
) -> Bounds {
    let Placed { y, at, end, said } = placed;
    let (y, at, end) = (*y, *at, *end);
    // The bar's own colours, from a blank cell of it where the offer stands.
    let bar = grid.cell(at, y).style;
    let first = grid.painted_so_far();
    let wide = measure.width(said, STATUS_FONT) + measure.width(PRESS, STATUS_FONT);
    let (top, bottom) = if cellix_components::measures::roomy(measure) {
        STATUS_CHIP
    } else {
        BELL_CHIP
    };
    let left = at as f32 + 0.4;
    let right = (at as f32 + 1.0 + wide + 0.7).min(end as f32 - 0.4);
    let chip = Bounds::cells(left, y as f32 + top, right - left, bottom - top);
    let style = Style {
        fg: if hovered { text } else { bar.fg },
        ..bar
    };
    let cell = grid.label_at(f32::from(at + 1), at + 1, y, said, style, end, 90);
    let x = f32::from(at + 1) + measure.width(said, STATUS_FONT);
    grid.label_at(x, cell, y, PRESS, Style { fg: accent, ..bar }, end, 90);
    grid.tag(
        first,
        RegionKind::StatusItem,
        chip,
        region::key(PRESS),
        if hovered { region::HOVER } else { 0 },
        Some(PRESS),
    );
    chip
}

/// A version's three numbers, without what follows a `-` or `+`, as #116 reads them.
fn parts(version: &str) -> Option<[u64; 3]> {
    let core = version.split(['-', '+']).next()?;
    let mut numbers = core.split('.').map(|n| n.parse::<u64>().ok());
    let found = [numbers.next()??, numbers.next()??, numbers.next()??];
    numbers.next().is_none().then_some(found)
}

/// Whether `mine` is newer than `server`'s, number by number.
pub(crate) fn newer_than(mine: &str, server: &str) -> bool {
    matches!((parts(mine), parts(server)), (Some(a), Some(b)) if a > b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cellix_render::CellMeasure;

    #[test]
    fn only_a_server_older_by_number_is_offered_a_newer_cellix() {
        assert!(newer_than("0.39.0", "0.38.3"));
        assert!(newer_than("0.39.10", "0.39.9"), "by number, not by letter");
        assert!(newer_than("1.0.0", "0.99.99"));
        assert!(!newer_than("0.39.0", "0.39.0"));
        assert!(
            !newer_than("0.38.3", "0.39.0"),
            "a newer server isn't offered an older one"
        );
        assert!(!newer_than("0.39.0", "unknown"));
        assert!(!newer_than("0.39.0", "0.38"));
    }

    fn bar(words: &str, items: &str) -> Grid {
        let mut grid = Grid::new(120, 3, Style::default());
        grid.put_str(1, 2, words, Style::default(), 120);
        let at = 120 - items.chars().count() as u16 - 1;
        grid.put_str(at, 2, items, Style::default(), 120);
        grid
    }

    /// It stands left of the bar's items at its right end, on blank cells only, the fullest
    /// words that fit first; none where nothing fits, or where the bar offers one itself.
    #[test]
    fn the_offer_stands_only_on_what_the_bar_left_blank() {
        let words = words("0.39.0", Some("lab"));
        let items = "Ln 1, Col 1  UTF-8  Rust  @  #";
        let grid = bar("main", items);
        let placed = place(&grid, &CellMeasure, &words).expect("room for it");
        assert_eq!(placed.said, "Cellix 0.39.0 is ready on lab · ");
        // Up to the first item, its words a column in, the chip's air after them and room
        // before the item: as far from it as the bar's items are from each other.
        assert_eq!(placed.end, 120 - items.len() as u16 - 1);
        assert_eq!(
            placed.at,
            placed.end - (placed.said.chars().count() + PRESS.len()) as u16 - 3
        );
        // Only the version, where the bar's words leave less room.
        let grid = bar(&"w".repeat(50), "Ln 1, Col 1  UTF-8  Rust  @  #");
        assert_eq!(
            place(&grid, &CellMeasure, &words).unwrap().said,
            "0.39.0 · "
        );
        // Nothing, where not even that fits.
        let grid = bar(&"w".repeat(70), "Ln 1, Col 1  UTF-8  Rust  @  #");
        assert_eq!(place(&grid, &CellMeasure, &words), None);
        // Nothing, where the bar offers a restart of its own (#116).
        let grid = bar("main", "Cellix 0.39.0 installed · Restart Server  @");
        assert_eq!(place(&grid, &CellMeasure, &words), None);
    }

    /// Words set narrower than the cells they'd take, as the pixel tiers set the bar's.
    struct Narrow;

    impl Measure for Narrow {
        fn advances(&self, text: &str, _font: Font) -> std::rc::Rc<Vec<f32>> {
            std::rc::Rc::new(text.chars().map(|_| 0.5).collect())
        }

        fn in_cells(&self) -> bool {
            false
        }
    }

    /// The bar's items are painted, right-aligned, over their letters in the cells, which the
    /// pixel tiers leave out: the offer stands just left of the words as they're drawn, not left
    /// of the cells their letters would take.
    #[test]
    fn the_offer_stands_by_the_items_as_painted_not_their_cells() {
        let words = words("0.39.0", None);
        let items = "Spaces: 4   UTF-8   Python   16 lines   Ln 1, Col 1";
        let mut grid = Grid::new(120, 3, Style::default());
        let wide = items.chars().count() as u16;
        let painted = Style {
            painted: true,
            ..Style::default()
        };
        grid.put_str(118 - wide, 2, items, painted, 120);
        grid.paint.push(Paint::Text {
            x: 118 * UNIT,
            y: 2 * UNIT,
            max_width: 118 * UNIT,
            text: items.into(),
            color: Rgb(1, 2, 3),
            font: STATUS_FONT,
            align_right: true,
            centred: false,
            underline: false,
            span_centred: false,
        });
        let placed = place(&grid, &Narrow, &words).expect("room for it");
        // Drawn at half a column a letter, the items start at 118 - 25.5.
        assert_eq!(placed.end, 92);
    }

    /// What's painted over the bar's row with no letters in its cells takes room too.
    /// A bar with words only at its left, as one with no file open, has no items at its right
    /// end: the offer stands there, not before the words.
    #[test]
    fn a_bar_with_nothing_at_its_right_end_has_the_offer_there() {
        let words = words("0.39.0", None);
        let mut grid = Grid::new(120, 3, Style::default());
        grid.put_str(2, 2, "Cmd+P open  Cmd+G review", Style::default(), 120);
        let placed = place(&grid, &CellMeasure, &words).expect("room for it");
        assert_eq!(placed.said, "Cellix 0.39.0 is ready · ");
        assert_eq!(placed.end, 119);
    }

    #[test]
    fn what_is_painted_on_the_bar_is_not_taken_for_blank() {
        let words = words("0.39.0", None);
        let mut grid = bar("main", "@");
        let clear = place(&grid, &CellMeasure, &words).unwrap();
        grid.panel(
            Bounds::cells(f32::from(clear.at) + 2., 2.1, 3., 0.8),
            22,
            Some(Rgb(1, 2, 3)),
            None,
        );
        // Only the shorter words fit right of the chip, clear of it.
        let moved = place(&grid, &CellMeasure, &words).unwrap();
        assert_eq!(moved.said, "0.39.0 · ");
        assert!(
            moved.at > clear.at + 5,
            "{moved:?} over a chip at {}",
            clear.at + 2
        );
    }
}
