//! The layer's Machine tab (#381): how busy this machine is and whose work it is. A headline
//! that says whether anything is short, a picture of the memory (or the cores) by who holds
//! it, the machine's totals, and a list of the workspaces, their agents and their jobs.
//!
//! Numbers change at every reading, and a row mustn't move from under the pointer: while the
//! pointer is on the list or a row is picked, the rows stand. Their numbers follow each
//! reading, a row whose thing has ended stays where it is and says so, nothing opens by
//! itself, and what's new waits. A press acts only on what the window showed at that place.

use cellix_components::machine_page::{
    self as model, Area, HISTORY, Headline, LOOKING, Look, UNREAD, areas, cells, picture_title,
    what,
};
use cellix_render::{Bounds, Rect, Rgb, Style};

use super::{Hit, Ink, NOTE, Named, TITLE, filter_chip, font};
use crate::machine::Busy;
use crate::theme::mix;

pub use cellix_components::machine_page::{Act, Asked, Key, Page, Refused, size};

impl From<Act> for Hit {
    fn from(act: Act) -> Hit {
        match act {
            Act::Pick(key) => Hit::Machine(key),
            Act::GoTo(folder, socket) => Hit::GoTo(folder, socket),
            Act::AskStop(id) => Hit::AskStop(id),
            // The terminal's page is given no workspace on another machine.
            Act::Open(key) => Hit::Machine(Key::Away(key)),
        }
    }
}

/// Under this many columns the page is narrow.
const NARROW: u16 = 90;
/// The columns of a memory number and of a CPU number, right-aligned.
const MEMORY_COL: u16 = 16;
const CPU_COL: u16 = 12;
/// The columns a row's button stands in.
const ACT_COL: u16 = 14;
/// What a row holds beside its name and a reason on it: the longest age, the figures and a button.
const BESIDE_ROOM: u16 = 12 + MEMORY_COL + CPU_COL + ACT_COL;
/// The fewest columns of a name a narrow row keeps beside its button.
const LEAST_NAME: u16 = 10;

/// Where the page's list stands, among the page's rows.
#[derive(Default)]
pub(super) struct Listed {
    /// Each logical row's top, including the space for reasons under earlier rows.
    pub tops: Vec<u16>,
    /// The row it starts on.
    pub from: Option<u16>,
    /// The picked row's first row and the one after its last, its reason with it.
    pub picked: Option<(u16, u16)>,
}

/// Draws the page from row 0 of `ink`'s area between `x` and `right`: how many rows it has,
/// and where its list stands.
pub(super) fn draw(
    ink: &mut Ink,
    (x, right): (u16, u16),
    page: &Page,
    here: &str,
) -> (u16, Listed) {
    let theme = ink.theme;
    let quiet = theme.secondary_words();
    let narrow = right.saturating_sub(x) < NARROW;
    let end = ink.words((x, 0), "Machine", (theme.heading, true, TITLE), right);
    let after = (end + 2.0).ceil() as u16;
    if let Some(why) = page.failed() {
        let said = format!("{UNREAD}. {why}");
        let wide = f32::from(right.saturating_sub(x));
        let mut r = 2;
        for words in crate::threads::wrap_in(&said, wide, font(100, false), ink.measure) {
            ink.words((x, r), &words, (quiet, false, 100), right);
            r += 1;
        }
        return (r, Listed::default());
    }
    let Some(busy) = page.busy() else {
        ink.words((x, 2), LOOKING, (quiet, false, 100), right);
        return (3, Listed::default());
    };
    let what = what(busy, here, narrow);
    ink.words((after, 0), &what, (quiet, false, 100), right);
    let mut r = 2;
    r = headline(ink, (x, r, right), busy, narrow);
    if let Some(detail) = model::ram_detail(busy, narrow) {
        ink.words((x, r), &detail, (quiet, false, NOTE), right);
        r += 1;
    }
    r += 1;
    // Narrow, the switch stands alone: the chart needs no title of its own there.
    let mut after_title = x;
    if !narrow {
        let title = picture_title(page.by_cpu);
        let end = ink.words((x, r), title, (quiet, true, NOTE), right);
        after_title = (end + 2.0).ceil() as u16;
    }
    let wide = |w: &str| ink.measure.width(w, font(NOTE, false)) + 2.0;
    let start = f32::from(right) - wide("Memory") - wide("CPU") - 1.0;
    // Beside the heading, where it moves nothing.
    if !page.by_cpu
        && let Some(said) = model::over(busy, narrow)
    {
        let end = (start - 2.0).max(0.0) as u16;
        ink.words((after_title, r), &said, (quiet, false, NOTE), end);
    }
    for (at, name, cpu) in [
        (start, "Memory", false),
        (start + wide("Memory") + 1.0, "CPU", true),
    ] {
        let picked = page.by_cpu == cpu;
        let color = if picked { theme.text.fg } else { quiet };
        filter_chip(ink, (at, r), name, (color, picked), Hit::MachineBy(cpu));
    }
    r += 2;
    // The chart's rows are kept whether it can be drawn or not, so the list under it stays.
    if let Some((whole, areas)) = areas(page, busy) {
        let shown = (page.picked.as_ref(), page.by_cpu, busy.machine.cores);
        picture(ink, (x, r, right), (whole, areas), narrow, shown);
    } else {
        ink.words((x, r), "Not known yet", (quiet, false, 100), right);
    }
    r += chart_rows(narrow) + 1;
    r = figures(ink, (x, r, right), page, busy, narrow);
    // In the air over the list, which starts on the same row whether this is said or not.
    if busy.gap {
        ink.words((x, r), model::INCOMPLETE, (quiet, false, NOTE), right);
    }
    r += 1;
    list(ink, (x, r, right), page, busy, narrow)
}

