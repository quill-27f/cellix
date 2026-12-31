//! The bar above a document: everything a page can do, one click away, in the order people
//! reach for it. Buttons that don't fit move into a menu at its end, so a page beside an
//! agent keeps the same tools.

use cellix_input::Format;
use cellix_render::{Bounds, Font, Grid, Icon, Measure, Paint, Rect, Rgb, Style, units};
use cellix_wire::notebook::Doing;

use crate::measures;
use crate::theme::Theme;

/// Size of the count over a view button.
const BADGE_SIZE: u8 = 72;
pub const BADGE_CHIP: (f32, f32) = (1.4, 0.6);
/// Right-aligned count, ringed in the background of the toolbar.
pub fn badge(
    grid: &mut Grid,
    measure: &dyn cellix_render::Measure,
    (right, top): (f32, f32),
    count: &str,
    (ground, fill, ink): (cellix_render::Rgb, cellix_render::Rgb, cellix_render::Rgb),
    clip: f32,
) {
    let font = Font {
        bold: true,
        size: BADGE_SIZE,
        ..Font::default()
    };
    let (least, tall) = BADGE_CHIP;
    let text = measure.width(count, font);
    let width = (text + 0.6).max(least);
    let left = right - width;
    let ring = Bounds::cells(left - 0.12, top - 0.06, width + 0.24, tall + 0.12);
    grid.panel(ring, crate::tabs::PILL_RADIUS, Some(ground), None);
    let chip = Bounds::cells(left, top, width, tall);
    grid.panel(chip, crate::tabs::PILL_RADIUS, Some(fill), None);
    grid.text_run(
        (left + (width - text) / 2.0, top + tall / 2.0 - 0.5),
        clip,
        count,
        (ink, false),
        font,
    );
}

/// A button's width, with air either side of its mark.
const WIDTH: u16 = 3;
/// The space between groups of buttons.
const GAP: u16 = 1;
/// How wide the paragraph style's button is.
const STYLES_WIDTH: u16 = 12;
/// The size of the words about a notebook's kernel, on its bar.
pub const KERNEL_WORDS_SIZE: u8 = 90;
/// The most characters of a kernel's name they show, and of cells they count.
const KERNEL_NAME: usize = 24;
const KERNEL_CELLS: usize = 99;
/// Icons are drawn at this share of a row.
const ICON_SIZE: f32 = cellix_render::GLYPH;
const MARK_SIZE: u8 = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Styles,
    Format(Format),
    Table,
    Image,
    Diagram,
    Math,
    Comment,
    Track,
    RunCell,
    RunAll,
    Interrupt,
    Restart,
    AddCode,
    AddText,
    Export,
    More,
    Cite,
    Build,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Face {
    Mark {
        text: &'static str,
        bold: bool,
        italic: bool,
        struck: bool,
    },
    Icon(Icon),
}

struct Button {
    tool: Tool,
    name: &'static str,
    face: Face,
    /// Starts a new group.
    gap: bool,
}

const fn mark(tool: Tool, name: &'static str, text: &'static str, gap: bool) -> Button {
    Button {
        tool,
        name,
        face: Face::Mark {
            text,
            bold: true,
            italic: false,
            struck: false,
        },
        gap,
    }
}

const fn icon(tool: Tool, name: &'static str, icon: Icon, gap: bool) -> Button {
    Button {
        tool,
        name,
        face: Face::Icon(icon),
        gap,
    }
}

