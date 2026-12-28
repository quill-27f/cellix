//! New Worktree. The branch draft and the selected agent belong to this window.
//! Only the workspace can validate the branch and make the checkout.

use crate::dialog::{self, popup};
use crate::field::TextBox;
use crate::measures::{self, BUTTON_GAP};
use crate::palette::{Input, input_press};
use crate::theme::Theme;
use cellix_input::{Command, Key, KeyEvent};
use cellix_render::{Font, Grid, Measure, Rect, Style, on_large_button};

/// The dialog's measures: its width in columns and its rows (an edge, the title, the box,
/// where it goes, which agent, the buttons, an edge). A row of air before the agents as well
/// left four pieces floating, the inner gaps as wide as the edges.
const WIDTH: u16 = 62;
/// The row of each part, from the dialog's top.
const TITLE_ROW: u16 = 1;
const FIELD_ROW: u16 = 2;
pub const NOTE_ROW: u16 = 3;
const AGENT_ROW: u16 = 4;
/// What the last choice of agent says: start nothing.
const NOTHING: &str = "Nothing";
const BUTTONS: [&str; 2] = ["Cancel", "Create"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Form {
    pub branch: TextBox,
    pub from: (String, String),
    /// Relative to the main checkout's parent, including the host's separator.
    pub prefix: String,
    pub agents: Vec<String>,
    pub picked: usize,
    pub error: Option<String>,
}

pub enum Intent {
    Stay,
    Cancel,
    Create,
}

pub fn slug(branch: &str) -> String {
    branch.trim().replace(['/', '\\'], "-")
}

impl Form {
    pub fn new(from: (String, String), prefix: String, agents: Vec<String>) -> Self {
        Self {
            branch: TextBox::default(),
            from,
            prefix,
            agents,
            picked: 0,
            error: None,
        }
    }

    pub fn place(&self) -> String {
        format!("{}{}", self.prefix, slug(&self.branch))
    }

    pub fn choices(&self) -> Vec<String> {
        let mut names = self.agents.clone();
        names.push(NOTHING.to_string());
        names
    }

    pub fn paste(&mut self, text: &str) {
        self.branch
            .insert(text.lines().next().unwrap_or_default().trim());
        self.error = None;
    }

    pub fn key(&mut self, key: KeyEvent, command: Option<Command>) -> Intent {
        let count = self.agents.len() + 1;
        match key.key {
            Key::Esc => return Intent::Cancel,
            Key::Enter => return Intent::Create,
            Key::Tab | Key::BackTab => {
                let step = if key.key == Key::Tab { 1 } else { count - 1 };
                self.picked = (self.picked + step) % count;
            }
            _ => {
                let was = self.branch.text().to_string();
                self.branch.key_as(key, command);
                if self.branch != was {
                    self.error = None;
                }
            }
        }
        Intent::Stay
    }
}

pub struct Layout<'a> {
    pub size: (u16, u16),
    pub measure: &'a dyn Measure,
    pub theme: &'a Theme,
}