fn headline(ink: &mut Ink, (x, r, right): (u16, u16, u16), busy: &Busy, narrow: bool) -> u16 {
    let theme = ink.theme;
    let quiet = theme.secondary_words();
    let machine = &busy.machine;
    let Headline {
        said, most, holder, ..
    } = model::headline(busy, narrow);
    let color = if machine.short {
        theme.attention
    } else {
        theme.heading
    };
    let size_of = if narrow { 100 } else { TITLE };
    let mut end = right;
    if let Some((name, folder, socket)) = &holder
        && !narrow
    {
        let label = format!("Go to {name}");
        end = right.saturating_sub(ink.button_width(&label));
        let go = Hit::GoTo(folder.clone(), socket.clone());
        let key = Named::Machine(Key::Session(socket.clone()));
        ink.mark((end, r), (right - end, 1), &key);
        ink.button((end, r), &label, false, go);
        end = end.saturating_sub(2);
    }
    ink.words((x, r), &said, (color, true, size_of), end);
    let Some(most) = most else {
        // Two rows whatever it says, so the list under it stays where it is.
        return r + 2;
    };
    let wide = ink.measure.width(&said, font(size_of, true));
    let after = x + (wide + 2.0).ceil() as u16;
    let room = f32::from(end.saturating_sub(after));
    if !narrow && ink.measure.width(&most, font(100, false)) <= room {
        ink.words((after, r), &most, (quiet, false, 100), end);
    } else {
        ink.words((x, r + 1), &most, (quiet, false, 100), right);
    }
    r + 2
}

/// The rows the chart stands in.
fn chart_rows(narrow: bool) -> u16 {
    if narrow { 4 } else { 5 }
}

