//! The views of a state window. A text terminal uses a column beside
//! the tree. A window with pictures draws them above the sidebar.
use super::{Hit, Out, Replica, Window};
use crate::{look::Look, toolbar};
use cellix_input::Command;
use cellix_render::{Bounds, Grid, Icon, Measure, Rect, Style};
use cellix_wire::Input;
use cellix_wire::state::{Mark, OUTLINE_SINCE, PROJECT_SEARCH_SINCE, REVIEW_SINCE, TODOS_SINCE};

const STEP: u16 = 3;
const RAIL: u16 = 4;
// Use the existing window actions for changes and agents. The state
// client opens their review page and list from the keyboard too.
const VIEWS: [(Icon, Command); 7] = [
    (Icon::Files, Command::ToggleSidebar),
    (Icon::Search, Command::FindInProject),
    (Icon::Outline, Command::ShowOutline),
    (Icon::Git, Command::ShowSourceControl),
    // The robot, as frames mark agents: the layers there open Agent Context, not here yet.
    (Icon::Agents, Command::ListAgents),
    (Icon::ListTodo, Command::ShowTodos),
    (Icon::Compass, Command::ShowCompass),
];

// The last view control toggles the current sidebar, leaving its contents alone.
const SIDEBAR_BUTTON: usize = VIEWS.len();
const MENU_BUTTON: u16 = 3;

/// Whether an agent here asks the person something, or a plan waits for their review.
fn needs_you(replica: &Replica) -> bool {
    replica.shell.plan.is_some()
        || (replica.shell.programs.iter())
            .any(|p| matches!(p.mark, Some(Mark::NeedsYou | Mark::Question)))
}

fn available(replica: &Replica, command: Command) -> bool {
    match command {
        Command::FindInProject => replica.minor >= PROJECT_SEARCH_SINCE,
        Command::ShowOutline => replica.minor >= OUTLINE_SINCE,
        Command::ShowSourceControl => replica.minor >= REVIEW_SINCE,
        Command::ShowTodos => replica.minor >= TODOS_SINCE,
        Command::ShowCompass => replica.compass.is_some(),
        _ => true,
    }
}

impl Window {
    /// Paint and register the sidebar button. Return the room left for tabs.
    /// Where the views have room, Hide goes there. With the sidebar away,
    /// Show starts at the row's own left edge, after any rail.
    pub(super) fn draw_sidebar_button(&mut self, grid: &mut Grid, look: Look, row: Rect) -> Rect {
        if row.w <= MENU_BUTTON || row.h == 0 || !self.tree_on {
            return row;
        }
        let body = self.layout().tree;
        let (cell, remaining) = match body {
            Some(area) if area.y > 0 && area.w >= 2 + STEP * (VIEWS.len() as u16 + 1) => {
                (Rect::new(area.right() - 1 - STEP, 0, STEP, 1), row)
            }
            Some(area) if area.x > 0 && area.h > 2 * VIEWS.len() as u16 + 1 => {
                (Rect::new(0, 2 * VIEWS.len() as u16, area.x, 1), row)
            }
            _ => (
                Rect::new(row.x, row.y, MENU_BUTTON, 1),
                Rect::new(row.x + MENU_BUTTON, row.y, row.w - MENU_BUTTON, row.h),
            ),
        };
        let icon = if body.is_some() {
            Icon::HideSidebar
        } else {
            Icon::ShowSidebar
        };
        let theme = look.theme;
        let hot = self.hover.is_some_and(|(x, y)| cell.contains(x, y));
        let ground = if remaining == row {
            theme.activity
        } else {
            theme.tab
        };
        let color = if hot {
            let at = f32::from(cell.x) + (f32::from(cell.w) - 1.95) / 2.0;
            crate::measures::bar_chip(
                grid,
                (at, cell.y, 1.95),
                (crate::tabs::PILL_RADIUS, theme.row_hover),
                look.measure,
            );
            theme.text.fg
        } else {
            theme.activity.fg
        };
        toolbar::draw_icon(grid, (icon, cellix_render::GLYPH), cell, color, ground);
        self.hits.push((cell, Hit::View(SIDEBAR_BUTTON)));
        remaining
    }

