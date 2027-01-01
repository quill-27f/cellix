//! The window's chrome: the row of the workspace's open documents, in this window's own
//! order, and the status row. The parts around the panes go here (#115 step 4's tabs,
//! status and their kin).

use cellix_render::{Bounds, Grid, Rect};
use cellix_wire::state::{ObjectId, Tab};

use super::Hit;
use crate::foot::STATUS_FONT;
use crate::look::Look;
use crate::state::replica::Replica;
use crate::tabs;

#[derive(Debug, Default)]
pub struct Chrome {
    /// The Task page's tab: what it says, and whether it's the one in front.
    pub task: Option<(String, bool)>,
    /// The tabs in this window's order, which it keeps when the shell changes.
    pub order: Vec<ObjectId>,
    /// The shell's hint of the document in front has been taken.
    hinted: bool,
    /// The strip as last drawn: which tabs fit, and the chips for those out of view.
    strip: tabs::Strip,
    /// Where the strip had to stand.
    strip_area: Rect,
    /// Where the wheel left the strip, as `tabs::strip` takes it.
    turned: Option<(usize, usize)>,
    /// The columns the terminal's workspace chips take at the status row's left and right,
    /// which its words keep clear of, as the frame route's do (`StatusRoom`).
    pub room: (u16, u16),
}

/// How the foot draws what the browser an agent drives says, which has a press of its own.
#[derive(Clone, Copy)]
pub struct Browse {
    /// What's after its last " · " is an action, on a chip: not where the emulated page's words
    /// end it.
    pub acts: bool,
    pub hover: Option<(u16, u16)>,
    pub one_row: bool,
}

impl Chrome {
    /// Takes in a new shell. Says which document to show where the one shown has gone, and
    /// the hint of the first shell.
    pub fn take_shell(&mut self, replica: &Replica, shown: Option<ObjectId>) -> Option<ObjectId> {
        let tabs: Vec<ObjectId> = replica.shell.tabs.iter().map(|t| t.id).collect();
        self.order.retain(|id| tabs.contains(id));
        for id in &tabs {
            if !self.order.contains(id) {
                self.order.push(*id);
            }
        }
        if !self.hinted {
            self.hinted = true;
            return replica.shell.active.or(tabs.first().copied());
        }
        if shown.is_none_or(|id| !tabs.contains(&id)) {
            return replica.shell.active.or(self.order.last().copied());
        }
        shown
    }

    /// The tab `by` steps from `from`, round again. From none of them, as where a file is
    /// gone, forward is the first and back the last.
    /// The tab a numbered tab's key shows: Ctrl+1 to 8 that one of the row, Ctrl+9 its last,
    /// as the frame route's does (#139). None past the last.
    pub fn nth(&self, n: u8) -> Option<ObjectId> {
        match n {
            9 => self.order.last().copied(),
            1..=8 => self.order.get(usize::from(n) - 1).copied(),
            _ => None,
        }
    }

    /// The key that shows `id`'s tab, where one does.
    pub(super) fn key_of(&self, id: ObjectId) -> Option<String> {
        let at = self.order.iter().position(|of| *of == id)?;
        tabs::tab_key(at + 1, self.order.len())
    }

    /// How many files have a tab here.
    pub fn count(&self) -> usize {
        self.order.len()
    }

    pub fn step(&self, from: Option<ObjectId>, by: i64) -> Option<ObjectId> {
        let Some(at) = from.and_then(|a| self.order.iter().position(|id| *id == a)) else {
            let end = if by > 0 {
                self.order.first()
            } else {
                self.order.last()
            };
            return end.copied();
        };
        let n = self.order.len() as i64;
        Some(self.order[(at as i64 + by).rem_euclid(n) as usize])
    }

    /// The index of the tab in front among `shown`, as the strip counts them.
    fn front_index(shown: &[&Tab], active: Option<ObjectId>) -> usize {
        (shown.iter())
            .position(|t| Some(t.id) == active)
            .unwrap_or(0)
    }

    /// Turns the strip a tab on, or back, as the wheel over it does, when they don't all fit:
    /// the tab in front stays in front, and may go out of view.
    pub fn turn(&mut self, replica: &Replica, on: bool, active: Option<ObjectId>) {
        let shown = self.shown(replica);
        let front = Self::front_index(&shown, active);
        if let Some(turned) = self.strip.turned(on, front) {
            self.turned = Some(turned);
        }
    }

