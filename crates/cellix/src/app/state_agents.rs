//! The Agents tab of a window drawn from data: its rows in words, and its presses, each
//! checked against what that window was sent. What a menu's rows do stays here.
use cellix_components::menu::Item;
use cellix_wire::agents_list::{MenuRow, Panel, Press};

use super::{App, Overlay};
use crate::menu::{Action as MenuAction, Item as MenuItem};

const MOVED: &str = "The list of agents changed. Look again before pressing";

/// What a menu made for such a window may do. The rest ask in a prompt this window can't show.
fn does(action: &MenuAction) -> bool {
    use MenuAction as M;
    matches!(
        action,
        M::OpenAgent(_)
            | M::OpenAgentInTab(_)
            | M::SendToBackground(_)
            | M::Transcript(_)
            | M::StopSession(_)
            | M::PutUnder { .. }
            | M::TakeOutFromUnder { .. }
            | M::NewRole(_)
            | M::EditRole(_)
            | M::CopyRole { .. }
            | M::StartListedRole(_)
            | M::DeleteRole(_)
            | M::ReviewWorktree(_)
            | M::RemoveWorktree(_)
            | M::MoveTo(..)
            | M::MoveHere(_)
            | M::ReviewAway(_)
            // Opens the rows beside it, or says there are none.
            | M::Submenu
    )
}

pub(super) fn kept(items: Vec<MenuItem>) -> Vec<MenuItem> {
    let mut rule = false;
    let mut out = Vec::new();
    for mut item in items {
        let parent = !item.sub.is_empty();
        item.sub = kept(item.sub);
        let gone = if parent {
            item.sub.is_empty()
        } else {
            item.action.as_ref().is_some_and(|a| !does(a))
        };
        // The line over a row that's left out goes over the next.
        rule |= item.rule;
        if gone {
            continue;
        }
        item.rule = std::mem::take(&mut rule) && !out.is_empty();
        out.push(item);
    }
    out
}

pub(crate) fn said(items: &[MenuItem]) -> Vec<MenuRow> {
    (items.iter())
        .map(|item| MenuRow {
            label: item.label.to_string(),
            detail: item.detail.as_ref().map(ToString::to_string),
            rule: item.rule,
            heading: item.heading,
            on: item.action.is_some() || !item.sub.is_empty(),
            sub: said(&item.sub),
        })
        .collect()
}

impl App {
    pub(crate) fn watch_state_agents(&mut self, open: bool) {
        if open && !self.view.state_agents {
            self.refresh_agents();
        }
        self.view.state_agents = open;
    }

    /// The list as this window's tab shows it, None while it has none.
    pub(super) fn state_agents(&self) -> Option<Box<Panel>> {
        if !self.view.state_agents {
            return None;
        }
        let mut rows = self.agent_rows();
        for row in &mut rows {
            row.ago = row.since.take().map(crate::agents::ago);
        }
        let list = self.agents.list();
        Some(Box::new(Panel { rows, list }))
    }