    pub(super) fn sidebar_tip(&self, grid: &mut Grid, look: Look) {
        let Some((x, y)) = self.hover else { return };
        if self.hit(x, y) != Some(Hit::View(SIDEBAR_BUTTON)) || y + 3 >= grid.height() {
            return;
        }
        let text = if self.layout().tree.is_some() {
            "Hide Sidebar"
        } else {
            "Show Sidebar"
        };
        let font = cellix_render::Font {
            size: 92,
            ..Default::default()
        };
        let width = (look.measure.width(text, font).ceil() as u16) + 2;
        if width + 2 > grid.width() {
            return;
        }
        let left = x
            .saturating_sub(width / 2)
            .clamp(1, grid.width() - width - 1);
        let area = Rect::new(left, y + 2, width, 1);
        let cells = look.measure.in_cells();
        let style = Style {
            fg: look.theme.text.fg,
            bg: look.theme.popup_ground(cells),
            ..look.theme.bar
        };
        grid.clear_paint_in(area);
        if cells {
            grid.fill(area, style);
        } else {
            grid.panel(
                Bounds::cells(
                    f32::from(left),
                    f32::from(area.y) - 0.1,
                    f32::from(width),
                    1.2,
                ),
                22,
                Some(style.bg),
                Some(look.theme.popup_border),
            );
        }
        grid.label_at(
            f32::from(left) + 1.,
            left + 1,
            area.y,
            text,
            style,
            area.right() - 1,
            font.size,
        );
    }

    /// The pointer on the row of air under the views is on the heading, which is painted part
    /// way into it (`tree::raise_heading`), as on frames.
    pub(super) fn on_sidebar_heading(&self, input: &Input) -> Option<Input> {
        let Input::Mouse {
            kind,
            x,
            y,
            steps,
            mods,
        } = *input
        else {
            return None;
        };
        let area = self.layout().tree.filter(|area| area.y > 1)?;
        let across = f32::from(area.x)..f32::from(area.right());
        (y as u16 + 1 == area.y && y >= 1.0 && across.contains(&x)).then_some(Input::Mouse {
            kind,
            x,
            y: y + 1.0,
            steps,
            mods,
        })
    }

    pub(super) fn rail_width(&self) -> u16 {
        if self.views_above || self.compact() || self.size.1 < 5 {
            0
        } else {
            RAIL
        }
    }

    /// The views' columns where the sidebar is away: none where the side pane fits only
    /// without them.
    pub(super) fn rail_alone(&self, full: bool) -> u16 {
        let rail = self.rail_width();
        let fits = |left| self.side.area(self.size, left, false).is_some();
        if !self.tree_on || !full && fits(0) && !fits(rail) {
            0
        } else {
            rail
        }
    }

    /// Brings the sidebar out from behind what's maximized, for a command of its own. Some
    /// where that's all there is to do: what it asks for was there already, and going by
    /// what's shown it would be put away instead.
    pub(super) fn uncover_sidebar(&mut self, command: Command) -> Option<Vec<Out>> {
        if !self.editor_maximized && !self.side.maximized {
            return None;
        }
        let there = match command {
            Command::ToggleSidebar => true,
            Command::ShowSourceControl => self.source.shown,
            Command::ShowOutline => self.outline.shown,
            Command::ShowTodos => self.todos.shown,
            _ => return None,
        };
        let hidden = self.tree_hidden;
        self.editor_maximized = false;
        self.side.maximized = false;
        if command == Command::ToggleSidebar {
            self.tree_hidden = false;
            self.sidebar_drawer = self.compact();
        }
        self.lay_out();
        (there && (!hidden || command == Command::ToggleSidebar)).then(Vec::new)
    }

