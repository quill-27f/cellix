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

use cellix_wire::review::todos::{Patch, Press, Row};
use cellix_wire::state::Change;

/// Only an open sidebar follows the log. A quiet tick compares one number.
#[derive(Default, Debug)]
pub(crate) struct Subscription {
    open: bool,
    generation: Option<u64>,
    sent: Vec<Row>,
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
            if previous != Some(&row) {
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

    pub(crate) fn change(&mut self, todos: &Todos) -> Option<Change> {
        if !self.open || self.generation == Some(todos.generation) {
            return None;
        }
        let rows = self.rows(todos);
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
        Some(Change::Todos(Patch {
            reset,
            first: first as u32,
            remove: (was.len() - first - tail) as u32,
            rows: now[first..now.len() - tail].to_vec(),
        }))
    }

    pub(crate) fn press(&mut self, app: &mut crate::app::App, press: Press) -> Result<(), String> {
        use store::State;
        let root = app.workspace.root().to_path_buf();
        if let Press::Watch(open) = press {
            *self = Self {
                open,
                ..Default::default()
            };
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
