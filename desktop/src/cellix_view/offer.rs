//! A newer Cellix offered on an older server's bar (#109). Desktop installs Cellix at its own
//! version on a workspace's machine, but the server already running there may have been started
//! by an older one, and an older server's bar has nothing to offer: #116's offer watches only the
//! program the server was started from, and a server from before #116 hasn't one. So Desktop
//! puts the offer on the bar itself, as #116 draws its own: what's ready, and Restart Server in
//! the accent, a press restarting the workspace's server through Desktop's Restart Workspace
//! Server. It stands only on what the server left blank, just left of the bar's own items at its
//! right end, so it never covers what the server draws; where there's no room, or the bar offers
//! a restart already, there's none. Once a press has restarted the server into Desktop's Cellix,
//! an older server there since is one an older Cellix's window started again as it reconnected:
//! that's said in the offer's place, with nothing to press, as pressing again would only race it
//! again (`again`).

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
    /// Restart Server follows the words, and a press restarts; none after a note (`again`).
    pub press: bool,
    /// Where the words start, in columns: painted, they end the bar's own gap between items
    /// before the first item, as each item ends before the next.
    pub start: f32,
}

/// The first Cellix whose servers step down when asked, keeping their sessions, as a restart
/// asks: servers came in this release with it, so an older one is a broker, which has no bar to
/// offer on. One that says it's older isn't offered a restart it couldn't take.
pub(crate) const STEPS_DOWN: &str = "0.38.0";

/// Whether a server at version `server` is offered Desktop's Cellix `mine`: older by number,
/// and one that can step down.
pub(crate) fn offered(mine: &str, server: &str) -> bool {
    newer_than(mine, server) && !newer_than(STEPS_DOWN, server)
}

/// What's said in the offer's place once Desktop's restart came back to an older server: an
/// older Cellix's window, on `machine` or this one, started its own `server` again. In a narrow
/// bar, only that it came back.
pub(crate) fn again(server: &str, machine: Option<&str>) -> [String; 2] {
    let full = match machine {
        Some(machine) => format!("An older Cellix window on {machine} started {server} again"),
        None => format!("An older Cellix window started {server} again"),
    };
    [full, format!("Cellix {server} started again")]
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
    place_with(grid, measure, words, PRESS)
}

/// `place`, for words said with nothing to press (`again`).
pub(crate) fn place_note(grid: &Grid, measure: &dyn Measure, words: &[String]) -> Option<Placed> {
    place_with(grid, measure, words, "")
}

/// Until the first restart, an older server can still lay out file details
/// under its restart button. Omit just the colliding runs in the displayed
/// copy. Keep the server's button, its hit area and the original frame intact.
pub(crate) fn clear_overlap(grid: &Grid, measure: &dyn Measure, shown: &mut Option<Grid>) {
    let Some(button) = grid
        .regions()
        .iter()
        .find(|r| r.kind == RegionKind::StatusItem && r.label.as_deref() == Some(PRESS))
    else {
        return;
    };
    let Some(row) = grid.height().checked_sub(grid.foot.max(1)) else {
        return;
    };
    for (index, paint) in grid.indexed_paint_on_row(row) {
        if index >= button.paint.0 as usize {
            break;
        }
        if let Paint::Text {
            align_right: true,
            x,
            text,
            font,
            ..
        } = paint
            && !text.is_empty()
            && *x > button.bounds.x
            && *x - cellix_render::units(measure.width(text, *font))
                < button.bounds.x + button.bounds.w
        {
            let copy = shown.get_or_insert_with(|| grid.clone());
            if let Paint::Text { text, .. } = &mut copy.paint[index] {
                text.clear();
            }
        }
    }
}

