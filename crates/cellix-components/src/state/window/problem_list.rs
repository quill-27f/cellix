//! This window's Problems tab, open from the count at the foot. The workspace sends the list
//! while it's open; a press names the problem as it was drawn.
use cellix_render::{Grid, Measure, Rect};
use cellix_wire::problems::{Press, SINCE};
use cellix_wire::state::{Action, SHELL};
use cellix_wire::{Input, Key, MouseKind};

use super::side::Panel;
use super::{Hit, Out, Replica, SideArea, Window};
use crate::problems::View;

#[derive(Debug, Default)]
pub(super) struct Part {
    top: usize,
}

impl Part {
    pub(super) fn scroll_to(&mut self, top: usize) {
        self.top = top;
    }
}

impl Window {
    /// Opens the list from its top, or closes it, as the count at the foot does.
    pub fn toggle_problems(&mut self, replica: &Replica) -> Vec<Out> {
        if replica.minor < SINCE {
            self.said = Some("Update the server to list problems here".into());
            return Vec::new();
        }
        if self.side.shows(Panel::Problems) {
            return self.close_problems(replica);
        }
        let subscribe = !self.side.has(Panel::Problems);
        self.problem_list = Part::default();
        self.show_panel(Panel::Problems);
        if subscribe {
            self.act_on(replica, SHELL, Action::Problems(Press::Watch(true)))
        } else {
            Vec::new()
        }
    }

    fn close_problems(&mut self, replica: &Replica) -> Vec<Out> {
        self.side.close(Panel::Problems, &replica.shell.programs);
        self.problem_list = Part::default();
        self.act_on(replica, SHELL, Action::Problems(Press::Watch(false)))
    }

    /// Where the list stands: a row under the pane's tabs, as the other lists start.
    fn problems_screen(area: SideArea) -> Rect {
        let air = u16::from(area.body.h > 1);
        let (body, screen) = (area.body, area.screen());
        Rect::new(body.x, body.y + air, screen.w, body.h - air)
    }

    fn problems_view<'a>(
        &self,
        replica: &'a Replica,
        area: SideArea,
        (measure, clear): (&dyn Measure, bool),
    ) -> Option<View<'a>> {
        let list = replica.shell.problem_list.as_deref()?;
        let screen = Self::problems_screen(area);
        Some(View {
            list,
            top: self
                .problem_list
                .top
                .min(crate::problems::last(list, screen.h)),
            screen,
            pane: area.panel(),
            edge: if measure.in_cells() || area.divider.w == 0 {
                0.0
            } else {
                0.5
            },
            hover: self.hover.filter(|_| clear),
        })
    }

    /// The list as Find reads it: its place, its scroll and how far it goes.
    pub(super) fn look_problems(
        &self,
        replica: &Replica,
        area: SideArea,
        measure: &dyn Measure,
        grid: Option<&mut Grid>,
    ) -> Option<(Rect, usize, usize)> {
        let view = self.problems_view(replica, area, (measure, false))?;
        let last = crate::problems::last(view.list, view.screen.h);
        if let Some(grid) = grid {
            view.draw(grid, &self.theme, measure);
        }
        Some((view.screen, view.top, last))
    }

    pub(super) fn draw_problems(
        &self,
        replica: &Replica,
        area: SideArea,
        grid: &mut Grid,
        (measure, clear): (&dyn Measure, bool),
    ) {
        let theme = &self.theme;
        let pane = area.panel();
        grid.fill(pane, theme.sidebar);
        match self.problems_view(replica, area, (measure, clear)) {
            Some(view) => view.draw(grid, theme, measure),
            None => {
                let (x, words) = (pane.x + 2, "Loading problems…");
                grid.label(x, pane.y, words, theme.sidebar, pane.right());
            }
        }
    }

    /// The whole message of the problem pointed at, over everything else.
    pub(super) fn problem_tip(&self, replica: &Replica, grid: &mut Grid, measure: &dyn Measure) {
        if self.side.shows(Panel::Problems)
            && let Some(area) = self.layout().side
            && let Some(view) = self.problems_view(replica, area, (measure, true))
        {
            view.draw_tip(grid, self.size, &self.theme, measure);
        }
    }

    pub(super) fn problems_points(&self, replica: &Replica, area: SideArea, y: u16) -> bool {
        (self.problems_view(replica, area, (&cellix_render::CellMeasure, true)))
            .is_some_and(|view| view.at(y).is_some())
    }

    pub(super) fn problems_input(
        &mut self,
        replica: &Replica,
        input: &Input,
        area: SideArea,
        measure: &dyn Measure,
    ) -> Option<Vec<Out>> {
        let last = |list| crate::problems::last(list, Self::problems_screen(area).h);
        let last = (replica.shell.problem_list.as_deref()).map_or(0, last);
        let scroll = |top: usize, down: bool, by: usize| match down {
            true => top.min(last).saturating_add(by).min(last),
            false => top.min(last).saturating_sub(by),
        };
        match input {
            Input::Mouse {
                kind, x, y, steps, ..
            } => {
                let (x, y) = (x.max(0.) as u16, y.max(0.) as u16);
                if matches!(kind, MouseKind::Left | MouseKind::Middle) {
                    match self.hit(x, y) {
                        Some(Hit::ProblemsClose) => return Some(self.close_problems(replica)),
                        Some(Hit::Problems) if *kind == MouseKind::Middle => {
                            return Some(self.close_problems(replica));
                        }
                        Some(Hit::Problems) => {
                            self.show_panel(Panel::Problems);
                            return Some(Vec::new());
                        }
                        _ => {}
                    }
                }
                if !self.side.shows(Panel::Problems) || !area.screen().contains(x, y) {
                    return None;
                }
                match kind {
                    MouseKind::Left => {
                        let view = self.problems_view(replica, area, (measure, true))?;
                        let Some((file, item)) = view.at(y) else {
                            return Some(Vec::new());
                        };
                        if view.ask_at(y, measure).is_some_and(|at| at.contains(x, y)) {
                            return Some(self.ask_about_problem(replica, file, item));
                        }
                        // The file gets the keyboard, as the problem's place does on frames.
                        self.side.focused = false;
                        let (file, item) = (file.to_owned(), item.clone());
                        let press = Press::Open { file, item };
                        return Some(self.act_on(replica, SHELL, Action::Problems(press)));
                    }
                    MouseKind::ScrollUp | MouseKind::ScrollDown => {
                        let by = 3 * usize::from((*steps).max(1));
                        let down = *kind == MouseKind::ScrollDown;
                        self.problem_list.top = scroll(self.problem_list.top, down, by);
                    }
                    _ => {}
                }
            }
            Input::Key { key, .. } if self.side.shows(Panel::Problems) && self.side.focused => {
                let page = area.body.h.saturating_sub(2) as usize;
                let (down, by) = match key {
                    Key::Esc => return Some(self.close_problems(replica)),
                    Key::Down | Key::Up => (*key == Key::Down, 1),
                    Key::PageDown | Key::PageUp => (*key == Key::PageDown, page),
                    _ => return Some(Vec::new()),
                };
                self.problem_list.top = scroll(self.problem_list.top, down, by);
            }
            _ => return None,
        }
        Some(Vec::new())
    }
}
