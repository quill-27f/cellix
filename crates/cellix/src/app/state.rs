//! What a state window (#115) reads of the workspace and asks of it: the open documents as
//! the shell lists them, a document's text by its identity, and the edits, saves and closes
//! a window sends as actions. Nothing here draws.

use super::view::ViewId;
use super::*;
use cellix_lang::lsp::Ask;
use cellix_wire::state::{Facts, Mark, ObjectId, ProgramTab, Shell, Tab};

/// The most entries of a bibliography listed to cite.
const MOST_CITATIONS: usize = 5000;
/// The most words of one document a window is told the spell check found.
const MOST_FLAGS: usize = 4096;

/// The state window the App acts for. What a window may do follows what that window last
/// showed: its server link says that here (`server::state::Link::behalf`), once, as a message
/// of the window's comes in and as its next batch is made, and everything the App then does or
/// refuses for it reads it, never what another window, or the workspace itself, shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Behalf {
    /// A program or document to bring forward in this window alone when the command finishes.
    pub program: Option<ObjectId>,
    /// The page of its own that stood over its files.
    pub over: Option<Over>,
    /// It reads Review's page (1.49), so Review opens in it.
    pub reviews: bool,
    pub previews: bool,
    pub setup: bool,
    /// A command of its own is under way, let through by the table (`App::window_may_run`):
    /// what that runs in turn is the App's.
    pub running: bool,
}

/// What was selected in a file before a window's command stood there (`App::state_stand_at`).
pub(crate) struct Stand {
    id: ObjectId,
    selections: cellix_core::Selections,
    /// Where the command's own selection ended, and how long the file was.
    after: usize,
    length: usize,
}

/// A page a state window stands over its files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Over {
    Setup,
    Settings,
    Compass,
    Review,
}

impl App {
    /// State windows draw every program, including helpers without a frame tab.
    /// Their selection must leave the frame's dock and peek untouched.
    pub(super) fn show_state_program(&mut self, index: usize) -> bool {
        let Some(window) = &mut self.view.behalf else {
            return false;
        };
        window.program = Some(self.dock.sessions[index].object);
        true
    }

    /// How many programs the side pane holds.
    #[cfg(test)]
    pub(crate) fn state_programs_held(&self) -> usize {
        self.dock.sessions.len()
    }

    /// App route tests act in the current view through the same link as a
    /// connected client. Keep its keyboard ownership separate from the frame.
    #[cfg(test)]
    pub(crate) fn test_state_view(&self) -> ViewId {
        self.views.current
    }

    /// What the last build this view asked for came to (`View::built`).
    pub(crate) fn state_built(&self) -> (u64, &str) {
        (self.view.built.0, &self.view.built.1)
    }

    /// The last file opened in this view from outside its window (`View::brought`).
    pub(crate) fn state_brought(&self) -> (u64, ObjectId, Option<u32>) {
        self.view.brought
    }

    /// A file brought to `from` since it had brought `before` is brought to `to` in its place.
    pub(crate) fn hand_over_brought(&mut self, from: ViewId, before: u64, to: ViewId) {
        let (count, id, line) = self.with_view(from, |app| app.view.brought);
        if count > before {
            self.with_view(to, |app| {
                app.view.brought = (app.view.brought.0 + 1, id, line);
            });
        }
    }

    /// Has the App act for `view` as the state window `behalf`, or as a window it draws itself
    /// where that's None. Gives what it stood for before, to put back.
    pub(crate) fn stand_for(&mut self, view: ViewId, behalf: Option<Behalf>) -> Option<Behalf> {
        let held = if self.views.current == view {
            &mut self.view
        } else {
            let mut parked = self.views.parked.iter_mut();
            &mut parked.find(|(id, _)| *id == view)?.1
        };
        std::mem::replace(&mut held.behalf, behalf)
    }

    /// Whether this state window may run `command`, by the one table of what its commands act
    /// on (`commands::runs`), or why not, in words. `named` is whether it named the file, at
    /// the revision it has of it.
    pub(super) fn window_may_run(&self, command: Command, named: bool) -> Result<(), String> {
        use cellix_components::commands::{COMMANDS, Runs, bare, runs};
        let title = (COMMANDS.iter().find(|(_, c)| *c == command)).map(|(title, _)| bare(title));
        let title = title.unwrap_or("That");
        if cellix_components::commands::on_setup(command)
            && !self.view.behalf.is_some_and(|window| window.setup)
        {
            return Err(format!("{title} isn't something this window can do yet"));
        }
        match runs(command) {
            Runs::Workspace => Ok(()),
            Runs::Window if command != Command::CloseTab || self.state_front().is_some() => Ok(()),
            Runs::Window | Runs::File if named => Ok(()),
            Runs::Window | Runs::File => {
                Err(format!("{title} works on a file: send it to the file"))
            }
            Runs::Unseen => Err(format!(
                "{title} is for the window that shows it, so nothing was answered"
            )),
            Runs::Nowhere => Err(format!("{title} isn't something this window can do yet")),
        }
    }

    /// Puts Compass's and setup's pages away, as a file opened over them does. Never for a state
    /// window, which shows neither: what's typed into setup stays.
    pub(super) fn clear_pages(&mut self) {
        if self.view.behalf.is_none() {
            self.compass_page = None;
            self.setup_page = None;
        }
    }

    /// Says why a state window's own act was refused: to that window alone, never in place of
    /// what the bar every frame window shares says (`Core::take`).
    pub(crate) fn refuse(&self, why: impl Into<String>) {
        self.say(why);
        self.refused.set(true);
    }

    /// Whether the App refused a state window something since this was last asked.
    pub(crate) fn take_refused(&self) -> bool {
        self.refused.take()
    }

    /// The page in front in the state window acted for.
    pub(super) fn state_front(&self) -> Option<Over> {
        self.view.behalf.and_then(|window| window.over)
    }

    /// Does `run` as a command of a state window's that the table lets through.
    pub(super) fn as_let_through<R>(&mut self, run: impl FnOnce(&mut App) -> R) -> R {
        let set = |app: &mut App, running| {
            (app.view.behalf.as_mut()).is_some_and(|w| std::mem::replace(&mut w.running, running))
        };
        let was = set(self, true);
        let done = run(self);
        set(self, was);
        done
    }

    /// Runs a command a state window sent by its title or a key, or that a key or press of its
    /// raw input came to, as the table says. Close Tab closes its page in front.
    pub(super) fn run_from_window(&mut self, command: Command) {
        if let Err(why) = self.window_may_run(command, false) {
            self.refuse(why);
            return;
        }
        if command == Command::CloseTab {
            if let Err(why) = self.state_close_front() {
                self.refuse(why);
            }
            return;
        }
        self.as_let_through(|app| app.run_here(command));
    }

    /// Closes the page in front in the state window acted for. The window counts as showing it
    /// till it has applied that, as with any page the server takes away.
    pub(super) fn state_close_front(&mut self) -> Result<(), String> {
        match self.state_front() {
            Some(Over::Settings) => self.state_settings_close(),
            Some(Over::Setup) => self.view.state_setup = None,
            Some(Over::Review) => self.state_close_review(),
            // Desktop's follows the server's view; a terminal's is its window's alone.
            Some(Over::Compass) if self.projects_visible() => self.set_compass_visible(false),
            Some(Over::Compass) => return Err("Close Compass with its ×".into()),
            None => return Err("No page is open here".into()),
        }
        Ok(())
    }

    /// Whether Undo now takes back the last action on the comments: they had the keyboard, in
    /// a window the App draws. A state window's Undo is of the file it shows.
    pub(super) fn undoes_comments(&self) -> bool {
        self.view.behalf.is_none() && self.comments_have_undo()
    }

