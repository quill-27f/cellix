//! An agent in a worktree of its own, from the Agents tab: the project's box that says so,
//! starting the agent there on a branch of its own, reading its work in Review and merging it
//! back into the branch the project is on, or throwing it away. The project's own checkout
//! isn't touched until the merge. Kept apart from `app.rs`, which reaches here through a
//! handful of calls; the git of it is `cellix_review::agent_branch`.

use super::worktree::{STOP_WAIT, listed, not_kept, unkept_since};

use super::*;
use crate::review::{BranchWork, Fixed};
use cellix_review::agent_branch::{self, Merged, Record};
use cellix_review::unkept::{self, Unkept};

/// What a Merge knows of the new files in the agent's worktree too large for Review, which a
/// commit of all its changes would take into the project's history unseen (#203).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Large {
    /// Not asked yet: the Merge looks, and asks where there are any.
    Unasked,
    /// Asked, with these as they were then, none where there were none: merge with them, or
    /// leave them in its worktree. Checked again before anything is merged.
    Answered { seen: Unkept, with: bool },
}

impl App {
    /// Reads the project's word on worktrees for the Agents tab's box: None outside a
    /// repository, where there's no box.
    pub(super) fn read_own_worktree(&mut self) {
        let root = self.workspace.root();
        self.agents.own_worktree =
            cellix_review::main_checkout(root).map(|_| agent_branch::load(root).own_worktree);
        // A tab joined again after a restart says its branch as it did.
        let store = agent_branch::load(root);
        for session in &mut self.dock.sessions {
            if session.branch.is_none()
                && let Some(folder) = session.started_in()
                && let Some(record) = store.agents.iter().find(|r| r.path == folder)
            {
                session.branch = Some(record.branch.clone());
            }
        }
    }

    /// Ticks or clears the box, for this project from now on.
    pub(super) fn toggle_own_worktree(&mut self) {
        let root = self.workspace.root().to_path_buf();
        let mut store = agent_branch::load(&root);
        store.own_worktree = !store.own_worktree;
        if let Err(e) = agent_branch::save(&root, &store) {
            self.say(format!("Could not keep that: {e}"));
            return;
        }
        self.agents.own_worktree = Some(store.own_worktree);
        self.say(if store.own_worktree {
            "New agents here each get a worktree"
        } else {
            "New agents here work in the project's folder"
        });
    }

    /// Starts an agent picked from the Agents tab or the + menu: in a worktree of its own
    /// where the project says so, else here. The terminal is never put in one.
    pub(super) fn start_from_list(&mut self, program: &str) {
        let own = self.agents.own_worktree == Some(true)
            || (self.agents.own_worktree.is_none()
                && cellix_review::main_checkout(self.workspace.root()).is_some()
                && agent_branch::load(self.workspace.root()).own_worktree);
        if own && program != crate::agents::SHELL.1 {
            self.start_in_worktree(program);
        } else {
            self.open_agent(program);
        }
    }

    /// Makes a branch and worktree for the agent beside the project, and starts it there in
    /// the side pane, its tab saying the branch. Its hooks still reach this window, which
    /// lists it, counts what it asks and reads its work.
    fn start_in_worktree(&mut self, program: &str) {
        let root = self.workspace.root().to_path_buf();
        let Some(main) = cellix_review::main_checkout(&root) else {
            self.open_agent(program);
            return;
        };
        let main = dunce::canonicalize(&main).unwrap_or(main);
        let name = (self.agents.installed_agents().iter())
            .find(|o| o.program == program)
            .map(|o| o.name.clone())
            .unwrap_or_else(|| crate::agents::display_name(program).to_string());
        let folder_of = |branch: &str| worktree::folder_for(&main, branch);
        let (branch, folder) = agent_branch::free_branch(&root, &name, folder_of);
        if let Some(parent) = folder.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(e) = cellix_review::add_worktree(&root, &branch, &folder) {
            self.say(format!("Could not make a worktree for {name}: {e}"));
            return;
        }
        let into = cellix_review::current_branch(&root).unwrap_or_else(|| "HEAD".into());
        let mut store = agent_branch::load(&root);
        store.agents.push(Record {
            agent: name.clone(),
            program: program.to_string(),
            branch: branch.clone(),
            path: folder.clone(),
            into,
        });
        if let Err(e) = agent_branch::save(&root, &store) {
            self.say(format!("Could not note {name}'s worktree: {e}"));
        }
        let (mut env, launch) = self.agent_launch(program);
        let var = cellix_agent::hook::WORKSPACE_VAR;
        env.push(format!("{var}={}", root.display()));
        let before = self.dock.sessions.len();
        self.start_session(&name, &launch, &env, &folder);
        if self.dock.sessions.len() > before
            && let Some(session) = self.dock.sessions.last_mut()
        {
            session.branch = Some(branch.clone());
        }
        self.agents.list_worktrees(&root);
        self.say(format!(
            "{name} works on {branch}, in a worktree beside the project"
        ));
    }

