//! Frame input handling and persistence for the shared to-do form.
use super::*;
pub(super) use cellix_components::todos::form::*;
use cellix_review::todos::Priority;

/// What removing a to-do came to.
pub(super) enum Removed {
    /// It went, by its number, with this many sub-tasks.
    Done {
        number: u64,
        children: usize,
    },
    /// It wasn't in the log any more: someone removed it meanwhile.
    Gone,
    Failed(String),
}

impl App {
    /// Opens the to-do at `at` of the list, its title and description in the dialog.
    pub(super) fn open_todo_form(&mut self, at: usize) {
        let Some(item) = self.todos.items.get(at) else {
            return;
        };
        let mut title = TextBox::new(&item.text);
        // Read from its start: its end is what a box scrolled to the caret would show, and
        // the start is what a long name is read from.
        title.set_caret(0);
        self.view.overlay = Overlay::TodoForm(TodoForm {
            id: Some(item.id.clone()),
            number: Some(item.number),
            parent: None,
            title,
            description: {
                // From the top, as the title is: a description is read from its start, and
                // the caret at its end showed only its last rows.
                let mut description = TextBox::new(&item.description);
                description.set_caret(0);
                description
            },
            opened_title: item.text.clone(),
            opened_description: item.description.clone(),
            priority: item.priority,
            opened_priority: item.priority,
            owner: item.owner.clone(),
            // A time before 2001 is one the log never really said, as a test's 1, 2, 3.
            created: Some(item.at).filter(|at| *at >= 1_000_000_000_000),
            comment: item.comment.clone(),
            field: 0,
            error: None,
            confirmed: [None, None],
            tool: 0,
            // Seen at its start, where it opens: the box follows the caret only once it moves.
            description_seen: (0, item.description.len()),
            ..TodoForm::default()
        });
    }

    /// Lists the to-dos to open one: the keyboard's way to a title and its owner the sidebar
    /// cuts short. Typing filters them by title or id, and Enter opens the dialog.
    pub(super) fn open_todo_list(&mut self) {
        use cellix_review::todos as store;
        if self.todos.items.is_empty() {
            self.say("There are no to-dos");
            return;
        }
        let items = self
            .todos
            .ordered()
            .into_iter()
            .filter_map(|at| self.todos.items.get(at))
            .map(|item| {
                let owner = if item.owner.is_empty() || item.owner == store::YOU {
                    "you".to_string()
                } else {
                    item.owner.clone()
                };
                let label = format!(
                    "{} · {}",
                    crate::todos::number_label(item.number),
                    item.text
                );
                Item::Todo(label, item.id.clone(), owner)
            })
            .collect();
        self.view.overlay = Overlay::Palette(Palette::asking(items, "Open a to-do"));
    }

    /// Opens the to-do `id` names in its dialog, as the palette's row for it does; one
    /// removed since the list was read says so.
    pub(super) fn open_todo_form_id(&mut self, id: &str) {
        match self.todos.items.iter().position(|item| item.id == id) {
            Some(at) => self.open_todo_form(at),
            None => self.say("That to-do was removed"),
        }
    }

    /// A comment made into a to-do: the dialog opens with the fix named from the comment's
    /// first words, the words it's on quoted, and the link back to the discussion kept.
    pub(super) fn make_todo_from_comment(&mut self, id: u32) {
        if let Some(thread) = self.threads.iter().find(|t| t.id == id) {
            self.view.overlay = Overlay::TodoForm(TodoForm::from_comment(thread));
        }
    }

    /// The author can choose a live owner, but creating a task never
    /// sends an agent a prompt. Giving it is a separate action.
    pub(super) fn state_todo_from_comment(
        &mut self,
        link: cellix_review::todos::CommentLink,
        title: &str,
        description: &str,
        priority: Priority,
        owner: Option<(u64, String)>,
    ) -> Result<(), String> {
        use cellix_review::todos as store;
        let title = title.trim();
        if title.is_empty() || title.contains(['\n', '\r']) {
            return Err("Name the to-do on one line".into());
        }
        if title.len() + description.len() > 1024 * 1024 {
            return Err("Use up to 1 MiB for the to-do".into());
        }
        let owner = if let Some((serial, name)) = owner {
            self.dock
                .sessions
                .iter()
                .enumerate()
                .find(|(i, s)| {
                    s.agent() && s.serial() == serial && self.dock.session_label(*i) == name
                })
                .ok_or("Choose the owner again. The agent tab changed")?;
            name
        } else {
            store::YOU.to_string()
        };
        self.add_todo_record(store::New {
            text: title,
            owner: &owner,
            source: store::YOU,
            parent: None,
            active: "",
            description: description.trim_end(),
            comment: Some(link),
            priority,
        })
        .map(|_| ())
    }