    /// Whether Undo now puts back the hunk discarded last in the workspace's own Review, which
    /// only the windows the App draws show.
    pub(super) fn undoes_discard(&self) -> bool {
        self.view.behalf.is_none() && (self.review.as_ref()).is_some_and(|r| r.discarded.is_some())
    }

    /// Refuses raw input from a state window while a page of the workspace's own is up, which
    /// that window doesn't show: it would act on the page. Says which page, and that it's
    /// another window's. Says whether it did. It goes once raw input has the window's own scope.
    pub(super) fn refused_anothers_page(&self) -> bool {
        // As they stand over one another.
        let pages = [
            (self.review.is_some(), "Review"),
            (self.setup_page.is_some(), "Set Up"),
            (self.compass_page.is_some(), "Compass"),
            (self.task_shown(), "Task"),
        ];
        let up = pages.iter().find(|(up, _)| *up);
        let Some((_, page)) = up.filter(|_| self.view.behalf.is_some()) else {
            return false;
        };
        self.refuse(format!(
            "{page} is open in another window, so nothing was done: close it there first"
        ));
        true
    }

    /// Refuses what a state window pastes or drops while a page of its own hides its file, and
    /// says so: nothing is kept on disk of what was put nowhere. Says whether it did.
    pub(super) fn refused_paste(&self) -> bool {
        let refused = self.view.behalf.is_some_and(|b| b.over.is_some());
        if refused {
            let front = self.editors.get(self.active()).map(Editor::title);
            let name = front.unwrap_or_else(|| "The file".into());
            self.refuse(format!("{name} is behind a page, so nothing was pasted"));
        }
        refused
    }

    /// Whether what's pasted or dropped goes nowhere because of a page: a state window's own,
    /// or one of Desktop's in this view, which that window may not have heard of yet. A state
    /// window is told why, always.
    pub(crate) fn page_keeps_paste(&self) -> bool {
        if self.refused_paste() {
            return true;
        }
        let up = self.view.page.is_some();
        if up && self.view.behalf.is_some() {
            self.refuse("A page is opening over the file, so nothing was pasted");
        }
        up
    }

    /// Puts a window's selection in its file while its command runs, in bytes; `stand_back`
    /// puts back what was there.
    pub(crate) fn state_stand_at(
        &mut self,
        id: ObjectId,
        anchor: u64,
        head: u64,
    ) -> Result<Stand, String> {
        let index = self.state_index(id).ok_or("That file was closed")?;
        let editor = &mut self.editors[index];
        let rope = editor.buffer.rope();
        let at = |byte: u64| rope.try_byte_to_char(byte as usize).ok();
        let (Some(anchor), Some(head)) = (at(anchor), at(head)) else {
            return Err("The file changed. Try again".into());
        };
        let selection = cellix_core::Selection {
            anchor,
            head,
            goal: None,
        };
        let length = rope.len_chars();
        let theirs = cellix_core::Selections::single(selection);
        Ok(Stand {
            id,
            after: anchor.max(head),
            length,
            selections: std::mem::replace(&mut editor.selections, theirs),
        })
    }

    /// The selection a window's command stood in front of, moved by what the command changed
    /// before it.
    pub(crate) fn stand_back(&mut self, stood: Stand) {
        let Some(index) = self.state_index(stood.id) else {
            return;
        };
        let editor = &mut self.editors[index];
        let length = editor.buffer.rope().len_chars();
        if length == stood.length {
            editor.selections = stood.selections;
            return;
        }
        let moved = |at: usize| {
            let at = if at >= stood.after {
                (at + length).saturating_sub(stood.length)
            } else {
                at
            };
            at.min(length)
        };
        let old = stood.selections.primary();
        editor.selections.set_single(cellix_core::Selection {
            anchor: moved(old.anchor),
            head: moved(old.head),
            goal: None,
        });
    }

    /// What the status bar says, taken from it.
    pub(crate) fn take_said(&self) -> String {
        std::mem::take(&mut *self.message.borrow_mut())
    }

    /// Refuses, in words to show, what acts on the file `index` while a page hides it.
    pub(super) fn state_in_view(&self, index: usize) -> Result<(), String> {
        if !self.file_hidden() {
            return Ok(());
        }
        let name = self.editors[index].title();
        Err(format!(
            "{name} is behind a page, so nothing was done to it"
        ))
    }

    /// The open documents, with the one in front of the current view as the hint.
    pub(crate) fn state_shell(&self) -> Shell {
        self.state_shell_for(&self.all_problems())
    }

    /// Takes in the records of what stopped, as opening the workspace does.
    #[cfg(test)]
    pub(crate) fn recover_for_test(&mut self) {
        let root = self.workspace.root().to_path_buf();
        self.recover_stopped(&crate::hold::folder_of(&root));
    }

    /// What opens a link, in place of this machine's own.
    #[cfg(test)]
    pub(crate) fn link_opener_for_test(&mut self, program: &str) {
        self.system_browser = vec![program.into()];
    }

    /// The person put `language`'s offer off, whatever this machine has.
    #[cfg(test)]
    pub(crate) fn no_offer_for_test(&mut self, language: &str) {
        self.not_now.push(language.into());
    }

    /// A browser that isn't on this machine, for windows that could show one.
    #[cfg(test)]
    pub(crate) fn browser_for_test(&mut self, program: &str) {
        self.settings.browser = Some(vec![program.into()]);
    }

    /// The tab the frames have in front.
    #[cfg(test)]
    pub(crate) fn frames_front(&self) -> Option<ObjectId> {
        Some(self.dock.sessions.get(self.dock.active?)?.object)
    }

    /// Puts something Cellix waits on at the foot.
    #[cfg(test)]
    pub(crate) fn busy_for_test(&mut self, words: Option<&'static str>) {
        self.source.busy = words;
    }