    /// Opens what the agent in Review's list at `index` changed in its worktree, at its file
    /// `file`: its whole branch against where it left the project's.
    pub(super) fn open_branch_work(&mut self, index: usize, file: usize) {
        let Some(found) = self
            .review_here()
            .and_then(|r| r.branches.get(index))
            .cloned()
        else {
            return;
        };
        let path = found.changes.get(file).map(|c| c.path.clone());
        self.show_branch_work(found.record, path.as_deref());
    }

    /// A worktree's row in the Agents tab, pressed: an agent's own is its work, to read and
    /// merge; any other its changes against its last commit, as before.
    pub(super) fn review_worktree(&mut self, path: PathBuf) {
        match agent_branch::record_at(self.workspace.root(), &path) {
            Some(record) => self.show_branch_work(record, None),
            None => self.show_review(self.new_review(path)),
        }
    }

    /// Review of an agent's work in its worktree, as it stands now.
    fn show_branch_work(&mut self, record: Record, path: Option<&Path>) {
        let root = self.workspace.root().to_path_buf();
        let Some((base, _)) = agent_branch::work(&root, &record) else {
            self.say(format!("{}'s worktree isn't there any more", record.agent));
            return;
        };
        let into = cellix_review::current_branch(&root).unwrap_or_else(|| record.into.clone());
        let snapshot = agent_branch::snapshot(&record.path);
        let folder = record.path.clone();
        let work = BranchWork {
            record,
            base,
            into,
            snapshot,
        };
        let mut review = Review::fixed(
            folder,
            self.registry.clone(),
            Fixed::Branch(Box::new(work)),
            path,
        );
        review.list_width.set(self.sidebar_width() - 1);
        review.measure = Some(self.view.measure.clone());
        self.settings_page = None;
        self.show_review(review);
    }

    /// The agent's work Review shows, if it shows one.
    fn shown_branch_work(&self) -> Option<BranchWork> {
        match self.review_here()?.fixed.as_ref()? {
            Fixed::Branch(work) => Some((**work).clone()),
            _ => None,
        }
    }

    /// Merge, on the agent's work in Review: merges its branch into the project's, once git
    /// says it goes in cleanly. Its worktree must still be as it was read, or it's read again
    /// first; a conflict is said, file by file, before anything changes.
    pub(super) fn merge_branch_work(&mut self, through: bool, large: Large) {
        let Some(work) = self.shown_branch_work() else {
            return;
        };
        let root = self.workspace.root().to_path_buf();
        let record = work.record.clone();
        if !through && agent_branch::snapshot(&record.path) != work.snapshot {
            let path = self
                .review_here()
                .and_then(|r| r.current_path().map(Path::to_path_buf));
            self.show_branch_work(record.clone(), path.as_deref());
            self.say(format!(
                "{} changed its work since you opened it: read it again, then merge",
                record.agent
            ));
            return;
        }
        // New files too large for Review would go in unseen: named first, and left out if
        // the person says so (#203).
        let (seen, with) = match large {
            Large::Unasked => {
                let Some(large) = unkept::too_large(&record.path) else {
                    self.say(format!(
                        "Merged nothing: what's in {}'s worktree couldn't be read",
                        record.agent
                    ));
                    return;
                };
                if !large.outside.is_empty() {
                    return self.ask_merge_large(&record, &work.into, large);
                }
                (large, true)
            }
            Large::Answered { seen, with } => {
                let now = unkept::too_large(&record.path);
                if now.as_ref().map(|now| &now.outside) != Some(&seen.outside) {
                    self.say(format!(
                        "Merged nothing: {}'s new files too large for Review changed since you \
                         were asked. Look again, then Merge",
                        record.agent
                    ));
                    return;
                }
                (seen, with)
            }
        };
        let left_out = if with { &[][..] } else { &seen.outside[..] };
        let leave: Vec<PathBuf> = left_out.iter().map(|o| o.path.clone()).collect();
        let named_out: Vec<String> = left_out.iter().map(|o| o.name.clone()).collect();
        let message = format!("{}'s work in its worktree", record.agent);
        match agent_branch::merge(&root, &record, &message, through, &leave) {
            Merged::Done(into) => {
                self.show_review(self.new_review(root));
                let left = match named_out.as_slice() {
                    [] => String::new(),
                    names => format!(", leaving {} in its worktree", named(names)),
                };
                self.say(format!("Merged {}'s work into {into}{left}", record.agent));
            }
            Merged::Conflicts(files) => {
                self.put_question(Confirm {
                    title: format!("{}'s work conflicts with {}", record.agent, work.into),
                    detail: format!(
                        "Both changed {}. Merging marks the conflicts in those files for you to \
                         resolve; its worktree and branch stay, so nothing is lost.",
                        named(&files)
                    ),
                    buttons: vec![
                        ("Cancel", Choice::Cancel),
                        (
                            "Merge and Resolve",
                            Choice::Worktree(WorktreeChoice::MergeThrough(
                                record.path.clone(),
                                seen,
                                with,
                            )),
                        ),
                    ],
                    selected: 0,
                });
            }
            Merged::Stopped(files) => {
                // Source Control lists what's left to resolve, the first of it open.
                if !self.source_showing() {
                    self.run_here(Command::ShowSourceControl);
                }
                match self.view.behalf {
                    Some(_) => self.view.state_review = None,
                    None => self.leave_review(super::Until::Page),
                }
                if let Some(first) = files.first() {
                    let _ = self.open(&root.join(first));
                }
                self.say(format!(
                    "Conflicts in {}: resolve them, then commit the merge",
                    named(&files)
                ));
            }
            Merged::Refused(why) => self.say(why),
        }
    }