    fn add_todo_record(&mut self, record: cellix_review::todos::New<'_>) -> Result<String, String> {
        let root = self.workspace.root().to_path_buf();
        let id = cellix_review::todos::add_new(&root, record)
            .map_err(|e| format!("Could not save the to-do: {e}"))?;
        self.todos.reload(&root);
        Ok(id)
    }

    /// Opens the dialog for a new to-do, under `parent` when it's a child.
    pub(super) fn open_todo_form_new(&mut self, parent: Option<String>) {
        if let Some(parent) = &parent {
            self.todos.unfold(parent);
        }
        self.view.overlay = Overlay::TodoForm(TodoForm {
            parent,
            ..TodoForm::default()
        });
    }

    /// Who the Owner's box offers: you, and each agent's open tab by its name.
    fn owner_items(&self) -> Vec<MenuItem> {
        let mut items = vec![MenuItem::new(
            cellix_review::todos::YOU,
            MenuAction::TodoOwner(cellix_review::todos::YOU.to_string()),
        )];
        for (index, session) in self.dock.sessions.iter().enumerate() {
            if !session.agent() || session.exited || session.browser {
                continue;
            }
            let name = self.dock.session_label(index);
            let icon = session.icon();
            let colour = crate::dock::icon_colour(icon, &self.view.theme);
            items.push(MenuItem::new(name.clone(), MenuAction::TodoOwner(name)).icon(icon, colour));
        }
        items
    }

    /// What Give says in the foot and gives to with one press: the default, or Give alone
    /// where the foot is narrow.
    fn form_give(&self) -> (String, Option<(Icon, Rgb)>) {
        match self.give_default() {
            Some(default) => (default.label, default.icon),
            None => ("Give to…".to_string(), None),
        }
    }