/// The areas side by side, each as wide as its share of the whole, a little apart.
fn picture(
    ink: &mut Ink,
    (x, r, right): (u16, u16, u16),
    (whole, areas): (f64, Vec<Area>),
    narrow: bool,
    (picked, by_cpu, cores): (Option<&Key>, bool, u32),
) {
    let theme = ink.theme;
    let cells = ink.measure.in_cells();
    let rows = chart_rows(narrow);
    // 8 px of air between one area's edge and the next.
    let gap = if cells { 1.0 } else { 0.6 };
    let inset = if cells { 1.0 } else { 1.1 };
    let total = f32::from(right - x);
    let areas = folded(ink, whole, areas, (total, gap, inset), (by_cpu, cores));
    let shares = model::shares(whole, &areas);
    let across = total - gap * (areas.len().saturating_sub(1)) as f32;
    // Each as wide as its share and no wider, so none is wider than one that holds more.
    let mut wides: Vec<f32> = shares.iter().map(|share| across * *share as f32).collect();
    // On cells the same whole ones serve the fill, what fits, the words and the press.
    if cells {
        model::whole_cells(&mut wides);
    }
    let mut at = f32::from(x);
    let quiet = theme.secondary_words();
    let ground = theme.text.bg;
    let mut under: Option<(f32, String)> = None;
    for (area, wide) in areas.iter().zip(wides) {
        let wide = wide.max(0.0);
        let (first, last) = (at.round() as u16, (at + wide).round() as u16);
        let on = match &area.key {
            Some(key) => ink.spot(
                (first, r),
                ((last - first).max(1), rows),
                Hit::Machine(key.clone()),
            ),
            None => {
                let y = ink.y(r);
                y.is_some_and(|y| {
                    ink.hover.is_some_and(|(hx, hy)| {
                        hx >= first && hx < last && hy >= y && hy < y + rows
                    })
                })
            }
        };
        let fill = match area.look {
            Look::Workspace => Some(theme.quiet_button(ground)),
            Look::Box | Look::Else | Look::Free | Look::Unknown => None,
        };
        // When a single small workspace cannot fold any further, put
        // its labels above its swatch. The swatch and hit keep the exact
        // share, and neither edge crowds the first or last letter.
        let compact = cells
            && fill.is_some()
            && area.parts.is_empty()
            && ink
                .measure
                .width(&area.name, font(100, true))
                .max(ink.measure.width(&area.said, font(NOTE, false)))
                + 2.0
                > wide;
        let chosen = area.key.is_some() && area.key.as_ref() == picked;
        if let Some(key) = &area.key {
            ink.mark(
                (first, r),
                ((last - first).max(1), rows),
                &Named::Machine(key.clone()),
            );
        }
        let border = match () {
            () if chosen => Some(theme.accent),
            () if on => Some(theme.text.fg),
            () if area.look == Look::Workspace => None,
            () => Some(theme.border),
        };
        let (from, to) = (f32::from(r) - 0.25, f32::from(r + rows));
        if cells {
            if let Some(fill) = fill.or(chosen.then_some(theme.tint)) {
                let top = if compact { r + 2 } else { r };
                block(ink, (first, last), (top, r + rows), fill);
            }
        } else if matches!(area.look, Look::Free | Look::Unknown) && border == Some(theme.border) {
            if let Some((from, to)) = ink.rows(from, to)
                && let Some(grid) = ink.grid.as_deref_mut()
            {
                let bounds = Bounds::cells(at, from, wide, to - from);
                grid.dashed_panel(bounds, 22, None, mix(theme.border, quiet, 0.5));
            }
        } else {
            ink.panel((at, wide), (from, to), (22, fill, border));
        }
        // The name and size stand in it where the name fits whole; where it doesn't, they're
        // said under the pointer, and the list names it.
        let inset = if cells && (fill.is_none() || compact) {
            0.0
        } else {
            inset
        };
        let room = wide - inset * 2.0;
        // "Everything else" keeps its name: on two rows where one has no room for it.
        let long = ink.measure.width(&area.name, font(100, true)) > room;
        let (name, more) = match area.name.split_once(' ') {
            Some((first, rest)) if long && area.look == Look::Else => (first, Some(rest)),
            _ => (area.name.as_str(), None),
        };
        let fits = |words: &str| ink.measure.width(words, font(NOTE, false)) <= room;
        let named = ink.measure.width(name, font(100, true)) <= room;
        // Two rows for the figure where no parts stand under it.
        let figure = model::figure_rows(&area.said, area.parts.is_empty(), fits);
        let boxed = format!("{} · Linux box", area.said);
        let figure = match area.look {
            Look::Box if fits(&boxed) => vec![boxed.as_str()],
            _ => figure,
        };
        let back = ink.ground;
        ink.ground = fill
            .filter(|_| area.look == Look::Workspace && !compact)
            .unwrap_or(ground);
        // Preserve labels that need the full width of a narrow cell
        // area, and leave one blank cell at each edge wherever they fit.
        let pad = cells
            && inset == 0.0
            && (!named || ink.measure.width(name, font(100, true)) + 2.0 <= room)
            && more.is_none_or(|word| ink.measure.width(word, font(100, true)) + 2.0 <= room)
            && figure
                .iter()
                .all(|word| ink.measure.width(word, font(NOTE, false)) + 2.0 <= room);
        let start = at + if pad { 1.0 } else { inset };
        let cell = start.ceil() as u16;
        let color = match area.look {
            Look::Workspace | Look::Box => theme.text.fg,
            _ => quiet,
        };
        let mut row = r;
        if named {
            ink.words_at((start, cell, row), name, (color, true, 100), last);
            row += 1;
            if let Some(more) = more {
                ink.words_at((start, cell, row), more, (color, true, 100), last);
                row += 1;
            }
        }
        for words in &figure {
            ink.words_at((start, cell, row), words, (quiet, false, NOTE), last);
            row += 1;
        }
        if !named {
            // Its name is said under the pointer.
            if on {
                under = Some((at, format!("{} · {}", area.name, area.said)));
            }
            if figure.is_empty() && area.look == Look::Unknown && wide >= 2.0 {
                let mid = at + (wide - ink.measure.width("?", font(100, true))) / 2.0;
                let cell = mid.ceil() as u16;
                ink.words_at((mid, cell, r), "?", (quiet, true, 100), last);
            }
        }
        if area.look == Look::Unknown && on {
            let words = format!("Not known, {}: no reading accounts for it", area.said);
            under = Some((at, words));
        }
        let part_named = parts_of(
            ink,
            (at, wide),
            (r + 2, rows - 2),
            area,
            narrow,
            (by_cpu, cores),
        );
        under = part_named.or(under);
        ink.ground = back;
        if area.look == Look::Else && on && by_cpu {
            let words = "Everything else, and programs that ran only a moment";
            under = Some((at, format!("{words} · {}", area.said)));
        }
        if area.look == Look::Free && on && !narrow {
            let means = match by_cpu {
                true => "Idle: cores with nothing to do",
                false => "Free: memory available to a new job",
            };
            under = Some((at, format!("{means}, {}", area.said)));
        }
        at += wide + gap;
    }
    if let Some((at, words)) = under {
        // Under the areas, so it covers none of the words it explains.
        tip(ink, (at, r + rows - 1, right), &words);
    }
}