    /// The bar and the watched lines use one merged set of task and language diagnostics.
    pub(crate) fn state_shell_for(&self, problems: &HashMap<PathBuf, Vec<Diagnostic>>) -> Shell {
        let root = self.workspace.root();
        let tabs = (self.editors.iter().enumerate())
            .map(|(index, editor)| {
                // A tab with no file has no path: its title would be taken for a file's.
                let path = editor.buffer.path().map_or_else(String::new, |path| {
                    path.strip_prefix(root)
                        .unwrap_or(path)
                        .to_string_lossy()
                        .into_owned()
                });
                Tab {
                    id: editor.object,
                    label: editor.title(),
                    path,
                    dirty: editor.buffer.is_dirty(),
                    remote: self.tab_is_remote(index),
                    incomplete: editor.buffer.incomplete(),
                    preview: editor.pdf.as_ref().map(|_| cellix_wire::preview::Kind::Pdf),
                    facts: Some(Facts {
                        language: Self::status_language(editor).into(),
                        tabs: editor.indentation.tabs,
                        indent: u32::try_from(editor.indentation.size).unwrap_or(u32::MAX),
                        final_newline: Self::ends_line(editor),
                        tracking: editor.tracking,
                        writing: editor.rendered,
                        wrap: editor.wrap || editor.rendered,
                        sticky: editor.sticky_lines.min(usize::from(u8::MAX)) as u8,
                        served: self.language_served(editor),
                        formats: self.language_formats(editor),
                        map: editor.minimap_on && !editor.rendered,
                        read_only: editor.buffer.read_only,
                    }),
                }
            })
            .collect();
        Shell {
            revision: 0,
            tabs,
            active: self.editors.get(self.active()).map(|e| e.object),
            root: (root.file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            branch: self.branch.clone(),
            memory_tip: self.memory_tip().map(Into::into),
            page_numbers: self.settings.page_line_numbers == Some(true),
            wide_pages: self.settings.reading_width == Some(false),
            steady_caret: self.settings.cursor_blink == Some(false),
            pane_left: self.pane_side_left(),
            change_waits: self.state_change_waiting().is_some(),
            opens_comments: self.exercising,
            newer: self.installed.newer.as_deref().map(Into::into),
            start: (self.editors.is_empty()).then(|| Box::new(self.start_facts())),
            consent: self.consent().map(|ask| Box::new(ask.trimmed())),
            changed_files: self.changed_count() as u16,
            waits: (self.waiting()).map(|words| {
                Box::new(cellix_wire::state::Waits(words.chars().take(256).collect()))
            }),
            // The state route has no Neovim input yet. Use the built-in
            // parser for "vim" even where this view has an idle Neovim.
            vim: self.settings.keymap.as_deref() == Some("vim"),
            preview: self.view.state_image.as_ref().map(|(id, path)| {
                Box::new(cellix_wire::preview::Side {
                    id: *id,
                    kind: if path
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
                    {
                        cellix_wire::preview::Kind::Pdf
                    } else {
                        cellix_wire::preview::Kind::Image
                    },
                    label: path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .chars()
                        .take(256)
                        .collect(),
                })
            }),
            programs: self.state_programs(),
            layouts: Box::new(cellix_wire::layouts::List {
                saved: self.state_layouts(),
                opened: u16::try_from(self.dock.splits.layout).unwrap_or(0),
                standing: self.state_pane(),
            }),
            // The view's, which Desktop's keyboard replaces (`use_keyboard`), in an order that
            // encodes the same each time.
            keybindings: (self.settings.keybindings.iter())
                .map(|(name, keys)| (name.clone(), keys.clone()))
                .collect(),
            problems: Self::problem_counts(problems),
            plan: self.state_plan().map(Box::new),
            ports: self
                .view
                .state_ports
                .then(|| self.port_rows().into_boxed_slice()),
            problem_list: self.state_problems(problems),
            agents: self.state_agents(),
            remote: None,
            disabled_starters: Default::default(),
            tracked: self
                .editors
                .iter()
                .filter(|e| e.tracking && e.dialect().is_writing() && e.notebook.is_none())
                .map(|e| (e.object, e.suggestions().len() as u32))
                .collect(),
        }
    }

    fn state_plan(&self) -> Option<cellix_wire::state::Plan> {
        let waiting = self.plan.as_ref()?;
        let editor = self
            .editors
            .iter()
            .find(|e| e.buffer.path() == Some(&waiting.path))?;
        Some(cellix_wire::state::Plan {
            request: waiting.request,
            document: editor.object,
            revision: editor.buffer.revision(),
            author: self.agents.plan_author().unwrap_or("An agent").into(),
            comments: self.plan_comments().len() as u32,
            preview: self.plan_fan_words().map(|words| (words, self.fanout.mode)),
        })
    }

    /// The plan is shared. Each window must answer what it saw, even when a
    /// second request names the same file or another window edited it.
    pub(crate) fn state_checked_plan(
        &mut self,
        seen: &cellix_wire::state::Plan,
    ) -> Result<String, String> {
        if self.state_plan().as_ref() != Some(seen) || self.handing_off() {
            return Err("The plan changed or was answered. Check it again".into());
        }
        let path = &self.plan.as_ref().unwrap().path;
        let buffer = self.state_buffer(seen.document).unwrap();
        let disk =
            std::fs::read_to_string(path).map_err(|_| "The plan cannot be read. Check it again")?;
        if buffer.incomplete()
            || buffer.differs_on_disk()
            || (!buffer.is_dirty() && disk != buffer.text())
        {
            return Err("The plan changed on disk or is still loading. Check it again".into());
        }
        Ok(disk)
    }

    pub(crate) fn state_decide_plan(
        &mut self,
        seen: &cellix_wire::state::Plan,
        decision: cellix_wire::state::PlanDecision,
    ) -> Result<(), String> {
        use cellix_wire::state::PlanDecision;
        let disk = self.state_checked_plan(seen)?;
        let path = &self.plan.as_ref().unwrap().path;
        let answer = match decision {
            PlanDecision::Machines | PlanDecision::On { .. } => {
                return Err("Check the machine before approving".into());
            }
            PlanDecision::Approve(mode) => {
                match (mode, &seen.preview) {
                    (Some(mode), Some(_)) => self.fanout.mode = mode,
                    (None, None) => {}
                    _ => return Err("Check how the plan will run before approving".into()),
                }
                Decision::Approve(self.plan_as_approved_with(Some(&disk)))
            }
            PlanDecision::SendBack(note) => Decision::SendBack(self.plan_feedback(path, &note)),
        };
        self.finish_plan(answer);
        Ok(())
    }

    /// The workspace's problems as the status bar counts them: the errors, and the rest.
    fn problem_counts(found: &HashMap<PathBuf, Vec<Diagnostic>>) -> (u32, u32) {
        let all = found.values().map(Vec::len).sum::<usize>();
        let errors = (found.values().flatten())
            .filter(|item| item.severity == 1)
            .count();
        let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        (count(errors), count(all - errors))
    }

    /// Takes what a language server found in `path`, as its report does, for tests.
    #[cfg(test)]
    pub(crate) fn put_diagnostics(&mut self, path: PathBuf, items: Vec<Diagnostic>) {
        self.lsp_event(LspEvent::Diagnostics(path, items));
    }

    /// The side pane's programs in its order, with what their tabs are drawn from (1.30).
    fn state_programs(&self) -> Vec<ProgramTab> {
        let sessions = &self.dock.sessions;
        let names = crate::dock::names_of(sessions);
        let mut agents: HashMap<usize, String> = (self.agent_rows().into_iter())
            .filter_map(|row| Some((self.agent_tab(&row.session)?, row.session)))
            .collect();
        (sessions.iter().zip(names).enumerate())
            .map(|(at, (session, (label, whole)))| ProgramTab {
                id: session.object,
                label,
                whole,
                serial: session.serial(),
                name: session.name.clone(),
                agent: session.agent_in_front().map(str::to_string),
                shell: session.shell,
                task: session.task(),
                browser: session.browser,
                running: session.running_program().is_some(),
                exited: session.exited,
                context: (session.usage.as_ref()).and_then(|u| u.percent()),
                mark: session.mark().map(|mark| match mark {
                    crate::dock::TabMark::Working => Mark::Working,
                    crate::dock::TabMark::NeedsYou { question: false } => Mark::NeedsYou,
                    crate::dock::TabMark::NeedsYou { question: true } => Mark::Question,
                    crate::dock::TabMark::Done => Mark::Done,
                    crate::dock::TabMark::Failed => Mark::Failed,
                }),
                acp: session.acp.is_some(),
                helper: !session.tabbed,
                session: agents.remove(&at),
                was: session.was,
            })
            .collect()
    }

    /// Numbers the lines of the programs in `watched`, and stops numbering the rest.
    pub(crate) fn state_count(&mut self, watched: &std::collections::HashSet<ObjectId>) {
        for session in &mut self.dock.sessions {
            session.count_lines(watched.contains(&session.object));
        }
    }

    /// A program a state window shows has been looked at: a turn it finished there is seen, as
    /// with a tab in front on frames (`see_front_tab`).
    pub(crate) fn state_saw(&mut self, watched: &std::collections::HashSet<ObjectId>) -> bool {
        let mut seen = false;
        for session in &mut self.dock.sessions {
            if watched.contains(&session.object) && std::mem::take(&mut session.done_unseen) {
                if let Some(id) = &session.agent_session {
                    self.agents.unseen.remove(id);
                }
                seen = true;
            }
        }
        seen
    }

    /// Typing and sending a comment both give the acting window control of program sizes.
    pub(crate) fn claim_program_sizes(
        &mut self,
        sizes: &std::collections::HashMap<ObjectId, (u16, u16)>,
    ) {
        if self.views.programs_by != Some(self.views.current) {
            self.views.programs_by = Some(self.views.current);
            let cell = self.cell_size();
            for session in &mut self.dock.sessions {
                if let Some(size) = sizes.get(&session.object) {
                    session.resize(*size, cell);
                }
            }
        }
    }

    /// An action of the acting state window on program `id` (1.30): a key, paste or press
    /// goes to it as the frame route's would, and makes this window the one that sizes the
    /// programs, each to the size its area last asked for (`sizes`); a size asked goes to the
    /// program only while it is. Refused, with the reason, where the program is gone or the
    /// action isn't one this server takes yet.
    pub(crate) fn state_program_act(
        &mut self,
        id: ObjectId,
        action: &cellix_wire::state::Action,
        sizes: &std::collections::HashMap<ObjectId, (u16, u16)>,
    ) -> Result<(), String> {
        use cellix_wire::state::Action;
        let at = (self.dock.sessions.iter())
            .position(|s| s.object == id)
            .ok_or("That program has closed")?;
        // An inactive agent tab needn't be watched. Resolve the object
        // the pointer landed on, never the active tab of some other window.
        if let Action::DropFile(name) = action {
            let root = self.workspace.root();
            let path = root.join(name);
            if !self.dock.sessions[at].agent() || self.dock.sessions[at].task() {
                return Err("Drop the file on a running agent".into());
            }
            if !Path::new(name)
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
                || !path.is_file()
                || !path
                    .canonicalize()
                    .and_then(|p| root.canonicalize().map(|r| p.starts_with(r)))
                    .unwrap_or(false)
            {
                return Err("That file isn't in the workspace".into());
            }
            let words = self.context_words(&path);
            self.claim_program_sizes(sizes);
            let session = &mut self.dock.sessions[at];
            return session
                .paste_names(&words)
                .map_err(|why| why.said(&session.name));
        }
        let presses = match action {
            Action::Key { .. } | Action::Paste(_) => true,
            Action::Mouse { kind, .. } => !matches!(kind, cellix_wire::MouseKind::Move),
            _ => false,
        };
        if presses {
            self.claim_program_sizes(sizes);
        }
        let session = &mut self.dock.sessions[at];
        match action {
            Action::Key { key, mods } => session.key(cellix_wire::key_event(*key, *mods)),
            Action::Paste(text) => {
                let given = session.paste(text);
                given.map_err(|why| why.said(&session.name))?;
            }
            Action::Mouse {
                kind,
                column,
                row,
                fine,
                mods,
            } => match mouse_kind(*kind) {
                MouseKind::ScrollUp => session.wheel(true, (*column, *row), *fine),
                MouseKind::ScrollDown => session.wheel(false, (*column, *row), *fine),
                kind => {
                    // Text it selects is the window's own to copy, not the server's.
                    session.mouse(kind, (*column, *row), *fine, mods.shift);
                }
            },
            Action::Resize { columns, rows } => {
                self.view.program_size = Some((*columns, *rows));
                if self.views.programs_by == Some(self.views.current) {
                    let cell = self.cell_size();
                    self.dock.sessions[at].resize((*columns, *rows), cell);
                }
            }
            Action::Focus(keys) => session.tell_keys(*keys),
            _ => return Err("Not something this server does".into()),
        }
        Ok(())
    }

    /// What Find finds in program `id` (1.30): every match in its history and screen, as
    /// the frame route's Find looks, by line number in the numbering it's in now, with that
    /// numbering's epoch. Refused where the program is gone, has no terminal, or the query
    /// can't be read.
    pub(crate) fn state_program_find(
        &self,
        id: ObjectId,
        query: &str,
        options: cellix_core::pattern::Options,
    ) -> Result<(u32, Vec<cellix_wire::state::program::Found>), String> {
        use cellix_core::pattern::char_ranges;
        let session = self.state_session(id).ok_or("That program has closed")?;
        if session.acp.is_some() {
            return Err("Find isn't in this tab".into());
        }
        let matcher = options.matcher(query)?;
        let lines = session.lines();
        let mut starts = Vec::with_capacity(lines.len());
        let mut at = 0;
        for line in &lines {
            starts.push(at);
            at += line.chars().count() + 1;
        }
        let head = session.program_head();
        // The text's first line is the oldest of its history.
        let first = i64::from(head.base) - i64::from(session.history());
        let found = char_ranges(&matcher, &lines.join("\n"), FOUND_MOST)
            .into_iter()
            .filter_map(|(start, end)| {
                let line = starts.partition_point(|s| *s <= start).saturating_sub(1);
                let column = start - starts.get(line).copied().unwrap_or(0);
                let room = lines.get(line).map_or(0, |l| l.chars().count());
                let columns = (end - start).min(room.saturating_sub(column)).max(1);
                Some(cellix_wire::state::program::Found {
                    line: u32::try_from(first + line as i64).ok()?,
                    column: u16::try_from(column).ok()?,
                    columns: u16::try_from(columns).ok()?,
                })
            })
            .collect();
        Ok((head.epoch, found))
    }

    /// A program in the side pane by its identity on the state route.
    pub(crate) fn state_session(&self, id: ObjectId) -> Option<&crate::dock::Session> {
        self.dock.sessions.iter().find(|s| s.object == id)
    }

    /// Count only text in this window's selection, never an editor's frame selection.
    /// Endpoints are character positions so even lines outside its cache can be selected.
    pub(crate) fn state_selected_words(
        &self,
        id: ObjectId,
        revision: u64,
        spans: Option<&[cellix_wire::state::Match]>,
    ) -> Option<u64> {
        let editor = &self.editors[self.state_index(id)?];
        if !editor.rendered || editor.buffer.revision() != revision {
            return None;
        }
        let Some(spans) = spans else {
            return editor
                .selected_words(&editor.buffer.text())
                .map(|n| n as u64);
        };
        let rope = editor.buffer.rope();
        let at = |(line, col): (u32, u32)| {
            let line = line as usize;
            let col = col as usize;
            (col <= rope.get_line(line)?.len_chars()).then(|| rope.line_to_char(line) + col)
        };
        // Require ordered, disjoint ranges. Overlaps could multiply the file's size.
        let mut last = 0;
        let mut text = String::new();
        for span in spans {
            let (start, end) = (at(span.from)?, at(span.to)?);
            if start < last || end <= start {
                return None;
            }
            if !text.is_empty() {
                text.push('\n');
            }
            text.extend(rope.slice(start..end).chars());
            last = end;
        }
        editor.selected_words(&text).map(|n| n as u64)
    }

    pub(crate) fn state_document_words(&self, id: ObjectId) -> Option<(u64, u64, bool)> {
        let editor = &self.editors[self.state_index(id)?];
        if !editor.rendered {
            return None;
        }
        let (all, paper) = editor.document_words(&self.editors);
        Some((editor.buffer.revision(), all as u64, paper))
    }

    pub(super) fn state_show_image(&mut self, path: &std::path::Path) {
        if self
            .view
            .state_image
            .as_ref()
            .is_none_or(|(_, old)| old != path)
        {
            self.view.state_image = Some((crate::editor::next_object(), path.to_path_buf()));
        }
    }

    /// The command line can have opened a picture before the first
    /// window attached. Take its path only. This view has its own watch.
    pub(crate) fn state_initial_image(&mut self) {
        if self.dock.open
            && self.dock.front == Front::Pdf
            && let Some(picture) = self.dock.pdf.as_ref().filter(|p| p.is_image())
        {
            let path = picture.path.clone();
            self.state_show_image(&path);
        }
    }

    pub(crate) fn state_image_id(&self) -> Option<ObjectId> {
        self.view.state_image.as_ref().map(|(id, _)| *id)
    }

    pub(crate) fn state_preview_path(&self, id: ObjectId) -> Option<&std::path::Path> {
        if let Some((key, path)) = &self.view.state_image
            && *key == id
        {
            return Some(path.as_path());
        }
        self.editors
            .get(self.state_index(id)?)?
            .pdf
            .as_ref()
            .map(|p| p.path.as_path())
    }

    /// The notebook of document `id`, a number that changes with what its page shows, and its
    /// kernel.
    pub(crate) fn state_notebook(&self, id: ObjectId) -> Option<crate::server::Book<'_>> {
        let editor = &self.editors[self.state_index(id)?];
        Some(crate::server::Book {
            book: editor.notebook.as_ref()?,
            stamp: editor.page_stamp(),
            kernel: self.kernel_of(editor)?,
        })
    }