fn place_with(grid: &Grid, measure: &dyn Measure, words: &[String], press: &str) -> Option<Placed> {
    let y = grid.height().checked_sub(grid.foot.max(1))?;
    // A proportional label can fit on the bar even when the cells underneath
    // hold only its first few letters. Older servers can send just the cells.
    if grid.row_text(y).contains(PRESS)
        || grid
            .paint_on_row(y)
            .any(|p| matches!(p, Paint::Text { text, .. } if text == PRESS))
    {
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
    // The first item's left edge as it's drawn: its letter's column, or where it's painted,
    // which is seldom on a column's edge. By the column alone, the gap before it came out up to
    // a column wider than the items keep between them (ui-expert on #109).
    let letter = {
        let cell = grid.cell(end, y);
        !cell.style.painted && !cell.symbol.trim().is_empty()
    };
    let painted = (spans(grid, measure, y).into_iter())
        .map(|(from, _)| from)
        .filter(|from| from.floor() >= f32::from(end))
        .fold(f32::INFINITY, f32::min);
    let first_left = if letter || painted.is_infinite() {
        f32::from(end)
    } else {
        painted
    };
    // The words end the bar's own gap between items before it: the details are joined by
    // three spaces (the app's `PART`), so each item ends that far before the next.
    let right = first_left - measure.width("   ", STATUS_FONT);
    words.iter().find_map(|said| {
        let start = right - measure.width(&format!("{said}{press}"), STATUS_FONT);
        // A column before the words, as #116's chip has, and a blank one before that, so it
        // doesn't run into the bar's words.
        let at = (start - 1.0).floor();
        (at >= 1.0).then_some(())?;
        let at = at as u16;
        (at - 1..end).all(|x| !used[x as usize]).then(|| Placed {
            y,
            at,
            end,
            said: said.clone(),
            press: !press.is_empty(),
            start,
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
    for (from, to) in spans(grid, measure, y) {
        let from = from.floor().max(0.) as usize;
        let to = (to.ceil().max(0.) as usize).min(width as usize);
        for column in used.iter_mut().take(to).skip(from) {
            *column = true;
        }
    }
    used
}

/// What's painted over row `y`, from and to the columns it's drawn in, but the bar's own ground
/// and the line over it.
fn spans(grid: &Grid, measure: &dyn Measure, y: u16) -> Vec<(f32, f32)> {
    let width = grid.width();
    let unit = UNIT as f32;
    let span = |b: &Bounds| (b.x as f32 / unit, (b.x + b.w) as f32 / unit);
    let mut spans = Vec::new();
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
                spans.push(if *align_right {
                    (at - wide, at)
                } else if *centred {
                    (at - wide / 2., at + wide / 2.)
                } else {
                    (at, at + wide)
                });
            }
            Paint::Panel { bounds, .. }
            | Paint::Wash { bounds, .. }
            | Paint::Icon { bounds, .. }
            | Paint::Monogram { bounds, .. }
            | Paint::Spinner { bounds, .. }
            | Paint::Strips { bounds, .. }
            | Paint::Corners { bounds, .. }
            | Paint::Image { bounds, .. } => spans.push(span(bounds)),
        }
    }
    spans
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
    let Placed {
        y,
        at,
        end,
        said,
        press,
        start,
    } = placed;
    let (y, at, end) = (*y, *at, *end);
    // The bar's own colours, from a blank cell of it where the offer stands.
    let bar = grid.cell(at, y).style;
    let first = grid.painted_so_far();
    let pressed = if *press { PRESS } else { "" };
    let wide = measure.width(said, STATUS_FONT) + measure.width(pressed, STATUS_FONT);
    // A status item's chip, as the app's are (`measures::status_chip`): one height across the
    // foot where a row has room (#159), and the terminal's line's own.
    let (top, bottom) = cellix_components::measures::status_chip(measure);
    // Its air either side, as #116's chip keeps, from where the words start as painted.
    let left = *start - 0.6;
    let right = (*start + wide + 0.7).min(end as f32 - 0.4);
    let chip = Bounds::cells(left, y as f32 + top, right - left, bottom - top);
    let style = Style {
        fg: if hovered { text } else { bar.fg },
        ..bar
    };
    let column = (start.round() as u16).max(at + 1);
    let cell = grid.label_at(*start, column, y, said, style, end, 90);
    // A note: said in the bar's colour, with nothing to press or light.
    if !*press {
        return chip;
    }
    let x = *start + measure.width(said, STATUS_FONT);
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
    fn a_server_from_before_servers_stepped_down_isnt_offered_a_restart() {
        assert!(offered("0.39.0", "0.38.0"));
        assert!(offered("0.39.0", "0.38.3"));
        assert!(
            !offered("0.39.0", "0.37.9"),
            "before servers, no step down to ask"
        );
        assert!(!offered("0.39.0", "0.1.0"));
        assert!(!offered("0.39.0", "0.39.0"));
    }

    #[test]
    fn a_note_in_the_offers_place_has_nothing_to_press() {
        let grid = bar("main  ·  Ln 3, Col 1", "UTF-8  ·  ⚑ 2");
        let words = again("0.38.0", None);
        let placed = place_note(&grid, &CellMeasure, &words).expect("room for it");
        assert_eq!(placed.said, words[0]);
        assert!(!placed.press);
        let mut drawn = grid.clone();
        draw(
            &mut drawn,
            &CellMeasure,
            &placed,
            (Rgb(1, 2, 3), Rgb(4, 5, 6)),
            false,
        );
        let row = drawn.row_text(placed.y);
        assert!(row.contains(&words[0]), "{row:?}");
        assert!(!row.contains(PRESS), "{row:?}");
        assert_eq!(
            drawn.regions().len(),
            grid.regions().len(),
            "a note is no item to press"
        );
        // Where the whole note doesn't fit, only that it came back.
        let narrow = bar(&"w".repeat(70), "UTF-8  ·  ⚑ 2");
        let short = place_note(&narrow, &CellMeasure, &words).map(|p| p.said);
        assert_eq!(short.as_deref(), Some(words[1].as_str()));
    }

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
        // Up to the first item: the words end three columns before it, as the bar's items end
        // before the next, and the chip's column and a blank one come before them.
        assert_eq!(placed.end, 120 - items.len() as u16 - 1);
        assert_eq!(
            placed.at,
            placed.end - (placed.said.chars().count() + PRESS.len()) as u16 - 4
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

    #[test]
    fn a_restart_painted_by_the_server_is_the_only_offer_on_the_bar() {
        let mut grid = bar("main", "@");
        let said = "Cellix 0.39.0 installed · ";
        // As in App::draw_status_update, both labels share a span measured in the
        // proportional font. Only the painted text has room for the whole action.
        let end = 116;
        let start = end - Narrow.width(&format!("{said}{PRESS}"), STATUS_FONT).ceil() as u16;
        let cell = grid.label_at(start.into(), start, 2, said, Style::default(), end, 90);
        let x = f32::from(start) + Narrow.width(said, STATUS_FONT);
        grid.label_at(x, cell, 2, PRESS, Style::default(), end, 90);
        assert!(!grid.row_text(2).contains(PRESS));
        assert!(
            grid.paint_on_row(2)
                .any(|p| matches!(p, Paint::Text { text, .. } if text == PRESS))
        );
        assert_eq!(place(&grid, &Narrow, &words("0.39.0", None)), None);
        assert_eq!(place_note(&grid, &Narrow, &again("0.38.0", None)), None);
    }

    #[test]
    fn an_old_servers_file_details_never_cover_its_restart_button() {
        let mut grid = bar("main", "@");
        let placed = place(&grid, &CellMeasure, &words("0.39.0", None)).unwrap();
        let label = |grid: &mut Grid, end: u16| {
            grid.label_right_at(end.into(), end, 2, "Ln 1, Col 1", Style::default(), 90);
        };
        label(&mut grid, placed.at - 1);
        label(&mut grid, placed.end);
        draw(
            &mut grid,
            &CellMeasure,
            &placed,
            (Rgb(1, 2, 3), Rgb(4, 5, 6)),
            false,
        );
        let mut shown = None;
        clear_overlap(&grid, &CellMeasure, &mut shown);
        let shown = shown.unwrap();
        let labels = |g: &Grid, word: &str| {
            g.paint_on_row(2)
                .filter(|p| matches!(p, Paint::Text {text, ..} if text == word))
                .count()
        };
        assert_eq!(labels(&grid, "Ln 1, Col 1"), 2);
        assert_eq!(labels(&shown, "Ln 1, Col 1"), 1);
        assert_eq!(labels(&shown, PRESS), 1);
        assert_eq!(shown.regions(), grid.regions());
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
        // The words end the items' own gap, "   " as painted, before the first item, as each
        // item ends before the next (ui-expert on #109: 33 px where the items keep 25).
        let ends = placed.start + Narrow.width(&format!("{}{PRESS}", placed.said), STATUS_FONT);
        assert_eq!(ends, 92.5 - Narrow.width("   ", STATUS_FONT));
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