const BUTTONS: [Button; 16] = [
    mark(Tool::Format(Format::Bold), "Bold", "B", false),
    Button {
        tool: Tool::Format(Format::Italic),
        name: "Italic",
        face: Face::Mark {
            text: "I",
            bold: false,
            italic: true,
            struck: false,
        },
        gap: false,
    },
    Button {
        tool: Tool::Format(Format::Strikethrough),
        name: "Strikethrough",
        face: Face::Mark {
            text: "S",
            bold: false,
            italic: false,
            struck: true,
        },
        gap: false,
    },
    icon(Tool::Format(Format::Code), "Code", Icon::Code, false),
    icon(Tool::Format(Format::Link), "Link", Icon::Link, false),
    icon(
        Tool::Format(Format::Bullet),
        "Bullet List",
        Icon::ListBullet,
        true,
    ),
    icon(
        Tool::Format(Format::Numbered),
        "Numbered List",
        Icon::ListNumber,
        false,
    ),
    icon(
        Tool::Format(Format::Task),
        "Task List",
        Icon::ListTask,
        false,
    ),
    icon(Tool::Format(Format::Quote), "Quote", Icon::Quote, false),
    icon(Tool::Math, "Formula", Icon::Sigma, true),
    icon(Tool::Table, "Table", Icon::Table, false),
    icon(Tool::Image, "Image", Icon::Picture, false),
    icon(Tool::Diagram, "Diagram", Icon::Diagram, false),
    icon(Tool::Format(Format::Rule), "Divider", Icon::Rule, false),
    icon(Tool::Comment, "Comment", Icon::Comment, true),
    icon(Tool::Track, "Track Changes", Icon::Track, false),
];

/// A notebook's bar: running comes first, then adding cells, then what a text cell needs.
const NOTEBOOK_BUTTONS: [Button; 11] = [
    icon(Tool::RunCell, "Run Cell", Icon::Play, false),
    icon(Tool::RunAll, "Run All Cells", Icon::PlayAll, false),
    icon(Tool::Interrupt, "Interrupt Kernel", Icon::Stop, false),
    icon(Tool::Restart, "Restart Kernel", Icon::Restart, false),
    icon(Tool::AddCode, "Add Code Cell", Icon::AddCell, true),
    icon(Tool::AddText, "Add Text Cell", Icon::AddText, false),
    mark(Tool::Format(Format::Bold), "Bold", "B", true),
    icon(Tool::Format(Format::Link), "Link", Icon::Link, false),
    icon(Tool::Math, "Formula", Icon::Sigma, false),
    icon(Tool::Table, "Table", Icon::Table, false),
    icon(Tool::Comment, "Comment", Icon::Comment, true),
];

const EXPORT: Button = icon(Tool::Export, "Export", Icon::Export, false);
const CITE: Button = icon(Tool::Cite, "Cite", Icon::Cite, false);
const BUILD: Button = icon(Tool::Build, "Build PDF", Icon::Play, false);
const MORE: Button = icon(Tool::More, "More", Icon::More, false);

/// A button on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    pub tool: Tool,
    pub name: &'static str,
    pub x: u16,
    pub width: u16,
}

fn placed(button: &Button, x: u16) -> Placed {
    Placed {
        tool: button.tool,
        name: button.name,
        x,
        width: WIDTH,
    }
}

/// Which bar a document gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bar {
    Page,
    Latex,
    /// With the cells its kernel's words want at the far end, at their longest.
    Notebook(u16),
    /// The one inside a Markdown box, as a to-do's description has: a note's tools, less
    /// the review's own (Comment and Track Changes), and nothing to export.
    Description,
}

/// A page's review tools, which a box of Markdown has no use for.
fn reviews(tool: Tool) -> bool {
    matches!(tool, Tool::Comment | Tool::Track)
}

/// The tools for a kind of document. A paper cites where a note has tasks.
fn buttons(bar: Bar) -> impl Iterator<Item = &'static Button> {
    let list: &'static [Button] = if matches!(bar, Bar::Notebook(_)) {
        &NOTEBOOK_BUTTONS
    } else {
        &BUTTONS
    };
    list.iter()
        .filter(move |button| bar != Bar::Description || !reviews(button.tool))
        .map(move |button| {
            if bar == Bar::Latex && button.tool == Tool::Format(Format::Task) {
                &CITE
            } else {
                button
            }
        })
}

/// Where a notebook's words about its kernel end, from the row's right: two cells before Export.
pub const KERNEL_WORDS_END: u16 = WIDTH + 3;

/// Cells between the last button and those words, 8 px and more at any size of type.
const KERNEL_WORDS_AIR: u16 = 2;