    fn form_layout(&self) -> cellix_components::todos::form::Layout<'_> {
        cellix_components::todos::form::Layout {
            size: self.view.size,
            pointer: self.view.hover.map(|_| self.view.pointer),
            measure: &*self.view.measure,
            theme: &self.view.theme,
            give: None,
        }
    }

    fn form_with_agent(&self) -> cellix_components::todos::form::Layout<'_> {
        cellix_components::todos::form::Layout {
            give: Some(self.form_give()),
            ..self.form_layout()
        }
    }
    pub(super) fn todo_form_area(&self, form: &TodoForm) -> Rect {
        self.form_layout().todo_form_area(form)
    }
    pub(super) fn todo_form_button_row(&self, form: &TodoForm) -> u16 {
        self.form_layout().todo_form_button_row(form)
    }
    #[cfg(test)]
    pub(super) fn todo_form_priorities(&self, form: &TodoForm) -> Vec<(Rect, Priority)> {
        self.form_layout().todo_form_priorities(form)
    }
    pub(super) fn todo_form_description(&self, form: &TodoForm) -> Rect {
        self.form_layout().todo_form_description(form)
    }
    pub(super) fn todo_form_toolbar(&self, form: &TodoForm) -> Rect {
        self.form_layout().todo_form_toolbar(form)
    }
    pub(super) fn todo_form_text(&self, form: &TodoForm) -> Rect {
        self.form_layout().todo_form_text(form)
    }
    pub(super) fn todo_form_foot(&self, form: &TodoForm) -> Vec<FootButton> {
        self.form_with_agent().todo_form_foot(form)
    }
    pub(super) fn todo_form_lifts(&self) -> (f32, f32) {
        self.form_layout().todo_form_lifts()
    }
    pub(super) fn description_rows(
        &self,
        form: &TodoForm,
        box_rect: Rect,
        measure: &dyn Measure,
    ) -> (Vec<(usize, usize)>, usize, usize) {
        self.form_layout().description_rows(form, box_rect, measure)
    }
    pub(super) fn follow_todo_description(&self, form: &mut TodoForm) {
        self.form_layout().follow_todo_description(form)
    }
    pub(super) fn draw_todo_form(&self, grid: &mut Grid, form: &TodoForm) {
        self.form_with_agent().draw_todo_form(grid, form)
    }
    #[cfg(test)]
    pub(super) fn todo_form_priority_row(&self) -> u16 {
        self.form_layout().todo_form_priority_row()
    }
    #[cfg(test)]
    pub(super) fn todo_form_owner_row(&self) -> u16 {
        self.form_layout().todo_form_owner_row()
    }
    #[cfg(test)]
    pub(super) fn todo_form_question(&self, form: &TodoForm, room: f32) -> String {
        self.form_layout().todo_form_question(form, room)
    }
    /// A lifted dialog puts the first line of the description across a
    /// row boundary. Start the panel just below that line so it leaves
    /// descenders intact. Keep an upward-opening menu where it fits.
    fn show_todo_tool_menu(&mut self, at: (u16, u16), items: Vec<MenuItem>) {
        self.show_menu(at, items);
        let (lift, _) = self.todo_form_lifts();
        if lift > 0.0
            && let Overlay::Menu(menu) = &mut self.view.overlay
            && menu.top() == at.1
        {
            let screen = Rect::new(0, 0, self.view.size.0, self.view.size.1);
            menu.level(1.0 - lift, &*self.view.measure, screen);
        }
    }

    /// Uses a tool of the description's toolbar on the description, as the page's toolbar
    /// uses it on a page's source: a mark round the selection or the word at the caret, a
    /// list or a quote on its lines, a rule under its line; and the heading menu, the link's
    /// address, the table and formula pickers, the picture's and the diagram's menus and the
    /// bar's own More over the dialog, which comes back when they close, with what they wrote
    /// in. Comment and Track Changes are a page's review tools, and the bar hasn't them.
    pub(super) fn todo_form_tool(&mut self, mut form: TodoForm, tool: toolbar::Tool) {
        use toolbar::Tool;
        let row = self.todo_form_toolbar(&form);
        let placed = toolbar::layout(row, Bar::Description);
        // A tool in More drops its menu from More, as the page's does.
        let x = placed
            .iter()
            .find(|button| button.tool == tool)
            .or_else(|| placed.iter().find(|button| button.tool == Tool::More))
            .map_or(row.x, |button| button.x);
        let below = (x, row.y + 1);
        form.field = DESCRIPTION;
        match tool {
            Tool::Format(Format::Link) => {
                self.view.todo_under = Some(form);
                self.ask("Link address", PromptAction::Link);
            }
            Tool::Format(Format::Rule) => {
                form.description.insert_block("---", 3);
                self.view.overlay = Overlay::TodoForm(form);
            }
            Tool::Format(format) => {
                form.description.format(format);
                self.view.overlay = Overlay::TodoForm(form);
            }
            Tool::Styles => {
                let level =
                    |name, level| MenuItem::run(name, Command::Format(Format::Level(level)));
                let items = vec![
                    level("Text", 0),
                    level("Heading 1", 1),
                    level("Heading 2", 2),
                    level("Heading 3", 3),
                    MenuItem::run("Code Block", Command::Format(Format::CodeBlock)).after_rule(),
                ];
                self.view.todo_under = Some(form);
                // The first button is inset by a column. Align a cell
                // menu with the field so it covers the Priority label.
                let at = if self.view.measure.in_cells() {
                    (row.x, below.1)
                } else {
                    below
                };
                self.show_todo_tool_menu(at, items);
            }
            Tool::Table => {
                self.view.todo_under = Some(form);
                self.view.overlay =
                    Overlay::TablePicker(TablePicker::new(below, &*self.view.measure));
            }
            Tool::Math => {
                self.view.todo_under = Some(form);
                self.view.overlay = Overlay::Math(MathPanel::new(below, &*self.view.measure));
            }
            // A picture from the project, or a path typed: pasting one would need a document
            // folder to put its file in, which a to-do hasn't.
            Tool::Image => {
                let items = vec![
                    MenuItem::new("From This Project…", MenuAction::ChooseImage),
                    MenuItem::new("Type a Path…", MenuAction::TypeImagePath),
                ];
                self.view.todo_under = Some(form);
                self.show_todo_tool_menu(below, items);
            }
            Tool::Diagram => {
                let templates = cellix_doc::diagram::TEMPLATES.iter().enumerate();
                let items = templates
                    .map(|(index, (name, ..))| MenuItem::new(*name, MenuAction::Diagram(index)))
                    .collect();
                self.view.todo_under = Some(form);
                self.show_todo_tool_menu(below, items);
            }
            Tool::More => {
                let items = toolbar::overflow(row, Bar::Description)
                    .into_iter()
                    .map(|(name, tool)| MenuItem::new(name, MenuAction::Tool(tool)))
                    .collect();
                self.view.todo_under = Some(form);
                self.show_todo_tool_menu(below, items);
            }
            _ => self.view.overlay = Overlay::TodoForm(form),
        }
    }

    /// The dialog's Cancel and its Save (or Add), the primary at the pair's right as the
    /// app's pairs stand, as (cells, x) from its right edge.
    #[cfg(test)]
    pub(super) fn todo_form_buttons(&self, form: &TodoForm) -> Vec<(String, u16)> {
        self.todo_form_foot(form)
            .into_iter()
            .filter(|button| matches!(button.foot, Foot::Cancel | Foot::Save))
            .map(|button| (button.cells, button.x))
            .collect()
    }

    /// A press on one of the foot's buttons, or Enter on the one with the keyboard.
    fn todo_form_press(&mut self, mut form: TodoForm, foot: Foot) {
        match foot {
            Foot::Cancel => self.view.overlay = Overlay::None,
            Foot::Save => self.save_todo_form(form),
            Foot::Give => match self.give_default() {
                Some(default) => self.give_from_form(form, default.to),
                None => self.give_menu_from_form(form),
            },
            Foot::GiveMenu => self.give_menu_from_form(form),
            Foot::Delete => {
                // Read afresh, so the question counts the sub-tasks there are now; one an
                // agent removed meanwhile is said so, and nothing else is touched.
                let root = self.workspace.root().to_path_buf();
                let items = cellix_review::todos::list(&root);
                let id = form.id.clone().unwrap_or_default();
                if !items.iter().any(|item| item.id == id) {
                    self.view.overlay = Overlay::None;
                    self.todos.reload(&root);
                    self.say("That to-do was removed meanwhile; nothing was deleted");
                    return;
                }
                let children = items
                    .iter()
                    .filter(|item| item.parent.as_deref() == Some(id.as_str()))
                    .count();
                form.asking = Some(u16::try_from(children).unwrap_or(u16::MAX));
                form.field = FOOT;
                // Keep it, the safe answer, has the keyboard.
                form.button = 1;
                self.view.overlay = Overlay::TodoForm(form);
            }
            Foot::Keep => {
                form.asking = None;
                form.field = FOOT;
                form.button = 0;
                self.view.overlay = Overlay::TodoForm(form);
            }
            Foot::Remove => self.delete_todo_form(form),
        }
    }

    /// Saves what the dialog holds, then gives the to-do to `to`; what went wrong saving keeps
    /// the dialog open, saying so.
    pub(super) fn give_from_form(&mut self, form: TodoForm, to: crate::give::GiveTo) {
        if let Some(id) = self.store_todo_form(form) {
            self.give(crate::give::Giving::Todo(id), to);
        }
    }

    /// Give's ▾ in the foot: the menu of everyone else, under it, over the dialog, which comes
    /// back if nothing's picked.
    fn give_menu_from_form(&mut self, form: TodoForm) {
        let area = self.todo_form_area(&form);
        let y = area.y + self.todo_form_button_row(&form);
        let x = self
            .todo_form_foot(&form)
            .iter()
            .find(|b| b.foot == Foot::GiveMenu)
            .map_or(area.x, |b| b.x);
        let giving = crate::give::Giving::Todo(form.id.clone().unwrap_or_default());
        self.view.todo_under = Some(form);
        self.show_give_menu((x, y + 1), giving);
    }

    /// Removes the to-do the dialog is on, as the list's Remove does, and closes it.
    fn delete_todo_form(&mut self, mut form: TodoForm) {
        let id = form.id.clone().unwrap_or_default();
        match self.remove_todo(&id) {
            Removed::Done { number, children } => {
                self.view.overlay = Overlay::None;
                let number = crate::todos::number_label(number);
                if children == 0 {
                    self.say(format!("Deleted {number}"));
                } else {
                    self.say(format!("Deleted {number} and {}", its_sub_tasks(children)));
                }
            }
            Removed::Gone => {
                self.view.overlay = Overlay::None;
                self.say("That to-do was removed meanwhile; nothing was deleted");
            }
            Removed::Failed(e) => {
                form.asking = None;
                form.error = Some(format!("Could not delete the to-do: {e}"));
                self.view.overlay = Overlay::TodoForm(form);
            }
        }
    }

    /// Removes the to-do `id` names, and its sub-tasks with it, as the log's remove does: by
    /// its id, read afresh from the log, so a list changed under a menu or a dialog never
    /// takes another. The list's Remove and the dialog's Delete both come here.
    pub(super) fn remove_todo(&mut self, id: &str) -> Removed {
        use cellix_review::todos as store;
        let root = self.workspace.root().to_path_buf();
        let items = store::list(&root);
        let Some(item) = items.iter().find(|item| item.id == id) else {
            self.todos.reload(&root);
            return Removed::Gone;
        };
        let number = item.number;
        let children = items
            .iter()
            .filter(|item| item.parent.as_deref() == Some(id))
            .count();
        if let Err(e) = store::remove(&root, id) {
            return Removed::Failed(e.to_string());
        }
        self.todos.reload(&root);
        Removed::Done { number, children }
    }

    /// Writes what the dialog holds: a new to-do, or the words and the description of the one
    /// it edits. Nothing is written for what didn't change.
    fn save_todo_form(&mut self, form: TodoForm) {
        let new = form.id.is_none();
        if self.store_todo_form(form).is_some() {
            self.say(if new { "To-do added" } else { "To-do saved" });
        }
    }

    /// Writes what the dialog holds and closes it, giving the to-do's id; what went wrong
    /// keeps it open, saying so, and gives none.
    fn store_todo_form(&mut self, mut form: TodoForm) -> Option<String> {
        use cellix_review::todos as store;
        let title = form.title.text().trim().to_string();
        let description = form.description.text().trim_end().to_string();
        if title.is_empty() {
            form.error = Some("Name the to-do".to_string());
            self.view.overlay = Overlay::TodoForm(form);
            return None;
        }
        let root = self.workspace.root().to_path_buf();
        let owner = if form.owner.trim().is_empty() {
            store::YOU.to_string()
        } else {
            form.owner.trim().to_string()
        };
        let Some(id) = form.id.clone() else {
            // A new one, in a line of the log: a create that fails leaves nothing, so a
            // press again writes one and not two.
            let result = self.add_todo_record(store::New {
                text: &title,
                owner: &owner,
                source: store::YOU,
                parent: form.parent.as_deref(),
                active: "",
                description: &description,
                comment: form.comment.clone(),
                priority: form.priority,
            });
            return match result {
                Ok(id) => {
                    self.view.overlay = Overlay::None;
                    Some(id)
                }
                Err(e) => {
                    form.error = Some(e);
                    self.view.overlay = Overlay::TodoForm(form);
                    None
                }
            };
        };
        // What the log holds now, read afresh: an agent may have renamed or removed it since
        // the list was drawn. Removed, it says so and keeps these words to copy; changed on
        // a field the person also changed, it says so before overwriting.
        let items = store::list(&root);
        let Some(item) = items.iter().find(|item| item.id == id).cloned() else {
            form.error =
                Some("That to-do was removed meanwhile. Its words are kept here to copy.".into());
            self.view.overlay = Overlay::TodoForm(form);
            return None;
        };
        let edited_title = title != form.opened_title;
        let edited_description = description != form.opened_description;
        // A change made meanwhile on a field the person also changed, unless the person has
        // already been told of exactly this value and pressed Save to keep theirs over it.
        let title_changed = edited_title && item.text != form.opened_title && item.text != title;
        let description_changed = edited_description
            && item.description != form.opened_description
            && item.description != description;
        if title_changed && form.confirmed[0].as_deref() != Some(item.text.as_str()) {
            form.error = Some(format!(
                "Its title changed meanwhile to \u{201c}{}\u{201d}. Save again to keep yours.",
                item.text
            ));
            form.confirmed[0] = Some(item.text.clone());
            self.view.overlay = Overlay::TodoForm(form);
            return None;
        }
        if description_changed && form.confirmed[1].as_deref() != Some(item.description.as_str()) {
            form.error =
                Some("Its description changed meanwhile. Save again to keep yours.".to_string());
            form.confirmed[1] = Some(item.description.clone());
            self.view.overlay = Overlay::TodoForm(form);
            return None;
        }
        let mut result = Ok(());
        if edited_title {
            result = store::edit(&root, &id, &title);
        }
        if result.is_ok() && edited_description {
            result = store::describe(&root, &id, &description);
        }
        // Its priority, when the person picked another: one picked elsewhere meanwhile stays
        // unless this dialog changed it too, as its words do.
        if result.is_ok() && form.priority != form.opened_priority {
            result = store::prioritize(&root, &id, form.priority);
        }
        // Its owner, where it differs from the log's: the person picked another.
        let logged = if item.owner.trim().is_empty() {
            store::YOU
        } else {
            item.owner.trim()
        };
        if result.is_ok() && owner != logged {
            result = store::own(&root, &id, &owner);
        }
        if let Err(e) = result {
            form.error = Some(format!("Could not save the to-do: {e}"));
            self.view.overlay = Overlay::TodoForm(form);
            return None;
        }
        self.view.overlay = Overlay::None;
        self.todos.reload(&root);
        Some(id)
    }

    fn take_form_intent(&mut self, form: TodoForm, intent: Intent) {
        match intent {
            Intent::Stay => self.view.overlay = Overlay::TodoForm(form),
            Intent::Tool(tool) => self.todo_form_tool(form, tool),
            Intent::Press(foot) => self.todo_form_press(form, foot),
            Intent::Owner(at) => {
                let items = self.owner_items();
                self.view.todo_under = Some(form);
                self.show_menu(at, items);
            }
        }
    }

    pub(super) fn todo_form_key(&mut self, mut form: TodoForm, key: KeyEvent) {
        let intent = self
            .form_with_agent()
            .key(&mut form, key, self.workflow.keys.command(key));
        self.take_form_intent(form, intent);
    }

    pub(super) fn todo_form_click(&mut self, mut form: TodoForm, mouse: MouseEvent) {
        let intent = self.form_with_agent().click(&mut form, mouse.at());
        self.take_form_intent(form, intent);
    }

    /// The wheel over the description's box scrolls its rows as far as it moves a page, and
    /// leaves the caret where it is. True when the pointer was over the box.
    pub(super) fn todo_form_wheel(&mut self, mouse: MouseEvent) -> bool {
        let Overlay::TodoForm(form) = &self.view.overlay else {
            return false;
        };
        let (fine_x, fine_y) = mouse.at();
        let (lift, _) = self.todo_form_lifts();
        let (x, y) = (fine_x as u16, (fine_y + lift) as u16);
        if !self.todo_form_description(form).contains(x, y) {
            return false;
        }
        let text = self.todo_form_text(form);
        let (rows, _, top) = self.description_rows(form, text, &*self.view.measure);
        let most = rows.len().saturating_sub(DESCRIPTION_ROWS as usize);
        let down = match mouse.kind {
            MouseKind::ScrollUp => false,
            MouseKind::ScrollDown => true,
            _ => return false,
        };
        // A page's step: a line an event in a trackpad's flood, gathering speed while a
        // wheel keeps turning. A row a notch whatever the pace, it crawled where a page ran.
        // Never more than the box shows less a row, so a row of what was in view stays in
        // it: a page's fastest step, six, is more than the box's five rows.
        let step = self.wheel_step(down).min(DESCRIPTION_STEP);
        let top = if down {
            (top + step).min(most)
        } else {
            top.saturating_sub(step)
        };
        if let Overlay::TodoForm(form) = &mut self.view.overlay {
            form.description_top = top;
        }
        true
    }
}