/// The workspaces' and boxes' areas, the largest first, with those too narrow to say their
/// name and size in one; what isn't one of them stays as it is, after them.
fn folded(
    ink: &Ink,
    whole: f64,
    areas: Vec<Area>,
    (total, gap, inset): (f32, f32, f32),
    (by_cpu, cores): (bool, u32),
) -> Vec<Area> {
    let shares = model::shares(whole, &areas);
    let across = total - gap * (areas.len().saturating_sub(1)) as f32;
    // Each area that isn't free has the same width for the same size.
    let each = (areas.iter().zip(&shares))
        .find(|(area, _)| area.look != Look::Free && area.value > 0.0)
        .map_or(0.0, |(area, share)| share / area.value);
    let held = |area: &Area| matches!(area.look, Look::Workspace | Look::Box);
    let (held, rest): (Vec<Area>, Vec<Area>) = areas.into_iter().partition(held);
    let measure = ink.measure;
    let fits = |area: &Area| {
        let room = across * (area.value * each) as f32 - inset * 2.0;
        measure.width(&area.name, font(100, true)) <= room
            && measure.width(&area.said, font(NOTE, false)) <= room
    };
    let mut areas = model::fold(
        held,
        |area| area.value,
        fits,
        |small| model::more_areas(small, by_cpu, cores),
    );
    areas.extend(rest);
    areas
}

/// The parts of a workspace's area, along its foot.
fn parts_of(
    ink: &mut Ink,
    (at, wide): (f32, f32),
    (r, rows): (u16, u16),
    area: &Area,
    narrow: bool,
    (by_cpu, cores): (bool, u32),
) -> Option<(f32, String)> {
    let theme = ink.theme;
    let quiet = theme.secondary_words();
    let cells = ink.measure.in_cells();
    if area.parts.is_empty() || wide < 4.0 {
        return None;
    }
    let gap = if cells { 1.0 } else { 0.25 };
    // Give the hottest job its two cells of padding when sharing out
    // columns, before folding the smaller jobs.
    let inset = 1.0;
    let measure = ink.measure;
    let needs = |part: &model::Part| {
        let name = measure.width(&part.name, font(NOTE, part.hot));
        let note = match narrow || part.hot {
            true => 0.0,
            false => measure.width(&part.note, font(NOTE, false)),
        };
        name.max(note) + inset * 2.0
    };
    let room = wide - gap * 2.0;
    let rough = wide - gap * (area.parts.len() + 1) as f32;
    let shows = |part: &model::Part| rough * (part.value / area.value) as f32 >= needs(part);
    let holds_name = |part: &model::Part| needs(part).ceil() <= room;
    let (parts, wides, gap) = if cells {
        cell_parts(area, wide, narrow, (by_cpu, cores), measure, needs, shows)
    } else {
        let parts = model::drawn_parts(&area.parts, holds_name, shows, (by_cpu, cores));
        let across = wide - gap * (parts.len() + 1) as f32;
        let widths = model::part_widths(&parts, area.value, across, |part| needs(part).ceil());
        (parts, widths, gap)
    };
    // An area with no room for a word of any piece shows none: the list has them.
    let says = |(part, wide): (&model::Part, &f32)| {
        let fits = |words: &str| ink.measure.width(words, font(NOTE, false)) <= *wide - inset * 2.0;
        ink.measure.width(&part.name, font(NOTE, part.hot)) <= *wide - inset * 2.0
            || !model::figure_rows(figure_of(part), rows >= 2, fits).is_empty()
    };
    if !parts.iter().zip(&wides).any(says) {
        return None;
    }
    let mut at = at + gap;
    let mut pointed = None;
    let plain = theme.quiet_button(theme.quiet_button(theme.text.bg));
    for (part, wide) in parts.iter().zip(wides) {
        // Nor one that holds next to nothing.
        if wide < 0.25 || (cells && !says((part, &wide))) {
            at += wide + gap;
            continue;
        }
        let fill = match part.hot {
            true => mix(theme.text.bg, theme.attention, 0.24),
            false => plain,
        };
        let (first, last) = (at.round() as u16, (at + wide).round() as u16);
        if cells {
            block(ink, (first, last), (r, r + rows), fill);
        } else {
            let border = part.hot.then_some(theme.attention);
            let to = f32::from(r + rows) - 0.15;
            ink.panel((at, wide), (f32::from(r), to), (14, Some(fill), border));
        }
        let room = wide - inset * 2.0;
        let name_width = ink.measure.width(&part.name, font(NOTE, part.hot));
        let start = at + inset;
        let cell = start.ceil() as u16;
        let back = ink.ground;
        ink.ground = fill;
        let fits = |words: &str| ink.measure.width(words, font(NOTE, false)) <= room;
        // The hot one's name is measured in the face it's drawn in.
        if !part.name.is_empty() && name_width <= room {
            let strong = part.hot;
            ink.words_at(
                (start, cell, r),
                &part.name,
                (theme.text.fg, strong, NOTE),
                last,
            );
            // With no room for whose it is and its size: its size, then whose.
            let whose = part.note.split(" · ").next().unwrap_or_default();
            let note = [part.note.as_str(), figure_of(part), whose]
                .into_iter()
                .find(|note| ink.measure.width(note, font(NOTE, false)) <= room);
            if let Some(note) = note.filter(|note| !narrow && !note.is_empty()) {
                let color = if part.hot { theme.text.fg } else { quiet };
                ink.words_at((start, cell, r + 1), note, (color, false, NOTE), last);
            }
        } else {
            let figure = model::figure_rows(figure_of(part), rows >= 2, fits);
            for (words, row) in figure.into_iter().zip(r..) {
                ink.words_at((start, cell, row), words, (quiet, false, NOTE), last);
            }
            let over = (ink.y(r).zip(ink.hover))
                .is_some_and(|(y, (hx, hy))| hx >= first && hx < last && hy >= y && hy < y + rows);
            if over && !part.name.is_empty() {
                pointed = Some((at, format!("{} · {}", part.name, figure_of(part))));
            }
        }
        ink.ground = back;
        at += wide + gap;
    }
    pointed
}