    /// The strip's tabs: `shown`, and the Task page's after them.
    fn each<'a>(
        shown: &[&'a Tab],
        active: Option<ObjectId>,
        task: Option<&'a (String, bool)>,
    ) -> Vec<tabs::Tab<'a>> {
        let mut each: Vec<tabs::Tab> = (shown.iter().enumerate())
            .map(|(i, tab)| tabs::Tab {
                name: &tab.label,
                mark: if tab.remote {
                    tabs::Mark::Remote
                } else {
                    tabs::Mark::File
                },
                dirty: tab.dirty,
                front: Some(tab.id) == active,
                key: tabs::key(i, &tab.label),
            })
            .collect();
        if let Some((name, front)) = task {
            each.push(tabs::Tab {
                name,
                mark: tabs::Mark::Task,
                dirty: false,
                front: *front,
                key: tabs::key(each.len(), name),
            });
        }
        each
    }

    /// The tab a drag at `x` would go before, counted among the strip's: past the files' where
    /// it would go after them all.
    pub(super) fn slot(&self, x: u16) -> usize {
        let found = (self.strip.tabs.iter()).find(|(_, at, width)| x < at + width / 2);
        found.map_or(self.order.len(), |(index, ..)| *index)
    }

    pub(super) fn strip_area(&self) -> Rect {
        self.strip_area
    }

    /// The file whose tab is the strip's `slot`.
    pub(super) fn nth_file(&self, slot: usize) -> Option<ObjectId> {
        self.order.get(slot).copied()
    }

    /// The column of the bar before the strip's tab `slot` (`tabs::gap_before`).
    pub(super) fn gap_before(
        &self,
        replica: &Replica,
        measure: &dyn cellix_render::Measure,
        place: (usize, Rect),
        button: Option<(u16, f32)>,
    ) -> f32 {
        let shown = self.shown(replica);
        let each = Self::each(&shown, None, self.task.as_ref());
        tabs::gap_before(measure, (&each, &self.strip), place, button)
    }

    /// Stands `id`'s tab before `before`'s, or after them all. Whether that moved it.
    pub(super) fn move_tab(&mut self, id: ObjectId, before: Option<ObjectId>) -> bool {
        let Some(from) = self.order.iter().position(|of| *of == id) else {
            return false;
        };
        let was = self.order.clone();
        self.order.remove(from);
        let to = match before {
            Some(before) if before == id => from,
            Some(before) => (self.order.iter().position(|of| *of == before)).unwrap_or(from),
            None => self.order.len(),
        };
        self.order.insert(to, id);
        self.order != was
    }

    /// The file whose tab stands beside `id`'s: the one before, or the one after the first.
    pub(super) fn beside(&self, id: ObjectId) -> Option<ObjectId> {
        let at = self.order.iter().position(|of| *of == id)?;
        let next = at.checked_sub(1).unwrap_or(at + 1);
        self.order.get(next).copied()
    }

    /// The shell's tabs in this window's order.
    fn shown<'a>(&self, replica: &'a Replica) -> Vec<&'a Tab> {
        (self.order.iter())
            .filter_map(|id| replica.shell.tabs.iter().find(|t| t.id == *id))
            .collect()
    }

    /// The ground of the tab row in `area`, with the line under it, between it and what its
    /// tabs are of: what stands on the row is drawn over it.
    pub fn draw_tab_row(look: Look, area: Rect, grid: &mut Grid) {
        if area.w == 0 {
            return;
        }
        grid.fill(area, look.theme.tab);
        let (x, y, w) = (
            f32::from(area.x),
            f32::from(area.y) + 1.0,
            f32::from(area.w),
        );
        grid.hairline(Bounds::cells(x, y, w, 0.0), look.theme.border);
    }

    /// Draws the tab row in `area` as every window draws its strip (`tabs`), `active` in
    /// front and the pointer at `hover`, and says where presses land.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_tabs(
        &mut self,
        look: Look,
        replica: &Replica,
        active: Option<ObjectId>,
        (area, strip): (Rect, Rect),
        hover: Option<(u16, u16)>,
        grid: &mut Grid,
        hits: &mut Vec<(Rect, Hit)>,
    ) {
        // A compact side pane can take the editor's last column. A
        // zero-width tab would place its close mark over the sidebar.
        if area.w == 0 {
            self.strip = tabs::Strip::default();
            return;
        }
        // Its last columns are for what stands at the window's top right.
        let area = strip;
        self.strip_area = area;
        let shown = self.shown(replica);
        // The Task page's tab comes after every file's.
        let task = self.task.clone();
        let ahead = task.as_ref().is_some_and(|(_, front)| *front);
        let active = active.filter(|_| !ahead);
        let each = Self::each(&shown, active, task.as_ref());
        let widths: Vec<u16> = each.iter().map(|t| tabs::width(look.measure, t)).collect();
        let front = if ahead {
            shown.len()
        } else {
            Self::front_index(&shown, active)
        };
        let strip = tabs::strip(look.measure, area, &widths, front, self.turned);
        tabs::draw(grid, look, area, &each, &strip, hover);
        for &(i, x, w) in &strip.tabs {
            let (shut, tab) = match shown.get(i) {
                Some(tab) => (Hit::Close(tab.id), Hit::Tab(tab.id)),
                None => (Hit::TaskClose, Hit::TaskTab),
            };
            // Its × and a little round it, so it isn't a pixel hunt, as `Strip::at` has it.
            let close = (x + w).saturating_sub(3).max(x);
            hits.push((Rect::new(close, area.y, x + w - close, 1), shut));
            hits.push((Rect::new(x, area.y, w, 1), tab));
        }
        self.strip = strip;
    }

    /// Where the status row's own items end: a column short of its right, clear of the
    /// workspace chips' room there.
    pub fn status_end(&self, area: Rect) -> u16 {
        (area.x + area.w).saturating_sub(self.room.1 + 1)
    }

    /// Draws the status row's words on row `y` in the bar's size of the interface's font,
    /// as the frame route's are, from column `from` to `to`: `said` from the start, and
    /// `details` ending at `to`, its painted words at `edge`, two columns apart. `details` is
    /// the caret's place, then the file's facts, which go from the last while they'd leave
    /// what's said no room, as the frame route's do; they read from the last, the caret's
    /// place at the end, which goes too where a message needs its room. The row's ground, and
    /// what stands before and after the words, the window draws (#153, #195). Says how many of
    /// the details it had room for, the caret's place first.
    pub fn draw_status(
        &self,
        look: Look,
        (said, details, attention): (&str, &[String], bool),
        (from, (to, edge)): (u16, (u16, f32)),
        y: u16,
        grid: &mut Grid,
        browsing: Option<Browse>,
    ) -> (usize, Option<(u16, u16)>) {
        let status = look.theme.status;
        if from >= to {
            return (0, None);
        }
        let mut pressed = None;
        let mut fits = 0;
        let span = |words: &str| look.measure.width(words, STATUS_FONT).ceil() as u16;
        let marked = attention && to - from > 2;
        if marked {
            grid.dot(
                f32::from(from) + 0.1,
                y,
                crate::measures::WAIT_SPIN,
                look.theme.attention,
                status,
            );
        }
        let from = from + if marked { 2 } else { 0 };
        let said_wide = if said.is_empty() {
            0
        } else {
            span(said).saturating_add(2)
        };
        let room = (to - from).saturating_sub(said_wide);
        // Keep the most important suffix (the caret) as space runs out.
        let words: Vec<_> = details.iter().rev().map(String::as_str).collect();
        let joined = words.join("   ");
        let mut right = joined.as_str();
        for word in words.iter().take(words.len().saturating_sub(1)) {
            if span(right) <= room {
                break;
            }
            right = &right[word.len() + 3..];
        }
        let mut end = to;
        if !right.is_empty() {
            let wide = span(right);
            if wide <= room {
                grid.label_right_at(edge, to, y, right, status, STATUS_FONT.size);
                fits = right.split("   ").count();
                // Two columns between what's said and the details.
                end = to.saturating_sub(wide.saturating_add(2));
            }
        }
        if !said.is_empty() && from < end {
            let size = STATUS_FONT.size;
            let mut ink = status;
            if attention {
                ink.fg = look.theme.attention;
            } else if browsing.is_some() {
                ink.fg = look.theme.accent;
            }
            let x = f32::from(from) - if marked { 0.4 } else { 0.0 };
            let mut room = f32::from(end) - x;
            let mut said = said;
            if let Some(browse) = browsing {
                let action = (!look.measure.in_cells() && browse.acts)
                    .then(|| said.rsplit_once(" · "))
                    .flatten();
                let theme = (look.theme, look.measure, browse.one_row);
                let chip = action.and_then(|pair| {
                    let at = (x, x + room, y);
                    let (_, sides) = crate::foot::draw_action(grid, at, pair, browse.hover, theme)?;
                    Some((pair.0, sides))
                });
                if let Some((words, (left, right))) = chip {
                    let (start, stop) = crate::foot::action_cells(left, right);
                    pressed = Some((start, stop.min(end)));
                    said = words;
                    room = left - x;
                } else {
                    let wide = look.measure.width(said, STATUS_FONT).ceil() as u16;
                    pressed = Some((from, (from + wide).min(end)));
                }
            }
            let said = crate::measures::elide_words(said, room, STATUS_FONT, look.measure);
            grid.label_at(x, from, y, &said, ink, end, size);
        }
        (fits, pressed)
    }
}
