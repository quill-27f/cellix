//! A scratch draw can move the same buttons to a different edit or prompt.
//! Only accept a press where that choice actually stood on screen.
use crate::{look::Look, state::window::QUESTION_WAIT};
use cellix_render::{Grid, Rect, Style};
use cellix_wire::state::{Action, program::AcpPress};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Button {
    place: Rect,
    generation: u64,
    choice: Choice,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Choice {
    Edit { edit: u64, keep: bool },
    SendWithout(u64),
}

#[derive(Debug, Default)]
pub(in crate::state::window) struct Review {
    pending: Vec<(Button, usize, Vec<cellix_render::Cell>)>,
    drawn: Vec<Button>,
    visible: Vec<(Button, Instant)>,
}

impl Review {
    /// Whether it stands on the screen now.
    pub(in crate::state::window) fn up(&self) -> bool {
        !self.visible.is_empty()
    }

    pub(in crate::state::window) fn begin(&mut self) {
        self.pending.clear();
        self.drawn.clear();
    }

    pub(super) fn draw(
        &mut self,
        grid: &mut Grid,
        look: Look,
        row: Rect,
        generation: u64,
        edit: u64,
    ) {
        let Look { theme, measure } = look;
        let mut x = row.x;
        let mut buttons = Vec::new();
        for keep in [true, false] {
            let (label, bg, fg) = if keep {
                ("Keep", theme.button, theme.button_text)
            } else {
                (
                    "Discard",
                    theme.quiet_button(theme.sidebar.bg),
                    theme.text.fg,
                )
            };
            let cells = crate::measures::button_cells(label, measure);
            let width = cells.chars().count() as u16;
            if width > row.right().saturating_sub(x) {
                break;
            }
            grid.button(
                x,
                row.y,
                &cells,
                label,
                bg,
                Style {
                    fg,
                    bg: if measure.in_cells() {
                        bg
                    } else {
                        theme.sidebar.bg
                    },
                    ..theme.sidebar
                },
            );
            let place = Rect::new(x, row.y, width, 1);
            let button = Button {
                place,
                generation,
                choice: Choice::Edit { edit, keep },
            };
            buttons.push(button);
            x += width + 1;
        }
        // The text bounds of the neighbouring button can extend past its fill.
        // Check for overpainting only after the row is complete.
        let mark = grid.mark_paint();
        for button in buttons {
            self.pending.push((
                button,
                mark,
                super::cells(button.place, grid).cloned().collect(),
            ));
        }
    }

    pub(super) fn offer(&mut self, grid: &mut Grid, place: Rect, generation: u64, hold: u64) {
        let button = Button {
            place,
            generation,
            choice: Choice::SendWithout(hold),
        };
        self.pending.push((
            button,
            grid.mark_paint(),
            super::cells(place, grid).cloned().collect(),
        ));
    }

    pub(in crate::state::window) fn finish(&mut self, grid: &Grid, covered: bool) {
        for (button, mark, before) in self.pending.drain(..) {
            if !covered && !super::overpainted(button.place, grid, mark, &before) {
                self.drawn.push(button);
            }
        }
    }

    pub(in crate::state::window) fn presented(&mut self, now: Instant) {
        self.visible = self
            .drawn
            .iter()
            .map(|b| {
                let since = self
                    .visible
                    .iter()
                    .find(|(old, _)| old == b)
                    .map_or(now, |(_, at)| *at);
                (*b, since)
            })
            .collect();
    }

    pub(in crate::state::window) fn unseen(&mut self) {
        self.visible.clear();
    }

    pub(in crate::state::window) fn press(
        &self,
        x: u16,
        y: u16,
        now: Instant,
    ) -> Option<Result<Action, &'static str>> {
        let hit = self.drawn.iter().find(|b| b.place.contains(x, y));
        let seen = self.visible.iter().find(|(b, _)| b.place.contains(x, y));
        if hit.is_none() && seen.is_none() {
            return None;
        }
        if let Some((button, since)) = seen
            && Some(button) == hit
        {
            let elapsed = now.saturating_duration_since(*since);
            if elapsed >= QUESTION_WAIT {
                let ms = elapsed.as_millis().min(u128::from(u32::MAX)) as u32;
                return Some(Ok(Action::Acp {
                    generation: button.generation,
                    press: match button.choice {
                        Choice::Edit { edit, keep } => AcpPress::Review { edit, keep, ms },
                        Choice::SendWithout(hold) => AcpPress::SendWithout { hold, ms },
                    },
                }));
            }
        }
        Some(Err("Wait for the button to appear before choosing"))
    }
}
