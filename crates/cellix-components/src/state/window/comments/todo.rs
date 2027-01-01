//! A linked task stays in this window until the server confirms the save.
//! An interrupted save is never replayed against a replacement discussion.
use super::*;
use crate::field::TextBox;
use crate::palette;
use crate::panels::{MathPanel, TablePicker};
use crate::todos::form::{self, Foot, Intent, Layout, TodoForm};
use crate::toolbar::{self, Bar, Tool};
use cellix_input::{Command, Format};
use cellix_wire::review::todos::YOU;
use cellix_wire::review::todos::{Edit, Target};
use cellix_wire::state::{Action, Outcome, Reply, SHELL, TODO_DIALOG_SINCE};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    Comment { id: u32, revision: u64 },
    Sidebar { serial: u64, loading: bool },
}

#[derive(Clone, Debug)]
pub(super) enum Picker {
    Table(TablePicker),
    Formula(MathPanel),
}

impl Picker {
    /// Match the menus below the lifted first description line, unless
    /// the picker already occupies the last available row.
    fn offset(&self, layout: &Layout<'_>) -> f32 {
        let area = match self {
            Self::Table(panel) => panel.area(),
            Self::Formula(panel) => panel.area(),
        };
        let (lift, _) = layout.todo_form_lifts();
        if lift > 0.0 && area.bottom() < layout.size.1 {
            1.0 - lift
        } else {
            0.0
        }
    }

    fn key(&mut self, key: cellix_input::Key) {
        match self {
            Self::Table(panel) => panel.key(key),
            Self::Formula(panel) => panel.key(key),
        }
    }

