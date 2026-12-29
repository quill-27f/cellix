//! The To-dos view: what is left in the workspace, in progress first, then to do, then what's
//! done. It reads the same `.cellix/todos.jsonl` the hooks and `cellix todo` write, so the
//! list is shared with every agent in the folder.
//!
//! Marks are one column of a 16 px box where there are pictures, and a glyph on cells: an
//! empty box, a half box for a parent some of whose children are done, a tick, and the
//! shared spinner for what's under way. A parent's box groups its children; a child stands
//! two columns in under an elbow, as the Agents list draws one. A parent's fold mark stands
//! at the row's end before its progress, so every row starts on the title's column.

use std::ops::{Deref, DerefMut};
use std::path::Path;
use std::time::SystemTime;

use cellix_review::todos as store;

pub use cellix_components::todos::*;

/// The To-dos panel and what it last read of the log: the drawing is `View`'s, in
/// cellix-components; reading the log is the app's.
#[derive(Default)]
pub struct Todos {
    view: View,
    generation: u64,
    /// When and how big the log was when it was last read, to know when to read it again.
    seen: Option<(SystemTime, u64)>,
    /// How many bytes of the log the items have read: the log only grows, a line an append,
    /// so a reload reads what came since rather than the whole of a long history.
    read: u64,
    event_count: usize,
    /// The number the next to-do the log gains gets, as the whole read would give it.
    next: u64,
}

impl Deref for Todos {
    type Target = View;
    fn deref(&self) -> &View {
        &self.view
    }
}

impl DerefMut for Todos {
    fn deref_mut(&mut self) -> &mut View {
        &mut self.view
    }
}

/// One count per link, independent of the window's subscription to the list.
#[derive(Debug, Default)]
pub(crate) struct Badge {
    seen: Option<u64>,
    count: u32,
}

impl Badge {
    pub fn read(&mut self, todos: &Todos) -> u32 {
        if self.seen != Some(todos.generation) {
            self.seen = Some(todos.generation);
            self.count = todos.in_progress() as u32;
        }
        self.count
    }

    pub fn changed(&mut self, todos: &Todos) -> Option<u32> {
        let before = self.count;
        let now = self.read(todos);
        (before != now).then_some(now)
    }
}

impl Todos {
    /// Reads the log afresh, as opening the view does.
    pub fn show(&mut self, root: &Path) {
        self.top = 0;
        self.reload(root);
    }

    /// Reads the log again, keeping the place in it, as after a press the app itself wrote.
    pub fn reload(&mut self, root: &Path) {
        self.generation += 1;
        self.seen = store::changed(root);
        match store::load_from(root, 0) {
            Some((events, read)) => {
                self.event_count = events.len();
                (self.view.items, self.next) = store::replay(&events);
                self.read = read;
            }
            None => {
                self.items.clear();
                self.read = 0;
                self.event_count = 0;
                self.next = 1;
            }
        }
        self.keep_numbers(root);
    }

    /// Writes back the numbers a log from before them was given as it was read, once: its
    /// next read finds them kept. A log that can't be written keeps them as it reads them.
    fn keep_numbers(&mut self, root: &Path) {
        if self.items.iter().all(|item| item.kept) {
            return;
        }
        if store::keep_numbers(root, &self.items).unwrap_or(false) {
            for item in &mut self.items {
                item.kept = true;
            }
        }
    }

    /// Reads the log again if it changed since it was last read, and says whether it did. The
    /// workspace's log is stat'd each tick even while the view is closed, since the views'
    /// row carries how many items are under way.
    pub fn poll(&mut self, root: &Path) -> bool {
        let seen = store::changed(root);
        if seen == self.seen {
            return false;
        }
        self.seen = seen;
        // The log only grows, a line an append, so a longer one is read from what was read:
        // reading its whole history for one agent edit is what made a long one's frames slow.
        // One gone, or no longer than what was read, was rewritten, and is read whole; so is
        // one nothing was read of yet, which gives the numbers their start.
        if self.read > 0
            && seen.is_some_and(|(_, len)| len > self.read)
            && let Some((events, read)) = store::load_from(root, self.read)
        {
            self.generation += 1;
            store::apply_to_at(
                &mut self.view.items,
                &mut self.next,
                &events,
                self.event_count,
            );
            self.event_count += events.len();
            self.read = read;
            // A Cellix from before numbers may have added one meanwhile.
            self.keep_numbers(root);
            return true;
        }
        self.reload(root);
        true
    }
}

