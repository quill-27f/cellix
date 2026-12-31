//! The side pane cut into groups, so several programs show at once. A window's groups are its
//! own, laid out and drawn as frames' (`splits`, `groups`); each program in front of one is
//! watched and sized to its own area.
use cellix_input::Command;
use cellix_render::{Grid, Measure, Rect};
use cellix_wire::state::{Action, ObjectId, ProgramTab};
use cellix_wire::{MouseKind, Pointer};

use super::side::{Side, SideArea};
use super::{Hit, LinkPick, Out, Window};
use crate::groups::{self, Group, GroupTab};
use crate::look::Look;
use crate::menu::{Item, Menu};
use crate::program_tabs::TabMark;
use crate::splits::{Splits, builtin_cuts};
use crate::state::replica::Replica;

/// The layouts this window can show of `splits::BUILTINS`: the agents' own page isn't here yet.
const LAYOUTS: usize = 2;

fn key(id: ObjectId) -> String {
    id.to_string()
}

fn keys(programs: &[ProgramTab]) -> Vec<String> {
    programs.iter().map(|p| key(p.id)).collect()
}

impl Side {
    /// Whether the programs are in front, not a view: groups hold programs alone.
    pub(super) fn on_programs(&self) -> bool {
        self.in_front().2.is_none()
    }

    /// The whole of the pane, the line beside the file included.
    fn whole(area: SideArea) -> Rect {
        let right = area.tabs.right();
        let left = area.divider.x;
        Rect::new(left, area.divider.y, right - left, area.divider.h)
    }

    pub(super) fn focus_group(&self) -> usize {
        self.active.map_or(0, |id| self.splits.group(&key(id)))
    }

    /// The groups in view, by number: none where the pane is one strip of tabs.
    pub(super) fn group_rects(&self, area: SideArea) -> Vec<(usize, Rect)> {
        let whole = Self::whole(area);
        if self.splits.cuts.is_empty() || !self.on_programs() || whole.w < 12 || whole.h < 4 {
            return Vec::new();
        }
        if self.splits.zoom {
            return vec![(self.focus_group(), whole)];
        }
        let (cells, _) = self.splits.rectangles(whole, false);
        if cells.len() != self.splits.cuts.len() + 1 {
            return Vec::new();
        }
        cells.into_iter().enumerate().collect()
    }

    /// Where group `r`'s program is: under its strip, clear of the line at its left.
    fn program_rect(&self, area: SideArea, r: Rect) -> Rect {
        let beside = r.x == area.divider.x && r.w > 1;
        let left = match self.sheet.filter(|_| beside) {
            Some((col, line)) => crate::side_pane::sheet_air(r.w, col, line),
            None => 1,
        };
        // As far from the window's corner at the right as one program alone stands.
        let corner = self.sheet.is_some() && r.right() == area.tabs.right();
        Rect::new(
            r.x + left,
            r.y + 1,
            r.w.saturating_sub(left + u16::from(corner)).max(1),
            r.h.saturating_sub(1),
        )
    }

    /// The pane's area, its body the program's in front where it's cut into groups.
    pub(super) fn grouped(&self, area: SideArea) -> SideArea {
        let front = self.focus_group();
        let group = (self.group_rects(area).into_iter()).find(|(g, _)| *g == front);
        match group {
            Some((_, r)) => SideArea {
                body: self.program_rect(area, r),
                ..area
            },
            None => area,
        }
    }

    /// The tab in front of group `g`: the program with the keyboard, or its last there.
    fn shown(&self, g: usize, programs: &[ProgramTab]) -> Option<ObjectId> {
        let mut members = (programs.iter().map(|p| p.id))
            .filter(|id| self.splits.group(&key(*id)) == g)
            .peekable();
        let first = members.peek().copied();
        let front = self.splits.front.get(&g);
        let mut last = None;
        for id in members {
            if self.active == Some(id) {
                return Some(id);
            }
            if front == Some(&key(id)) {
                last = Some(id);
            }
        }
        last.or(first)
    }