    /// Asks before a Merge that would commit new files too large for Review into `into`'s
    /// history, where one is hard to take out again: Cancel, as picked; merge leaving them in
    /// the agent's worktree; or with them (#203).
    fn ask_merge_large(&mut self, record: &Record, into: &str, large: Unkept) {
        let one = large.outside.len() == 1;
        let them = if one { "it" } else { "them" };
        let (goes, stays) = if one {
            ("it goes", "it stays")
        } else {
            ("they go", "they stay")
        };
        self.put_question(Confirm {
            title: format!("{}'s work has files too large for Review", record.agent),
            detail: format!(
                "If merged, {goes} into {into}'s history, where a file this large is hard to \
                 take out again. If left out, {stays} in its worktree.{}",
                listed(&large, "Not shown in Review:")
            ),
            buttons: vec![
                ("Cancel", Choice::Cancel),
                (
                    // Each says what becomes of them, not a word apart (ui-expert on scene 316).
                    if them == "it" {
                        "Leave It Out"
                    } else {
                        "Leave Them Out"
                    },
                    Choice::Worktree(WorktreeChoice::MergeLarge(
                        record.path.clone(),
                        large.clone(),
                        false,
                    )),
                ),
                (
                    if them == "it" {
                        "Include It"
                    } else {
                        "Include Them"
                    },
                    Choice::Worktree(WorktreeChoice::MergeLarge(record.path.clone(), large, true)),
                ),
            ],
            selected: 0,
        });
    }

    /// Discard…, on the agent's work in Review: asks before its worktree and branch go.
    pub(super) fn ask_discard_branch_work(&mut self) {
        let Some(work) = self.shown_branch_work() else {
            return;
        };
        self.ask_discard(work.record);
    }

    /// Asks before `record`'s worktree and branch go, or says at once that they can't, while
    /// what an earlier Cellix left runs there: a question saying it stops wasn't so (841266a5
    /// review).
    pub(super) fn ask_discard(&mut self, record: Record) {
        if self.discard_refused(&record) {
            return;
        }
        // What would go, read before it's asked; unread, nothing is asked or discarded.
        let Some(unkept) = unkept::read(&record.path, Some(&record.into)) else {
            self.say(format!(
                "Kept {}'s worktree: what's in it couldn't be read",
                record.agent
            ));
            return;
        };
        let with = match unkept.counted() {
            counted if counted.is_empty() => String::new(),
            counted => format!(", with {counted}"),
        };
        let running: Vec<String> = (self.running_in(&record.path).into_iter())
            .map(|index| self.dock.sessions[index].name.clone())
            .collect();
        // What stops comes first: it happens at once.
        let stops = match running.len() {
            0 => String::new(),
            1 => format!("{} stops. ", running[0]),
            _ => format!("{} stop. ", and_list(running.iter().map(String::as_str))),
        };
        self.put_question(Confirm {
            title: format!("Discard {}'s worktree?", record.agent),
            detail: format!(
                "{stops}Its folder and the branch {} are deleted{with}. The project stays as it \
                 is.{}",
                record.branch,
                not_kept(&unkept)
            ),
            buttons: vec![
                ("Cancel", Choice::Cancel),
                (
                    "Discard",
                    Choice::Worktree(WorktreeChoice::Discard(record.path.clone(), unkept)),
                ),
            ],
            selected: 0,
        });
    }