impl Layout<'_> {
    pub fn area(&self) -> Rect {
        let screen = Rect::new(0, 0, self.size.0, self.size.1);
        // Leave a column of the editor either side of the rounded corners.
        let width = WIDTH.min(screen.w.saturating_sub(2));
        let height = self.button_row() + dialog::foot(self.measure);
        let y = (screen.h / 4).min(screen.h.saturating_sub(height));
        Rect::new(screen.x + (screen.w - width) / 2, y, width, height)
    }

    /// The buttons' row, from the dialog's top: the row after its last control, as a card's
    /// are, with a row between them only where a button all but fills its row
    /// (`App::card_gap`). The empty row there stood 62 px of nothing between the choice of
    /// agent and the buttons.
    fn button_row(&self) -> u16 {
        AGENT_ROW + 1 + dialog::gap(self.measure)
    }

    /// When the full row won't fit, show the selected name between two
    /// arrows. Every choice stays reachable by mouse and by Tab.
    pub fn segments(&self, form: &Form) -> Vec<(Rect, String, usize)> {
        if form.prefix.is_empty() {
            return Vec::new();
        }
        let area = self.area();
        let choices = form.choices();
        let count = choices.len();
        let width = choices
            .iter()
            .map(|name| measures::button_cells(name, self.measure).chars().count())
            .max()
            .unwrap_or(0);
        let y = area.y + AGENT_ROW;
        let right = area.right().saturating_sub(2);
        let room = area.w.saturating_sub(if area.w >= 38 { 18 } else { 4 });
        if width.saturating_mul(count) <= usize::from(room) {
            let start = right - (width * count) as u16;
            return choices
                .into_iter()
                .enumerate()
                .map(|(i, name)| {
                    (
                        Rect::new(start + (width * i) as u16, y, width as u16, 1),
                        name,
                        i,
                    )
                })
                .collect();
        }
        if room < 9 {
            return Vec::new();
        }
        let width = room.min(36);
        let x = right - width;
        let selected = form.picked;
        let label = measures::clip_middle_as(
            &choices[selected],
            f32::from(width - 8),
            Font::default(),
            self.measure,
        );
        vec![
            (
                Rect::new(x, y, 3, 1),
                "‹".into(),
                (selected + count - 1) % count,
            ),
            (Rect::new(x + 3, y, width - 6, 1), label, selected),
            (
                Rect::new(right - 3, y, 3, 1),
                "›".into(),
                (selected + 1) % count,
            ),
        ]
    }

    /// Cancel and Create, each as (cells, x), from the dialog's right edge.
    fn buttons(&self) -> Vec<(String, u16)> {
        let area = self.area();
        let mut x = area.right().saturating_sub(2);
        let mut placed = Vec::new();
        for label in BUTTONS.iter().rev() {
            let cells = measures::button_cells(label, self.measure);
            x = x.saturating_sub(cells.chars().count() as u16);
            placed.push((cells, x));
            x = x.saturating_sub(BUTTON_GAP);
        }
        placed.reverse();
        placed
    }

    /// How far its parts and its buttons are raised in their rows (`measures::dialog_lifts`):
    /// its last control is the choice of agent.
    pub fn lifts(&self) -> (f32, f32) {
        measures::dialog_lifts(measures::DialogLast::Control, self.measure)
    }

    pub fn click(&self, form: &mut Form, at: (f32, f32)) -> Intent {
        let area = self.area();
        let y = area.y + self.button_row();
        let width = |cells: &String| cells.chars().count() as u16;
        let buttons = self.buttons();
        // Each where it's painted, raised in its row.
        let (lift, raise) = self.lifts();
        let pressed = buttons
            .iter()
            .position(|(c, x)| on_large_button((*x, y), width(c), (at.0, at.1 + raise)));
        let fine = at;
        let at = (at.0 as u16, (at.1 + lift) as u16);
        let segment = self
            .segments(form)
            .iter()
            .find(|(rect, _, _)| rect.contains(at.0, at.1))
            .map(|(_, _, i)| *i);
        // A press in the box puts the caret at the letter pressed.
        let (line, field) = self.field(form);
        if line.contains(at.0, at.1) {
            let at = input_press(line, &field, fine.0, self.measure);
            form.branch.set_caret(at);
        }

        match (pressed, segment) {
            (Some(0), _) => Intent::Cancel,
            (Some(_), _) => Intent::Create,
            (None, Some(index)) => {
                form.picked = index;
                Intent::Stay
            }
            (None, None) if area.contains(at.0, at.1) => Intent::Stay,
            _ => Intent::Cancel,
        }
    }

    /// The branch's box: its line, on the dialog's text edges, and what it shows.
    pub fn field<'a>(&self, form: &'a Form) -> (Rect, Input<'a>) {
        let area = self.area();
        let (left, right) = (area.x + 2, area.right().saturating_sub(2));
        let line = Rect::new(left, area.y + FIELD_ROW, right.saturating_sub(left), 1);
        let field = Input::of(&form.branch, "Branch name", true, self.theme.popup);
        (line, field)
    }

    pub fn draw(
        &self,
        grid: &mut Grid,
        form: &Form,
        pointer: Option<(f32, f32)>,
        can_create: bool,
    ) {
        let theme = self.theme;
        let area = self.area();
        popup(grid, area, theme);
        let (lift, raise) = self.lifts();
        let words = grid.painted_so_far();
        let caret = grid.caret;
        let base = Style {
            fg: theme.text.fg,
            bg: theme.popup,
            ..theme.bar
        };
        let strong = Style {
            bold: true,
            fg: theme.heading,
            ..base
        };
        let dim = Style {
            fg: theme.popup_dim,
            ..base
        };
        let (left, right) = (area.x + 2, area.right().saturating_sub(2));
        let title = "New Worktree";
        let end = grid.label(left, area.y + TITLE_ROW, title, strong, right);
        let (branch, commit) = &form.from;
        let from = if form.prefix.is_empty() {
            "Reading checkout…".into()
        } else if commit.is_empty() {
            format!("from {branch}")
        } else {
            format!("from {branch} at {commit}")
        };
        // A column after the title as it's painted, and after its cells where it isn't.
        let bold = Font {
            bold: true,
            ..Font::default()
        };
        let after = f32::from(left) + self.measure.width(title, bold) + 1.0;
        grid.label_at(after, end + 1, area.y + TITLE_ROW, &from, dim, right, 90);
        let (line, field) = self.field(form);
        crate::palette::input(grid, line, &field, self.measure, theme);
        let room = f32::from(right.saturating_sub(left));
        let note_font = Font {
            size: 90,
            ..Font::default()
        };
        let note = match &form.error {
            None if form.prefix.is_empty() => ("Checking which agents are available…".into(), dim),
            Some(error) => (
                error.clone(),
                Style {
                    fg: theme.error,
                    ..base
                },
            ),
            None if form.branch.trim().is_empty() => (
                "A new branch from here, in a folder beside the project".to_string(),
                dim,
            ),
            None => {
                let place = form.place();
                let full = format!("Beside the project, in {place}");
                if self.measure.width(&full, note_font) > room {
                    (format!("..{}{place}", std::path::MAIN_SEPARATOR), dim)
                } else {
                    (full, dim)
                }
            }
        };
        let preview = measures::clip_middle_as(&note.0, room, note_font, self.measure);
        grid.label_at(
            left as f32,
            left,
            area.y + NOTE_ROW,
            &preview,
            note.1,
            right,
            90,
        );
        if area.w >= 38 && !form.prefix.is_empty() {
            grid.label(left, area.y + AGENT_ROW, "Start in it", base, right);
        }
        let segments: Vec<(Rect, String, bool)> = self
            .segments(form)
            .into_iter()
            .map(|(rect, name, index)| (rect, name, index == form.picked))
            .collect();
        // The pointer as it stands on what's raised.
        let hover = pointer.map(|(px, py)| (px as u16, (py + lift) as u16));
        let pointed = (hover, theme.popup, self.measure.in_cells());
        crate::settings_page::draw_segments(grid, &segments, pointed, theme);
        grid.lift_since(words, lift);
        // The field's caret, which it set, goes up with its words.
        if let Some(own) = grid.caret.as_mut().filter(|own| Some(**own) != caret) {
            own.y -= cellix_render::units(lift);
        }
        let buttons = grid.painted_so_far();
        let y = area.y + self.button_row();
        for (i, (cells, x)) in self.buttons().iter().enumerate() {
            let primary = i == 1;
            if primary && !can_create {
                continue;
            }
            let width = cells.chars().count() as u16;
            let hovered =
                pointer.is_some_and(|(px, py)| on_large_button((*x, y), width, (px, py + raise)));
            let fill = if primary {
                theme.button
            } else {
                theme.secondary(theme.popup, hovered)
            };
            let style = Style {
                fg: if primary {
                    theme.button_text
                } else {
                    theme.text.fg
                },
                bg: fill,
                ..base
            };
            grid.large_button(*x, y, cells, BUTTONS[i], fill, style);
        }
        grid.lift_since(buttons, raise);
    }
}