    /// Tests check no spelling unless they ask.
    #[cfg(test)]
    pub(crate) fn check_spelling(&mut self) {
        self.spell_on = true;
    }

    /// What the bibliographies of document `id` have to cite, as the list a window shows.
    pub(crate) fn state_citations(
        &self,
        id: ObjectId,
    ) -> Result<Vec<cellix_wire::git::Row>, String> {
        let index = self.state_index(id).ok_or("That file was closed")?;
        let found = self.citations(index);
        if found.is_empty() {
            return Err(NO_BIBLIOGRAPHY.into());
        }
        let row = |(label, note): (String, String)| cellix_wire::git::Row {
            label,
            note: note.chars().take(300).collect(),
            apart: false,
        };
        Ok(found.into_iter().take(MOST_CITATIONS).map(row).collect())
    }

    /// The documents state windows have open now, whose words are checked as a page's are.
    /// One too long to be a page isn't, as it's shown as its source.
    pub(crate) fn state_proofread(&mut self, mut watched: Vec<ObjectId>) {
        watched.retain(|id| {
            self.state_buffer(*id)
                .is_some_and(|b| b.rope().len_bytes() as u64 <= cellix_components::document::MOST)
        });
        self.state_pages = watched;
    }

    /// What Enter puts in at each of `selections` in document `id`, as the editor types it.
    pub(crate) fn state_line_breaks(
        &self,
        id: ObjectId,
        selections: &cellix_core::Selections,
    ) -> Option<Vec<(String, usize)>> {
        Some(self.editors[self.state_index(id)?].line_breaks(selections))
    }