fn cell_parts(
    area: &Area,
    wide: f32,
    narrow: bool,
    (by_cpu, cores): (bool, u32),
    measure: &dyn cellix_render::Measure,
    needs: impl Fn(&model::Part) -> f32,
    shows: impl Fn(&model::Part) -> bool,
) -> (Vec<model::Part>, Vec<f32>, f32) {
    let holds_name = |part: &model::Part| needs(part) <= wide;
    // Start with the same small jobs folded as on pixels. If a
    // remaining label still cannot fit, fold the remaining jobs
    // beside the headline into one. Always count from the original jobs.
    let mut fold_rest = false;
    loop {
        let parts = model::drawn_parts(
            &area.parts,
            holds_name,
            |part| !fold_rest && shows(part),
            (by_cpu, cores),
        );
        let least = |part: &model::Part| {
            let name = measure.width(&part.name, font(NOTE, part.hot));
            let size = measure.width(figure_of(part), font(NOTE, false));
            // A long command may only have room for its figure.
            if (part.hot && holds_name(part)) || shows(part) {
                name + 2.0
            } else {
                name.min(size) + 2.0
            }
        };
        let mut minima: Vec<_> = parts.iter().map(least).collect();
        // The parts are largest first. No smaller job gets more cells.
        let mut min = 0.0_f32;
        for width in minima.iter_mut().rev() {
            min = min.max(*width);
            *width = min;
        }
        let needed = minima.iter().sum::<f32>();
        let with_gaps = wide - (parts.len() + 1) as f32;
        let gap = if needed <= with_gaps { 1.0 } else { 0.0 };
        let across = if gap == 0.0 { wide } else { with_gaps };
        let mut widths = model::part_widths(&parts, area.value, across, &needs);
        let room = widths.iter().sum::<f32>().round();
        if needed <= room {
            // Add whose job it is only after the other labels fit.
            if let Some(first) = parts.first().filter(|p| p.hot && !narrow) {
                let note = measure.width(&first.note, font(NOTE, false)) + 2.0;
                if needed - minima[0] + note <= room {
                    minima[0] = minima[0].max(note);
                }
            }
            model::whole_cells(&mut widths);
            widths = model::widths(&widths, &minima);
            model::whole_cells(&mut widths);
            return (parts, widths, gap);
        }
        if fold_rest {
            model::whole_cells(&mut widths);
            return (parts, widths, gap);
        }
        fold_rest = true;
    }
}

/// A part's size alone, without whose it is.
fn figure_of(part: &model::Part) -> &str {
    part.note.rsplit(" · ").next().unwrap_or_default()
}

/// Whole cells of `fill`, on the cell tier.
fn block(ink: &mut Ink, (first, last): (u16, u16), (from, to): (u16, u16), fill: Rgb) {
    let style = Style {
        bg: fill,
        ..ink.theme.text
    };
    for r in from..to {
        if let (Some(y), true) = (ink.y(r), last > first)
            && let Some(grid) = ink.grid.as_deref_mut()
        {
            grid.fill(Rect::new(first, y, last - first, 1), style);
        }
    }
}

/// What the pointer's area says, in a box over the picture's second row.
fn tip(ink: &mut Ink, (at, r, right): (f32, u16, u16), words: &str) {
    let theme = ink.theme;
    let wide = ink.measure.width(words, font(100, false)) + 2.0;
    let left = at.min(f32::from(right) - wide).max(0.0);
    let cell = (left + 1.0).ceil() as u16;
    let back = ink.ground;
    ink.ground = theme.popup;
    if ink.measure.in_cells() {
        block(
            ink,
            (left as u16, (left + wide).ceil() as u16),
            (r + 1, r + 2),
            theme.popup,
        );
    } else {
        let rows = (f32::from(r) + 0.9, f32::from(r) + 2.1);
        ink.panel(
            (left, wide),
            rows,
            (22, Some(theme.popup), Some(theme.popup_border)),
        );
    }
    ink.words_at(
        (left + 1.0, cell, r + 1),
        words,
        (theme.text.fg, false, 100),
        right,
    );
    ink.ground = back;
}