    /// The programs in view and where each is.
    pub(super) fn in_view(&self, area: SideArea, programs: &[ProgramTab]) -> Vec<(ObjectId, Rect)> {
        let groups = self.group_rects(area);
        if groups.is_empty() {
            return self.active.map(|id| (id, area.body)).into_iter().collect();
        }
        (groups.into_iter())
            .filter_map(|(g, r)| Some((self.shown(g, programs)?, self.program_rect(area, r))))
            .collect()
    }

    /// Keeps the groups to the programs there are: one that ended leaves its own, one that
    /// started goes where it was asked for, or beside the program with the keyboard.
    pub(super) fn regroup(&mut self, programs: &[ProgramTab]) {
        if self.splits.cuts.is_empty() {
            return;
        }
        let keys = keys(programs);
        let gone: Vec<String> = (self.splits.tabs.keys())
            .filter(|k| !keys.contains(k))
            .cloned()
            .collect();
        for tab in gone {
            self.splits.remove(&tab);
        }
        for tab in &keys {
            if !self.splits.tabs.contains_key(tab) {
                let g = (self.splits.target.take()).unwrap_or_else(|| self.focus_group());
                self.splits.tabs.insert(tab.clone(), g);
                self.splits.front.insert(g, tab.clone());
            }
        }
        self.remember(programs);
    }

    /// The program with the keyboard stays in front of its group when another takes over.
    pub(super) fn remember(&mut self, programs: &[ProgramTab]) {
        if !self.splits.cuts.is_empty() {
            let active = self.active.map(key);
            self.splits = self.splits.now(&keys(programs), active.as_deref());
        }
    }

    fn group(
        &self,
        r: Rect,
        end: u16,
        g: usize,
        programs: &[ProgramTab],
    ) -> (Group, Vec<ObjectId>) {
        let members: Vec<&ProgramTab> = (programs.iter())
            .filter(|p| self.splits.group(&key(p.id)) == g)
            .collect();
        let shown = self.shown(g, programs);
        let tabs = (members.iter())
            .map(|p| GroupTab {
                label: p.label.clone(),
                icon: match &p.agent {
                    Some(agent) => crate::icons::program_icon(agent, false, false),
                    None => crate::icons::program_icon(&p.name, p.shell || p.task, p.browser),
                },
                exited: p.exited,
                mark: p.mark.and_then(TabMark::of),
                context: p.context.map(|percent| format!("{percent}%")),
                lead: None,
            })
            .collect();
        let group = Group {
            area: r,
            end,
            tabs,
            shown: members.iter().position(|p| Some(p.id) == shown),
            focused: self.focused && g == self.focus_group(),
        };
        (group, members.iter().map(|p| p.id).collect())
    }
}

impl Window {
    /// The groups' programs, strips and edges, over the pane's own ground. `kept` columns of the
    /// top row are the icons' at the window's right.
    pub(super) fn draw_groups(
        &mut self,
        look: Look,
        replica: &Replica,
        (area, kept): (SideArea, u16),
        hover: Option<(u16, u16)>,
        grid: &mut Grid,
    ) {
        let programs = &replica.shell.programs;
        let rects = self.side.group_rects(area);
        let whole = Side::whole(area);
        let all: Vec<Rect> = rects.iter().map(|(_, r)| *r).collect();
        grid.fill(whole, look.theme.activity);
        for &(g, r) in &rects {
            grid.fill(r, look.theme.sidebar);
            let end = if r.y == whole.y && r.right() == whole.right() {
                r.right().saturating_sub(kept)
            } else {
                r.right()
            };
            let (group, ids) = self.side.group(r, end, g, programs);
            let shown = group.shown.map(|at| ids[at]);
            if let Some(part) = (self.programs.iter()).find(|p| Some(p.id) == shown) {
                let body = self.side.program_rect(area, r);
                let from = grid.painted_so_far();
                part.draw(look, replica, body, group.focused, grid);
                if (replica.program(part.id)).is_some_and(|p| p.head.conversation.is_none()) {
                    let ground = look.theme.sidebar.bg;
                    crate::measures::inset_program(grid, body, from, ground, look.measure);
                }
            }
            let place = groups::Place {
                pane: whole,
                all: &all,
                sheets: false,
                zoomed: self.side.splits.zoom,
            };
            groups::draw(grid, look, &group, place, hover);

            let (plus, zoom) = group.buttons();
            self.hits.push((plus, Hit::StartIn(g)));
            self.hits.extend(zoom.map(|cell| (cell, Hit::ZoomSplit)));
            self.hits.extend(
                group
                    .more(look.measure)
                    .map(|cell| (cell, Hit::MoreTabs(g))),
            );
            for (at, cell) in group.places(look.measure) {
                let front = group.focused && Some(at) == group.shown;
                if let Some(close) = groups::close(cell).filter(|_| front) {
                    self.hits.push((close, Hit::CloseProgram(ids[at])));
                }
                self.hits.push((cell, Hit::Program(ids[at])));
            }
            if shown.is_none() {
                let under = Rect::new(r.x, r.y + 1, r.w, r.h.saturating_sub(1));
                self.hits.push((under, Hit::StartIn(g)));
            }
        }
    }

