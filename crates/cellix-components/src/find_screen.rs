//! What Find does over a screen that lists things rather than a file or a terminal: a list in
//! the side pane, Review or the Task page. It reads all the screen holds by drawing it tall,
//! scrolls it to the match it's on and marks what shows. Both routes' windows use it.
use cellix_render::{Bounds, Grid, Measure, Paint, Rect, Rgb, Style};

use crate::find::{Find, Looked};
use crate::theme::Theme;

/// Rows a screen is drawn into for Find to read all it holds.
pub const ROWS: u16 = 600;
/// Most matches marked on one row.
const ROW_MATCHES: usize = 64;
/// A mark behind painted letters: its share of the row, and how far it reaches past them.
const MARK_HEIGHT: f32 = 0.76;
const MARK_AIR: f32 = 0.1;

/// A window whose screens Find looks through.
pub trait Screen {
    fn size(&self) -> (u16, u16);
    /// What a grid to read it from starts as.
    fn ground(&self) -> Style;
    /// The parts of a screen, each scrolling on its own: its place, how far it's scrolled and
    /// the furthest it goes. `tall` is every part from its top in a grid `ROWS` tall. `rows` is
    /// how many rows each part held when it was read, for a part with no end of its own.
    fn parts(&self, looked: Looked, tall: bool, rows: &[usize]) -> Vec<(Rect, usize, usize)>;
    fn scroll(&mut self, looked: Looked, part: usize, top: usize);
    /// Draws it as it stands, or `tall`, never to be shown.
    fn draw(&self, grid: &mut Grid, looked: Looked, tall: bool);
}

/// A row's letters across `rect` and the column each stands in: a wide letter takes two
/// columns and is one letter.
pub fn row_chars(grid: &Grid, rect: Rect, y: u16) -> (String, Vec<u16>) {
    let mut text = String::new();
    let mut columns = Vec::new();
    for x in rect.x..rect.right().min(grid.width()) {
        if let Some(letter) = grid.cell(x, y).symbol.chars().next() {
            text.push(letter);
            columns.push(x);
        }
    }
    (text, columns)
}

/// Every row the screen Find is on holds, part by part and each from its top, with how
/// many rows each part has: what Find looks through there. A part longer than
/// `ROWS` is read that far.
fn rows(screen: &mut impl Screen, looked: Looked) -> (Vec<String>, Vec<usize>) {
    let parts = screen.parts(looked, false, &[]);
    for part in 0..parts.len() {
        screen.scroll(looked, part, 0);
    }
    let mut grid = Grid::new(screen.size().0, ROWS, screen.ground());
    screen.draw(&mut grid, looked, true);
    let (mut rows, mut counts) = (Vec::new(), Vec::new());
    for (rect, ..) in screen.parts(looked, true, &[]) {
        let mut part: Vec<String> = (rect.y..rect.bottom().min(ROWS))
            .map(|y| row_chars(&grid, rect, y).0)
            .collect();
        while part.last().is_some_and(|row| row.trim().is_empty()) {
            part.pop();
        }
        counts.push(part.len());
        rows.extend(part);
    }
    for (part, (_, top, _)) in parts.iter().enumerate() {
        screen.scroll(looked, part, *top);
    }
    (rows, counts)
}

/// Searches the screen `find` is on for its query: all it holds, each part from its top.
pub fn search(screen: &mut impl Screen, find: &mut Find) {
    let (rows, parts) = rows(screen, find.looked);
    find.search(&rows.join("\n"), 0);
    find.rows = rows;
    find.parts = parts;
}

