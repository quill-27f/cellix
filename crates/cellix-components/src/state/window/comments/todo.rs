//! A linked task stays in this window until the server confirms the save.
//! An interrupted save is never replayed against a replacement discussion.
use super::*;
use crate::field::TextBox;
use crate::palette;
use crate::todos::form::{self, Foot, Intent, Layout, TodoForm};
use crate::toolbar::{self, Bar, Tool};
use cellix_input::{Command, Format};
use cellix_wire::review::todos::YOU;
use cellix_wire::state::{Outcome, Reply};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Linked {
    pub(in crate::state::window) form: TodoForm,
    pub(in crate::state::window) owner: Option<u64>,
    id: u32,
    revision: u64,
    pending: Option<u64>,
    stale: bool,
    prompt: Option<(Tool, TextBox)>,
}

impl Linked {
    pub(super) fn new(card: &cellix_wire::comments::Card) -> Self {
        Self {
            form: TodoForm::from_comment(&card.thread),
            owner: None,
            id: card.thread.id,
            revision: card.revision,
            pending: None,
            stale: false,
            prompt: None,
        }
    }

    pub(in crate::state::window) fn disconnected(mut self) -> Self {
        self.stale = true;
        self.form.error = Some(
            if self.pending.take().is_some() {
                "Connection lost. Check To-dos before adding this again."
            } else {
                "Reconnected. Copy your draft and reopen the comment."
            }
            .into(),
        );
        self
    }

    fn field(&mut self) -> Option<&mut TextBox> {
        if let Some((_, field)) = &mut self.prompt {
            return Some(field);
        }
        match self.form.field {
            form::TITLE => Some(&mut self.form.title),
            form::DESCRIPTION => Some(&mut self.form.description),
            _ => None,
        }
    }

    fn edit(&mut self, command: Command) -> Vec<Out> {
        let Some(field) = self.field() else {
            return Vec::new();
        };
        if matches!(command, Command::Cut | Command::Copy) {
            let Some(words) = field.selected().map(str::to_owned) else {
                return Vec::new();
            };
            if command == Command::Cut {
                field.delete_selection();
            }
            return vec![Out::Clipboard(words)];
        }
        field.run(command);
        Vec::new()
    }

    fn insert(&mut self, text: &str) {
        let multiline = self.prompt.is_none() && self.form.field == form::DESCRIPTION;
        if let Some(field) = self.field() {
            if multiline {
                field.insert(text)
            } else {
                field.insert(text.split(['\r', '\n']).next().unwrap_or_default())
            }
        }
    }

    fn prompt_input(
        &mut self,
        input: &Input,
        measure: &dyn Measure,
        screen: Rect,
        theme: &crate::theme::Theme,
    ) {
        let Some((tool, field)) = &mut self.prompt else {
            return;
        };
        match input {
            Input::Key { key: Key::Esc, .. } => self.prompt = None,
            Input::Key {
                key: Key::Enter, ..
            } => {
                let value = field.text().trim();
                if value.is_empty() {
                    return;
                }
                let description = &mut self.form.description;
                match tool {
                    Tool::Image => {
                        description.insert(&format!("![]({})", value.replace(' ', "%20")))
                    }
                    Tool::Math => description.insert_formula((value, value.len(), false)),
                    _ => description.make_link(value),
                }
                self.prompt = None;
            }
            Input::Key { key, mods, .. } => {
                field.line_key(cellix_wire::key_event(*key, *mods));
            }
            Input::Mouse {
                kind: MouseKind::Left,
                x,
                y,
                ..
            } => {
                let (_, line) = palette::prompt_area(screen);
                if line.contains(*x as u16, *y as u16) {
                    let shown = palette::Input::of(field, "", true, theme.popup);
                    let at = palette::input_press(line, &shown, *x, measure);
                    field.set_caret(at);
                }
            }
            _ => {}
        }
    }
}

impl Window {
    fn todo_layout<'a>(&'a self, measure: &'a dyn Measure) -> Layout<'a> {
        Layout {
            size: self.size,
            pointer: self.hover.map(|_| self.pointer),
            measure,
            theme: &self.theme,
            give: None,
        }
    }