/// The machine's totals: the cores busy and the memory held over the last ten minutes, load,
/// swap and disk. What the machine doesn't say is said so.
fn figures(
    ink: &mut Ink,
    (x, r, right): (u16, u16, u16),
    page: &Page,
    busy: &Busy,
    narrow: bool,
) -> u16 {
    let said = model::figures(page, busy, narrow);
    let theme = ink.theme;
    let quiet = theme.secondary_words();
    let gap = if narrow { 2.0 } else { 4.0 };
    let mut at = f32::from(x);
    for (name, value, graph) in said {
        let cell = at.ceil() as u16;
        if cell >= right {
            break;
        }
        at = ink.words_at((at, cell, r), name, (quiet, false, 100), right) + 1.0;
        if !value.is_empty() {
            let cell = at.ceil() as u16;
            at = ink.words_at((at, cell, r), &value, (theme.text.fg, false, 100), right) + 1.0;
        }
        if let Some(of_cpu) = graph {
            at = spark(ink, (at, r, right), page, of_cpu);
        }
        at += gap;
    }
    r + 1
}

/// The last ten minutes as small bars, the newest at the right; gives where it ends.
fn spark(ink: &mut Ink, (at, r, right): (f32, u16, u16), page: &Page, of_cpu: bool) -> f32 {
    const BARS: usize = 12;
    let end = at + BARS as f32;
    let Some(y) = ink.y(r) else {
        return end;
    };
    if end > f32::from(right) {
        return end;
    }
    let Some((now, ..)) = page.history().back() else {
        return end;
    };
    let span = HISTORY / BARS as u32;
    let color = ink.theme.secondary_words();
    let style = ink.style(color, false);
    let cells = ink.measure.in_cells();
    for bar in 0..BARS {
        // Each bar is its own stretch of time, counted back from the last reading; one with
        // no reading in it stands empty.
        let back = (BARS - 1 - bar) as u32;
        let known: Vec<f32> = (page.history().iter())
            .filter(|(then, ..)| {
                let age = now.saturating_duration_since(*then);
                age >= span * back && age < span * (back + 1)
            })
            .filter_map(|(_, cpu, memory)| if of_cpu { *cpu } else { *memory })
            .collect();
        if known.is_empty() {
            continue;
        }
        let share = (known.iter().sum::<f32>() / known.len() as f32).clamp(0.0, 1.0);
        let Some(grid) = ink.grid.as_deref_mut() else {
            continue;
        };
        if cells {
            let step = (share * 7.0).round() as usize;
            let glyph = ["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"][step];
            grid.put_str(at as u16 + bar as u16, y, glyph, style, right);
        } else {
            let high = 0.08 + share * 0.5;
            let bounds = Bounds::cells(at + bar as f32, f32::from(y) + 0.8 - high, 0.7, high);
            grid.panel(bounds, 6, Some(color), None);
        }
    }
    end
}

/// The question before a job is stopped, in the middle of the page: every word of it whole,
/// wrapped, with the workspace's folder on a line of its own. Where the window has no room
/// for all of it, there's no Stop.
pub(super) fn question(ink: &mut Ink, asked: &Asked) {
    let theme = ink.theme;
    let quiet = theme.secondary_words();
    let area = ink.area;
    let wide = 62.min(area.w.saturating_sub(2));
    // Too little room for a box: nothing is drawn, and Esc still takes it down.
    if wide < 6 {
        return;
    }
    let inner = wide.saturating_sub(4).max(4);
    let measure = ink.measure;
    let wrapped = |words: &str, bold: bool| {
        crate::threads::wrap_in(words, f32::from(inner), font(100, bold), measure)
    };
    let title = wrapped(&asked.title(), true);
    let folder = wrapped(&super::tilde(&asked.folder, None), false);
    let body = [
        wrapped(&asked.started(), false),
        wrapped(&asked.asks(), false),
    ]
    .concat();
    let more = (asked.hidden() > 0).then(|| format!("and {} more", asked.hidden()));
    let (stop, keep) = ("Stop the Job", "Keep Running");
    let buttons = ink.button_width(stop) + ink.button_width(keep) + 1;
    // A row of air above, between the three parts, and below.
    let needed = (title.len() + folder.len() + body.len() + 5 + usize::from(more.is_some())) as u16;
    let whole = needed <= area.h && buttons <= inner;
    let lines: Vec<(String, bool)> = if whole {
        let title = title.into_iter().map(|words| (words, true));
        let folder = folder.into_iter().map(|words| (words, false));
        (title.chain(folder))
            .chain([(String::new(), false)])
            .chain(body.into_iter().map(|words| (words, false)))
            .collect()
    } else {
        let small = wrapped("Make the window larger to stop this job.", false);
        small.into_iter().map(|words| (words, false)).collect()
    };
    let more = more.filter(|_| whole);
    let high = (lines.len() as u16 + 4 + u16::from(more.is_some())).min(area.h);
    let x = area.x + area.w.saturating_sub(wide) / 2;
    let top = area.h.saturating_sub(high) / 2;
    if ink.measure.in_cells() {
        block(ink, (x, x + wide), (top, top + high), theme.popup);
    } else {
        let rows = (f32::from(top), f32::from(top + high));
        ink.panel(
            (f32::from(x), f32::from(wide)),
            rows,
            (22, Some(theme.popup), Some(theme.popup_border)),
        );
    }
    let (left, right) = (x + 2, x + wide - 2);
    let mut r = top + 1;
    for (words, bold) in &lines {
        let color = if *bold { theme.text.fg } else { quiet };
        ink.words((left, r), words, (color, *bold, 100), right);
        r += 1;
    }
    if let Some(label) = &more {
        ink.button((left, r), label, false, Hit::EveryName);
        r += 1;
    }
    let r = (r + 1).min(top + high.saturating_sub(2));
    let at_stop = right.saturating_sub(ink.button_width(stop));
    let at_keep = match whole {
        true => at_stop.saturating_sub(ink.button_width(keep) + 1),
        false => right.saturating_sub(ink.button_width(keep)).max(x),
    };
    let on_keep = !whole || !asked.on_stop;
    ink.button((at_keep, r), keep, on_keep, Hit::KeepRunning);
    if whole {
        ink.button((at_stop, r), stop, asked.on_stop, Hit::StopJob);
    }
}