    /// The views have their own columns or rows, outside the panel.
    pub(super) fn sidebar_body(&self, width: u16, height: u16) -> Rect {
        if width < crate::tree::LEAST_WIDTH || height < 4 || self.compact() {
            return Rect::new(0, 0, width, height);
        }
        if self.views_above {
            Rect::new(0, 2, width, height - 2)
        } else if width >= crate::tree::LEAST_WIDTH + RAIL {
            Rect::new(RAIL, 0, width - RAIL, height)
        } else {
            Rect::new(0, 0, width, height)
        }
    }

    pub(super) fn draw_views(
        &mut self,
        grid: &mut Grid,
        look: Look,
        replica: &Replica,
        body: Rect,
    ) {
        let above = body.y > 0;
        if !above && body.x == 0 {
            return;
        }
        let theme = look.theme;
        let area = if above {
            Rect::new(0, 0, body.w, body.y)
        } else {
            Rect::new(0, 0, body.x, body.h)
        };
        grid.fill(area, theme.activity);
        if above {
            grid.hairline(Bounds::cells(0., 1., f32::from(area.w), 0.), theme.border);
        }
        let current = if self.compass.sidebar || self.compass.is_open() {
            Command::ShowCompass
        } else if self.source.shown {
            Command::ShowSourceControl
        } else if self.todos.shown {
            Command::ShowTodos
        } else if self.outline.shown {
            Command::ShowOutline
        } else if self.project.shown {
            Command::FindInProject
        } else {
            Command::ToggleSidebar
        };
        for (index, (icon, command)) in VIEWS.iter().copied().enumerate() {
            if !available(replica, command) {
                continue;
            }
            let n = index as u16;
            let cell = if above {
                Rect::new(1 + n * STEP, 0, STEP, 1)
            } else {
                Rect::new(0, n * 2, RAIL, 1)
            };
            if cell.bottom() > area.bottom() || cell.right() > area.right() {
                break;
            }
            let hot = self.hover.is_some_and(|(x, y)| cell.contains(x, y));
            let on = body.w > 0 && current == command;
            // The icon itself carries the alert, as on frames: no room is left for a dot.
            let fg = if command == Command::ListAgents && needs_you(replica) {
                theme.attention
            } else if on || hot {
                theme.text.fg
            } else {
                theme.activity.fg
            };
            let count = if command == Command::ShowSourceControl {
                usize::from(replica.shell.changed_files.min(99))
            } else if command == Command::ShowTodos {
                replica
                    .todos_doing
                    .map_or_else(|| self.todos.in_progress(), |n| n as usize)
                    .min(99)
            } else {
                0
            };
            self.hits.push((cell, Hit::View(index)));
            if above {
                let left = f32::from(cell.x);
                if hot {
                    grid.panel(
                        Bounds::cells(left + 0.25, 0.055, 2.5, 0.89),
                        crate::tabs::PILL_RADIUS,
                        Some(theme.row_hover),
                        None,
                    );
                }
                toolbar::draw_icon(grid, (icon, cellix_render::GLYPH), cell, fg, theme.activity);
                if on {
                    grid.panel(
                        Bounds::cells(left + 0.3, 0.94, 2.4, 0.06),
                        0,
                        Some(theme.accent),
                        None,
                    );
                }
                if count > 0
                    && (command == Command::ShowSourceControl || area.w >= crate::tree::WIDTH)
                {
                    let right = if command == Command::ShowSourceControl {
                        3.2
                    } else {
                        3.3
                    };
                    toolbar::badge(
                        grid,
                        look.measure,
                        (left + right, 0.02),
                        &count.to_string(),
                        (theme.activity.bg, theme.accent, theme.button_text),
                        f32::from(area.right()),
                    );
                }
            } else {
                let bg = if on {
                    theme.tint
                } else if hot {
                    theme.row_hover
                } else {
                    theme.activity.bg
                };
                let style = Style {
                    fg,
                    bg,
                    ..theme.activity
                };
                grid.fill(cell, style);
                grid.put_icon(1, cell.y, icon, (1, 1), style);
                if on {
                    grid.put_str(
                        0,
                        cell.y,
                        "▌",
                        Style {
                            fg: theme.accent,
                            ..style
                        },
                        1,
                    );
                }
                if count > 0 {
                    let label = if count > 9 {
                        "+".into()
                    } else {
                        count.to_string()
                    };
                    grid.put_str(2, cell.y, &label, style, RAIL);
                }
            }
        }
    }