    fn choose(&self, form: &mut TodoForm, point: Option<(u16, f32)>) {
        match self {
            Self::Table(panel) => {
                let size = match point {
                    Some((x, y)) => panel.size_at(x, y),
                    None => Some(panel.size),
                };
                if let Some(size) = size {
                    form.insert_table(size);
                }
            }
            Self::Formula(panel) => {
                let index = match point {
                    Some((x, y)) => panel.symbol_at(x, y),
                    None => Some(panel.selected),
                };
                if let Some(index) = index {
                    form.insert_symbol(index);
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Linked {
    pub(in crate::state::window) form: TodoForm,
    pub(in crate::state::window) owner: Option<u64>,
    source: Source,
    pending: Option<u64>,
    asked: Option<u64>,
    stale: bool,
    prompt: Option<(Tool, TextBox)>,
}

impl Linked {
    fn sidebar_owner(&self) -> Option<(u64, String)> {
        let form = &self.form;
        if form.owner == form.opened_owner || form.id.is_none() && form.owner == YOU {
            None
        } else {
            Some((self.owner.unwrap_or(0), form.owner.clone()))
        }
    }

    pub(super) fn new(card: &cellix_wire::comments::Card) -> Self {
        Self {
            form: TodoForm::from_comment(&card.thread),
            owner: None,
            source: Source::Comment {
                id: card.thread.id,
                revision: card.revision,
            },
            pending: None,
            asked: None,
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
                match self.source {
                    Source::Sidebar { .. } => "Reconnected. Copy your draft and reopen the to-do.",
                    Source::Comment { .. } => {
                        "Reconnected. Copy your draft and reopen the comment."
                    }
                }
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
                    Tool::Image => self.form.insert_picture(value),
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
    pub fn todo_form(&self) -> Option<&TodoForm> {
        self.comments.todo.as_ref().map(|t| &t.form)
    }

    pub(in crate::state::window) fn begin_todo(
        &mut self,
        replica: &Replica,
        target: Target,
    ) -> Vec<Out> {
        if replica.minor < TODO_DIALOG_SINCE {
            self.said = Some("Update the server to edit to-dos".into());
            return Vec::new();
        }
        let parent = match &target {
            Target::Child { id, .. } => Some(id.clone()),
            _ => None,
        };
        let loading = matches!(target, Target::Existing { .. });
        let out = self.act_on(replica, SHELL, Action::EditTodo(Edit::Open(target)));
        self.comments.task_picker = None;
        self.comments.todo = Some(Box::new(Linked {
            form: TodoForm {
                parent,
                owner: YOU.into(),
                ..Default::default()
            },
            source: Source::Sidebar {
                serial: self.serial,
                loading,
            },
            owner: None,
            pending: None,
            asked: None,
            stale: false,
            prompt: None,
        }));
        out
    }

    pub(in crate::state::window) fn take_todo_dialog(&mut self, applied: &super::super::Applied) {
        if let Some((serial, note)) = applied
            .todo_given
            .as_ref()
            .filter(|(s, _)| self.todos.giving == Some(*s))
        {
            self.todos.giving = None;
            if self
                .comments
                .todo
                .as_ref()
                .is_some_and(|t| t.pending == Some(*serial))
            {
                self.comments.todo = None;
            }
            self.said = Some(note.clone());
            return;
        }
        let Some(todo) = self.comments.todo.as_mut() else {
            return;
        };
        let Source::Sidebar { serial, loading } = todo.source else {
            return;
        };
        if applied.snapshot && !todo.stale {
            self.comments.task_picker = None;
            if loading {
                self.comments.todo = None;
            } else {
                **todo = todo.clone().disconnected();
            }
            return;
        }
        if let Some((request, result)) = applied
            .todo_removal
            .as_ref()
            .filter(|(request, _)| todo.pending == Some(*request))
        {
            use cellix_wire::review::todos::Removal;
            todo.pending = None;
            match result {
                Removal::Ask(children) => {
                    todo.asked = Some(*request);
                    todo.form.asking = Some(*children);
                    todo.form.error = None;
                    todo.form.field = form::FOOT;
                    todo.form.button = 1;
                }
                Removal::Gone => {
                    self.comments.todo = None;
                    self.said =
                        Some("That to-do was removed meanwhile. Nothing was deleted.".into());
                }
                Removal::Deleted { number, children } => {
                    self.comments.todo = None;
                    let also = if *children == 0 {
                        String::new()
                    } else {
                        format!(" and {}", form::its_sub_tasks((*children).into()))
                    };
                    self.said = Some(format!(
                        "Deleted {}{also}",
                        crate::todos::number_label(*number)
                    ));
                }
            }
            return;
        }
        if !todo.stale
            && loading
            && let Some(dialog) = applied
                .todo_dialog
                .as_deref()
                .filter(|d| d.serial == serial)
            && let Some(task) = &dialog.detail
        {
            todo.form = TodoForm::from_task(task);
            todo.source = Source::Sidebar {
                serial,
                loading: false,
            };
        }
    }

    pub(in crate::state::window) fn deleting_todo(&self) -> Option<u64> {
        self.comments.todo.as_ref()?.asked
    }

    fn delete_todo(&mut self, replica: &Replica, foot: Foot) -> Vec<Out> {
        let Some(todo) = self.comments.todo.as_mut() else {
            return Vec::new();
        };
        let Source::Sidebar {
            serial,
            loading: false,
        } = todo.source
        else {
            return Vec::new();
        };
        if todo.stale || todo.pending.is_some() || todo.form.id.is_none() {
            return Vec::new();
        }
        let edit = match foot {
            Foot::Delete => Edit::AskDelete { serial },
            Foot::Keep => {
                todo.form.asking = None;
                todo.asked = None;
                todo.form.button = 0;
                todo.form.field = form::FOOT;
                return Vec::new();
            }
            Foot::Remove => {
                let Some(asked) = todo
                    .asked
                    .filter(|a| Some(*a) == self.todos.deletion_visible)
                else {
                    return Vec::new();
                };
                Edit::ConfirmDelete { serial, asked }
            }
            _ => return Vec::new(),
        };
        todo.pending = Some(self.serial + 1);
        self.act_on(replica, SHELL, Action::EditTodo(edit))
    }

    fn cancel_todo(&mut self, replica: &Replica) -> Vec<Out> {
        if let Some(todo) = self.comments.todo.take()
            && !todo.stale
            && let Source::Sidebar { serial, .. } = todo.source
        {
            return self.act_on(replica, SHELL, Action::EditTodo(Edit::Cancel { serial }));
        }
        Vec::new()
    }

    fn todo_layout<'a>(&'a self, measure: &'a dyn Measure) -> Layout<'a> {
        Layout {
            size: self.size,
            pointer: self.hover.map(|_| self.pointer),
            measure,
            theme: &self.theme,
            give: self.todos.form_give(),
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
        if matches!(todo.source, Source::Sidebar { loading: true, .. }) {
            return;
        }
        self.todo_layout(measure).draw_todo_form(grid, &todo.form);
        if self.menu.is_some()
            || self.comments.task_picker.is_some()
            || todo.prompt.is_some()
            || self.palette.choosing_picture()
        {
            grid.cursor = None;
            grid.caret = None;
            grid.cursor_blinks = false;
        }
        let mut popup = self.theme;
        if measure.in_cells() {
            popup.popup = popup.popup_ground(true);
        }
        if let Some(picker) = &self.comments.task_picker {
            let offset = picker.offset(&self.todo_layout(measure));
            let point = self.hover.map(|(x, _)| (x, self.pointer.1 - offset));
            let from = grid.painted_so_far();
            match picker {
                Picker::Table(p) => p.draw(grid, point, &popup),
                Picker::Formula(p) => p.draw(grid, point, &popup),
            }
            grid.lift_since(from, -offset);
        }
        if let Some((tool, field)) = &todo.prompt {
            let theme = &popup;
            let name = match tool {
                Tool::Image => "Picture path",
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
        if self.todos.giving == Some(reply.serial) {
            self.todos.giving = None;
        }
        if reply.outcome != Outcome::Done
            && let Some(todo) = self.comments.todo.as_mut()
            && matches!(todo.source,Source::Sidebar{serial,..} if serial==reply.serial)
        {
            if matches!(todo.source, Source::Sidebar { loading: true, .. }) {
                self.comments.todo = None;
            } else {
                todo.pending = None;
                todo.stale = true;
                todo.form.error = reply.correction.clone();
            }
            return;
        }
        let Some(todo) = self
            .comments
            .todo
            .as_mut()
            .filter(|t| t.pending == Some(reply.serial))
        else {
            return;
        };
        if reply.outcome == Outcome::Done {
            let added = todo.form.id.is_none();
            self.comments.todo = None;
            self.said = Some(if added { "To-do added" } else { "To-do saved" }.into());
        } else {
            todo.pending = None;
            if todo.asked.take().is_some() {
                todo.form.asking = None;
                todo.form.button = 0;
            }
            todo.form.error = Some(
                reply
                    .correction
                    .clone()
                    .unwrap_or_else(|| "Could not save the to-do".into()),
            );
        }
    }

    pub(in crate::state::window) fn todo_to_give(
        &mut self,
    ) -> Option<cellix_wire::review::todos::GiveFrom> {
        use cellix_wire::review::todos::{Fields, GiveFrom};
        let todo = self.comments.todo.as_mut()?;
        if todo.stale || todo.pending.is_some() || todo.form.asking.is_some() {
            return None;
        }
        let form = &mut todo.form;
        if form.title.text().trim().is_empty() {
            form.error = Some("Name the to-do".into());
            form.field = form::TITLE;
            return None;
        }
        let mut fields = Fields {
            title: form.title.text().to_owned(),
            description: form.description.text().to_owned(),
            priority: form.priority,
            owner: todo.owner.map(|serial| (serial, form.owner.clone())),
        };
        let from = match todo.source {
            Source::Sidebar {
                serial,
                loading: false,
            } => {
                fields.owner = todo.sidebar_owner();
                GiveFrom::Dialog { serial, fields }
            }
            Source::Comment { id, revision } => GiveFrom::Comment {
                id,
                revision,
                fields,
            },
            _ => return None,
        };
        todo.pending = Some(self.serial + 1);
        todo.form.error = None;
        Some(from)
    }

    fn submit_todo(&mut self, replica: &Replica) -> Vec<Out> {
        let Some(todo) = self.comments.todo.as_mut() else {
            return Vec::new();
        };
        if todo.stale || todo.pending.is_some() {
            return Vec::new();
        }
        let Source::Comment { id, revision } = todo.source else {
            let Source::Sidebar {
                serial,
                loading: false,
            } = todo.source
            else {
                return Vec::new();
            };
            let form = &mut todo.form;
            if form.title.text().trim().is_empty() {
                form.error = Some("Name the to-do".into());
                form.field = form::TITLE;
                return Vec::new();
            }
            let edit = Edit::Save {
                serial,
                title: form.title.text().to_owned(),
                description: form.description.text().to_owned(),
                priority: form.priority,
                owner: todo.sidebar_owner(),
            };
            todo.form.error = None;
            todo.pending = Some(self.serial + 1);
            return self.act_on(replica, SHELL, Action::EditTodo(edit));
        };
        let Some(shown) = replica
            .comments
            .as_ref()
            .filter(|s| s.card(id).is_some_and(|c| c.revision == revision))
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

    pub(in crate::state::window) fn todo_picture_path(&mut self) {
        if let Some(todo) = self.comments.todo.as_mut() {
            todo.prompt = Some((Tool::Image, TextBox::default()));
        }
    }

    pub(in crate::state::window) fn todo_picture(&mut self, name: &str, measure: &dyn Measure) {
        if let Some(mut todo) = self.comments.todo.take() {
            todo.form.insert_picture(name);
            self.todo_layout(measure)
                .follow_todo_description(&mut todo.form);
            self.comments.todo = Some(todo);
        }
    }

    pub(in crate::state::window) fn todo_diagram(&mut self, index: usize, measure: &dyn Measure) {
        if let Some(mut todo) = self.comments.todo.take() {
            todo.form.insert_diagram(index);
            self.todo_layout(measure)
                .follow_todo_description(&mut todo.form);
            self.comments.todo = Some(todo);
        }
    }

    // Match the frame dialog. Its lifted first line straddles a cell boundary.
    fn todo_tool_menu(
        &mut self,
        at: (u16, u16),
        items: Vec<Item<LinkPick>>,
        measure: &dyn Measure,
    ) {
        let screen = Rect::new(0, 0, self.size.0, self.size.1);
        let mut menu = Menu::new(at, items, measure, screen);
        let (lift, _) = self.todo_layout(measure).todo_form_lifts();
        if lift > 0.0 && menu.top() == at.1 {
            menu.level(1.0 - lift, measure, screen);
        }
        self.menu = Some(menu);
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
        let x = if tool == Tool::Styles && measure.in_cells() {
            row.x
        } else {
            x
        };
        let at = (x, row.y + 1);
        todo.form.field = form::DESCRIPTION;
        let field = &mut todo.form.description;
        match tool {
            Tool::Image => {
                self.todo_tool_menu(
                    at,
                    vec![
                        Item::new("From This Project…", LinkPick::TodoPicture),
                        Item::new("Type a Path…", LinkPick::TodoPicturePath),
                    ],
                    measure,
                );
            }
            Tool::Format(Format::Link) => todo.prompt = Some((tool, TextBox::default())),
            Tool::Format(Format::Rule) => field.insert_block("---", 3),
            Tool::Format(format) => todo.form.format_description(format),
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
                self.todo_tool_menu(at, items, measure);
            }
            Tool::More => {
                let items = toolbar::overflow(row, Bar::Description)
                    .into_iter()
                    .map(|(name, t)| Item::new(name, LinkPick::TodoTool(t)))
                    .collect();
                self.todo_tool_menu(at, items, measure);
            }
            Tool::Table => {
                let mut panel = TablePicker::new(at, measure);
                panel.fit(self.size);
                self.comments.task_picker = Some(Picker::Table(panel));
            }
            Tool::Math => {
                let pages = self.comments.markdown.unwrap_or(&crate::markdown::Plain);
                let mut panel = MathPanel::new(at, measure, pages);
                panel.fit(self.size);
                self.comments.task_picker = Some(Picker::Formula(panel));
            }
            Tool::Diagram => {
                let items = cellix_core::diagram::TEMPLATES
                    .iter()
                    .enumerate()
                    .map(|(index, (name, ..))| Item::new(*name, LinkPick::TodoDiagram(index)))
                    .collect();
                self.todo_tool_menu(at, items, measure);
            }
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
        if self.menu.is_some() || self.palette.choosing_picture() {
            return Vec::new();
        }
        let Some(mut todo) = self.comments.todo.take() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if todo.pending.is_none() && self.comments.task_picker.is_none() {
            out = todo.edit(command);
            self.todo_layout(measure)
                .follow_todo_description(&mut todo.form);
        }
        self.comments.todo = Some(todo);
        out
    }

    pub(in crate::state::window) fn todo_input(
        &mut self,
        replica: &mut Replica,
        input: &Input,
        measure: &dyn Measure,
    ) -> Vec<Out> {
        if self.menu.is_some() {
            return self.menu_input(replica, input, measure).unwrap_or_default();
        }
        let Some(mut todo) = self.comments.todo.take() else {
            return Vec::new();
        };
        if matches!(todo.source, Source::Sidebar { loading: true, .. }) {
            self.comments.todo = Some(todo);
            if matches!(input, Input::Key { key: Key::Esc, .. }) {
                return self.cancel_todo(replica);
            }
            self.said = Some("Opening to-do…".into());
            return Vec::new();
        }
        if todo.pending.is_some() {
            let message = match todo.source {
                Source::Comment { .. } => "Adding to-do…",
                Source::Sidebar { .. } => "Waiting for the server…",
            };
            self.comments.todo = Some(todo);
            self.said = Some(message.into());
            return Vec::new();
        }
        if let Some(mut picker) = self.comments.task_picker.take() {
            match input {
                Input::Key { key: Key::Esc, .. } => {}
                Input::Key {
                    key: Key::Enter,
                    repeat: false,
                    ..
                } => {
                    picker.choose(&mut todo.form, None);
                }
                Input::Mouse {
                    kind: MouseKind::Left,
                    x,
                    y,
                    ..
                } => {
                    let offset = picker.offset(&self.todo_layout(measure));
                    picker.choose(&mut todo.form, Some((*x as u16, *y - offset)));
                }
                _ => {
                    if let Input::Key { key, .. } = input {
                        picker.key(cellix_wire::key_event(*key, Default::default()).key);
                    }
                    self.comments.task_picker = Some(picker);
                }
            }
            self.todo_layout(measure)
                .follow_todo_description(&mut todo.form);
            self.comments.todo = Some(todo);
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
                    let step = self
                        .wheel
                        .batch(*kind == MouseKind::ScrollDown, self.wheel_at, *steps)
                        .min(form::DESCRIPTION_STEP);
                    let most = rows.len().saturating_sub(form::DESCRIPTION_ROWS as usize);
                    todo.form.description_top = if *kind == MouseKind::ScrollUp {
                        top.saturating_sub(step)
                    } else {
                        (top + step).min(most)
                    };
                }
                // A wheel keeps the caret in place, even off screen.
                self.comments.todo = Some(todo);
                return Vec::new();
            }
            _ => Intent::Stay,
        };
        layout.follow_todo_description(&mut todo.form);
        self.comments.todo = Some(todo);
        match intent {
            Intent::Stay => {}
            Intent::Press(foot @ (Foot::Keep | Foot::Remove | Foot::Delete)) => {
                return self.delete_todo(replica, foot);
            }
            Intent::Press(foot @ (Foot::Give | Foot::GiveMenu)) => {
                let Some(form) = self.todo_form() else {
                    return Vec::new();
                };
                let layout = self.todo_layout(measure);
                let area = layout.todo_form_area(form);
                let x = layout
                    .todo_form_foot(form)
                    .iter()
                    .find(|b| b.foot == Foot::GiveMenu)
                    .map_or(area.x, |b| b.x);
                let y = area.y + layout.todo_form_button_row(form) + 1;
                return self.choose_giver(replica, None, foot == Foot::GiveMenu, (x, y), measure);
            }
            Intent::Press(Foot::Save) => return self.submit_todo(replica),
            Intent::Press(Foot::Cancel) => return self.cancel_todo(replica),
            Intent::Owner { at, drop } => {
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
                let screen = Rect::new(0, 0, self.size.0, self.size.1);
                let mut menu = crate::menu::Menu::new(at, items, measure, screen);
                if menu.top() == at.1 {
                    menu.level(drop, measure, screen);
                }
                self.menu = Some(menu);
            }
            Intent::Tool(tool) => self.todo_tool(tool, measure),
        }
        out
    }
}
