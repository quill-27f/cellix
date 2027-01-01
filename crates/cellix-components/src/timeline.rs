//! A file's history under the Explorer, as VS Code's Timeline: the newest commits that
//! changed it, each opening what it did.

use cellix_render::{Bounds, Font, Grid, Measure, Rect, Style};
pub use cellix_wire::timeline::{Commit, SHOWN, Told};

use crate::theme::Theme;

/// The sidebar needs this many rows before the timeline takes any from the tree.
const LEAST_SIDEBAR: u16 = 18;
const SIDE: u16 = 2;

/// What a click in the timeline lands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Fold,
    Commit(usize),
    More,
}

fn rows(told: &Told, folded: bool) -> u16 {
    if told.name.is_empty() {
        return 0;
    }
    if folded {
        return 1;
    }
    let listed = told.commits.len().min(SHOWN) as u16;
    let more = u16::from(told.total as usize > SHOWN);
    // The header, the commits or a word that there are none, and air under them.
    1 + listed.max(1) + more + 1
}

/// The tree's part of the sidebar, and the timeline's under it.
pub fn split(told: &Told, folded: bool, area: Rect) -> (Rect, Option<Rect>) {
    let rows = rows(told, folded);
    if rows == 0 || area.h < LEAST_SIDEBAR {
        return (area, None);
    }
    let tree = Rect::new(area.x, area.y, area.w, area.h - rows);
    let below = Rect::new(area.x, tree.bottom(), area.w, rows);
    (tree, Some(below))
}

pub fn hit(told: &Told, folded: bool, area: Rect, (x, y): (u16, u16)) -> Option<Hit> {
    if !area.contains(x, y) {
        return None;
    }
    let row = (y - area.y) as usize;
    if row == 0 {
        return Some(Hit::Fold);
    }
    if folded {
        return None;
    }
    let index = row - 1;
    if index < told.commits.len().min(SHOWN) {
        return Some(Hit::Commit(index));
    }
    (index == SHOWN && told.total as usize > SHOWN).then_some(Hit::More)
}

pub fn draw(
    (told, folded): (&Told, bool),
    grid: &mut Grid,
    area: Rect,
    hover: Option<(u16, u16)>,
    (now, measure): (i64, &dyn Measure),
    theme: &Theme,
) {
    grid.fill(area, theme.sidebar);
    let rule = Bounds::cells(area.x as f32, area.y as f32, area.w as f32, 0.0);
    grid.hairline(rule, theme.popup_border);
    let quiet = Style {
        fg: theme.gutter.fg,
        ..theme.sidebar
    };
    let left = area.x + SIDE;
    let right = area.right().saturating_sub(SIDE);
    let name = &told.name;
    // The chevron in the margin, the name on the inset every sidebar heading has.
    let heading = format!("TIMELINE · {name}");
    let font = Font {
        bold: true,
        size: crate::sidebar::SECTION_SIZE,
        ..Default::default()
    };
    let room = (right - left - 1) as f32;
    let heading = crate::source::clip_as(&heading, room, font, measure);
    let place = (left + 1, right, area.y);
    crate::sidebar::section_heading(grid, place, (&heading, None), Some(folded), theme);
    if folded {
        return;
    }
    if told.commits.is_empty() {
        let word = if told.reading {
            "Reading…"
        } else {
            "Not committed yet"
        };
        grid.label(left + 1, area.y + 1, word, quiet, right);
        return;
    }
    for (index, commit) in told.commits.iter().take(SHOWN).enumerate() {
        let y = area.y + 1 + index as u16;
        let whole = Rect::new(area.x, y, area.w, 1);
        if hover.is_some_and(|h| whole.contains(h.0, h.1)) {
            let wash = crate::measures::band(whole, 0.0, 0.06, measure);
            grid.panel(wash, 14, Some(theme.row_hover), None);
        }
        // A dot, as the graph marks a commit.
        let style = Style {
            fg: theme.accent,
            painted: true,
            ..theme.sidebar
        };
        grid.put_str(left, y, "●", style, left + 1);
        let dot = Bounds::cells(left as f32 + 0.18, y as f32 + 0.35, 0.64, 0.3);
        grid.panel(dot, 15, Some(theme.accent), None);
        // The agent that made it, before when, where an agent did.
        let age = cellix_wire::source::age(commit.time, now);
        let age = match &commit.agent {
            Some(agent) => format!("{agent} · {age}"),
            None => age,
        };
        grid.label_right(right, y, &age, quiet, 90);
        let end = right.saturating_sub(age.chars().count() as u16 + 1);
        let room = end.saturating_sub(left + 4) as f32;
        let summary = crate::source::clip(&commit.summary, room, measure);
        grid.label(left + 3, y, &summary, theme.sidebar, end.saturating_sub(1));
    }
    if told.total as usize > SHOWN {
        let y = area.y + 1 + SHOWN as u16;
        let more = format!("Show all {}…", told.total);
        grid.label(left + 3, y, &more, quiet, right);
    }
}
