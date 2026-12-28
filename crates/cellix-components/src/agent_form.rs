//! Add and edit a custom runner on the Settings page. The window owns
//! the draft and the workspace checks it on Save.

use crate::dialog::{self, popup};
use crate::field::TextBox;
use crate::measures::{self, BUTTON_GAP};
use crate::palette::Input;
use crate::theme::Theme;
use cellix_input::{Key, KeyEvent};
use cellix_render::{Bounds, Grid, Icon, Measure, Rect, Style, on_large_button};
use cellix_wire::settings::CustomAgent;

/// How wide the Add Agent dialog is, where the window has room: two columns of agents, each
/// with its ring, mark, name and program.
const AGENT_FORM_WIDTH: u16 = 66;
/// The narrowest dialog whose works-like list keeps two columns.
const AGENT_FORM_TWO_COLUMNS: u16 = 66;
/// The size of the dialog's labels and quiet words: small over its fields, as the board's.
const AGENT_FORM_LABEL: u8 = 82;

/// The Add Agent form, which also edits: a runner's name, its command, and the agent it
/// works like, picked among `AGENTS`. `editing` says which of `settings.agents` it edits.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentForm {
    pub name: TextBox,
    pub command: TextBox,
    /// Whether the keyboard is on the command's field rather than the name's.
    pub cycle: bool,
    pub like: usize,
    pub editing: Option<usize>,
    pub error: Option<String>,
    // The form stays at the same place until the window changes size.
    placed: std::cell::Cell<Option<(u16, u16, u16)>>,
}

pub enum Intent {
    Stay,
    Save,
    Cancel,
}

impl AgentForm {
    pub fn edit(index: usize, agent: &CustomAgent) -> Self {
        Self {
            name: TextBox::new(&agent.name),
            command: TextBox::new(&agent.command),
            like: crate::agents::likes()
                .position(|(_, program)| program == agent.like)
                .unwrap_or(0),
            editing: Some(index),
            ..Self::default()
        }
    }

    pub fn field_mut(&mut self) -> &mut TextBox {
        if self.cycle {
            &mut self.command
        } else {
            &mut self.name
        }
    }

    pub fn key(&mut self, key: KeyEvent) -> Intent {
        match key.key {
            Key::Esc => return Intent::Cancel,
            Key::Enter => return Intent::Save,
            Key::Tab => self.cycle = !self.cycle,
            _ => {
                self.field_mut().key(key);
            }
        }
        Intent::Stay
    }

    pub fn runner(&self) -> CustomAgent {
        CustomAgent {
            name: self.name.text().trim().into(),
            command: self.command.text().trim().into(),
            like: crate::agents::likes()
                .nth(self.like)
                .map_or_else(String::new, |(_, program)| program.to_string()),
        }
    }
}

pub struct Layout<'a> {
    pub size: (u16, u16),
    pub measure: &'a dyn Measure,
    pub theme: &'a Theme,
}