    /// A press on what starts, closes or lists programs in the pane's strips. None for any other.
    pub(super) fn press_strip(
        &mut self,
        replica: &Replica,
        hit: Hit,
        measure: &dyn Measure,
    ) -> Option<Vec<Out>> {
        let starts = replica.minor >= cellix_wire::state::STARTERS_SINCE;
        match hit {
            Hit::StartProgram if starts => {
                self.side.splits.target = None;
                Some(self.ask_starters(replica))
            }
            Hit::StartIn(g) if starts => {
                self.side.splits.target = Some(g);
                Some(self.ask_starters(replica))
            }
            Hit::CloseProgram(id) => Some(self.close_program(replica, id)),
            Hit::MoreTabs(g) => {
                self.list_tabs(replica, g, measure);
                Some(Vec::new())
            }
            _ => None,
        }
    }

    /// Closes a program's tab: at once where it's idle, and after the server's question where
    /// what it does would stop.
    pub(super) fn close_program(&mut self, replica: &Replica, id: ObjectId) -> Vec<Out> {
        if replica.minor < cellix_wire::state::WRAP_SINCE {
            return Vec::new();
        }
        self.act_on(replica, id, Action::Close)
    }

    pub(super) fn show_program(&mut self, replica: &Replica, id: ObjectId) {
        let programs = &replica.shell.programs;
        if programs.iter().any(|p| p.id == id) {
            self.side.remember(programs);
            self.side.bring();
            self.side.active = Some(id);
        } else {
            self.said = Some("That program has closed".into());
        }
    }

    fn list_tabs(&mut self, replica: &Replica, g: usize, measure: &dyn Measure) {
        let button = self.hits.iter().find(|(_, hit)| *hit == Hit::MoreTabs(g));
        let Some((button, _)) = button else {
            return;
        };
        let items = (replica.shell.programs.iter())
            .filter(|p| self.side.splits.group(&key(p.id)) == g)
            .map(|p| Item::new(p.label.clone(), LinkPick::ShowProgram(p.id)))
            .collect();
        let screen = Rect::new(0, 0, self.size.0.saturating_sub(1), self.size.1);
        let at = (button.x, button.bottom());
        self.menu = Some(Menu::new(at, items, measure, screen));
    }

    /// The program under the pointer takes the keyboard, as a press on frames' groups does.
    pub(super) fn focus_group_at(&mut self, replica: &Replica, at: (u16, u16)) {
        let Some(area) = self.layout().side else {
            return;
        };
        let programs = &replica.shell.programs;
        let under = (self.side.group_rects(area).into_iter())
            .find(|(_, r)| r.contains(at.0, at.1) && at.1 > r.y)
            .and_then(|(g, _)| self.side.shown(g, programs));
        if under.is_some() && under != self.side.active {
            self.side.remember(programs);
            self.side.active = under;
            self.lay_out();
        }
    }

