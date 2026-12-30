//! The views of a state window. A text terminal uses a column beside
//! the tree. A window with pictures draws them above the sidebar.
use super::{Hit, Out, Replica, Window};
use crate::{look::Look, toolbar};
use cellix_input::Command;
use cellix_render::{Bounds, Grid, Icon, Measure, Rect, Style};
use cellix_wire::state::{OUTLINE_SINCE, PROJECT_SEARCH_SINCE, REVIEW_SINCE, TODOS_SINCE};

const STEP: u16 = 3;
const RAIL: u16 = 4;
// Use the existing window actions for changes and agents. The state
// client opens their review page and list from the keyboard too.
const VIEWS: [(Icon, Command); 7] = [
    (Icon::Files, Command::ToggleSidebar),
    (Icon::Search, Command::FindInProject),
    (Icon::Outline, Command::ShowOutline),
    (Icon::Git, Command::ShowSourceControl),
    (Icon::Layers, Command::ListAgents),
    (Icon::ListTodo, Command::ShowTodos),
    (Icon::Compass, Command::ShowCompass),
];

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
    pub(super) fn rail_width(&self) -> u16 {
        if self.views_above || self.compact() || self.size.1 < 5 {
            0
        } else {
            RAIL
        }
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
        let current = if self.compass.is_open() {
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
            let on = current == command;
            let fg = if on || hot {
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
            && (self.source.shown || self.outline.shown || self.todos.shown || self.project.shown)
        {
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