use cellix_wire::review::todos::{Fields, Patch, Press, Row};
use cellix_wire::state::Change;

/// Only an open sidebar or picker follows the log. A quiet tick compares one number.
#[derive(Default, Debug)]
pub(crate) struct Subscription {
    open: bool,
    generation: Option<u64>,
    sent: Vec<Row>,
    details: std::collections::HashMap<String, u64>,
    dialog: Option<(u64, form::TodoForm)>,
    deletion: Option<(u64, Vec<store::Item>)>,
}

/// Changing a description can change what Give sends even when none
/// of the text in the sidebar has moved. Keep a compact stamp on the
/// server instead of sending every description to every open list.
fn task_details(item: &store::Item) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut stamp = std::collections::hash_map::DefaultHasher::new();
    item.description.hash(&mut stamp);
    item.comment
        .as_ref()
        .map(|link| (&link.file, link.comment))
        .hash(&mut stamp);
    stamp.finish()
}

impl Subscription {
    /// Keep a row's version across unrelated writes. A parent box acts on
    /// its whole group, so a change to that group also renews the parent.
    fn rows(&self, todos: &Todos) -> Vec<Row> {
        use std::collections::{HashMap, HashSet};
        let mut old: HashMap<_, _> = self.sent.iter().map(|r| (r.id.as_str(), r)).collect();
        let mut groups = HashSet::new();
        let mut rows = Vec::with_capacity(todos.items.len());
        for item in &todos.items {
            let previous = old.remove(item.id.as_str());
            let mut row = Row {
                id: item.id.clone(),
                number: item.number,
                text: item.text.clone(),
                active: item.active.clone(),
                state: item.state,
                owner: item.owner.clone(),
                parent: item.parent.clone(),
                priority: item.priority,
                version: previous.map_or(todos.generation, |r| r.version),
            };
            if previous != Some(&row) || self.details.get(&item.id) != Some(&task_details(item)) {
                row.version = todos.generation;
                groups.extend(item.parent.as_deref());
                groups.extend(previous.and_then(|r| r.parent.as_deref()));
            }
            rows.push(row);
        }
        groups.extend(old.into_values().filter_map(|r| r.parent.as_deref()));
        for row in &mut rows {
            if groups.contains(row.id.as_str()) {
                row.version = todos.generation;
            }
        }
        rows
    }