/// Whether `row` has room for a notebook's words about its kernel beside every button. They give
/// way before any button does, and then lead the menu at the end.
pub fn kernel_words_fit(row: Rect, bar: Bar) -> bool {
    let Bar::Notebook(words) = bar else {
        return false;
    };
    let all = buttons(bar).map(|b| WIDTH + if b.gap { GAP } else { 0 });
    let parts = [
        1,
        STYLES_WIDTH,
        GAP,
        KERNEL_WORDS_AIR,
        words,
        KERNEL_WORDS_END,
    ];
    let wanted: usize = parts.into_iter().chain(all).map(usize::from).sum();
    wanted <= usize::from(row.w)
}

/// Where the button between a page and its source stands, at the end of the row under the tabs
/// in `main`.
pub fn page_switch(main: Rect, name: &str) -> Option<Rect> {
    let width = name.chars().count() as u16 + 2;
    let x = main.right().checked_sub(width + 1)?;
    Some(Rect::new(x, 1, width, 1))
}

/// How far that button is lowered in its row, and where its foot stands, in rows from its row's
/// top, where rows have room to lower it in. The line's own pixels and then the air the side
/// has, which is a column less the side's line.
pub fn page_switch_stands(measure: &dyn Measure) -> Option<(f32, f32)> {
    let roomy = measures::roomy(measure) && !measure.in_cells();
    let (wide, tall) = measure.cell_pixels().filter(|_| roomy)?;
    let tall = tall as f32;
    let line = tall / measure.row_air().max(1.0);
    let (top, foot) = cellix_render::row_button_in_row(tall, line);
    let unit = units(1.0) as f32;
    let drop = (((wide as f32 - top) / tall * unit).ceil() / unit).max(0.0);
    Some((drop, foot / tall + drop))
}

/// That button, called `name`: quiet, and lighter when pointed at, as every one that isn't the
/// main one.
pub fn draw_page_switch(
    grid: &mut Grid,
    (cell, name): (Rect, &str),
    hover: Option<(u16, u16)>,
    (theme, measure): (&Theme, &dyn Measure),
) {
    let behind = grid.cell(cell.x, cell.y).style.bg;
    let quiet = theme.quiet_button(behind);
    let fill = if hover.is_some_and(|h| cell.contains(h.0, h.1)) {
        theme.quiet_button(quiet)
    } else {
        quiet
    };
    let cells = format!("{name:^width$}", width = cell.w as usize);
    // Painted, the cells keep their ground and the chip alone is filled.
    let label = Style {
        fg: theme.text.fg,
        bg: if measure.in_cells() { fill } else { behind },
        ..theme.breadcrumb
    };
    // Shorter than the row's control where a row has room: as tall as one, it stood 4 px under
    // the tab line over it. Lowered to stand as far under that line as its end is from the
    // sheet's side, a column from it: in its row's middle it was 7 px under the line and 16
    // from the side.
    let from = grid.painted_so_far();
    grid.row_button((cell.x, cell.y), &cells, name, fill, label);
    if let Some((drop, _)) = page_switch_stands(measure).filter(|(drop, _)| *drop > 0.0) {
        grid.lift_since(from, -drop);
    }
}

/// A kernel's name, cut where it's long.
pub fn kernel_name(name: &str) -> String {
    let mut shown: String = name.chars().take(KERNEL_NAME).collect();
    if name.chars().nth(KERNEL_NAME).is_some() {
        shown.pop();
        shown.push('…');
    }
    shown
}

/// What the kernel called `name` is doing with `runs` cells. A long name is cut, and more than
/// `KERNEL_CELLS` cells are said to be so, since the bar keeps room for these words at their
/// longest (`kernel_words_width`).
pub fn kernel_words(name: &str, started: bool, runs: usize) -> String {
    let shown = kernel_name(name);
    match runs {
        0 if started => format!("{shown}, idle"),
        0 => format!("{shown}, not started"),
        1 => format!("{shown}, running"),
        many if many > KERNEL_CELLS => format!("{shown}, running {KERNEL_CELLS}+ cells"),
        many => format!("{shown}, running {many} cells"),
    }
}

/// The cells those words take at their longest, as letters in cells and as they're painted.
pub fn kernel_words_width(name: &str, measure: &dyn Measure) -> u16 {
    let font = Font {
        size: KERNEL_WORDS_SIZE,
        ..Font::default()
    };
    let widest = [(true, 0), (false, 0), (true, 1), (true, KERNEL_CELLS + 1)]
        .map(|(started, runs)| kernel_words(name, started, runs))
        .iter()
        .map(|words| measure.width(words, font).max(words.chars().count() as f32))
        .fold(0.0, f32::max);
    widest.ceil() as u16
}

