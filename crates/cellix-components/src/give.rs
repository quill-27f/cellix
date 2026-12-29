//! Give: the one way work is handed to an agent (to-do #58). A to-do, or a Compass
//! recommendation that becomes one, goes to an agent's open tab, a new agent, or through the
//! approved harness to its lead or one of its roles. Every surface that hands out work shows
//! the same split button: "Give to <who>", which gives it to the default with one press, and a
//! ▾ beside it that opens a menu of everyone else. This module holds what's given and to whom,
//! and how the button is drawn; `app::give` does the giving.

use std::path::PathBuf;

use cellix_render::{Bounds, Font, Grid, Icon, Measure, Rect, Rgb, Style};

use crate::theme::Theme;

/// What's given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Giving {
    /// A to-do of the workspace's, by its id.
    Todo(String),
    /// A Compass recommendation of the project at this folder, by its id: it becomes the
    /// to-do `brief-<id>` as it's given.
    Brief(PathBuf, String),
}

/// Who it's given to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GiveTo {
    /// An agent's open tab in the side pane, by its serial.
    Tab(u64),
    /// A new agent of this program, started with the to-do as its first prompt.
    New(String),
    /// The approved harness's lead, which hands it on to the role that takes it.
    Lead,
    /// One of the approved harness's roles, by its file's name.
    Role(String),
}

/// The ▾'s columns where there are pixels: a chevron and its air either side.
const ARROW: u16 = 3;
/// The columns an icon before the words takes on pixels, its air with it.
const ICON: f32 = 2.0;

/// The columns the button's two parts take: its words (and icon), and the ▾.
pub fn widths(label: &str, icon: bool, measure: &dyn Measure) -> (u16, u16) {
    if measure.in_cells() {
        // "[Give to Codex ▾]": the words and the bracket before them, then "▾]".
        return (label.chars().count() as u16 + 2, 2);
    }
    let font = Font {
        size: crate::measures::BUTTON_TEXT,
        ..Font::default()
    };
    let words = measure.width(label, font) + crate::measures::BUTTON_ROOM * 2.0;
    let icon = if icon { ICON } else { 0.0 };
    let main = ((words + icon).ceil() as u16).max(label.chars().count() as u16);
    (main, ARROW)
}

/// How the split button looks: its words, the mark of who it gives to, and whether it's the
/// row's filled one.
pub struct Look<'a> {
    pub label: &'a str,
    pub icon: Option<(Icon, Rgb)>,
    pub primary: bool,
    /// The ground it stands on, for the quiet fill and the gap between its parts.
    pub ground: Rgb,
    /// A dialog's foot's, as tall as the buttons beside it.
    pub large: bool,
}

/// Draws the split button from `x` on row `y`, the pointer on its words or its ▾ lighting it;
/// gives where its two parts are.
pub fn draw(
    grid: &mut Grid,
    (x, y): (u16, u16),
    look: &Look,
    (on_main, on_arrow): (bool, bool),
    (theme, measure): (&Theme, &dyn Measure),
) -> (Rect, Rect) {
    let (main, arrow) = widths(look.label, look.icon.is_some(), measure);
    let main_rect = Rect::new(x, y, main, 1);
    let arrow_rect = Rect::new(x + main, y, arrow, 1);
    let (fill, fg) = if look.primary {
        (theme.button, theme.button_text)
    } else {
        (theme.quiet_button(look.ground), theme.text.fg)
    };
    let lit = |on: bool| if on { theme.quiet_button(fill) } else { fill };
    let style = Style {
        fg,
        bg: look.ground,
        bold: false,
        italic: false,
        underline: false,
        painted: false,
    };
    let chip = |grid: &mut Grid, x: u16, cells: &str, fill: Rgb| {
        // In a text terminal the two halves have only their cell styles.
        // Keep the primary ink on the same fill as the painted button.
        let style = if measure.in_cells() && look.primary {
            Style { bg: fill, ..style }
        } else {
            style
        };
        if look.large {
            grid.large_button(x, y, cells, "", fill, style);
        } else {
            grid.button(x, y, cells, "", fill, style);
        }
    };
    if measure.in_cells() {
        let words = format!("[{} ", look.label);
        chip(grid, x, &words, lit(on_main));
        chip(grid, x + main, "▾]", lit(on_arrow));
        return (main_rect, arrow_rect);
    }
    // One chip, its outer corners round and its inner ones square, as the board's are, with a
    // line of the ground between its words and its ▾; lit whole under the pointer.
    let cells = crate::measures::button_cells(look.label, measure);
    let held: String = cells.chars().take(main as usize).collect();
    // The ▾ in its cells too, under the paint, so the screen's text says it's there.
    let mark = format!("{:^w$}", "▾", w = arrow as usize);
    let whole = format!("{held:<w$}{mark}", w = main as usize);
    chip(grid, x, &whole, lit(on_main || on_arrow));
    let gap = Bounds::cells(f32::from(x + main), f32::from(y) + 0.1, 0.0, 0.8);
    grid.hairline(gap, look.ground);
    let font = Font {
        size: crate::measures::BUTTON_TEXT,
        ..Font::default()
    };
    let words = measure.width(look.label, font);
    let icon = if look.icon.is_some() { ICON } else { 0.0 };
    let start = f32::from(x) + (f32::from(main) - words - icon) / 2.0;
    // On the filled one the mark takes the words' ink: an agent's colour on the fill was
    // hard to see.
    if let Some((mark, colour)) = look.icon {
        let colour = if look.primary { fg } else { colour };
        grid.small_glyph(start - 0.2, y, mark, colour, "", style);
    }
    grid.button_words(start + icon + words / 2.0, y, look.label, fg);
    let middle = f32::from(x + main) + f32::from(arrow) / 2.0;
    grid.small_glyph(middle - 1.0, y, Icon::ChevronDown, fg, "", style);
    (main_rect, arrow_rect)
}

/// A ▾'s menu's heading, as the server named it: the menu keeps its headings for as long as
/// it runs, so they're the few words Give has.
pub fn heading(words: &str) -> &'static str {
    match words {
        "Open tabs" => "Open tabs",
        "New" => "New",
        "Harness" => "Harness",
        _ => "Others",
    }
}

/// The quieter words after a ▾'s row, as the server said them: whether its tab is free. None
/// for words Give doesn't have.
pub fn note(words: &str) -> Option<&'static str> {
    ["free", "working", "needs you", "not open", "picks the role"]
        .into_iter()
        .find(|w| *w == words)
}

/// Compass and To-dos show the same recipients. A press carries the
/// choice offered on that particular surface.
pub(crate) fn recipient_items<A: crate::menu::Choice>(
    givers: &cellix_wire::compass::Givers,
    theme: &Theme,
    choose: impl Fn(&cellix_wire::compass::Giver) -> A,
) -> Vec<crate::menu::Item<A>> {
    let mut items = Vec::new();
    for (heading, rows) in &givers.groups {
        items.push(crate::menu::Item::heading(crate::give::heading(heading)));
        for giver in rows {
            let pick = choose(giver);
            let mut item = crate::menu::Item::new(giver.label.clone(), pick);
            if let Some(icon) = giver.icon {
                item = item.icon(icon, crate::icons::icon_colour(icon, theme));
            }
            if let Some(note) = giver.note.as_deref().and_then(crate::give::note) {
                item = item.note(note);
            }
            items.push(item);
        }
    }
    items
}