    pub(crate) fn change(&mut self, todos: &Todos) -> Option<Patch> {
        if !self.open || self.generation == Some(todos.generation) {
            return None;
        }
        let rows = self.rows(todos);
        self.details = todos
            .items
            .iter()
            .map(|t| (t.id.clone(), task_details(t)))
            .collect();
        let reset = self.generation.replace(todos.generation).is_none();
        let was = std::mem::replace(&mut self.sent, rows);
        let now = &self.sent;
        let first = was.iter().zip(now).take_while(|(a, b)| a == b).count();
        if !reset && first == now.len() && first == was.len() {
            return None;
        }
        let tail = was[first..]
            .iter()
            .rev()
            .zip(now[first..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        Some(Patch {
            reset,
            first: first as u32,
            remove: (was.len() - first - tail) as u32,
            rows: now[first..now.len() - tail].to_vec(),
        })
    }

    fn save(
        &mut self,
        app: &mut crate::app::App,
        asked: u64,
        fields: Fields,
    ) -> Result<String, String> {
        use cellix_components::field::TextBox;
        let (_, form) = self
            .dialog
            .as_mut()
            .filter(|(s, _)| *s == asked)
            .ok_or("Open the to-do again. The dialog changed.")?;
        let Fields {
            title,
            description,
            priority,
            owner,
        } = fields;
        if title.trim().is_empty() || title.contains(['\n', '\r']) {
            return Err("Name the to-do on one line".into());
        }
        if title.len() + description.len() > 1024 * 1024 {
            return Err("Use up to 1 MiB for the to-do".into());
        }
        form.owner = match owner {
            None => form.opened_owner.clone(),
            Some((0, name)) if name == store::YOU => name,
            Some(agent) => app.checked_todo_owner(Some(agent))?,
        };
        form.title = TextBox::new(title);
        form.description = TextBox::new(description);
        form.priority = priority;
        let id = app.write_todo_form(form).ok_or_else(|| {
            form.error
                .take()
                .unwrap_or_else(|| "Could not save the to-do".into())
        })?;
        self.dialog = None;
        self.deletion = None;
        Ok(id)
    }

    /// The caller checks the exact recipient before a save can mutate the log.
    pub(crate) fn for_give(
        &mut self,
        app: &mut crate::app::App,
        from: cellix_wire::review::todos::GiveFrom,
        card: Option<&cellix_review::threads::Thread>,
    ) -> Result<String, String> {
        use cellix_wire::review::todos::GiveFrom;
        match from {
            GiveFrom::Dialog { serial, fields } => {
                if let Some((_, form)) = self.dialog.as_ref().filter(|(s, _)| *s == serial)
                    && let Some(id) = &form.id
                {
                    app.todos.reload(app.workspace.root());
                    let item = app
                        .todos
                        .items
                        .iter()
                        .find(|t| &t.id == id)
                        .ok_or("That to-do was removed.")?;
                    // Save can merge an untouched field. Give must never
                    // send different words from the draft being handed off.
                    if item.text != form.opened_title || item.description != form.opened_description
                    {
                        return Err(
                            "The to-do changed. Save it and review the new words before giving it."
                                .into(),
                        );
                    }
                }
                self.save(app, serial, fields)
            }
            GiveFrom::Comment { id, fields, .. } => {
                let seen = card.ok_or("That comment has changed. Check it again")?;
                if app.state_current_comment(seen)? != seen {
                    return Err("That comment has changed. Check it again".into());
                }
                let link = store::CommentLink {
                    file: seen.file.clone(),
                    comment: id,
                };
                app.state_todo_from_comment(
                    link,
                    &fields.title,
                    &fields.description,
                    fields.priority,
                    fields.owner,
                )
            }
            GiveFrom::Row { id, version } => {
                let stale = "The task changed. Check it before giving it to an agent.";
                if !self.open || self.dialog.is_some() {
                    return Err(stale.into());
                }
                app.todos.reload(app.workspace.root());
                let rows = self.rows(&app.todos);
                let row = rows
                    .iter()
                    .find(|r| r.id == id && r.version == version)
                    .ok_or(stale)?;
                if !self.sent.contains(row)
                    || row.state != store::State::Todo
                    || rows.iter().any(|r| r.parent.as_deref() == Some(&id))
                {
                    return Err(stale.into());
                }
                Ok(id)
            }
        }
    }

    /// Opening a dialog takes a copy of the fields from disk, including the
    /// description that the list never sends. Only this connection can save it.
    pub(crate) fn edit(
        &mut self,
        app: &mut crate::app::App,
        serial: u64,
        edit: cellix_wire::review::todos::Edit,
    ) -> Result<Option<Change>, String> {
        use cellix_wire::review::todos::{Detail, Dialog, Edit, Target};
        let stale = "Open the to-do again. The list or the dialog changed.";
        let root = app.workspace.root().to_path_buf();
        match edit {
            Edit::Open(target) => {
                self.dialog = None;
                self.deletion = None;
                if !self.open || self.generation.is_none() {
                    return Err(stale.into());
                }
                app.todos.reload(&root);
                let mut form = form::TodoForm {
                    owner: store::YOU.into(),
                    ..Default::default()
                };
                let detail = match &target {
                    Target::New => None,
                    Target::Child { id, version } | Target::Existing { id, version } => {
                        let current = self.rows(&app.todos);
                        let at = current
                            .iter()
                            .position(|row| &row.id == id && row.version == *version)
                            .ok_or(stale)?;
                        if !self.sent.contains(&current[at]) {
                            return Err(stale.into());
                        }
                        let item = &app.todos.items[at];
                        if matches!(target, Target::Child { .. }) {
                            if item.parent.is_some() {
                                return Err("Only a top-level to-do can have sub-tasks".into());
                            }
                            form.parent = Some(id.clone());
                            None
                        } else {
                            let detail = Detail::from(item);
                            form = form::TodoForm::from_task(&detail);
                            Some(detail)
                        }
                    }
                };
                self.dialog = Some((serial, form));
                Ok(Some(Change::TodoDialog(Box::new(Dialog {
                    serial,
                    detail,
                }))))
            }
            Edit::Save {
                serial: asked,
                title,
                description,
                priority,
                owner,
            } => {
                self.save(
                    app,
                    asked,
                    Fields {
                        title,
                        description,
                        priority,
                        owner,
                    },
                )?;
                Ok(None)
            }
            Edit::RemoveRow { id, version } => {
                if !self.open || self.dialog.is_some() {
                    return Err(stale.into());
                }
                app.todos.reload(&root);
                let current = self.rows(&app.todos);
                let row = current
                    .iter()
                    .find(|r| r.id == id && r.version == version)
                    .ok_or(stale)?;
                if !self.sent.contains(row) {
                    return Err(stale.into());
                }
                store::remove(&root, &id)
                    .map_err(|why| format!("Could not remove the to-do: {why}"))?;
                app.todos.reload(&root);
                Ok(None)
            }
            Edit::AskDelete { serial: opened } | Edit::ConfirmDelete { serial: opened, .. } => {
                use cellix_wire::review::todos::Removal;
                let id = self
                    .dialog
                    .as_ref()
                    .filter(|(s, _)| *s == opened)
                    .and_then(|(_, f)| f.id.as_deref())
                    .ok_or(stale)?;
                app.todos.reload(&root);
                let Some(item) = app.todos.items.iter().find(|t| t.id == id) else {
                    self.dialog = None;
                    self.deletion = None;
                    return Ok(Some(Change::TodoRemoval(serial, Removal::Gone)));
                };
                let group: Vec<_> = app
                    .todos
                    .items
                    .iter()
                    .filter(|t| t.id == id || t.parent.as_deref() == Some(id))
                    .cloned()
                    .collect();
                let children = u16::try_from(group.len() - 1)
                    .map_err(|_| "Too many sub-tasks to delete together")?;
                let result = if let Edit::ConfirmDelete { asked, .. } = edit {
                    if !self
                        .deletion
                        .take()
                        .is_some_and(|(question, was)| question == asked && was == group)
                    {
                        return Err(
                            "The to-do or its sub-tasks changed. Review them before deleting."
                                .into(),
                        );
                    }
                    let number = item.number;
                    store::remove(&root, id)
                        .map_err(|why| format!("Could not remove the to-do: {why}"))?;
                    app.todos.reload(&root);
                    self.dialog = None;
                    Removal::Deleted { number, children }
                } else {
                    self.deletion = Some((serial, group));
                    Removal::Ask(children)
                };
                Ok(Some(Change::TodoRemoval(serial, result)))
            }
            Edit::Cancel { serial: asked } => {
                if self.dialog.as_ref().is_some_and(|(s, _)| *s == asked) {
                    self.deletion = None;
                    self.dialog = None;
                }
                Ok(None)
            }
        }
    }

    pub(crate) fn press(&mut self, app: &mut crate::app::App, press: Press) -> Result<(), String> {
        use store::State;
        let root = app.workspace.root().to_path_buf();
        if let Press::Watch(open) = press {
            // The picker can close as soon as it sends Open. Its dialog
            // and deletion question outlive the subscription to the list.
            self.open = open;
            self.generation = None;
            self.sent.clear();
            self.details.clear();
            if open {
                app.todos.poll(&root);
            }
            return Ok(());
        }
        let stale =
            "The to-dos changed as you pressed, so nothing was done. Check the list and try again.";
        if !self.open || self.generation.is_none() {
            return Err(stale.into());
        }
        // A hook can append between the last poll and this action.
        app.todos.reload(&root);
        let now = self.rows(&app.todos);
        let states = store::effective_states(&app.todos.items);
        let check = |id: &str, version: u64| {
            let at = now
                .iter()
                .position(|row| row.id == id && row.version == version)
                .ok_or(stale)?;
            if !self.sent.iter().any(|row| row == &now[at]) {
                return Err(stale);
            }
            Ok(at)
        };
        let result = match press {
            Press::Toggle { id, version } => {
                let at = check(&id, version)?;
                let state = if states[at] == State::Done {
                    State::Todo
                } else {
                    State::Done
                };
                store::set(&root, &id, state)
            }
            Press::Clear(ids) => {
                // Never clear a finished child of an open parent, or a task
                // finished after the fold the person actually pressed.
                if ids.len() > now.len() {
                    return Err(stale.into());
                }
                let mut unique = std::collections::HashSet::new();
                for (id, version) in &ids {
                    let at = check(id, *version)?;
                    if !unique.insert(id) || now[at].parent.is_some() || states[at] != State::Done {
                        return Err(stale.into());
                    }
                }
                ids.iter().try_for_each(|(id, _)| store::remove(&root, id))
            }
            Press::Watch(_) => unreachable!(),
        };
        app.todos.reload(&root);
        result.map_err(|why| format!("Could not save the to-do: {why}"))
    }
}