/// What a kernel is said to be doing, on the bar and in its menu.
pub fn kernel_said(name: &str, doing: &Doing) -> String {
    match doing {
        Doing::NotStarted => kernel_words(name, false, 0),
        Doing::Idle => kernel_words(name, true, 0),
        Doing::Running(runs) => kernel_words(name, true, *runs as usize),
        Doing::Stopping => format!("{}, stopping", kernel_name(name)),
        Doing::MayRun => format!("{}, may still run", kernel_name(name)),
        Doing::Unknown => kernel_name(name),
    }
}

/// Those words, right-aligned on the bar in `row`, where there's room for them.
pub fn draw_kernel_words(grid: &mut Grid, row: Rect, bar: Bar, words: &str, theme: &Theme) {
    if !kernel_words_fit(row, bar) {
        return;
    }
    let quiet = Style {
        fg: theme.status.fg,
        ..theme.breadcrumb
    };
    let right = row.right().saturating_sub(KERNEL_WORDS_END);
    grid.label_right(right, row.y, words, quiet, KERNEL_WORDS_SIZE);
}

/// The buttons that fit in `row`, styles first and Export at the far end.
pub fn layout(row: Rect, bar: Bar) -> Vec<Placed> {
    let mut out = vec![Placed {
        tool: Tool::Styles,
        name: "Paragraph Style",
        x: row.x + 1,
        width: STYLES_WIDTH,
    }];
    // A box has no Export: its last column is the box's own air.
    let exports = bar != Bar::Description;
    let export = row
        .right()
        .saturating_sub(if exports { WIDTH + 1 } else { 1 });
    let build = bar == Bar::Latex;
    let edge = export.saturating_sub(if build { WIDTH } else { 0 });
    let mut end = row.x + 1 + STYLES_WIDTH + GAP;
    let last = edge.saturating_sub(WIDTH + GAP);
    let mut hidden = false;
    for button in buttons(bar) {
        let x = end + if button.gap { GAP } else { 0 };
        if hidden || x + WIDTH > last {
            hidden = true;
            continue;
        }
        out.push(placed(button, x));
        end = x + WIDTH;
    }
    // One button left over fits where the menu would go, and needs no menu.
    let left: Vec<&Button> = buttons(bar)
        .filter(|b| !out.iter().any(|p| p.tool == b.tool))
        .collect();
    // Without room for its kernel's words, a notebook's menu says them. The one left over, its
    // Comment, keeps its place on the bar then, and the button before it goes in the menu.
    let says = matches!(bar, Bar::Notebook(_)) && !kernel_words_fit(row, bar);
    match left.as_slice() {
        [one] if says => {
            if let Some(gives) = out.pop() {
                end = gives.x + GAP + WIDTH;
                out.push(placed(one, gives.x + GAP));
            }
            out.push(placed(&MORE, end));
        }
        _ if says => out.push(placed(&MORE, end + GAP)),
        [] => {}
        [one] => out.push(placed(one, end + GAP)),
        _ => out.push(placed(&MORE, end + GAP)),
    }
    if build {
        out.push(placed(&BUILD, edge));
    }
    if exports {
        out.push(placed(&EXPORT, export));
    }
    out
}

/// The buttons that didn't fit, for the menu at the end.
pub fn overflow(row: Rect, bar: Bar) -> Vec<(&'static str, Tool)> {
    let shown = layout(row, bar);
    buttons(bar)
        .filter(|b| !shown.iter().any(|p| p.tool == b.tool))
        .map(|b| (b.name, b.tool))
        .collect()
}

pub fn hit(row: Rect, x: u16, bar: Bar) -> Option<Placed> {
    layout(row, bar)
        .into_iter()
        .find(|p| x >= p.x && x < p.x + p.width)
}

/// How wide the bar must be for all its buttons, since narrower chrome holds no toolbar.
pub const MIN_WIDTH: u16 = STYLES_WIDTH + WIDTH * 3;