    pub(in crate::state::window) fn draw_linked_todo(
        &self,
        grid: &mut Grid,
        measure: &dyn Measure,
    ) {
        let Some(todo) = &self.comments.todo else {
            return;
        };
        self.todo_layout(measure).draw_todo_form(grid, &todo.form);
        if let Some((tool, field)) = &todo.prompt {
            let theme = &self.theme;
            let name = match tool {
                Tool::Image => "Picture path",
                Tool::Math => "Formula",
                _ => "Link address",
            };
            let (area, line) = palette::prompt_area(self.palette_screen(measure));
            let parts = palette::prompt_bar(grid, area, theme);
            palette::prompt_label(grid, area, name, theme);
            let shown = palette::Input::of(field, "", true, theme.popup);
            palette::prompt_field(grid, line, &shown, parts, (measure, theme));
        }
    }

    pub(in crate::state::window) fn todo_reply(&mut self, reply: &Reply) {
        let Some(todo) = self
            .comments
            .todo
            .as_mut()
            .filter(|t| t.pending == Some(reply.serial))
        else {
            return;
        };
        if reply.outcome == Outcome::Done {
            self.comments.todo = None;
            self.said = Some("To-do added".into());
        } else {
            todo.pending = None;
            todo.form.error = Some(
                reply
                    .correction
                    .clone()
                    .unwrap_or_else(|| "Could not add the to-do".into()),
            );
        }
    }

    fn submit_todo(&mut self, replica: &Replica) -> Vec<Out> {
        let Some(todo) = self.comments.todo.as_mut() else {
            return Vec::new();
        };
        if todo.stale || todo.pending.is_some() {
            return Vec::new();
        }
        let Some(shown) = replica
            .comments
            .as_ref()
            .filter(|s| s.card(todo.id).is_some_and(|c| c.revision == todo.revision))
        else {
            todo.form.error = Some("Comment changed. Copy your draft and open it again.".into());
            return Vec::new();
        };
        let form = &mut todo.form;
        if form.title.text().trim().is_empty() {
            form.error = Some("Name the to-do".into());
            form.field = form::TITLE;
            return Vec::new();
        }
        let press = cellix_wire::comments::Press::MakeTodo {
            title: form.title.text().to_owned(),
            description: form.description.text().to_owned(),
            priority: form.priority,
            owner: todo.owner.map(|serial| (serial, form.owner.clone())),
        };
        let id = todo.id;
        let out = self.comment_action(replica, shown, id, press);
        if !out.is_empty()
            && let Some(todo) = self.comments.todo.as_mut()
        {
            todo.pending = Some(self.serial);
            todo.form.error = None;
            self.said = Some("Adding to-do…".into());
        }
        out
    }

    pub(in crate::state::window) fn todo_tool(&mut self, tool: Tool, measure: &dyn Measure) {
        let Some(mut todo) = self.comments.todo.take() else {
            return;
        };
        let row = self.todo_layout(measure).todo_form_toolbar(&todo.form);
        let placed = toolbar::layout(row, Bar::Description);
        let x = placed
            .iter()
            .find(|p| p.tool == tool)
            .or_else(|| placed.iter().find(|p| p.tool == Tool::More))
            .map_or(row.x, |p| p.x);
        let at = (x, row.y + 1);
        todo.form.field = form::DESCRIPTION;
        let field = &mut todo.form.description;
        match tool {
            Tool::Format(Format::Link) | Tool::Image | Tool::Math => {
                todo.prompt = Some((tool, TextBox::default()))
            }
            Tool::Format(Format::Rule) => field.insert_block("---", 3),
            Tool::Format(format) => field.format(format),
            Tool::Styles => {
                let mut items: Vec<_> = ["Text", "Heading 1", "Heading 2", "Heading 3"]
                    .into_iter()
                    .zip(0..)
                    .map(|(name, n)| {
                        Item::new(name, LinkPick::TodoTool(Tool::Format(Format::Level(n))))
                    })
                    .collect();
                items.push(
                    Item::new(
                        "Code Block",
                        LinkPick::TodoTool(Tool::Format(Format::CodeBlock)),
                    )
                    .after_rule(),
                );
                self.card_menu(at, items, measure);
            }
            Tool::More => {
                let items = toolbar::overflow(row, Bar::Description)
                    .into_iter()
                    .map(|(name, t)| Item::new(name, LinkPick::TodoTool(t)))
                    .collect();
                self.card_menu(at, items, measure);
            }
            Tool::Table => field.insert_block("|   |   |\n|---|---|\n|   |   |", 2),
            Tool::Diagram => field.insert_block("```mermaid\nflowchart LR\n    A --> B\n```", 28),
            _ => {}
        }
        self.todo_layout(measure)
            .follow_todo_description(&mut todo.form);
        self.comments.todo = Some(todo);
    }