    pub(super) fn press_view(
        &mut self,
        replica: &mut Replica,
        index: usize,
        measure: &dyn Measure,
    ) -> Vec<Out> {
        if index == SIDEBAR_BUTTON {
            return self
                .run_command(replica, Command::ToggleSidebar)
                .unwrap_or_default();
        }
        let command = VIEWS[index].1;
        if command == Command::ShowSourceControl && replica.minor < cellix_wire::source::SINCE {
            return self
                .command(replica, Command::OpenDiff, measure)
                .unwrap_or_default();
        }
        if !available(replica, command) {
            return Vec::new();
        }
        if command == Command::ToggleSidebar
            && (self.compass.sidebar
                || self.source.shown
                || self.outline.shown
                || self.todos.shown
                || self.project.shown)
        {
            self.compass.sidebar = false;
            self.source.shown = false;
            self.outline.shown = false;
            self.todos.shown = false;
            self.project.shown = false;
            self.project.panel.focus = None;
            self.project.target = None;
            self.side.focused = false;
            self.tree_hidden = false;
            return Vec::new();
        }
        self.command(replica, command, measure).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cellix_render::{CellMeasure, FontMeasure, Paint};
    use cellix_wire::MouseKind;

    fn outline(width: u16) -> Window {
        let mut window = Window::new((width, 40), 1);
        window.outline.shown = true;
        window.lay_out();
        window
    }

    #[test]
    fn a_state_sidebars_heading_has_air_under_the_views_and_takes_a_press_there() {
        let mut replica = Replica::default();
        let mut window = outline(150);
        let measure = FontMeasure::new(17, 37);
        let mut grid = Grid::new(150, 40, Style::default());
        // Laid out for this measure once drawn with it.
        window.draw(&replica, &mut grid, &measure);
        window.draw(&replica, &mut grid, &measure);
        let area = window.layout().tree.unwrap();
        assert_eq!(area.y, 2, "the views' row, and one of air");
        let top = grid.paint.iter().find_map(|p| match p {
            Paint::Text { text, y, .. } if text == "OUTLINE" => Some(*y),
            _ => None,
        });
        let raised = cellix_render::units(crate::tree::HEADING_RAISE);
        assert_eq!(top, Some(2 * cellix_render::UNIT - raised));
        assert!(grid.row_text(2).contains("OUTLINE"), "{}", grid.text());
        let mut hover = |x: f32, y: f32| {
            let input = Input::Mouse {
                kind: MouseKind::Move,
                x,
                y,
                steps: 1,
                mods: Default::default(),
            };
            window.input(&mut replica, &input, &measure);
            window.hover
        };
        assert_eq!(hover(3.5, 1.5), Some((3, 2)), "the air is the heading's");
        assert_eq!(hover(3.5, 0.5), Some((3, 0)), "the views' row is its own");
        let right = f32::from(area.right());
        assert_eq!(hover(right + 2.5, 1.5).map(|at| at.1), Some(1));
    }

    #[test]
    fn a_state_drawer_is_no_wider_than_the_tree_would_be() {
        for (width, wide) in [(80, crate::tree::LEAST_WIDTH), (150, crate::tree::WIDTH)] {
            let mut window = outline(width);
            let replica = Replica::default();
            let mut grid = Grid::new(width, 40, Style::default());
            window.draw(&replica, &mut grid, &CellMeasure);
            assert_eq!(window.layout().tree.unwrap().w, wide, "{width} columns");
        }
    }
}