    /// What the spell check found in `id` as it is now: none until this revision has been
    /// checked.
    pub(crate) fn state_spelling(&self, id: ObjectId) -> Option<cellix_wire::state::Spelling> {
        let editor = &self.editors[self.state_index(id)?];
        let revision = editor.buffer.revision();
        if editor.spelled != Some(revision) {
            return None;
        }
        let rope = editor.buffer.rope();
        let flags = (editor.current_issues().iter())
            .take(MOST_FLAGS)
            .map(|issue| cellix_wire::state::Flag {
                start: rope.char_to_byte(issue.start) as u64,
                end: rope.char_to_byte(issue.end) as u64,
                spelling: issue.spelling,
                fixes: issue.fixes.clone(),
            })
            .collect();
        Some(cellix_wire::state::Spelling {
            id,
            revision,
            flags,
        })
    }

    /// Adds a word to the dictionary for the acting window.
    pub(crate) fn state_learn(&mut self, word: &str) -> Result<(), String> {
        let word = word.trim();
        if word.is_empty() || word.chars().count() > 100 || word.chars().any(char::is_control) {
            return Err("That word can't go in the dictionary".into());
        }
        self.learn(word);
        Ok(())
    }

    /// The paper `id` is, with its project as it was read at the last save.
    pub(crate) fn state_paper(&self, id: ObjectId) -> Option<crate::server::PaperRead<'_>> {
        let editor = &self.editors[self.state_index(id)?];
        Some(crate::server::PaperRead {
            path: editor.buffer.path(),
            project: editor.paper()?,
        })
    }

    /// Lines `first` to `last` of document `id`, where they're a piece only LaTeX can draw and
    /// `digest` is of their words: where its picture is kept. One that isn't built is asked for.
    pub(crate) fn state_drawn(
        &self,
        id: ObjectId,
        (first, last): (u32, u32),
        digest: u64,
    ) -> Option<(PathBuf, u64)> {
        let editor = &self.editors[self.state_index(id)?];
        editor.drawn_piece((first as usize, last as usize), digest)
    }

    /// A press on the notebook `target`, from a window that showed its page.
    pub(crate) fn state_cells(
        &mut self,
        target: ObjectId,
        press: cellix_wire::notebook::Press,
    ) -> Result<(), String> {
        let index = self.state_index(target).ok_or("That file was closed")?;
        self.state_in_view(index)?;
        if self.panes.is_empty() {
            return Err("No pane to run it in".into());
        }
        self.in_front(Some(index), |app| {
            app.as_let_through(|app| app.window_cells(press))
        })
    }

    /// Read the target from this revision on the host. A source change while
    /// the request was travelling cannot turn the press into another open.
    pub(crate) fn state_page_link(
        &mut self,
        id: ObjectId,
        revision: u64,
        at: u64,
        copy: bool,
    ) -> Result<Option<cellix_wire::state::Change>, String> {
        use cellix_wire::state::Change;
        let index = self.state_index(id).ok_or("That file was closed")?;
        self.state_in_view(index)?;
        let editor = &self.editors[index];
        let rope = editor.buffer.rope();
        if !editor.rendered
            || editor.buffer.revision() != revision
            || at >= rope.len_bytes() as u64
            || rope.char_to_byte(rope.byte_to_char(at as usize)) != at as usize
        {
            return Err("The page changed. Press the link again".into());
        }
        let link = editor
            .page_link(rope.byte_to_char(at as usize))
            .ok_or("There's no link here")?;
        let linked = match self.resolve_page_link(editor, link)? {
            links::Linked::Reference(_, _, key, _) if copy => {
                self.say("Copied the link");
                return Ok(Some(Change::Copy { id, text: key }));
            }
            links::Linked::Reference(path, line, ..) => links::Linked::File(path, Some(line)),
            linked => linked,
        };
        match linked {
            links::Linked::Web(address) => {
                if copy {
                    self.say("Copied the link");
                    return Ok(Some(Change::Copy { id, text: address }));
                }
                if !cellix_components::links::web_address(&address) {
                    return Err("This window only opens http and https links".into());
                }
                self.open_page(address);
                Ok(None)
            }
            links::Linked::File(path, line) => {
                if !path.is_file() {
                    return Err(format!("No file called {} here", self.relative(&path)));
                }
                if copy {
                    self.say("Copied the path");
                    return Ok(Some(Change::Copy {
                        id,
                        text: path.display().to_string(),
                    }));
                }
                self.open(&path)
                    .map_err(|e| format!("Could not open {}: {e}", self.relative(&path)))?;
                let opened = self.state_id_of(&path).ok_or("That file was closed")?;
                Ok(Some(Change::Opened {
                    id: opened,
                    line: line.map(|n| n.min(u32::MAX as usize) as u32),
                }))
            }
            _ => Err("There's no link here".into()),
        }
    }

    /// What a state window has selected in document `id`, for Claude Code. One of a text that
    /// has changed since says nothing: the window tells it again once it has the change.
    pub(crate) fn state_standing(&mut self, id: ObjectId, revision: u64, (from, to): (u64, u64)) {
        let Some(editor) = self.state_index(id).map(|i| &self.editors[i]) else {
            return;
        };
        let rope = editor.buffer.rope();
        if editor.buffer.revision() != revision || from > to || to > rope.len_bytes() as u64 {
            return;
        }
        let char_at = |at: u64| rope.byte_to_char(at as usize);
        self.stands = Self::ide_range(editor, char_at(from), char_at(to));
    }

    pub(crate) fn state_mention(
        &mut self,
        id: ObjectId,
        revision: u64,
        from: u64,
        to: u64,
    ) -> Result<(), String> {
        let index = self.state_index(id).ok_or("That file was closed")?;
        self.state_in_view(index)?;
        let buffer = &self.editors[index].buffer;
        let rope = buffer.rope();
        let boundary = |at: u64| {
            at <= rope.len_bytes() as u64
                && rope.char_to_byte(rope.byte_to_char(at as usize)) == at as usize
        };
        if buffer.revision() != revision || from >= to || !boundary(from) || !boundary(to) {
            return Err("The selection changed. Select the words again".into());
        }
        let line = |at| rope.byte_to_line(at as usize);
        self.mention_lines(index, line(from), line(to))?;
        Ok(())
    }

    pub(crate) fn state_buffer(&self, id: ObjectId) -> Option<&Buffer> {
        self.state_index(id).map(|i| &self.editors[i].buffer)
    }

    /// The highlighter's spans over line `line` of document `id` as it is now, when known.
    pub(crate) fn state_line_spans(
        &self,
        id: ObjectId,
        line: usize,
        out: &mut Vec<cellix_lang::Span>,
    ) -> bool {
        (self.state_index(id)).is_some_and(|i| self.editors[i].line_spans(line, out))
    }

    /// Whether no highlighter reads the document: it has no colours to wait for.
    pub(crate) fn state_plain(&self, id: ObjectId) -> bool {
        let buffer = self.state_buffer(id);
        (buffer.and_then(|b| b.path()))
            .is_none_or(|path| cellix_lang::Registry::language_name(path).is_none())
    }

    pub(crate) fn state_line_brackets(
        &self,
        id: ObjectId,
        line: usize,
        out: &mut Vec<(usize, Option<usize>)>,
    ) {
        if let Some(i) = self.state_index(id) {
            self.editors[i].line_brackets(line, out);
        }
    }

    pub(crate) fn state_line_change(
        &self,
        id: ObjectId,
        line: usize,
    ) -> Option<cellix_review::LineChange> {
        self.editors[self.state_index(id)?].line_change(line)
    }

    /// Document `id`, for a map of it beside its code.
    pub(crate) fn state_mapped(&self, id: ObjectId) -> Option<&crate::editor::Editor> {
        let editor = &self.editors[self.state_index(id)?];
        (editor.minimap_on && !editor.rendered).then_some(editor)
    }

    /// Where the code of document `id` folds, for a window that shows it as it's written.
    pub(crate) fn state_folds(&self, id: ObjectId) -> std::rc::Rc<[cellix_wire::state::Fold]> {
        (self.state_index(id)).map_or_else(Default::default, |i| self.editors[i].wire_folds())
    }

    pub(super) fn state_index(&self, id: ObjectId) -> Option<usize> {
        self.editors.iter().position(|e| e.object == id)
    }

    /// Bytes `at..at + remove` of document `id` become `insert`, as one undo step. Refused,
    /// with the reason, where the document can't take it.
    pub(crate) fn state_edit(
        &mut self,
        id: ObjectId,
        at: u64,
        remove: u64,
        insert: &str,
    ) -> Result<(), String> {
        self.state_edit_group(id, at, remove, insert, false)
    }

    pub(crate) fn state_edit_group(
        &mut self,
        id: ObjectId,
        at: u64,
        remove: u64,
        insert: &str,
        append: bool,
    ) -> Result<(), String> {
        let index = self.state_index(id).ok_or("That file was closed")?;
        self.state_in_view(index)?;
        let editor = &mut self.editors[index];
        if editor.buffer.read_only || editor.pdf.is_some() {
            return Err(format!("{} is read only", editor.title()));
        }
        // While the rest of a large file is still coming, an edit goes in as typing does
        // in a window: the text that arrives comes after it, and saving waits for all of it.
        let rope = editor.buffer.rope();
        let end = at
            .checked_add(remove)
            .ok_or("That place isn't in the file any more")?;
        let (at, end) = (at as usize, end as usize);
        let boundary = |byte: usize| {
            byte <= rope.len_bytes() && {
                let c = rope.byte_to_char(byte);
                rope.char_to_byte(c) == byte
            }
        };
        if !boundary(at) || !boundary(end) {
            return Err("That place isn't in the file any more".into());
        }
        let (start, stop) = (rope.byte_to_char(at), rope.byte_to_char(end));
        if start == stop && insert.is_empty() {
            return Ok(());
        }
        if append && start == stop {
            editor
                .buffer
                .continue_typing_at(&mut editor.selections, start, insert.to_string());
        } else {
            editor
                .buffer
                .edit_ranges(&mut editor.selections, &[(start, stop, insert.to_string())]);
        }
        Ok(())
    }

    pub(crate) fn state_tracks(&self, id: ObjectId) -> bool {
        self.state_index(id).is_some_and(|index| {
            let editor = &self.editors[index];
            editor.tracking && editor.dialect().is_writing() && editor.notebook.is_none()
        })
    }

    /// The window names its own file and caret. Leave the shared editor's
    /// caret alone while making or settling suggestions in the document.
    pub(crate) fn state_track_step(
        &mut self,
        id: ObjectId,
        selections: &mut cellix_core::Selections,
        step: &cellix_wire::state::CaretStep,
    ) -> Result<Option<String>, String> {
        use cellix_wire::state::CaretStep;
        let index = self.state_index(id).ok_or("That file was closed")?;
        self.state_in_view(index)?;
        let editor = &mut self.editors[index];
        if editor.notebook.is_some() {
            return Err("Track Changes is off here: it doesn't cover notebooks yet".into());
        }
        if !editor.dialect().is_writing() || editor.pdf.is_some() {
            return Err("Track Changes is for writing documents".into());
        }
        if editor.buffer.read_only && !matches!(step, CaretStep::StepChange { .. }) {
            return Err(format!("{} is read only", editor.title()));
        }
        match step {
            CaretStep::Track(on) => {
                if editor.tracking == *on {
                    return Ok(None);
                }
                if !editor.buffer.is_dirty() && editor.buffer.differs_on_disk() {
                    return Err("File changed on disk. Reload before changing tracking".into());
                }
                let message = self.toggle_tracking_at(index);
                Ok(Some(message.into()))
            }
            CaretStep::StepChange { forward } => {
                let found =
                    cellix_doc::changes::find(&editor.buffer.text(), editor.change_syntax());
                if found.is_empty() {
                    return Err("No suggestions in this document".into());
                }
                let head = selections.primary().head;
                let next = if *forward {
                    found.iter().position(|c| c.start > head).unwrap_or(0)
                } else {
                    found
                        .iter()
                        .rposition(|c| c.start < head)
                        .unwrap_or(found.len() - 1)
                };
                selections.set_single(cellix_core::Selection::cursor(found[next].start));
                Ok(Some(format!("Suggestion {} of {}", next + 1, found.len())))
            }
            _ => editor.state_suggestion(selections, step),
        }
    }

    /// Apply all the window's ranges as one undo step. Keep the shared
    /// editor's own selections in place, as for a single state edit.
    pub(crate) fn state_caret_edit(
        &mut self,
        id: ObjectId,
        edits: &[(usize, usize, String)],
    ) -> Result<(), String> {
        let index = self.state_index(id).ok_or("That file was closed")?;
        self.state_in_view(index)?;
        let editor = &mut self.editors[index];
        if editor.buffer.read_only || editor.pdf.is_some() {
            return Err(format!("{} is read only", editor.title()));
        }
        editor.buffer.edit_ranges(&mut editor.selections, edits);
        Ok(())
    }

    /// Find's Replace in document `id` (1.39), as the frame route's bar replaces: where `query`
    /// matches with `options`, the words become `with`, a regular expression's groups put in.
    /// `only`, bytes from and to as they are now, is replaced only where the query still
    /// matches exactly there; None replaces every match, as one undo step, the text from the
    /// first to the last sent as one splice. Where changes are tracked, each is a suggestion.
    /// Says how many it replaced.
    pub(crate) fn state_replace(
        &mut self,
        id: ObjectId,
        (query, options): (&str, cellix_core::pattern::Options),
        with: &str,
        only: Option<(u64, u64)>,
    ) -> Result<usize, String> {
        let index = self.state_index(id).ok_or("That file was closed")?;
        self.state_in_view(index)?;
        let matcher = options.matcher(query)?;
        let editor = &self.editors[index];
        let text = editor.buffer.text();
        let tracking = editor.tracking.then(|| editor.change_syntax());
        let becomes = |found: &str| {
            let new = options.replacement(&matcher, found, with);
            match tracking {
                Some(syntax) => cellix_doc::changes::mark(found, &new, syntax),
                None => new,
            }
        };
        let (from, to, insert, count) = match only {
            Some((from, to)) => {
                let (from, to) = (from as usize, to as usize);
                let gone = || "That isn't there any more: find it again".to_string();
                if to > text.len() || !text.is_char_boundary(from) || !text.is_char_boundary(to) {
                    return Err(gone());
                }
                let hit = (matcher.find_at(&text, from))
                    .filter(|hit| hit.start() == from && hit.end() == to && from < to)
                    .ok_or_else(gone)?;
                (from, to, becomes(hit.as_str()), 1)
            }
            None => {
                let hits: Vec<_> = (matcher.find_iter(&text))
                    .filter(|hit| hit.start() < hit.end())
                    .collect();
                let (Some(first), Some(last)) = (hits.first(), hits.last()) else {
                    return Ok(0);
                };
                let (from, to) = (first.start(), last.end());
                let mut insert = String::with_capacity(to - from);
                let mut at = from;
                for hit in &hits {
                    insert.push_str(&text[at..hit.start()]);
                    insert.push_str(&becomes(hit.as_str()));
                    at = hit.end();
                }
                (from, to, insert, hits.len())
            }
        };
        self.state_edit(id, from as u64, (to - from) as u64, &insert)?;
        Ok(count)
    }

    /// Saves document `id` as Save does in a window: through the same writer, its checks and
    /// what follows a save. The current view's pane shows it for that moment only.
    pub(crate) fn state_save(&mut self, id: ObjectId) -> Result<(), String> {
        let index = self.state_index(id).ok_or("That file was closed")?;
        self.state_in_view(index)?;
        let focus = self.view.focus.min(self.panes.len().saturating_sub(1));
        let Some(slot) = self.panes.get_mut(focus) else {
            return Err("No pane to save from".into());
        };
        let was = std::mem::replace(slot, index);
        self.save();
        if let Some(slot) = self.panes.get_mut(focus) {
            *slot = was.min(self.editors.len().saturating_sub(1));
        }
        Ok(())
    }

    /// A background tab has no watched document revision. Closing a tab
    /// shown as dirty can only ask. The question binds its answer to the
    /// actual file and revision, even if a different window answers it.
    pub(crate) fn state_close(
        &mut self,
        id: ObjectId,
        shown_dirty: bool,
    ) -> Result<Option<String>, String> {
        if let Some(index) = self.dock.sessions.iter().position(|s| s.object == id) {
            // As a frame's ×: a question first where what it's doing would stop.
            self.as_person(|app| app.close_session_tab(index));
            return Ok(None);
        }
        let index = self.state_index(id).ok_or("That file was closed")?;
        self.state_in_view(index)?;
        // What has come from its kernel is saved first, or makes it unsaved.
        self.save_results();
        if self.editors[index].buffer.is_dirty() {
            if shown_dirty {
                self.in_front(Some(index), |app| {
                    app.as_person(|app| {
                        if !app.asks_to_stop_cells(Leaving::CloseTab) {
                            app.confirm_leaving(Leaving::CloseTab);
                        }
                    })
                });
                return Ok(None);
            }
            return Err(format!(
                "{} has unsaved changes: save it first",
                self.editors[index].title()
            ));
        }
        // Where it asks, its question stands in every window, and the document until it's answered.
        let cleared = self.as_person(|app| app.clear_to_close(index));
        let Some(closed) = cleared.and_then(|cleared| self.take_tab(cleared)) else {
            return Ok(None);
        };
        if let Some(plan) = &self.plan
            && closed.buffer.path() == Some(plan.path.as_path())
        {
            self.let_plan_go();
        }
        let last = self.editors.len().saturating_sub(1);
        for pane in &mut self.panes {
            if *pane > index {
                *pane -= 1;
            }
            *pane = (*pane).min(last);
        }
        Ok(self.unsent_kept(closed.buffer.path()))
    }

    /// Opens what program `program`'s output names, as a Ctrl+press there does on frames: a
    /// web address as a page, or a file read from the folder the program is in, then the one
    /// it started in, then the workspace's. Says which document a file is.
    pub(crate) fn state_open_from(
        &mut self,
        program: ObjectId,
        name: &str,
    ) -> Result<Option<ObjectId>, String> {
        let folders = (self.state_session(program))
            .ok_or("That program has closed")?
            .folders();
        if name.starts_with("http://") || name.starts_with("https://") {
            self.open_page(name.to_string());
            return Ok(None);
        }
        let found = (folders.iter())
            .find_map(|folder| self.file_named_from(name, folder))
            .or_else(|| self.file_named(name))
            .ok_or_else(|| format!("No file called {name} here"))?;
        let path = found.0;
        self.open(&path)
            .map_err(|e| format!("Could not open {name}: {e}"))?;
        (self.state_id_of(&path))
            .map(Some)
            .ok_or_else(|| format!("{name} isn't a text file"))
    }

    /// The preview or document open for this path in this view.
    pub(crate) fn state_id_of(&self, path: &std::path::Path) -> Option<ObjectId> {
        if let Some((id, opened)) = &self.view.state_image
            && opened == path
        {
            return Some(*id);
        }
        (self.editors.iter())
            .find(|e| e.buffer.path() == Some(path))
            .map(|e| e.object)
    }

    /// What completes the word before byte `at` of document `id`, as typing there on frames
    /// suggests, and how many characters before `at` a picked one takes the place of (1.33).
    /// A state window shows no page, so prose suggests as its text does on frames; `forced`
    /// is Complete's ask, and `symbols` the language server's words, once it has answered.
    pub(crate) fn state_suggest(
        &self,
        id: ObjectId,
        at: u64,
        forced: bool,
        symbols: &[String],
    ) -> Result<(Vec<cellix_lang::complete::Candidate>, usize), String> {
        let index = self.state_index(id).ok_or("That file was closed")?;
        self.state_in_view(index)?;
        let buffer = &self.editors[index].buffer;
        let rope = buffer.rope();
        let at = usize::try_from(at).unwrap_or(usize::MAX);
        if at > rope.len_bytes() || rope.char_to_byte(rope.byte_to_char(at)) != at {
            return Err("That place isn't in the file any more".into());
        }
        let head = rope.byte_to_char(at);
        let Some((items, from)) = self.suggestions_at(index, head, (forced, false), symbols) else {
            return Ok((Vec::new(), 0));
        };
        let start = from.unwrap_or_else(|| buffer.word_at(head).0).min(head);
        Ok((items, head - start))
    }

    /// Asks the language server of document `id`'s language what completes the word before
    /// byte `at`, as a frame's typing does, with the text as it is now: the answer comes as
    /// `state_symbols` under the tag returned, with the document's revision it was asked at.
    /// None where no server runs for it.
    pub(crate) fn state_ask_symbols(&mut self, id: ObjectId, at: u64) -> Option<(u64, u64)> {
        self.state_language_at(id, at, Asking::Words).ok()
    }

    pub(crate) fn state_ask_definition(
        &mut self,
        id: ObjectId,
        at: u64,
    ) -> Result<(u64, u64), String> {
        self.state_language_at(id, at, Asking::Definition)
    }

    pub(super) fn state_language_at(
        &mut self,
        id: ObjectId,
        at: u64,
        asking: Asking,
    ) -> Result<(u64, u64), String> {
        let index = self.state_index(id).ok_or("That file isn't open here")?;
        let editor = &mut self.editors[index];
        if editor.large() {
            return Err("Language tools are unavailable for a large file".into());
        }
        let path = editor
            .buffer
            .path()
            .ok_or("Save the file to use language tools")?
            .to_path_buf();
        let language = Registry::language_name(&path).ok_or("No language server for this file")?;
        let client = self
            .servers
            .get_mut(language)
            .ok_or_else(|| format!("No language server for {language}"))?;
        let rope = editor.buffer.rope();
        let at = usize::try_from(at)
            .ok()
            .filter(|at| *at <= rope.len_bytes())
            .ok_or("The file changed")?;
        let head = rope.byte_to_char(at);
        if rope.char_to_byte(head) != at {
            return Err("The file changed".into());
        }
        let line = rope.char_to_line(head);
        let column = head - rope.line_to_char(line);
        // The server answers about the text it holds: the letter just typed goes first.
        let revision = editor.buffer.revision();
        if editor.synced != revision {
            client.change(&path, &editor.buffer.text());
            editor.synced = revision;
        }
        self.state_symbols_asked += 1;
        let tag = self.state_symbols_asked;
        let utf16 = (rope.slice(rope.line_to_char(line)..head).chars())
            .map(char::len_utf16)
            .sum();
        match asking {
            Asking::Words => client.completion_for(&path, line, column, tag),
            Asking::Definition => client.definition_for(&path, line, column, utf16, tag),
            Asking::For(mut ask) => {
                // The fixes offered are for the problems on the caret's line.
                if let Ask::Fixes(problems) = &mut ask {
                    let here = (self.diagnostics.get(&path).into_iter().flatten())
                        .filter(|d| d.line == line);
                    problems
                        .extend(here.map(|d| (d.line, d.column, d.message.clone(), d.severity)));
                }
                client.ask_for(tag, &path, (line, column, utf16), ask);
            }
        }
        Ok((tag, revision))
    }

    /// The language server's words for the ask tagged `tag`, once they've come.
    pub(crate) fn state_symbols_for(&self, tag: u64) -> Option<&[String]> {
        (self.state_symbols.iter())
            .find(|(t, _)| *t == tag)
            .map(|(_, words)| words.as_slice())
    }

    /// Opens a file from the workspace's folder, and says which document it is.
    pub(crate) fn state_open(&mut self, name: &str) -> Result<ObjectId, String> {
        let path = self.workspace.root().join(name);
        self.open(&path)
            .map_err(|e| format!("Could not open {name}: {e}"))?;
        self.state_id_of(&path)
            .ok_or_else(|| format!("{name} isn't a text file"))
    }
}