    // Desktop menus dispatch commands directly, without a corresponding key event.
    pub(in crate::state::window) fn todo_command(
        &mut self,
        command: Command,
        measure: &dyn Measure,
    ) -> Vec<Out> {
        if self.menu.is_some() {
            return Vec::new();
        }
        let Some(mut todo) = self.comments.todo.take() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if todo.pending.is_none() {
            out = todo.edit(command);
            self.todo_layout(measure)
                .follow_todo_description(&mut todo.form);
        }
        self.comments.todo = Some(todo);
        out
    }

    pub(in crate::state::window) fn todo_input(
        &mut self,
        replica: &Replica,
        input: &Input,
        measure: &dyn Measure,
    ) -> Vec<Out> {
        if self.menu.is_some() {
            return self.menu_input(replica, input, measure).unwrap_or_default();
        }
        let Some(mut todo) = self.comments.todo.take() else {
            return Vec::new();
        };
        if todo.pending.is_some() {
            self.comments.todo = Some(todo);
            self.said = Some("Adding to-do…".into());
            return Vec::new();
        }
        let command = match input {
            Input::Key { key, mods, .. } => {
                self.bindings.command(cellix_wire::key_event(*key, *mods))
            }
            _ => None,
        };
        let layout = self.todo_layout(measure);
        let mut out = Vec::new();
        let intent = match input {
            Input::Text(text) => {
                todo.insert(text);
                Intent::Stay
            }
            Input::Key { .. } if matches!(command, Some(Command::Copy | Command::Cut)) => {
                if let Some(command) = command {
                    out = todo.edit(command);
                }
                Intent::Stay
            }
            _ if todo.prompt.is_some() => {
                todo.prompt_input(input, measure, self.palette_screen(measure), &self.theme);
                Intent::Stay
            }
            Input::Key { key, mods, repeat } => {
                if *repeat && matches!(key, Key::Esc | Key::Enter) {
                    Intent::Stay
                } else {
                    layout.key(&mut todo.form, cellix_wire::key_event(*key, *mods), command)
                }
            }
            Input::Mouse {
                kind: MouseKind::Left,
                x,
                y,
                ..
            } => layout.click(&mut todo.form, (*x, *y)),
            Input::Mouse {
                kind: kind @ (MouseKind::ScrollUp | MouseKind::ScrollDown),
                steps,
                x,
                y,
                ..
            } => {
                let area = layout.todo_form_description(&todo.form);
                if area.contains(*x as u16, *y as u16) {
                    let text = layout.todo_form_text(&todo.form);
                    let (rows, _, top) = layout.description_rows(&todo.form, text, measure);
                    let step = usize::from(*steps).clamp(1, form::DESCRIPTION_STEP);
                    let most = rows.len().saturating_sub(form::DESCRIPTION_ROWS as usize);
                    todo.form.description_top = if *kind == MouseKind::ScrollUp {
                        top.saturating_sub(step)
                    } else {
                        (top + step).min(most)
                    };
                }
                Intent::Stay
            }
            _ => Intent::Stay,
        };
        layout.follow_todo_description(&mut todo.form);
        self.comments.todo = Some(todo);
        match intent {
            Intent::Stay => {}
            Intent::Press(Foot::Save) => return self.submit_todo(replica),
            Intent::Press(Foot::Cancel) => self.comments.todo = None,
            Intent::Owner(at) => {
                let mut items = vec![Item::new(YOU, LinkPick::TodoOwner(None, YOU.into()))];
                items.extend(
                    replica
                        .shell
                        .programs
                        .iter()
                        .filter(|p| !p.shell && !p.browser && !p.exited)
                        .map(|p| {
                            Item::new(
                                p.label.clone(),
                                LinkPick::TodoOwner(Some(p.serial), p.label.clone()),
                            )
                        }),
                );
                self.card_menu(at, items, measure);
            }
            Intent::Tool(tool) => self.todo_tool(tool, measure),
            Intent::Press(_) => {}
        }
        out
    }
}