    /// The cut whose line is at `at`, and what it divides.
    fn cut_at(&self, at: (u16, u16)) -> Option<usize> {
        let area = self.layout().side?;
        let groups = self.side.group_rects(area);
        if groups.len() < 2 || groups.iter().any(|(_, r)| r.contains(at.0, at.1)) {
            return None;
        }
        let (_, lines) = self.side.splits.rectangles(Side::whole(area), false);
        lines.iter().rposition(|r| r.contains(at.0, at.1))
    }

    /// Takes the drag of the line between two groups. None where the pointer isn't on one.
    pub(super) fn cut_mouse(&mut self, kind: MouseKind, at: (u16, u16)) -> bool {
        let Some(i) = self.side.cut else {
            self.side.cut = self.cut_at(at).filter(|_| kind == MouseKind::Left);
            return self.side.cut.is_some();
        };
        match kind {
            MouseKind::Drag => {
                let Some(area) = self.layout().side else {
                    return true;
                };
                let (_, lines) = self.side.splits.rectangles(Side::whole(area), false);
                let cut = self.side.splits.cuts.get_mut(i);
                if let (Some(r), Some(cut)) = (lines.get(i), cut) {
                    let (to, span) = if cut.right {
                        (at.0.saturating_sub(r.x), r.w)
                    } else {
                        (at.1.saturating_sub(r.y), r.h)
                    };
                    let percent = 100 * u32::from(to) / u32::from(span.max(1));
                    cut.percent = percent.clamp(5, 95) as u16;
                }
            }
            MouseKind::Up => self.side.cut = None,
            _ => {}
        }
        true
    }

    /// The arrow over a line between two groups, and while it's dragged.
    pub(super) fn cut_pointer(&self, at: Option<(u16, u16)>) -> Option<Pointer> {
        let i = self.side.cut.or_else(|| self.cut_at(at?))?;
        Some(if self.side.splits.cuts.get(i)?.right {
            Pointer::EwResize
        } else {
            Pointer::NsResize
        })
    }

    /// The groups' commands. None for any other.
    pub(super) fn group_command(
        &mut self,
        replica: &Replica,
        command: Command,
    ) -> Option<Vec<Out>> {
        match command {
            Command::SplitSideRight | Command::SplitSideDown => {
                self.split_side(replica, command == Command::SplitSideRight);
            }
            Command::ZoomSplit => {
                if !self.side.splits.cuts.is_empty() {
                    self.side.splits.zoom = !self.side.splits.zoom;
                }
            }
            Command::Layout(i) if i < LAYOUTS => self.choose_layout(replica, i),
            Command::NextLayout | Command::PreviousLayout => {
                let step = if command == Command::NextLayout {
                    1
                } else {
                    LAYOUTS - 1
                };
                self.choose_layout(replica, (self.side.splits.layout + step) % LAYOUTS);
            }
            _ => return None,
        }
        self.lay_out();
        Some(Vec::new())
    }

    fn split_side(&mut self, replica: &Replica, right: bool) {
        let programs = &replica.shell.programs;
        let Some(id) = self.side.active.filter(|_| self.side.open) else {
            self.said = Some("Open a terminal or an agent to split its pane".into());
            return;
        };
        let g = self.side.focus_group();
        let keys = keys(programs);
        let mut splits = self.side.splits.now(&keys, Some(&key(id)));
        if splits.place(&key(id), g, Some(right), &keys) {
            self.side.splits = splits;
            self.side.focused = true;
        } else {
            self.said = Some("The pane has no room for another split".into());
        }
    }

    fn choose_layout(&mut self, replica: &Replica, i: usize) {
        let mut splits = Splits {
            layout: i,
            cuts: builtin_cuts(i),
            ..Default::default()
        };
        splits.deal(&keys(&replica.shell.programs));
        self.side.splits = splits;
        self.side.show_programs(&replica.shell.programs);
        self.sidebar_drawer = false;
        self.side.maximized = false;
        self.editor_maximized = false;
    }
}