/// What to ask a file's language server about a place.
pub(super) enum Asking {
    Words,
    Definition,
    For(Ask),
}

pub(crate) struct DefinitionReply {
    pub tag: u64,
    pub result: Result<cellix_wire::state::Definition, String>,
}

/// The most matches Find in a program sends, as the frame route's Find keeps.
const FOUND_MOST: usize = 10_000;

/// The wire's mouse kind as the input's.
fn mouse_kind(kind: cellix_wire::MouseKind) -> MouseKind {
    use cellix_wire::MouseKind as Wire;
    match kind {
        Wire::Left => MouseKind::Left,
        Wire::Middle => MouseKind::Middle,
        Wire::Right => MouseKind::Right,
        Wire::Up => MouseKind::Up,
        Wire::Drag => MouseKind::Drag,
        Wire::Move => MouseKind::Move,
        Wire::ScrollUp => MouseKind::ScrollUp,
        Wire::ScrollDown => MouseKind::ScrollDown,
        Wire::ScrollLeft => MouseKind::ScrollLeft,
        Wire::ScrollRight => MouseKind::ScrollRight,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_vim_setting_reaches_state_even_without_a_frame_parser() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(dunce::canonicalize(dir.path()).unwrap(), (80, 20));
        // With Neovim installed the frame engine has no built-in parser.
        // Exercise that case on hosts with and without the executable.
        app.settings.keymap = Some("vim".into());
        app.vim = None;
        app.neovim = crate::neovim::Neovim::start(&["--clean"]).ok();
        assert!(app.state_shell().vim);
        app.settings.keymap = Some("neovim".into());
        assert!(!app.state_shell().vim);
        app.settings.keymap = Some("simple".into());
        assert!(!app.state_shell().vim);
    }

    /// A tab with no file has an empty path, not its title: a test's output titled untitled
    /// and a file named untitled were one path to a window, which then put the one's place
    /// on the other after a restart (batch 5's review, 11).
    #[test]
    fn a_tab_with_no_file_has_no_path() {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        std::fs::write(root.join("untitled"), "a file\n").unwrap();
        let mut app = App::new(root.clone(), (80, 20));
        app.open(&root.join("untitled")).unwrap();
        let output = Buffer::from_text("$ cargo test\n");
        let editor = Editor::new(output, app.view.measure.clone(), app.registry.clone());
        app.editors.push(editor);
        let shell = app.state_shell();
        let tabs: Vec<_> = (shell.tabs.iter())
            .map(|t| (t.label.as_str(), t.path.as_str()))
            .collect();
        assert_eq!(tabs, [("untitled", "untitled"), ("untitled", "")]);
    }

    /// Find's Replace for a state window (1.39), as the frame route's bar replaces: a regular
    /// expression's groups go in, a match that isn't where it was any more is refused, every
    /// match goes as one undo step, and where changes are tracked each is a suggestion.
    #[test]
    fn a_state_windows_replace_puts_groups_in_refuses_a_moved_match_and_marks_tracked_changes() {
        use cellix_core::pattern::Options;
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        std::fs::write(root.join("a.md"), "two three\nthree two\n").unwrap();
        let mut app = App::new(root.clone(), (80, 20));
        app.open(&root.join("a.md")).unwrap();
        let id = app.state_id_of(&root.join("a.md")).unwrap();
        let text = |app: &App| app.state_buffer(id).unwrap().text();
        let regex = Options {
            regex: true,
            case: true,
            ..Options::default()
        };

        // One match, its group put in.
        let one = app.state_replace(id, ("t(wo|hree)", regex), "T$1", Some((4, 9)));
        assert_eq!(one, Ok(1));
        assert_eq!(text(&app), "two Three\nthree two\n");
        // Where it no longer matches, nothing changes.
        let moved = app.state_replace(id, ("t(wo|hree)", regex), "T$1", Some((4, 9)));
        assert!(moved.is_err(), "{moved:?}");
        let half = app.state_replace(id, ("t(wo|hree)", regex), "T$1", Some((0, 2)));
        assert!(half.is_err(), "part of a match: {half:?}");
        assert_eq!(text(&app), "two Three\nthree two\n");

        // Every match, as one undo step.
        let all = app.state_replace(id, ("t(wo|hree)", regex), "T$1", None);
        assert_eq!(all, Ok(3));
        assert_eq!(text(&app), "Two Three\nThree Two\n");
        let revision = app.state_buffer(id).unwrap().revision();
        app.state_command(id, "undo", revision).unwrap();
        assert_eq!(text(&app), "two Three\nthree two\n");

        // Tracked, each is a suggestion to accept or reject.
        let index = app.state_index(id).unwrap();
        app.editors[index].tracking = true;
        let plain = Options::default();
        let tracked = app.state_replace(id, ("two", plain), "2", None);
        assert_eq!(tracked, Ok(2));
        assert_eq!(text(&app), "{~~two~>2~~} Three\nthree {~~two~>2~~}\n");
    }
}