/// Scrolls the part the match Find is on stands in so the match shows, a third of the
/// way down where it goes that far. Each part scrolls in its own rows, so the place is
/// found by looking.
pub fn show<S: Screen>(screen: &mut S, find: &Find) {
    let (size, ground) = (screen.size(), screen.ground());
    if let Some((part, ..)) = find.listed_matches().get(find.current) {
        let (looked, part) = (find.looked, *part);
        let parts = screen.parts(looked, false, &find.parts);
        if let Some(&(rect, was, last)) = parts.get(part) {
            let wanted = rect.y + rect.h / 3;
            // The row the match shows on with the part scrolled to `top`, if it shows.
            let shows = |screen: &mut S, top: usize| -> Option<u16> {
                Screen::scroll(screen, looked, part, top);
                let mut grid = Grid::new(size.0, size.1, ground);
                Screen::draw(screen, &mut grid, looked, false);
                let on = marks(screen, &grid, find).into_iter().find(|m| m.3);
                on.map(|(y, ..)| y)
            };
            // Where a part scrolls a row at a time, the match's own row says how far,
            // and a long diff isn't drawn once for every row it has.
            let above = usize::from(rect.h / 3);
            let guess = find
                .row_in_part(find.current)
                .saturating_sub(above)
                .min(last);
            let mut best = shows(screen, guess).map(|y| (y.abs_diff(wanted), guess));
            if best.is_none() {
                for top in 0..=last.min(usize::from(ROWS)) {
                    match (shows(screen, top), best) {
                        (Some(y), _) => {
                            let off = y.abs_diff(wanted);
                            if best.is_none_or(|(least, _)| off < least) {
                                best = Some((off, top));
                            }
                        }
                        // Past the tops that show it.
                        (None, Some(_)) => break,
                        (None, None) => {}
                    }
                }
            }
            screen.scroll(looked, part, best.map_or(was, |(_, top)| top));
        }
    }
}

/// Each match in view on the screen Find is on, as it's drawn on `grid`: its row, its
/// first column, its columns, and whether it's the one Find is on. Which of all a part's
/// matches these are is told from their order, since a part's rows aren't the screen's.
pub fn marks(screen: &impl Screen, grid: &Grid, find: &Find) -> Vec<(u16, u16, u16, bool)> {
    let Ok(matcher) = find.options.matcher(&find.query) else {
        return Vec::new();
    };
    let all = find.listed_matches();
    let mut marks = Vec::new();
    let parts = screen.parts(find.looked, false, &find.parts);
    for (part, (rect, ..)) in parts.into_iter().enumerate() {
        let mut seen = Vec::new();
        let mut view = Vec::new();
        for y in rect.y..rect.bottom().min(grid.height()) {
            let (text, columns) = row_chars(grid, rect, y);
            let found = cellix_core::pattern::char_ranges(&matcher, &text, ROW_MATCHES);
            for (start, end) in found {
                if end <= start || end > columns.len() {
                    continue;
                }
                let letters: String = text.chars().skip(start).take(end - start).collect();
                let x = columns[start];
                seen.push((y, x, columns[end - 1] + 1 - x, (start, letters)));
            }
            view.push(text);
        }
        // This part's matches, each with its place among all of them.
        let own: Vec<(usize, &(usize, usize, String))> = all
            .iter()
            .enumerate()
            .filter(|(_, m)| m.0 == part)
            .collect();
        let fits = |from: usize| {
            seen.iter().enumerate().all(|(i, mark)| {
                own.get(from + i)
                    .is_some_and(|(_, m)| m.1 == mark.3.0 && m.2 == mark.3.1)
            })
        };
        let on = own.iter().position(|(index, _)| *index == find.current);
        // Where their order fits more than one run of the part's, as lines alike but for what's
        // round them do, the one whose rows are most like those in view; of those, the one
        // Find is in.
        let first = find.parts.iter().take(part).sum::<usize>();
        let like = |from: usize| {
            let (Some((index, _)), Some(mark)) = (own.get(from), seen.first()) else {
                return 0;
            };
            let (row, at) = (
                first + find.row_in_part(*index),
                usize::from(mark.0 - rect.y),
            );
            (view.iter().enumerate())
                .filter(|(y, text)| {
                    (row + y)
                        .checked_sub(at)
                        .and_then(|row| find.rows.get(row))
                        .is_some_and(|row| {
                            !row.trim().is_empty() && row.trim_end() == text.trim_end()
                        })
                })
                .count()
        };
        let runs: Vec<usize> = (0..own.len()).filter(|from| fits(*from)).collect();
        let from = if runs.len() > 1 {
            let in_it = |from: usize| on.is_some_and(|on| (from..from + seen.len()).contains(&on));
            (runs.into_iter().rev()).max_by_key(|from| (like(*from), in_it(*from)))
        } else {
            runs.first().copied()
        };
        for (i, (y, x, w, _)) in seen.into_iter().enumerate() {
            let it = from.zip(on).is_some_and(|(from, on)| from + i == on);
            marks.push((y, x, w, it));
        }
    }
    marks
}

