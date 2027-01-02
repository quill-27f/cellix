//! Find over a screen of this window that isn't a file: Review, an agent's task, or the list in
//! front of the side pane. What it holds is here already, so the window looks by itself, as the
//! frame route's does (`find_screen`).
use cellix_render::{Grid, Measure, Rect, Style};

use super::finding::{Finding, Stale};
use super::side::Panel;
use super::{Out, Over, Window};
use crate::find::Looked;
use crate::find_screen::{self, ROWS, Screen};
use crate::state::replica::Replica;

/// The window while Find reads one of its screens.
struct Looking<'a> {
    window: &'a mut Window,
    replica: &'a Replica,
    measure: &'a dyn Measure,
}

impl Looking<'_> {
    fn area(&self, looked: Looked, tall: bool) -> Option<Rect> {
        let area = match looked {
            Looked::Pane => return None,
            Looked::Review => Window::compass_area(&self.window.layout())?,
            Looked::Task => self.window.task_area()?,
        };
        Some(if tall {
            Rect::new(area.x, 0, area.w, ROWS)
        } else {
            area
        })
    }
}

impl Screen for Looking<'_> {
    fn size(&self) -> (u16, u16) {
        self.window.size
    }

    fn ground(&self) -> Style {
        self.window.theme.sidebar
    }

    fn parts(&self, looked: Looked, tall: bool, rows: &[usize]) -> Vec<(Rect, usize, usize)> {
        let window = &self.window;
        if looked == Looked::Pane {
            let list = window.look_list(self.replica, self.measure, tall, None);
            return list.into_iter().collect();
        }
        let Some(area) = self.area(looked, tall) else {
            return Vec::new();
        };
        match looked {
            Looked::Review => vec![window.review.view.scrolling(area)],
            _ => window.look_task(area, rows.last().copied().unwrap_or(0), self.measure),
        }
    }

    fn scroll(&mut self, looked: Looked, part: usize, top: usize) {
        match looked {
            Looked::Pane => self.window.scroll_list(top),
            Looked::Review => {
                self.window.review.view.scroll_to(top);
                self.window.review.let_go_of_anchor();
            }
            Looked::Task => {
                if let Some(area) = self.area(looked, false) {
                    self.window.scroll_task(area, part, top);
                }
            }
        }
    }

    fn draw(&self, grid: &mut Grid, looked: Looked, tall: bool) {
        grid.with_cells(self.measure.in_cells(), |grid| {
            if looked == Looked::Pane {
                (self.window).look_list(self.replica, self.measure, tall, Some(grid));
            } else if let Some(area) = self.area(looked, tall) {
                if looked == Looked::Review {
                    self.window
                        .review
                        .draw_cards(grid, area, &self.window.theme);
                } else {
                    self.window.draw_task_in(grid, area, self.measure);
                }
            }
        });
    }
}

impl Window {
    /// The list in front of the side pane, where it's one Find looks through.
    fn listing(&self) -> Option<Panel> {
        let lists = [
            Panel::Comments,
            Panel::Agents,
            Panel::Problems,
            Panel::Ports,
        ];
        let front = lists.into_iter().find(|panel| self.side.shows(*panel))?;
        self.layout().side.map(|_| front)
    }

    /// The screen Ctrl+F looks through in place of a file: the list the last press was on, or
    /// the page in front.
    pub(super) fn looks_at(&self) -> Option<Looked> {
        if self.side.focused && self.side.active.is_some() {
            return None;
        }
        let covered = matches!(
            self.over(),
            Some(Over::Settings | Over::Setup | Over::Compass)
        );
        if self.pressed_side && !covered && self.listing().is_some() {
            return Some(Looked::Pane);
        }
        match self.over()? {
            Over::Review => Some(Looked::Review),
            Over::Task => Some(Looked::Task),
            _ => None,
        }
    }

    /// Whether the screen Find looks through still shows.
    pub(super) fn still_shows(&self, looked: Looked) -> bool {
        match looked {
            Looked::Pane => self.listing().is_some(),
            Looked::Review => self.over() == Some(Over::Review),
            Looked::Task => self.over() == Some(Over::Task),
        }
    }