fn draw_face(grid: &mut Grid, face: Face, cell: Rect, color: Rgb, style: Style) {
    let (y, middle) = (cell.y, cell.x as f32 + cell.w as f32 / 2.0);
    match face {
        Face::Icon(icon) => {
            let side = ICON_SIZE;
            // A square in pixels: a cell is about twice as tall as it's wide.
            let across = side * 2.0;
            let left = middle - across / 2.0;
            let top = y as f32 + (1.0 - side) / 2.0;
            grid.paint.push(Paint::Icon {
                bounds: Bounds::cells(left, top, across, side),
                icon,
                color,
            });
            // The cell tier shows the name's first letter.
            let letter = fallback(icon);
            let shown = Style {
                fg: color,
                painted: true,
                ..style
            };
            grid.put_str(cell.x + 1, y, letter, shown, cell.right());
        }
        Face::Mark {
            text,
            bold,
            italic,
            struck,
        } => {
            let font = Font {
                bold,
                italic,
                size: MARK_SIZE,
                ..Font::default()
            };
            let shown = Style {
                fg: color,
                bold,
                italic,
                ..style
            };
            grid.paint.push(Paint::Text {
                x: units(middle),
                y: units(y as f32),
                max_width: units(cell.w as f32),
                text: text.to_string(),
                color,
                font,
                align_right: false,
                centred: true,
                underline: false,
                span_centred: false,
            });
            let mut buffer = shown;
            buffer.painted = true;
            grid.put_str(cell.x + 1, y, text, buffer, cell.right());
            if struck {
                let line = Bounds::cells(middle - 0.6, y as f32 + 0.54, 1.2, 0.0);
                grid.hairline(line, color);
            }
        }
    }
}

pub use crate::icons::fallback;

pub use crate::icons::draw_icon;

/// Draws the bar across `row`. `style` names the caret's paragraph, and `active` the formats
/// it's already in.
pub fn draw(
    grid: &mut Grid,
    row: Rect,
    (paragraph, active, tracking): (&str, &[Format], bool),
    bar: Bar,
    hover: Option<(u16, u16)>,
    theme: &Theme,
) {
    let state = (paragraph, active, tracking);
    draw_on(
        grid,
        row,
        state,
        bar,
        (hover, None),
        (theme, theme.breadcrumb),
    );
}