/// The workspaces, their agents and their jobs; gives the row after it.
fn list(
    ink: &mut Ink,
    (x, r, right): (u16, u16, u16),
    page: &Page,
    busy: &Busy,
    narrow: bool,
) -> (u16, Listed) {
    let theme = ink.theme;
    let quiet = theme.secondary_words();
    // Narrow, the figures stand closer, so a job's name and age keep their room.
    // There it keeps no column for buttons either: the row pointed at or picked has its own
    // beside the figures.
    let (act, cpu, memory) = match narrow {
        // By the widest words a size takes, so none runs under a button.
        true => {
            let widest = ink.measure.width("at least 99.9 GB", font(100, false));
            (0, CPU_COL - 2, widest.ceil() as u16 + 1)
        }
        false => (ACT_COL, CPU_COL, MEMORY_COL),
    };
    // A part is said longer: its column is as wide as the widest one on the list.
    let cores = busy.machine.cores;
    let first = page.readings < 2;
    let widest = (page.lines().iter())
        .map(|line| cells(line, cores, first).1)
        .map(|said| ink.measure.width(&said, font(100, false)).ceil() as u16)
        .max();
    let cpu = cpu.max(widest.unwrap_or(0) + 2);
    // A name goes before figures that leave it no room: CPU goes first, then memory.
    let needed = x + 2 + 3 + LEAST_NAME;
    let show_cpu = !narrow || right.saturating_sub(act + cpu + memory) >= needed;
    let show_memory = !narrow || show_cpu || right.saturating_sub(act + memory) >= needed;
    let cpu = if show_cpu { cpu } else { 0 };
    let memory = if show_memory { memory } else { 0 };
    let cpu_at = right.saturating_sub(act);
    let memory_at = cpu_at.saturating_sub(cpu);
    let name_end = memory_at.saturating_sub(memory);
    ink.words((x, r), "Workspaces", (quiet, true, NOTE), name_end);
    if show_memory {
        ink.words_right((memory_at, r), "Memory", (quiet, NOTE));
    }
    if show_cpu {
        ink.words_right((cpu_at, r), "CPU", (quiet, NOTE));
    }
    let mut listed = Listed {
        from: Some(r),
        ..Default::default()
    };
    let mut r = r + 1;
    for line in page.lines() {
        let top = r;
        if ink.grid.is_none() {
            listed.tops.push(top);
        }
        let step = if narrow { 2 } else { 3 };
        let at = x + line.depth * step;
        let on = ink.spot(
            (x.saturating_sub(1), r),
            (right.saturating_sub(x) + 2, 1),
            Hit::Machine(line.key.clone()),
        );
        ink.mark(
            (x.saturating_sub(1), r),
            (right.saturating_sub(x) + 2, 1),
            &Named::Machine(line.key.clone()),
        );
        let chosen = page.picked.as_ref() == Some(&line.key);
        let ground = match () {
            () if chosen => theme.tint,
            () if on => theme.row_hover,
            () => theme.text.bg,
        };
        ink.ground = ground;
        if chosen || on {
            let wide = right.saturating_sub(x) + 2;
            if ink.measure.in_cells() {
                block(
                    ink,
                    (x.saturating_sub(1), x.saturating_sub(1) + wide),
                    (r, r + 1),
                    ground,
                );
            } else {
                let rows = (f32::from(r), f32::from(r + 1));
                ink.panel(
                    (f32::from(x) - 1.0, f32::from(wide)),
                    rows,
                    (14, Some(ground), None),
                );
            }
        }
        if let Some(y) = ink.y(r) {
            let style = ink.style(quiet, false);
            if let Some(grid) = ink.grid.as_deref_mut() {
                grid.glyph(f32::from(at), y, line.icon.0, quiet, line.icon.1, style);
            }
        }
        let strong = line.depth == 0 && !matches!(line.key, Key::Elsewhere | Key::Unplaced);
        let color = match line.key {
            _ if line.ended || line.unsure => quiet,
            Key::Own(_) | Key::Folder(_) | Key::Unknown(..) | Key::Elsewhere => quiet,
            _ => theme.text.fg,
        };
        // Narrow, its button stands before the figures, and the name gives it the room.
        let button = (line.act.clone())
            .filter(|_| !narrow || chosen || on)
            .map(|act| {
                let label = act.label();
                (ink.button_width(label), label, Hit::from(act))
            })
            // Narrow, none where it would leave no name to read: Enter does it.
            .filter(|(wide, ..)| !narrow || name_end > at + 3 + LEAST_NAME + wide);
        let name_right = match &button {
            Some((wide, ..)) if narrow => name_end.saturating_sub(wide + 1),
            _ => name_end,
        };
        // Where no figure is left to say so, the name keeps a sign that its work isn't known.
        let unread = line.unsure || matches!(line.key, Key::Unknown(..));
        let name = match unread && !show_memory {
            true => format!("? {}", line.name),
            false => line.name.clone(),
        };
        // Why it has no Stop: on its own row, pointed at or picked, where the page is wide
        // enough for it beside the name, any age, figures and a button. Where it isn't, it's a
        // line of its own under the row, there all the time: it covers no other row, and none
        // moves as the pointer comes and goes. That is settled by the page's width and by the
        // name and reason the row was listed with, never by what's live, so held rows stay put.
        // In that room stands what's so now, or nothing; and it's never cut.
        let measure = ink.measure;
        let wide = f32::from(right.saturating_sub(at + 3).max(4));
        let wrapped = |why: &str| crate::threads::wrap_in(why, wide, font(NOTE, false), measure);
        let said = |why: &str| {
            let said = format!("· {why}");
            (measure.width(&said, font(NOTE, false)), said)
        };
        let under = (line.room.as_ref())
            .filter(|(why, name)| {
                let name = measure.width(name, font(100, false)).ceil() as u16;
                let spare = right.saturating_sub(at + 3 + name.saturating_add(BESIDE_ROOM));
                said(why).0 > f32::from(spare)
            })
            .map(|(why, _)| {
                let rows = wrapped(why).len();
                let now = line.why.as_deref().map(wrapped);
                let words = now.filter(|words| words.len() <= rows);
                (rows as u16, words.unwrap_or_default())
            });
        let end = ink.words((at + 3, r), &name, (color, strong, 100), name_right);
        let after = end + 1.0;
        // A reason to stand here takes its room first: the note says what fits in what's left.
        let beside = (line.why.as_deref())
            .filter(|_| under.is_none() && (on || chosen))
            .map(said)
            .filter(|(width, _)| *width <= f32::from(name_right) - after);
        let kept = beside.as_ref().map_or(0.0, |(width, _)| width + 1.0);
        let room = f32::from(name_right) - after - kept;
        // Whole or not at all: a cut age says nothing.
        let note = (model::notes(line).into_iter())
            .map(|said| format!("· {said}"))
            .find(|note| ink.measure.width(note, font(NOTE, false)) <= room);
        let shown = !narrow
            || line.ended
            || line.unsure
            || matches!(line.key, Key::Job(_) | Key::Box(_))
            || (!line.part && line.load.in_memory().is_some());
        let note = note.filter(|_| shown);
        let mut after = after;
        if let Some(note) = &note {
            let cell = after.ceil() as u16;
            ink.words_at((after, cell, r), note, (quiet, false, NOTE), name_right);
            after += ink.measure.width(note, font(NOTE, false)) + 1.0;
        }
        if let Some((_, words)) = beside {
            let cell = after.ceil() as u16;
            ink.words_at((after, cell, r), &words, (quiet, false, NOTE), name_right);
        }
        let (memory, cpu) = cells(line, cores, first);
        let dim = |said: &str| if said == "not known" { quiet } else { color };
        if show_memory {
            ink.words_right((memory_at, r), &memory, (dim(&memory), 100));
        }
        if show_cpu {
            ink.words_right((cpu_at, r), &cpu, (dim(&cpu), 100));
        }
        if let Some((wide, label, act)) = button {
            let edge = if narrow { name_end } else { right };
            let start = edge.saturating_sub(wide);
            ink.button((start, r), label, false, act);
            ink.mark((start, r), (wide, 1), &Named::MachineAct(line.key.clone()));
        }
        ink.ground = theme.text.bg;
        r += 1;
        if let Some((rows, words)) = under {
            r = reason(ink, (at + 3, r, right), (rows, &words), &line.key);
        }
        if chosen {
            listed.picked = Some((top, r));
        }
    }
    (r, listed)
}

/// Why the job above has no Stop, in the `rows` from row `r` down, under its name; gives the
/// row after. A press on its words is a press on that job's row; a line kept empty takes none.
fn reason(
    ink: &mut Ink,
    (x, r, right): (u16, u16, u16),
    (rows, words): (u16, &[String]),
    key: &Key,
) -> u16 {
    let quiet = ink.theme.secondary_words();
    let size = (right.saturating_sub(x), words.len() as u16);
    if !words.is_empty() {
        ink.spot((x, r), size, Hit::Machine(key.clone()));
        // Seen with its row, so a press meant for it never picks one come to its place.
        ink.mark((x, r), size, &Named::Machine(key.clone()));
    }
    for (at, words) in (r..).zip(words) {
        ink.words((x, at), words, (quiet, false, NOTE), right);
    }
    r + rows
}