    /// The screen Find looks through, while it's one and not a file or a program.
    pub(super) fn looked(&self) -> Option<Looked> {
        let find = &self.finding.as_ref()?.find;
        find.listed.then_some(find.looked)
    }

    /// Ctrl+F over such a screen: the bar, with the keyboard.
    pub(super) fn find_on_screen(&mut self, replica: &Replica, looked: Looked) -> Vec<Out> {
        let mut out = Vec::new();
        if self.looked() != Some(looked) {
            out = self.close_find(replica);
            self.finding = Some(Finding::on_screen(looked));
        }
        if let Some(finding) = &mut self.finding {
            finding.focused = true;
            let end = finding.find.query.text().len();
            finding.find.query.select(0, end);
        }
        out
    }

    /// Where the bar stands over such a screen: over the pane it ends where its lists' words
    /// do, two columns in.
    pub(super) fn looked_bar(&self, looked: Looked) -> Option<Rect> {
        Some(match looked {
            Looked::Pane => {
                self.listing()?;
                crate::find::bar_area(self.layout().side?.screen(), 2, false)
            }
            _ => crate::find::bar_area(Self::compass_area(&self.layout())?, 1, false),
        })
    }

    /// Looks again where the words, the screen or the match asked for changed, before the
    /// screen is drawn.
    pub(super) fn look(&mut self, replica: &Replica, measure: &dyn Measure) {
        let Some(mut finding) = self.finding.take_if(|f| f.find.listed) else {
            return;
        };
        let looked = finding.find.looked;
        let now = (
            self.size,
            looked == Looked::Pane && self.layout().side.is_some(),
        );
        if finding.stale == Stale::No && finding.at != Some(now) {
            finding.stale = Stale::Again;
        }
        finding.at = Some(now);
        let stale = std::mem::replace(&mut finding.stale, Stale::No);
        if stale != Stale::No && self.still_shows(looked) {
            if looked == Looked::Review {
                self.reflow_review(replica);
            }
            let find = &mut finding.find;
            let mut screen = Looking {
                window: self,
                replica,
                measure,
            };
            if stale != Stale::Show {
                let on = find.current;
                find_screen::search(&mut screen, find);
                if stale == Stale::Again {
                    // It stays on the match it was on, and the screen where it was scrolled.
                    find.current = on.min(find.matches.len().saturating_sub(1));
                }
            }
            if stale != Stale::Again {
                find_screen::show(&mut screen, find);
            }
        }
        self.finding = Some(finding);
    }

    /// Marks what Find found on the screen just drawn.
    pub(super) fn mark_looked(
        &mut self,
        replica: &Replica,
        grid: &mut Grid,
        measure: &dyn Measure,
    ) {
        let Some(finding) = self.finding.take_if(|f| f.find.listed) else {
            return;
        };
        let screen = Looking {
            window: self,
            replica,
            measure,
        };
        let marks = find_screen::marks(&screen, grid, &finding.find);
        find_screen::mark(grid, &marks, (measure, &self.theme), |_| {});
        self.finding = Some(finding);
    }

    /// The list in front of the pane, and how far it's scrolled and can be; drawn too, in a
    /// `grid`. `tall` is all of it from its top.
    fn look_list(
        &self,
        replica: &Replica,
        measure: &dyn Measure,
        tall: bool,
        grid: Option<&mut Grid>,
    ) -> Option<(Rect, usize, usize)> {
        let front = self.listing()?;
        let mut area = self.layout().side?;
        if tall {
            (area.body.y, area.body.h) = (0, ROWS);
        }
        match front {
            Panel::Comments => self.look_comments(replica, area, measure, grid),
            Panel::Agents => self.look_agents(replica, area, measure, grid),
            Panel::Problems => self.look_problems(replica, area, measure, grid),
            Panel::Ports => self.look_ports(replica, area, measure, grid),
            Panel::Preview(_) => None,
        }
    }

    fn scroll_list(&mut self, top: usize) {
        match self.listing() {
            Some(Panel::Comments) => self.comments.scroll_to(top),
            Some(Panel::Agents) => self.agents.scroll_to(top),
            Some(Panel::Problems) => self.problem_list.scroll_to(top),
            Some(Panel::Ports) => self.ports.scroll_to(top),
            Some(Panel::Preview(_)) | None => {}
        }
    }
}