/// Marks what Find found in the pane's list: the cells, and behind what's painted over
/// them, since text set in pixels doesn't stand on its cells' columns.
pub fn mark(
    grid: &mut Grid,
    marks: &[(u16, u16, u16, bool)],
    (measure, theme): (&dyn Measure, &Theme),
    mut moved: impl FnMut(usize),
) {
    for &(y, x, w, on) in marks {
        // The one Find is on is the blue, ringed where there are pixels, as in a file.
        let (color, ring) = if on {
            (theme.current_match(), Some(theme.focus))
        } else {
            (theme.found, None)
        };
        let spot = Rect::new(x, y, w, 1);
        // One or the other: painted letters aren't over their cells, so a mark on the
        // cells too would show beside them. Code is its cells' own letters in pixels too.
        let painted = !measure.in_cells() && grid.cell(x, y).style.painted;
        if painted {
            if let Some(index) = mark_painted(grid, spot, (color, ring), measure) {
                moved(index);
            }
        } else {
            grid.set_style(spot, |style| Style { bg: color, ..style });
            if let Some(ring) = ring.filter(|_| !measure.in_cells()) {
                let shape = Bounds::cells(f32::from(x), f32::from(y), f32::from(w), 1.0);
                grid.panel(shape, 4, None, Some(ring));
            }
        }
    }
}

/// Puts a mark behind the painted letters that stand in `spot`'s cells: the run of text
/// painted on that row whose letters those are, measured to where they start and end.
fn mark_painted(
    grid: &mut Grid,
    spot: Rect,
    (color, ring): (Rgb, Option<Rgb>),
    measure: &dyn Measure,
) -> Option<usize> {
    let unit = cellix_render::UNIT;
    let letters: Vec<char> = (spot.x..spot.right())
        .filter_map(|x| grid.cell(x, spot.y).symbol.chars().next())
        .collect();
    let row = i32::from(spot.y) * unit;
    let mut place = None;
    for (index, paint) in grid.paint.iter().enumerate() {
        let Paint::Text {
            x,
            y,
            text,
            font,
            align_right,
            centred: false,
            ..
        } = paint
        else {
            continue;
        };
        // On this row, or lifted a little in it.
        if (*y - row).abs() > unit / 2 {
            continue;
        }
        let wide = |text: &str| measure.width(text, *font);
        let right = *x as f32 / unit as f32;
        let left = if *align_right {
            right - wide(text)
        } else {
            right
        };
        let chars: Vec<char> = text.chars().collect();
        // Its first letter's cell is at or just after where it's painted from.
        let found = [left.floor(), left.ceil(), left.ceil() + 1.0]
            .into_iter()
            .filter_map(|first| usize::try_from(i32::from(spot.x) - first as i32).ok())
            .find(|from| chars.get(*from..from + letters.len()) == Some(&letters[..]));
        if let Some(from) = found {
            let before: String = chars[..from].iter().collect();
            let these: String = letters.iter().collect();
            place = Some((index, left + wide(&before), wide(&these), *y));
            break;
        }
    }
    let (index, at, wide, y) = place?;
    let top = y as f32 / unit as f32 + (1.0 - MARK_HEIGHT) / 2.0;
    let bounds = Bounds::cells(at - MARK_AIR, top, wide + MARK_AIR * 2.0, MARK_HEIGHT);
    let mark = Paint::Panel {
        bounds,
        radius: 8,
        fill: Some(color),
        border: ring,
        shadow: false,
        dashed: false,
        inset: false,
    };
    grid.insert_paint(index, mark);
    Some(index)
}