    /// A press in the list `sent` to the window, or, with `menu`, for the menu of what it's
    /// on. Gives the menu it opened.
    pub(crate) fn state_agents_press(
        &mut self,
        sent: &Panel,
        press: Press,
        menu: bool,
    ) -> Result<Option<Vec<MenuItem>>, String> {
        let now = self.agents.list();
        let moved = || MOVED.to_string();
        // The row as it was sent, there still, with the name the press gives.
        fn same<T: PartialEq>(sent: &[T], now: &[T], at: u16, is: impl Fn(&T) -> bool) -> bool {
            let at = usize::from(at);
            sent.get(at)
                .is_some_and(|row| is(row) && now.get(at) == Some(row))
        }
        let place = (1, 1);
        self.view.overlay = Overlay::None;
        match press {
            Press::Start(at, name) if !menu => {
                if !same(&sent.list.starters, &now.starters, at, |s| s.name == name) {
                    return Err(moved());
                }
                let program = self.agents.installed_agents()[usize::from(at)]
                    .program
                    .clone();
                self.start_from_list(&program);
            }
            Press::Tree(at, name) => {
                // How much changed in it may have moved since: it's the same worktree.
                let shown = sent.list.trees.get(usize::from(at)).ok_or_else(moved)?;
                let here = now.trees.get(usize::from(at)).ok_or_else(moved)?;
                if shown.branch != name
                    || (&shown.branch, &shown.folder) != (&here.branch, &here.folder)
                {
                    return Err(moved());
                }
                let path = self.agents.worktrees[usize::from(at)].path.clone();
                if menu {
                    self.open_worktree_menu(path, place);
                } else {
                    self.review_worktree(path);
                }
            }
            Press::Role(at, name) => {
                if !same(&sent.list.roles, &now.roles, at, |r| r.name == name) {
                    return Err(moved());
                }
                if menu {
                    self.open_role_menu(at.into(), place);
                } else {
                    self.press_role(at.into());
                }
            }
            Press::Agent(id) | Press::Fold(id) if !sent.rows.iter().any(|r| r.session == id) => {
                return Err(moved());
            }
            Press::Agent(id) if menu => self.open_agent_menu(&id, place),
            Press::Agent(id) => self.look_at_agent(&id),
            Press::Fold(id) => self.fold_agent(&id),
            Press::NewRole => self.ask_where_new_role(place),
            Press::OwnWorktree if !menu && sent.list.own_worktree == now.own_worktree => {
                self.toggle_own_worktree();
            }
            Press::Start(..) | Press::OwnWorktree => return Err(moved()),
        }
        Ok(self.taken_menu())
    }

    /// The menu the App just opened, taken from the view, which draws none of its own.
    fn taken_menu(&mut self) -> Option<Vec<MenuItem>> {
        self.view.menu_row = None;
        match std::mem::replace(&mut self.view.overlay, Overlay::None) {
            Overlay::Menu(menu) => Some(kept(menu.into_items())).filter(|items| !items.is_empty()),
            other => {
                self.view.overlay = other;
                None
            }
        }
    }

    /// Does what the row at `path` of a menu made here does.
    pub(crate) fn pick_state_menu(
        &mut self,
        items: &[MenuItem],
        path: &[u16],
    ) -> Result<(), String> {
        let action = Item::at(items, path)
            .filter(|item| item.sub.is_empty())
            .and_then(|item| item.action.clone())
            .filter(does)
            .ok_or("Open the menu again")?;
        self.menu_action(action);
        Ok(())
    }
}

#[cfg(test)]
impl App {
    /// Has the list offer `programs` and the terminal, whatever this machine has, and the
    /// box for worktrees, ticked or not.
    pub(crate) fn pretend_agents(&mut self, programs: &[&'static str]) {
        self.agents.pretend_installed(programs);
        self.refresh_agents();
        self.agents.settle_worktrees();
    }

    /// Shows card `card` of a folder's broker: Claude Code asks to start Codex on `task`.
    pub(crate) fn ask_to_start(&mut self, card: u32, task: &str) {
        self.team.remote = true;
        super::team::TOLD_BROKER.with(|told| told.borrow_mut().clear());
        let start = crate::team_core::Start {
            name: "reviewer".into(),
            kind: "codex".into(),
            program: vec!["codex".into()],
            folder: self.workspace.root().to_path_buf(),
            task: Some(task.into()),
            task_arg: false,
            parent: None,
            outlive: false,
            by: "Claude Code".into(),
            tab: Some("Review the queue".into()),
            place: None,
            env: Vec::new(),
            role: None,
            note: None,
        };
        self.broker_note(cellix_agent::route::Note::Consent {
            key: format!("start:reviewer#{card}"),
            title: "wants to start reviewer".into(),
            detail: String::new(),
            session: "claude-1".into(),
            caller: None,
            start: serde_json::to_value(&start).unwrap(),
        });
    }

    /// The answers this thread's broker was given, each with its card's key.
    pub(crate) fn answers_told() -> Vec<(String, String)> {
        super::team::TOLD_BROKER.with(|told| {
            (told.borrow().iter())
                .filter_map(|word| match word {
                    cellix_agent::route::Word::Consent { key, choice } => {
                        Some((key.clone(), choice.clone()))
                    }
                    _ => None,
                })
                .collect()
        })
    }
}