impl Layout<'_> {
    /// How wide the Add Agent dialog is: room for the agents it can work like in two
    /// columns, each with its mark, its name and its program, where the window has it.
    fn width(&self) -> u16 {
        // A cell of the window shows either side where it's narrow, so it reads as a dialog
        // over the page rather than a band across it.
        AGENT_FORM_WIDTH.min(self.size.0.saturating_sub(2))
    }

    /// The columns of the works-like list at a dialog `width` columns wide: two where both
    /// hold a name and its program apart, else one.
    fn columns(width: u16) -> u16 {
        if width >= AGENT_FORM_TWO_COLUMNS {
            2
        } else {
            1
        }
    }

    /// The Add Agent dialog's place on screen.
    fn area(&self, form: &AgentForm) -> Rect {
        let screen = Rect::new(0, 0, self.size.0, self.size.1);
        let width = self.width();
        let height = self.button_row(form) + dialog::foot(self.measure);
        let y = (screen.h / 4).min(screen.h.saturating_sub(height));
        let x = form
            .placed
            .get()
            .filter(|&(w, h, _)| (w, h) == self.size)
            .map_or((screen.w - width) / 2, |(_, _, x)| x);
        Rect::new(x, y, width, height)
    }

    /// Keep a background label whole beside the dialog. Try the nearest
    /// columns first. Drawing and clicking both use the place we found.
    fn place(&self, grid: &Grid, form: &AgentForm) {
        if form
            .placed
            .get()
            .is_some_and(|(w, h, _)| (w, h) == self.size)
        {
            return;
        }
        let area = self.area(form);
        let mut left = area.x;
        if !self.measure.in_cells() {
            let hurt = |x| {
                let layer = Bounds::inset(Rect { x, ..area }, 0.0, 0.0);
                grid.words_hurt(self.measure, layer, grid.paint.len())
            };
            let mut least = hurt(left);
            for step in 1..=8u16 {
                if least == 0 {
                    break;
                }
                for x in [area.x.saturating_sub(step), area.x + step] {
                    if x == 0 || x + area.w >= self.size.0 {
                        continue;
                    }
                    let n = hurt(x);
                    if n < least {
                        left = x;
                        least = n;
                    }
                }
            }
        }
        form.placed.set(Some((self.size.0, self.size.1, left)));
    }

    /// The dialog's buttons' row, from its top: a title, two labelled fields, the works-like
    /// list, a line saying what the choice gives, then the buttons, as a card's are, a row
    /// lower where what went wrong is said.
    fn button_row(&self, form: &AgentForm) -> u16 {
        let width = self.width();
        let error = u16::from(form.error.is_some());
        7 + self.segment_rows(width) + 1 + error + dialog::gap(self.measure)
    }

    /// How many rows the works-like list takes at a dialog `width` columns wide: one agent
    /// a row in each column.
    fn segment_rows(&self, width: u16) -> u16 {
        (crate::agents::likes().count() as u16).div_ceil(Self::columns(width))
    }

    /// How far the dialog's parts and its buttons are raised in their rows where a row has
    /// room: the works-like segments are the last control over its buttons, so the air round
    /// them is shared as a card's is.
    pub fn lifts(&self) -> (f32, f32) {
        measures::dialog_lifts(measures::DialogLast::Control, self.measure)
    }

    /// Where each of the two fields stands, as its line and the field itself, shown as a box
    /// like any other.
    fn field<'a>(&self, form: &'a AgentForm, which: u8) -> (Rect, Input<'a>) {
        let area = self.area(form);
        let y = area.y + 3 + 2 * u16::from(which);
        let line = Rect::new(area.x + 2, y, area.w.saturating_sub(4), 1);
        let (field, hint) = if which == 0 {
            (&form.name, "Name")
        } else {
            (&form.command, "Command")
        };
        let input = Input::of(field, hint, form.cycle == (which == 1), self.theme.popup);
        (line, input)
    }

    /// The works-like list: each of `AGENTS` on a row of its own, in reading order across
    /// the columns, every one as wide as its column.
    fn segments(&self, form: &AgentForm) -> Vec<(Rect, &'static str)> {
        let area = self.area(form);
        let left = area.x + 2;
        let room = area.w.saturating_sub(4);
        let columns = Self::columns(area.w);
        // Columns of one width; a cell left over goes to the gap between them, so the list
        // still ends where the fields do.
        let wide = (room + 1) / columns - 1;
        let gap = room - wide * columns;
        let gap = if columns > 1 { gap / (columns - 1) } else { 0 };
        crate::agents::likes()
            .enumerate()
            .map(|(index, (_, program))| {
                let (row, column) = (index as u16 / columns, index as u16 % columns);
                let x = left + column * (wide + gap);
                (Rect::new(x, area.y + 7 + row, wide, 1), program)
            })
            .collect()
    }

    /// The form's Cancel, then Add (or Save) at the end, as the To-do dialog's are: (cells,
    /// x) from the dialog's right edge.
    fn buttons(&self, form: &AgentForm) -> Vec<(String, u16)> {
        let area = self.area(form);
        let mut x = area.right().saturating_sub(2);
        let mut placed = Vec::new();
        let labels: [&str; 2] = [
            "Cancel",
            if form.editing.is_some() {
                "Save"
            } else {
                "Add"
            },
        ];
        for label in labels.into_iter().rev() {
            let cells = measures::button_cells(label, self.measure);
            x = x.saturating_sub(cells.chars().count() as u16);
            placed.push((cells, x));
            x = x.saturating_sub(BUTTON_GAP);
        }
        placed.reverse();
        placed
    }

    /// What a press in the Add Agent form does: puts the caret in a field, picks the
    /// works-like agent, or presses Add and Cancel.
    pub fn click(&self, form: &mut AgentForm, at: (f32, f32)) -> Intent {
        let (fine_x, fine_y) = at;
        let (lift, raise) = self.lifts();
        // What's painted is raised in its row where there's air, so the pointer is read
        // against where it would stand in the row the thing drawn there lives in.
        let (x, y) = (fine_x as u16, (fine_y + lift) as u16);
        let area = self.area(form);
        for which in 0..2u8 {
            let (line, input) = self.field(form, which);
            if line.contains(x, y) {
                let caret = crate::palette::input_press(line, &input, fine_x, self.measure);
                form.cycle = which == 1;
                form.field_mut().set_caret(caret);
                return Intent::Stay;
            }
        }
        for (rect, program) in self.segments(form) {
            if rect.contains(x, y) {
                form.like = crate::agents::likes()
                    .position(|(_, p)| p == program)
                    .unwrap_or(form.like);
                return Intent::Stay;
            }
        }
        let buttons = self.buttons(form);
        let buttons_y = area.y + self.button_row(form);
        for (index, (cells, bx)) in buttons.iter().enumerate() {
            let width = cells.chars().count() as u16;
            // Where it's painted, raised in its row: a press anywhere on the button answers.
            if on_large_button((*bx, buttons_y), width, (fine_x, fine_y + raise)) {
                return if index == 1 {
                    Intent::Save
                } else {
                    Intent::Cancel
                };
            }
        }
        Intent::Stay
    }

    /// Draws the Add Agent dialog: a title, the two fields, the works-like pick and the
    /// buttons.
    pub fn draw(
        &self,
        grid: &mut Grid,
        form: &AgentForm,
        found: bool,
        pointer: Option<(f32, f32)>,
    ) {
        let theme = self.theme;
        self.place(grid, form);
        let area = self.area(form);
        popup(grid, area, theme);
        let (lift, raise) = self.lifts();
        let words = grid.painted_so_far();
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
        let title = if form.editing.is_some() {
            "Edit Agent"
        } else {
            "Add Agent"
        };
        grid.label(left, area.y + 1, title, strong, right);
        // Each label small over its field, as the board draws them.
        let small = |grid: &mut Grid, y: u16, text: &str| {
            grid.label_at(f32::from(left), left, y, text, dim, right, AGENT_FORM_LABEL);
        };
        small(grid, area.y + 2, "Name");
        let (line, field) = self.field(form, 0);
        crate::palette::input(grid, line, &field, self.measure, theme);
        small(grid, area.y + 4, "Command");
        let (line, field) = self.field(form, 1);
        crate::palette::input(grid, line, &field, self.measure, theme);
        // Whether the command is found, said at the field's end where the words leave room:
        // a runner that isn't on the PATH is offered nowhere.
        let command = form.command.text().trim();
        let typed = usize::from(line.x) + 1 + command.chars().count();
        let tag = "on PATH";
        if found
            && line.y < grid.height()
            && line.right() <= grid.width()
            && typed + 2 + tag.chars().count() < usize::from(line.right())
        {
            // A status, in the green the Settings page's "found on the PATH" is, not a
            // suggestion to take.
            let end = line.right().saturating_sub(1);
            let status = Style {
                fg: theme.git_added,
                bg: grid.cell(end, line.y).style.bg,
                ..base
            };
            grid.label_right_at(f32::from(end), end, line.y, tag, status, AGENT_FORM_LABEL);
        }
        small(grid, area.y + 6, "Works like");
        let quiet = Style {
            fg: theme.popup_dim,
            ..base
        };
        for (rect, program) in self.segments(form) {
            let picked = crate::agents::likes().nth(form.like).map(|l| l.1) == Some(program);
            let name = crate::agents::display_name(program);
            // The radio marks identify every choice. Only the picked row
            // needs a wash, with the whole row for icons and descenders.
            if picked {
                grid.panel(Bounds::inset(rect, 0.0, 0.0), 12, Some(theme.pick), None);
            }
            let (ring, ring_colour) = if picked {
                (Icon::RadioOn, theme.accent)
            } else {
                (Icon::Radio, theme.popup_dim)
            };
            let ring_text = crate::toolbar::fallback(ring);
            grid.glyph(
                f32::from(rect.x) + 1.0,
                rect.y,
                ring,
                ring_colour,
                ring_text,
                base,
            );
            let (icon, colour) = crate::agents::mark(program, theme);
            let fallback = crate::toolbar::fallback(icon);
            grid.glyph(
                f32::from(rect.x) + 3.5,
                rect.y,
                icon,
                colour,
                fallback,
                base,
            );
            let end = rect.right().saturating_sub(1);
            // An ACP agent has no program of its own to name: its row says nothing there.
            let program = if program == crate::agents::ACP.1 {
                ""
            } else {
                program
            };
            let program_cells = program.chars().count() as u16;
            let words = Style {
                bold: picked,
                ..base
            };
            let name_end = end.saturating_sub(program_cells + 1);
            grid.label(rect.x + 6, rect.y, name, words, name_end);
            grid.label_right_at(
                f32::from(end),
                end,
                rect.y,
                program,
                // On the picked row's wash the quiet colour falls under 4.5 to 1: the words'.
                if picked {
                    Style {
                        fg: theme.text.fg,
                        ..base
                    }
                } else {
                    quiet
                },
                AGENT_FORM_LABEL,
            );
        }
        let below = area.y + 7 + self.segment_rows(area.w);
        grid.label_at(
            f32::from(left),
            left,
            below,
            if crate::agents::likes().nth(form.like).map(|l| l.1) == Some(crate::agents::ACP.1) {
                "Cellix speaks the Agent Client Protocol to it in its own tab."
            } else {
                "This agent sets its marks, hooks and how a session resumes."
            },
            dim,
            right,
            AGENT_FORM_LABEL,
        );
        if let Some(error) = &form.error {
            let style = Style {
                fg: theme.error,
                ..base
            };
            grid.label(left, below + 1, error, style, right);
        }
        grid.lift_since(words, lift);
        // The caret a field set goes up with its words.
        if let Some(own) = grid.caret.as_mut() {
            own.y -= cellix_render::units(lift);
        }
        let labels = if form.editing.is_some() {
            ["Cancel", "Save"]
        } else {
            ["Cancel", "Add"]
        };
        let buttons = grid.painted_so_far();
        let y = area.y + self.button_row(form);
        for (index, (cells, x)) in self.buttons(form).iter().enumerate() {
            let on = index == 1;
            let width = cells.chars().count() as u16;
            let hovered =
                pointer.is_some_and(|(px, py)| on_large_button((*x, y), width, (px, py + raise)));
            let quiet = theme.quiet_button(theme.popup);
            let fill = match (on, hovered) {
                (true, _) => theme.button,
                (false, true) => theme.quiet_button(quiet),
                (false, false) => quiet,
            };
            let style = Style {
                fg: if on { theme.button_text } else { theme.text.fg },
                bg: fill,
                ..base
            };
            grid.large_button(*x, y, cells, labels[index], fill, style);
        }
        grid.lift_since(buttons, raise);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_agent_form_clears_a_background_label_and_its_buttons_move_with_it() {
        let measure = cellix_render::FontMeasure::new(19, 56).with_type_row(36);
        let theme = Theme::default();
        let layout = Layout {
            size: (120, 40),
            measure: &measure,
            theme: &theme,
        };
        let mut form = AgentForm::default();
        let mut grid = Grid::new(120, 40, theme.text);
        grid.label(91, 16, "Remove", theme.text, 120);
        let before = layout.area(&form);
        let painted = grid.paint.len();
        let hurt =
            |grid: &Grid, area| grid.words_hurt(&measure, Bounds::inset(area, 0.0, 0.0), painted);
        assert!(hurt(&grid, before) > 0);
        layout.draw(&mut grid, &form, false, None);
        let after = layout.area(&form);
        assert_eq!(hurt(&grid, after), 0);
        let (_, x) = layout.buttons(&form).pop().unwrap();
        let y = after.y + layout.button_row(&form);
        let (_, raise) = layout.lifts();
        assert!(matches!(
            layout.click(&mut form, (f32::from(x) + 1.0, f32::from(y) + 0.5 - raise)),
            Intent::Save
        ));
    }
}