    /// Takes the agent's worktree and branch away, stopping it first where it still runs there.
    /// What's there is looked at again against what the question said, `seen`, before anything
    /// stops, and again once what ran there has ended: on a difference nothing goes (#194).
    pub(super) fn discard_branch_work(&mut self, path: &Path, seen: Unkept) {
        let root = self.workspace.root().to_path_buf();
        let mut store = agent_branch::load(&root);
        let Some(at) = store.agents.iter().position(|r| r.path == path) else {
            return;
        };
        let record = store.agents[at].clone();
        // Seen again as it goes ahead: something may have come since the question.
        if self.discard_refused(&record) {
            return;
        }
        if let Err(why) = unkept_since(&record.path, Some(&record.into), &seen) {
            self.say(format!(
                "Nothing discarded from {}'s worktree: {why}. Look again, then Discard",
                record.agent
            ));
            self.show_review(self.new_review(root));
            return;
        }
        let running = self.running_in(&record.path);
        if !running.is_empty() {
            // Stopped, then looked at once more: it may have written as it went.
            for &index in &running {
                self.dock.sessions[index].stop();
            }
            for &index in &running {
                self.dock.sessions[index].wait_ended(STOP_WAIT);
            }
            if let Err(why) = unkept_since(&record.path, Some(&record.into), &seen) {
                let names: Vec<String> = (running.iter())
                    .map(|&index| self.dock.sessions[index].name.clone())
                    .collect();
                self.say(format!(
                    "Stopped {}; nothing discarded from its worktree: {why}. Look again, then \
                     Discard",
                    and_list(names.iter().map(String::as_str))
                ));
                self.show_review(self.new_review(root));
                return;
            }
        }
        for index in running.into_iter().rev() {
            self.dock.close(index);
        }
        match agent_branch::discard(&root, &record) {
            Ok(()) => {
                store.agents.remove(at);
                let _ = agent_branch::save(&root, &store);
                self.show_review(self.new_review(root.clone()));
                self.agents.list_worktrees(&root);
                self.say(format!(
                    "Discarded {}'s worktree and its branch {}",
                    record.agent, record.branch
                ));
            }
            Err(e) => self.say(format!(
                "Could not discard {}'s worktree: {e}",
                record.agent
            )),
        }
    }
}

impl App {
    /// Whether `record`'s worktree must stay, and it's said: what an earlier Cellix left runs
    /// there, and its branch stays with it (`Session::runs_on`). Seen before anything there
    /// stops, so a discard that can't go ahead stops nothing at all (9502151b review, 7).
    fn discard_refused(&mut self, record: &Record) -> bool {
        let runs_on: Vec<String> = (self.running_in(&record.path).into_iter())
            .filter(|&index| self.dock.sessions[index].runs_on())
            .map(|index| self.dock.sessions[index].name.clone())
            .collect();
        if !runs_on.is_empty() {
            self.say(format!(
                "Kept {}'s worktree: {} runs on there, left by an earlier Cellix; close its tab \
                 first",
                record.agent,
                and_list(runs_on.iter().map(String::as_str))
            ));
        }
        !runs_on.is_empty()
    }

    /// The tabs whose programs run in `folder`, by index, in order.
    fn running_in(&self, folder: &Path) -> Vec<usize> {
        (self.dock.sessions.iter().enumerate())
            .filter(|(_, s)| !s.exited && s.started_in() == Some(folder))
            .map(|(index, _)| index)
            .collect()
    }
}

/// Files as a sentence names them: "a.rs", "a.rs and b.rs", "a.rs, b.rs and 3 more".
fn named(files: &[String]) -> String {
    match files {
        [] => "the same files".to_string(),
        [one] => one.clone(),
        [one, two] => format!("{one} and {two}"),
        [one, two, rest @ ..] => format!("{one}, {two} and {} more", rest.len()),
    }
}