/// `draw`, on the ground `base` gives its cells — a box's, inside one — with the button the
/// keyboard is on, `focus`, ringed as a focused control is.
pub fn draw_on(
    grid: &mut Grid,
    row: Rect,
    (paragraph, active, tracking): (&str, &[Format], bool),
    bar: Bar,
    (hover, focus): (Option<(u16, u16)>, Option<Tool>),
    (theme, base): (&Theme, Style),
) {
    let all = layout(row, bar);
    for button in &all {
        let cell = Rect::new(button.x, row.y, button.width, 1);
        let on_it = hover.is_some_and(|h| cell.contains(h.0, h.1));
        let on = match button.tool {
            Tool::Format(format) => active.contains(&format),
            Tool::Track => tracking,
            _ => false,
        };
        let focused = focus == Some(button.tool);
        if on_it || on || focused {
            let fill = if on { theme.pick } else { theme.popup_hover };
            let edge = focused.then_some(theme.focus);
            grid.panel(Bounds::inset(cell, 0.12, 0.1), 16, Some(fill), edge);
        }
        let color = if on || on_it || focused {
            theme.text.fg
        } else {
            theme.status.fg
        };
        if button.tool == Tool::Styles {
            let shown = Style { fg: color, ..base };
            let right = cell.right().saturating_sub(2);
            grid.label_at(
                cell.x as f32 + 0.8,
                cell.x + 1,
                row.y,
                paragraph,
                shown,
                right,
                90,
            );
            let top = row.y as f32 + 0.2;
            let left = cell.right() as f32 - 1.9;
            grid.paint.push(Paint::Icon {
                bounds: Bounds::cells(left, top, 1.0, 0.6),
                icon: Icon::ChevronDown,
                color,
            });
            continue;
        }
        let face = buttons(bar)
            .chain([&EXPORT, &MORE, &BUILD])
            .find(|b| b.tool == button.tool)
            .map(|b| b.face);
        if let Some(face) = face {
            draw_face(grid, face, cell, color, base);
        }
    }
    for button in buttons(bar).filter(|b| b.gap) {
        if let Some(shown) = all.iter().find(|p| p.tool == button.tool) {
            let x = shown.x as f32 - GAP as f32 / 2.0;
            let line = Bounds::cells(x, row.y as f32 + 0.22, 0.0, 0.56);
            grid.hairline(line, theme.border);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_console_controls_fit_the_unpatched_mono_font() {
        use cellix_render::{Cell, spinner};
        let font = ttf_parser::Face::parse(
            include_bytes!("../../cellix-render/fonts/JetBrainsMonoVariable.ttf"),
            0,
        )
        .unwrap();
        let check = |mark: &str| {
            let cell = Cell {
                symbol: mark.into(),
                style: Style {
                    painted: true,
                    ..Style::default()
                },
            };
            let shown = crate::console::symbol(&cell);
            assert!(
                shown.chars().all(|c| font.glyph_index(c).is_some()),
                "missing console control {mark} rendered as {shown}"
            );
        };
        for button in BUTTONS.iter().chain(NOTEBOOK_BUTTONS.iter()) {
            match button.face {
                Face::Icon(icon) => {
                    let mark = fallback(icon);
                    assert_ne!(mark, "?", "missing toolbar mark for {icon:?}");
                    check(mark);
                }
                Face::Mark { text, .. } => check(text),
            }
        }
        for mark in ["◐", "☐", "☑", "↳", "▤", "↻"] {
            check(mark);
        }
        for mark in spinner::FRAMES {
            check(mark);
        }
        for icon in [
            Icon::AgentClaude,
            Icon::AgentCodex,
            Icon::AgentGemini,
            Icon::Log,
            Icon::Maximize,
            Icon::Minimize,
            Icon::ShowPane,
            Icon::HidePane,
            Icon::Close,
            Icon::HidePanel,
            Icon::Globe,
            Icon::Copy,
            Icon::Bell,
            Icon::Check,
            Icon::CircleX,
        ] {
            check(fallback(icon));
        }
    }

    #[test]
    fn a_notebooks_groups_are_divided_where_they_start() {
        let row = Rect::new(10, 1, 100, 1);
        let theme = Theme::named(Some("dark"));
        let mut grid = Grid::new(120, 3, theme.text);
        draw(
            &mut grid,
            row,
            ("", &[], false),
            Bar::Notebook(25),
            None,
            &theme,
        );
        let lines = grid
            .paint
            .iter()
            .filter(|p| matches!(p, Paint::Hairline { .. }));
        let gaps = NOTEBOOK_BUTTONS.iter().filter(|b| b.gap).count();
        assert_eq!(lines.count(), gaps);
    }

    /// At any width a notebook's words about its kernel stand clear of the buttons, or give way
    /// to a menu that says them, before any button does (#332).
    #[test]
    fn a_notebooks_kernel_words_never_reach_its_buttons() {
        let words = 25;
        let bar = Bar::Notebook(words);
        let mut fitted = false;
        let mut kept = 0;
        for w in MIN_WIDTH + WIDTH + 2..140 {
            let row = Rect::new(10, 1, w, 1);
            let shown = layout(row, bar);
            let more = shown.iter().any(|b| b.tool == Tool::More);
            let fits = kernel_words_fit(row, bar);
            assert_eq!(more, !fits, "{w}");
            assert!(fits || !fitted, "{w}: it comes and goes");
            fitted = fits;
            for pair in shown.windows(2) {
                assert!(pair[0].x + pair[0].width <= pair[1].x, "{w}: {pair:?}");
            }
            // Comment alone was never in the menu: it had the menu's place, and keeps one.
            let hidden = overflow(row, bar);
            assert_ne!(hidden, [("Comment", Tool::Comment)], "{w}");
            if hidden == [("Table", Tool::Table)] {
                kept += 1;
                assert!(shown.iter().any(|b| b.tool == Tool::Comment), "{w}");
            }
            let ends = shown[shown.len() - 2];
            assert!(ends.x + ends.width <= shown[shown.len() - 1].x, "{w}");
            if fits {
                assert!(hidden.is_empty(), "{w}");
                let last = &shown[shown.len() - 2];
                let begins = row.right() - KERNEL_WORDS_END - words;
                assert!(last.x + last.width + 2 <= begins, "{w}: {last:?}");
            }
        }
        assert!(fitted, "a wide bar has them");
        assert!(kept > 0, "Table goes in the menu for Comment");
        let row = Rect::new(0, 1, u16::MAX, 1);
        assert!(!kernel_words_fit(row, Bar::Notebook(u16::MAX)));
    }

    #[test]
    fn a_wide_bar_shows_everything() {
        let row = Rect::new(10, 1, 100, 1);
        let buttons = layout(row, Bar::Page);
        assert_eq!(buttons.len(), BUTTONS.len() + 2);
        assert!(overflow(row, Bar::Page).is_empty());
        assert_eq!(buttons.last().unwrap().tool, Tool::Export);
        assert_eq!(
            buttons.last().unwrap().x + WIDTH + 1,
            110,
            "Export ends the row"
        );
    }

    #[test]
    fn what_doesnt_fit_moves_to_the_menu() {
        let row = Rect::new(0, 1, 40, 1);
        let buttons = layout(row, Bar::Page);
        assert!(buttons.iter().any(|b| b.tool == Tool::More));
        let hidden = overflow(row, Bar::Page);
        assert_eq!(buttons.len() - 3 + hidden.len(), BUTTONS.len());
        assert!(hidden.iter().any(|(name, _)| *name == "Comment"));
        for pair in buttons.windows(2) {
            assert!(pair[0].x + pair[0].width <= pair[1].x, "{pair:?}");
        }
    }

    #[test]
    fn a_click_finds_its_button() {
        let row = Rect::new(0, 1, 100, 1);
        let bold = layout(row, Bar::Page)[1];
        let found = hit(row, bold.x + 1, Bar::Page);
        assert_eq!(found.map(|p| p.name), Some("Bold"));
        assert_eq!(hit(row, 70, Bar::Page), None);
    }

    /// A box's bar has a note's tools less the review's, and no Export: its tools fold into
    /// More where the box is narrow, as a page's do.
    #[test]
    fn a_boxs_bar_has_the_writing_tools_and_folds_when_narrow() {
        let row = Rect::new(4, 1, 72, 1);
        let tools: Vec<Tool> = layout(row, Bar::Description)
            .iter()
            .map(|b| b.tool)
            .collect();
        for tool in [
            Tool::Styles,
            Tool::Format(Format::Bold),
            Tool::Format(Format::Link),
            Tool::Format(Format::Task),
            Tool::Math,
            Tool::Table,
            Tool::Image,
            Tool::Diagram,
            Tool::Format(Format::Rule),
        ] {
            assert!(tools.contains(&tool), "{tool:?} in {tools:?}");
        }
        for tool in [Tool::Comment, Tool::Track, Tool::Export, Tool::More] {
            assert!(!tools.contains(&tool), "{tool:?} in {tools:?}");
        }
        let last = layout(row, Bar::Description).last().copied().unwrap();
        assert!(last.x + last.width < row.right(), "inside the box");
        let narrow = Rect::new(4, 1, 36, 1);
        let shown = layout(narrow, Bar::Description);
        assert!(shown.iter().any(|b| b.tool == Tool::More));
        let hidden = overflow(narrow, Bar::Description);
        assert!(
            hidden.iter().any(|(name, _)| *name == "Divider"),
            "{hidden:?}"
        );
        assert!(!hidden.iter().any(|(name, _)| *name == "Comment"));
        assert_eq!(shown.len() - 2 + hidden.len(), BUTTONS.len() - 2);
    }

    #[test]
    fn a_paper_cites_and_builds() {
        let row = Rect::new(0, 1, 100, 1);
        let tools: Vec<Tool> = layout(row, Bar::Latex).iter().map(|b| b.tool).collect();
        assert!(tools.contains(&Tool::Cite));
        assert!(tools.contains(&Tool::Build));
        assert!(!tools.contains(&Tool::Format(Format::Task)));
    }
}
