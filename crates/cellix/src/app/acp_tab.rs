//! An ACP agent's tab, on screen: the conversation Cellix draws itself for an agent that speaks
//! the Agent Client Protocol (`crate::acp`), where every other agent's tab is its terminal.
//!
//! From the top: the conversation, the person's messages with the accent's bar before them,
//! the agent's replies laid out as a page lays out Markdown, its thoughts quietly, each tool
//! call on a line with its state's mark (turning, ✓ or ✗) and its output's last lines under
//! it, and its plan as steps ticked off. Under it a card while the agent asks something, Deny,
//! Always Allow and Allow as Cellix's own asks have them, or its ways to sign in; then a line
//! saying what's going on, with Stop while a turn runs; then the box to write in. The agent's
//! state feeds the Agents list, the tab's mark, Notifications and the needs-you count as an
//! agent's hooks' news does, under the session `acp:<serial>`; each turn takes a checkpoint
//! first and is logged, so its changes stand in Review under its name; and the files it reads
//! and writes go through the editor.

use super::*;
use crate::acp::{self, Answer, Entry, Phase, Status, Tone, ToolStatus, Want};
use cellix_agent::{AgentEvent, AgentState};

/// Columns between the pane's sides and the conversation's words.
const SIDE: u16 = 2;
/// The most rows the box to write in grows to, before it scrolls.
const BOX_MOST: usize = 6;
/// How many of a tool's last lines of output show under it.
const OUTPUT_ROWS: usize = 3;
/// The rows a wheel's notch scrolls the conversation.
const WHEEL_ROWS: usize = 3;
pub(super) const ALLOW: &str = "Allow";
pub(super) const ALWAYS_ALLOW: &str = "Always Allow";
pub(super) const ALWAYS_DENY: &str = "Always Deny";
pub(super) const STOP: &str = "Stop";
pub(super) const START_AGAIN: &str = "Start Again";
use cellix_components::acp::SAVING;
pub(super) use cellix_components::acp::SEND_WITHOUT;

/// Where a tab's news goes under, among every agent's: its own, apart from any hook's.
pub(crate) fn session_id(session: &Session) -> String {
    format!("acp:{}", session.serial())
}

/// One row of the conversation as it's drawn.
enum Line {
    Gap,
    /// A row of what the person sent, the accent's bar before it.
    You(String),
    /// A row of the agent's reply, laid out as a page.
    Page(Box<crate::rendered::Row>),
    /// A row of words: a thought, quietly, or Cellix's own note.
    Words(String, Kind),
    /// A tool call: its mark, what it does, and the file it's about, which a press opens.
    Tool(Mark, String, Option<String>),
    /// A row of a tool's output, quietly, under it.
    Output(String),
    Diff(char, String),
    Review(usize),
    PlanHead,
    /// A step of the plan: its mark, on its first row, and words.
    Step(Option<Mark>, String),
}

use cellix_components::acp::Mark;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// The agent's name, over what a new conversation says.
    Title,
    Thought,
    Note,
    Error,
}

/// Where the tab's parts stand in its body.
struct Places {
    /// The conversation.
    talk: Rect,
    /// The card asking the person, when one does.
    card: Option<Rect>,
    /// The rows a card may take, over the line saying what's going on.
    card_rows: u16,
    /// The line saying what's going on.
    status: u16,
    context: Option<u16>,
    /// The box to write in: its rows.
    field: Rect,
    /// Whether the box, and the line of its actions, are drawn: a card short of room takes
    /// their rows, as the box can't be used while it asks.
    composer: bool,
    /// An ask whose card hasn't room even for its edges, its heading and its buttons: the
    /// line saying what's going on says how to give it room, and a press there does.
    unfit: bool,
}

impl App {
    /// Starts an agent that speaks the Agent Client Protocol in a tab of the side pane, by
    /// its name and its command line.
    pub(crate) fn start_acp(&mut self, name: &str, command: &str) {
        if self.acp_refused(name) {
            return;
        }
        let root = self.workspace.root().to_path_buf();
        let argv = acp::split_command(command);
        if self.view.behalf.is_none() {
            self.dock.open = true;
        }
        let member = self.member_for(name, &argv);
        let started = acp::Acp::start(argv, &root);
        let size = self.session_size().unwrap_or((80, 24));
        let mut session = Session::acp(name, acp::Tab::new(started), size, self.cell_size());
        session.agent_session = Some(session_id(&session));
        session.member = member;
        self.dock.sessions.push(session);
        let index = self.dock.sessions.len() - 1;
        if !self.show_state_program(index) {
            self.show_started_session(name, index);
        }
        self.poll_acp();
    }

    /// Whether `name` can't be started as a stop is being decided, or was: said, and nothing
    /// changed. It runs in this process, so no launch in the ledger asks it (codex-review on #347's
    /// gate, 9).
    fn acp_refused(&self, name: &str) -> bool {
        #[cfg(unix)]
        if let Err(e) = self.ledger.may_begin() {
            self.say(crate::hold::start_failed_said(name, &e));
            return true;
        }
        let _ = name;
        false
    }

    /// Takes in what every ACP agent said and did since the last look, answers what it asked
    /// of the editor, and tells the rest of Cellix what it's doing. Says whether anything
    /// changed on screen.
    pub(super) fn poll_acp(&mut self) -> bool {
        let mut changed = false;
        for index in 0..self.dock.sessions.len() {
            if self.dock.sessions[index].acp.is_none() {
                continue;
            }
            // A prompt the person has just sent waits for its turn's checkpoint.
            self.acp_news(index);
            let Some(tab) = self.dock.sessions[index].acp.as_mut() else {
                continue;
            };
            changed |= tab.acp.poll();
            changed |= tab.take_unsent();
            changed |= tab.send_queued();
            let wants = std::mem::take(&mut tab.acp.session.wants);
            for want in wants {
                self.acp_want(index, want);
                changed = true;
            }
            self.acp_news(index);
            if let Some(tab) = self.dock.sessions[index].acp.as_mut() {
                tab.acp.flush();
            }
            changed |= self.acp_tell(index);
        }
        changed
    }

    /// Acts on a tab's news: a turn that begins takes its checkpoint and is logged, so Review
    /// puts what it changes down to this agent.
    fn acp_news(&mut self, index: usize) {
        let root = self.workspace.root().to_path_buf();
        let newest = cellix_review::threads::next_id(&self.threads) - 1;
        let session = &mut self.dock.sessions[index];
        let id = session_id(session);
        let agent = session.name.clone();
        let Some(tab) = session.acp.as_mut() else {
            return;
        };
        for news in std::mem::take(&mut tab.acp.session.news) {
            match news {
                acp::News::TurnStarted(text) => {
                    tab.asked = Some(text.clone());
                    tab.ended = None;
                    let began = cellix_review::tasks::Began::now(&root);
                    // Its time and its checkpoint are the moment's it's sent.
                    let event = cellix_review::tasks::Event::Prompt {
                        at: 0,
                        session: id.clone(),
                        agent: agent.clone(),
                        text: cellix_review::tasks::clip_prompt(&text),
                        commit: None,
                        threads: newest,
                        attempt: None,
                    };
                    let (log, folder) = (self.prompt_log.clone(), root.clone());
                    // Dropped with the hold where the prompt never goes.
                    let (went, sent) = std::sync::mpsc::channel::<()>();
                    let (tell, git, hold) = acp::Hold::new(
                        began,
                        Box::new(move |turn| {
                            let sent =
                                cellix_review::tasks::say_sent(&folder, event, turn.as_ref());
                            log.then(move || sent.write());
                            let _ = went.send(());
                        }),
                    );
                    tab.acp.hold = Some(hold);
                    let root = root.clone();
                    // Refused a thread, `tell` is dropped, and the prompt goes without one.
                    let _ = std::thread::Builder::new()
                        .name("acp-checkpoint".into())
                        .spawn(move || {
                            let saved = git.over(|| checkpoint_turn(&root, &text, &tell));
                            // Nothing more comes of it, and the tab needn't wait to know.
                            drop(tell);
                            if !saved && git.ran_out() && sent.recv().is_ok() && fills(&root) {
                                cellix_review::fill_cache(&root);
                            }
                        });
                }
                acp::News::TurnEnded(reason) => tab.ended = Some(reason),
                acp::News::Asking(_) | acp::News::Failed(_) => {}
            }
        }
    }

    /// Tells the Agents list, the tab's mark, Notifications and the needs-you count what the
    /// agent in tab `index` is doing, when that has changed, as its hooks' news would.
    fn acp_tell(&mut self, index: usize) -> bool {
        let session = &self.dock.sessions[index];
        let Some(tab) = session.acp.as_ref() else {
            return false;
        };
        let name = session.name.clone();
        // The ask its row stands for: a change in what an answer would allow renews the row's
        // occurrence here, once, whatever the row's words, so nothing shown before answers it
        // (#172; codex-106).
        let ask = (tab.acp.session.ask.as_ref()).map(|ask| (ask.request(), ask.changed()));
        if tab.listed.as_ref().map(|(ask, _)| ask) != ask.as_ref() {
            let key = format!("ask:{}", session_id(session));
            let occurrence = crate::inbox::occurrence();
            if let Some(tab) = self.dock.sessions[index].acp.as_mut() {
                tab.listed = ask.map(|ask| (ask, occurrence));
            }
            self.inbox.renew(&key, occurrence);
        }
        let session = &self.dock.sessions[index];
        let Some(tab) = session.acp.as_ref() else {
            return false;
        };
        let (state, detail) = acp_state(&name, tab);
        let said = (state, detail.clone());
        if tab.said.as_ref() == Some(&said) {
            return false;
        }
        let event = AgentEvent {
            session: session_id(session),
            agent: name,
            state,
            detail,
            folder: self.workspace.root().display().to_string(),
            pid: None,
            transcript: String::new(),
            name: session
                .member
                .as_ref()
                .map_or_else(String::new, |m| m.name.clone()),
            prompt: tab.asked.clone().unwrap_or_default(),
            by: None,
        };
        if let Some(tab) = self.dock.sessions[index].acp.as_mut() {
            tab.said = Some(said);
        }
        self.serve(Request::Agent(event));
        true
    }

    /// Answers what an ACP agent asked of the editor: a file read as the editor has it, its
    /// unsaved words too, or written, which the editor takes in as it does any agent's edit,
    /// and the task log notes as this agent's change.
    fn acp_want(&mut self, index: usize, want: Want) {
        let reply = match want {
            Want::Read {
                id,
                path,
                line,
                limit,
            } => {
                if let Some(why) = self.acp_not_text(&path) {
                    if let Some(tab) = self.dock.sessions[index].acp.as_mut() {
                        tab.acp.session.reply(id, Err(why));
                    }
                    return;
                }
                // Read once, before the agent is given anything, and what's kept is that very
                // text, so a save after this is one it hasn't seen, and its write is refused. A
                // tab with no unsaved edits, or still loading, is given from the disk, which has
                // it whole.
                let disk = std::fs::read(&path);
                let unsaved = (self.unsaved_at(&path).into_iter())
                    .find(|e| !e.buffer.incomplete())
                    .map(crate::editor::Editor::as_file);
                let read = match unsaved {
                    Some(text) => text,
                    None => disk.and_then(|bytes| {
                        String::from_utf8(bytes).map_err(|e| io::Error::other(e.utf8_error()))
                    }),
                };
                #[cfg(test)]
                after_read();
                match &read {
                    Ok(text) => {
                        let part = crate::acp::lines_in(text, line, limit);
                        self.acp_given(index, &path, acp::Given::new(text).part(part));
                    }
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {
                        self.acp_given(index, &path, acp::Given::nothing());
                    }
                    Err(_) => {}
                }
                let text = read.map_err(|e| format!("{} couldn't be read: {e}", path.display()));
                let read = text.map(
                    |text| serde_json::json!({"content": crate::acp::lines_of(&text, line, limit)}),
                );
                (id, read)
            }
            Want::Write { id, path, content } => {
                let entry = self.dock.sessions[index]
                    .acp
                    .as_ref()
                    .map_or(0, |t| t.acp.session.entries.len());
                let refused = (self.acp_not_text(&path))
                    .or_else(|| self.acp_read_only(&path))
                    .or_else(|| self.acp_not_a_notebook(&path, &content))
                    .or_else(|| self.acp_out_of_date(index, &path));
                if let Some(why) = refused {
                    if let Some(tab) = self.dock.sessions[index].acp.as_mut() {
                        tab.acp.session.reply(id, Err(why));
                    }
                    return;
                }
                let root = self.workspace.root();
                let edit = acp::edit::Edit::prepare(root, &path, &content, entry);
                let written = path
                    .parent()
                    .map_or(Ok(()), std::fs::create_dir_all)
                    .and_then(|()| {
                        // Told there was none, it makes one, never over one made since.
                        if self
                            .acp_known(index, &path)
                            .is_some_and(|g| g.version.is_none())
                        {
                            let mut made = std::fs::File::create_new(&path)?;
                            return io::Write::write_all(&mut made, content.as_bytes());
                        }
                        std::fs::write(&path, &content)
                    });
                let written = match written {
                    Ok(()) => {
                        // As it landed: written byte for byte, no line endings changed.
                        let all = 0..content.len();
                        self.acp_given(index, &path, acp::Given::new(&content).part(all));
                        if let (Some(edit), Some(tab)) =
                            (edit, self.dock.sessions[index].acp.as_mut())
                        {
                            if tab.edits.len() >= acp::edit::MAX_EDITS {
                                tab.edits.remove(0);
                            }
                            tab.edits.push(edit);
                        }
                        self.acp_wrote(index, &path);
                        Ok(serde_json::json!({}))
                    }
                    Err(e) => Err(format!("{} couldn't be written: {e}", path.display())),
                };
                (id, written)
            }
        };
        if let Some(tab) = self.dock.sessions[index].acp.as_mut() {
            tab.acp.session.reply(reply.0, reply.1);
        }
    }

    /// Why no agent may read or write `path` as text: it's open here as something else, a PDF in
    /// a tab or a PDF or picture in the side pane. The tab holds none of it, and an agent given
    /// that as its text wrote the file back empty (#208).
    fn acp_not_text(&self, path: &Path) -> Option<String> {
        let shown = self.dock.pdf.as_ref();
        let tab = (self.editors.iter())
            .filter(|e| e.buffer.stands_in())
            .filter_map(|e| e.buffer.path());
        tab.chain(shown.map(|view| view.path.as_path()))
            .any(|p| is_file(p, path))
            .then(|| format!("{} isn't text", self.acp_name(path)))
    }

    /// Why no agent may write `path`: the page open here is read only.
    fn acp_read_only(&self, path: &Path) -> Option<String> {
        (self.editors.iter())
            .filter(|e| e.buffer.read_only)
            .filter_map(|e| e.buffer.path())
            .any(|p| is_file(p, path))
            .then(|| format!("{} is read only in Cellix", self.acp_name(path)))
    }

    /// Why no agent may write `content` to `path`: it's open as a notebook, and that isn't one,
    /// as the page Cellix shows isn't (#304).
    fn acp_not_a_notebook(&self, path: &Path, content: &str) -> Option<String> {
        (self.editors.iter())
            .filter(|e| e.notebook.is_some())
            .filter_map(|e| e.buffer.path())
            .find(|p| is_file(p, path))?;
        let why = cellix_doc::notebook::Notebook::check(content).err()?;
        let name = self.acp_name(path);
        Some(format!(
            "{name} is a notebook, and what you sent isn't one: {why}"
        ))
    }

    /// `path` as an agent is told of it: from the project's root.
    fn acp_name(&self, path: &Path) -> String {
        let name = path.strip_prefix(self.workspace.root()).unwrap_or(path);
        name.display().to_string()
    }

    /// Keeps what the agent in tab `index` was given of `path`, or wrote to it: under that name,
    /// and under every other it knows the same file by, where parts of one version add up.
    fn acp_given(&mut self, index: usize, path: &Path, given: acp::Given) {
        let Some(tab) = self.dock.sessions[index].acp.as_mut() else {
            return;
        };
        let mut all = given.clone();
        for (_, known) in tab.given.iter_mut().filter(|(p, _)| is_file(p, path)) {
            known.add(given.clone());
            all.add(known.clone());
        }
        match tab.given.iter_mut().find(|(p, _)| p == path) {
            Some((_, known)) => *known = all,
            None => tab.given.push((path.to_path_buf(), all)),
        }
    }

    /// What the agent in tab `index` was given of `path`: by that very name if it ever asked by
    /// it, whatever the name leads to now, else by another name of the file.
    fn acp_known(&self, index: usize, path: &Path) -> Option<&acp::Given> {
        let given = &self.dock.sessions[index].acp.as_ref()?.given;
        (given.iter().find(|(p, _)| p == path))
            .or_else(|| given.iter().find(|(p, _)| is_file(p, path)))
            .map(|(_, given)| given)
    }

    /// Every tab the file at `path` is open in with edits that aren't saved, by whatever name.
    fn unsaved_at(&self, path: &Path) -> Vec<&crate::editor::Editor> {
        (self.editors.iter())
            .filter(|e| e.buffer.is_dirty())
            .filter(|e| e.buffer.path().is_some_and(|p| is_file(p, path)))
            .collect()
    }

    /// Why the agent in tab `index` mayn't write `path`: what it was given isn't what stands now,
    /// in the tab where the file is open with unsaved edits, else on disk, or it was given only
    /// part of that. So nothing it didn't read is erased, whatever put it there: typing, Undo, a
    /// save, a reload, a tab closed without saving, another program. Told there was no file, it
    /// may make one only while there's none. Where unsaved edits and the file, or two tabs of
    /// it, tell two stories, only the person can say which stands (#138, #304). A file the agent
    /// never read, with no unsaved edits here, is written as the person allows.
    fn acp_out_of_date(&self, index: usize, path: &Path) -> Option<String> {
        let name = self.acp_name(path);
        let disk = match std::fs::read(path) {
            Ok(bytes) => Some(acp::Bytes::of(&bytes)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Some(format!("{name} couldn't be read: {e}")),
        };
        let unsaved = self.unsaved_at(path);
        if unsaved.iter().any(|e| e.buffer.incomplete()) {
            return Some(format!(
                "{name} has unsaved edits in Cellix and is still loading: read it again once it has"
            ));
        }
        let mut drafts = Vec::new();
        for tab in &unsaved {
            match tab.as_file() {
                Ok(text) => drafts.push(acp::Bytes::of(text.as_bytes())),
                Err(why) => return Some(format!("{name} can't be written: {why}")),
            }
        }
        if drafts.windows(2).any(|two| two[0] != two[1]) {
            return Some(format!(
                "{name} is open twice in Cellix, with unsaved edits that differ: settle it in Cellix first"
            ));
        }
        let began = |e: &&crate::editor::Editor| e.buffer.disk_hash().map(acp::Bytes);
        if unsaved.iter().any(|e| disk.is_some() && began(e).is_none()) {
            return Some(format!(
                "{name} has unsaved edits in Cellix made while it loaded: save it in Cellix first"
            ));
        }
        if unsaved.iter().any(|e| began(e) != disk) {
            return Some(format!(
                "{name} has unsaved edits in Cellix and changed on disk too: settle it in Cellix first"
            ));
        }
        let Some(given) = self.acp_known(index, path) else {
            return (!drafts.is_empty())
                .then(|| format!("{name} has unsaved edits in Cellix: read it first"));
        };
        if given.version != drafts.first().copied().or(disk) {
            return Some(format!(
                "{name} has changed since you read it: read it again first"
            ));
        }
        (!given.whole()).then(|| {
            format!("you were given only part of {name} as it is now: read the whole file first")
        })
    }

    /// Notes in the task log that the agent in tab `index` changed `path`, as a hook notes an
    /// agent's edit.
    fn acp_wrote(&mut self, index: usize, path: &Path) {
        let root = self.workspace.root().to_path_buf();
        let session = &self.dock.sessions[index];
        let file = path.strip_prefix(&root).unwrap_or(path);
        let event = cellix_review::tasks::Event::Change {
            at: cellix_review::tasks::now(),
            session: session_id(session),
            agent: session.name.clone(),
            name: session
                .member
                .as_ref()
                .map_or_else(String::new, |m| m.name.clone()),
            files: vec![file.display().to_string()],
            commit: None,
        };
        let _ = cellix_review::tasks::record(&root, &event);
    }

    /// Starts the agent in tab `index` again, after it ended: the same command line, a new
    /// conversation under what the old one said.
    pub(super) fn restart_acp(&mut self, index: usize) {
        let root = self.workspace.root().to_path_buf();
        if self.acp_refused(&self.dock.sessions[index].name) {
            return;
        }
        let session = &mut self.dock.sessions[index];
        let Some(tab) = session.acp.as_mut() else {
            return;
        };
        session.restarts += 1;
        let mut entries = std::mem::take(&mut tab.acp.session.entries);
        let command = tab.acp.command.clone();
        tab.acp.stop();
        tab.acp = acp::Acp::start(command, &root);
        entries.push(Entry::Note("Started again.".to_string(), Tone::Quiet));
        entries.append(&mut tab.acp.session.entries);
        tab.acp.session.entries = entries;
        for (_, given) in &mut tab.given {
            given.forget_parts();
        }
        tab.back = 0;
        self.poll_acp();
    }

    /// Answers the permission the agent in tab `index` waits on.
    pub(super) fn answer_acp(&mut self, index: usize, answer: Answer) {
        if let Some(tab) = self.dock.sessions[index].acp.as_mut() {
            tab.acp.session.answer(answer);
            tab.acp.flush();
        }
        self.acp_tell(index);
    }

    /// Sends `text` to the ACP agent in tab `index` as the person's prompt, for tests that
    /// drive several such tabs.
    #[cfg(test)]
    pub(crate) fn acp_prompt_for_test(&mut self, index: usize, text: &str) -> bool {
        let Some(tab) = self.dock.sessions[index].acp.as_mut() else {
            return false;
        };
        let sent = tab.acp.session.send(text);
        tab.acp.flush();
        sent
    }

    /// The bar's column, the well's first row and how many rows it shows, for agent tab
    /// `index`'s card.
    #[cfg(test)]
    pub(crate) fn acp_well_for_test(&self, index: usize) -> Option<(u16, u16, usize)> {
        if let Some(area) = self.route.window(|w| {
            let id = self.dock.sessions.get(index)?.object;
            w.programs.iter().find(|p| p.id == id)?.permission_well()
        }) {
            let well = area?;
            return Some((well.right().saturating_sub(1), well.y, usize::from(well.h)));
        }
        let tab = self.dock.sessions.get(index)?.acp.as_deref()?;
        let screen = self.dock_screen()?;
        let places = self.acp_places(screen, tab);
        let card = places.card?;
        let laid = self.acp_asking_laid(tab, card.w, places.card_rows)?;
        let y = laid.well_y(card);
        let well = well_rect(card, y, &laid);
        Some((well.right().saturating_sub(1), y, laid.shown))
    }

    /// The key its ask waits under in Notifications, of the ACP agent in tab `index`, and
    /// whether it asks now.
    #[cfg(test)]
    pub(crate) fn acp_ask_for_test(&self, index: usize) -> (String, bool) {
        let session = &self.dock.sessions[index];
        let key = format!("ask:{}", session_id(session));
        let asks = self.acp_asking(&key) == Some(index);
        (key, asks)
    }

    /// How many ACP agents' tabs there are, the last one's index after it.
    #[cfg(test)]
    pub(crate) fn tabs_for_test(&self) -> usize {
        self.dock.sessions.len()
    }

    /// The tab whose ask is under `key` in Notifications, while it still asks.
    pub(super) fn acp_asking(&self, key: &str) -> Option<usize> {
        let id = key.strip_prefix("ask:")?;
        self.dock.sessions.iter().position(|s| {
            s.acp
                .as_ref()
                .is_some_and(|tab| tab.acp.session.ask.is_some())
                && session_id(s) == id
        })
    }

    /// Where the parts of tab `index` stand in its body, `screen`.
    fn acp_places(&self, screen: Rect, tab: &acp::Tab) -> Places {
        let width = screen.w.saturating_sub(SIDE * 2);
        let rows = self.acp_box_rows(tab, width);
        let shown = rows.len().clamp(1, BOX_MOST) as u16;
        let field_y = screen.bottom().saturating_sub(shown + 1);
        let field = Rect::new(screen.x + SIDE, field_y, width, shown);
        let context = (screen.h >= 12 && width >= 12).then(|| field_y.saturating_sub(2));
        let status = context.unwrap_or(field_y).saturating_sub(2);
        // A card asking takes the row the conversation keeps clear at the top, and short of
        // room for all it asks, the box's rows and its actions' too: the box can't be used
        // while it asks, and a card that can't show what it asks can't let it be allowed
        // (claude-1, from claude-state's picture of Desktop's pane at the foot).
        let asking = tab.acp.session.ask.is_some();
        let top = if asking { screen.y } else { screen.y + 1 };
        let card_w = screen.w.saturating_sub(2);
        let short = asking && self.acp_card_short(tab, card_w, status.saturating_sub(top));
        let (status, context, composer) = if short {
            (screen.bottom().saturating_sub(2), None, false)
        } else {
            (status, context, true)
        };
        let card_rows = status.saturating_sub(top);
        let height = self.acp_card_height(tab, card_w, card_rows);
        let unfit = asking && height.is_some_and(|height| height > card_rows);
        let card = height.filter(|_| !unfit).map(|height| {
            let y = status.saturating_sub(height);
            Rect::new(
                screen.x + 1,
                y.max(screen.y),
                screen.w.saturating_sub(2),
                height,
            )
        });
        let talk_end = card.map_or(status.saturating_sub(1), |card| card.y.saturating_sub(1));
        let talk = Rect::new(
            screen.x + SIDE,
            screen.y + 1,
            width,
            talk_end.saturating_sub(screen.y + 1),
        );
        Places {
            talk,
            card,
            card_rows,
            status,
            context,
            field,
            composer,
            unfit,
        }
    }

    /// Whether the card asking, in `rows` at `width`, leaves out any of what it would show
    /// with room: a row of its well, its words, or the gap over its buttons.
    fn acp_card_short(&self, tab: &acp::Tab, width: u16, rows: u16) -> bool {
        let laid = |rows| {
            self.acp_asking_laid(tab, width, rows)
                .map(|laid| laid.height())
        };
        laid(rows)
            .zip(laid(u16::MAX / 2))
            .is_some_and(|(there, room)| there < room)
    }

    /// The box's rows as what's written wraps in it, as byte ranges.
    fn acp_box_rows(&self, tab: &acp::Tab, width: u16) -> Vec<(usize, usize)> {
        let inner = f32::from(width.saturating_sub(2).max(1));
        crate::threads::wrap_spans(tab.input.text(), inner, &*self.view.measure)
    }

    /// What the card asking the person says under its title, at a card `width` wide.
    fn acp_card_words(&self, tab: &acp::Tab, width: u16) -> Option<(String, Vec<String>)> {
        let name = self.acp_agent_name(tab);
        let room = f32::from(width.saturating_sub(4));
        if let Some(ask) = &tab.acp.session.ask {
            let title = wants_to(&name, &ask.title);
            let detail = match ask.kind.as_str() {
                "edit" | "delete" | "move" => "File changes appear in Review.",
                "execute" => "It runs a command as you.",
                "fetch" => "It reads from the network.",
                _ => "It goes on once you answer.",
            };
            return Some((title, self.wrap(detail, room)));
        }
        if let Phase::SignIn(ways) = &tab.acp.session.phase {
            let title = format!("{name} needs you to sign in");
            let said = ways
                .iter()
                .find_map(|way| way.description.clone())
                .unwrap_or_else(|| "Pick how, and it opens a session once you have.".to_string());
            return Some((title, self.wrap(&said, room)));
        }
        None
    }

    /// The card's height, a card asking the person, as the consent card is laid out: its
    /// edges, its title, its words, the gap and its buttons.
    fn acp_card_height(&self, tab: &acp::Tab, width: u16, rows: u16) -> Option<u16> {
        if let Some(laid) = self.acp_asking_laid(tab, width, rows) {
            return Some(laid.height());
        }
        let (_, words) = self.acp_card_words(tab, width)?;
        Some(words.len() as u16 + 4 + self.card_gap())
    }

    /// A card asking to run something, or to fetch or use a tool, laid out in the `rows` it
    /// may take at `width`: its heading by kind, the agent's own words as its claim, the folder
    /// it runs in, and in a well what will run, in as many rows as it takes, never cut. Up to
    /// six rows show whole; more show five and a count, or, opened, eight that scroll. Where
    /// the pane is short the well shrinks and scrolls, and the buttons stay. An edit, a
    /// deletion or a move is drawn as before: its diff is in Review (#185).
    /// What the card for `ask` shows in its well, with where it runs: two checkouts of one
    /// name look alike everywhere else (codex-106; claude-1's ruling).
    fn will_run_of(&self, tab: &acp::Tab, ask: &acp::Ask) -> WillRun {
        self.acp_call(
            tab,
            ask,
            tab.card.of == ask.card_request() && tab.card.diffs,
        )
    }

    fn acp_call(&self, tab: &acp::Tab, ask: &acp::Ask, diffs: bool) -> WillRun {
        // The machine is named unless Cellix knows the server, the window and its terminal are
        // all on this one: a terminal over SSH with the App held here has files_remote false
        // (codex-106 on c1ce3700; claude-1: fail safe).
        let here = !self.view.over_ssh && !self.view.files_remote && !self.view.link_unknown;
        let machine = (!here).then(super::card_machine);
        let place = Place {
            workspace: self.workspace.root(),
            agent: &tab.acp.session.root,
            machine: machine.as_ref().and_then(Option::as_deref),
            unnamed: matches!(machine, Some(None)),
        };
        will_run(ask, &place, diffs)
    }

    /// What a card with no room for a row of what it asks says: how to give it room.
    fn cramped_words(&self, ask: &acp::Ask) -> &'static str {
        let maxed = self.view.maximized == Some(super::Maximized::Pane);
        match (ask.kind == "execute", maxed) {
            (true, false) => "Make this pane taller to read the command",
            (true, true) => "Make the window taller to read the command",
            (false, false) => "Make this pane taller to read what it asks",
            (false, true) => "Make the window taller to read what it asks",
        }
    }

    fn acp_asking_laid(&self, tab: &acp::Tab, width: u16, rows: u16) -> Option<AskLaid> {
        let ask = tab.acp.session.ask.as_ref()?;
        let name = self.acp_agent_name(tab);
        let room = f32::from(width.saturating_sub(4));
        let mut run = self.will_run_of(tab, ask);
        let mut says = (run.says.as_deref()).map_or_else(Vec::new, |says| {
            let said = format!("It says: {}", super::team::card_visible(says));
            self.wrap(&said, room)
        });
        // A claim longer than two rows, or with a word wider than its row, is read in the well,
        // which wraps it as it wraps the command: never cut (codex-106 on fb4f7872, 3).
        let font = Font::default();
        // Wider in cells than the font draws it, it would be clipped where it's labelled
        // (codex-106 on 01e0bb8b, 2).
        let overwide = (says.iter()).any(|line| {
            let wide = self.view.measure.width(line, font);
            wide.max(super::team::grid_cells(line)) > room
        });
        if (says.len() > 2 || overwide)
            && let Some(claim) = run.says.take()
        {
            says.clear();
            run.lines.insert(0, format!("It says: {claim}"));
            run.keyed.iter_mut().for_each(|line| *line += 1);
            run.keyed.insert(0, 0);
            run.marks.iter_mut().for_each(|(line, _)| *line += 1);
        }
        let lines: Vec<&str> = run.lines.iter().map(String::as_str).collect();
        let drawn = cellix_components::whole::shown_wrapped(
            &lines,
            f32::from(well_text_room(width)),
            None,
            &*self.view.measure,
            MONO,
        );
        let unshown = !drawn.whole && !drawn.lines.is_empty();
        let well = drawn.lines;
        let keys = row_keys(&well, &run.lines, &run.keyed);
        let marks = row_marks(&well, &run.marks);
        // The rows Allow waits for, and the compact card's change, by the row each starts on.
        let starts: Vec<usize> = (well.iter().enumerate())
            .filter(|(_, row)| !row.continues)
            .map(|(n, _)| n)
            .collect();
        let required = (run.required)
            .and_then(|lines| starts.get(lines).copied())
            .unwrap_or(well.len());
        // A link only where a press has diffs to show: "the change isn't given" is plain words.
        let change = (run.compact == Some(true))
            .then(|| run.required.and_then(|lines| lines.checked_sub(1)))
            .flatten()
            .and_then(|line| starts.get(line).copied());
        let detail = acp_detail(ask, &run);
        let mut detail = self.wrap(detail, room);
        let what = if ask.kind == "execute" { "run" } else { "do" };
        let mut vague = Vec::new();
        if run.vague {
            vague.extend(self.wrap(
                &format!("{name} didn't say exactly what it will {what}"),
                room,
            ));
        }
        // Where the machine must be named and can't be, nothing may be allowed (claude-1).
        let unnamed = run.unnamed;
        if unnamed {
            vague.extend(self.wrap("Cellix can't tell which machine this is", room));
        }
        // What can't be drawn as it is can't be allowed (claude-dstate's read-back).
        if unshown {
            vague.extend(self.wrap("Part of it can't be shown as it is", room));
        }
        // Short of room, the line saying what a command does goes first, then the agent's own
        // words for it, then the gap over the buttons: what will run comes before what it's
        // called, and the well's ground keeps it apart from the buttons.
        let fixed = |says: &[String], detail: &[String], gap: u16| {
            let words = says.len() + detail.len() + vague.len();
            let words = u16::try_from(words).unwrap_or(u16::MAX);
            usize::from(rows.saturating_sub(gap.saturating_add(4).saturating_add(words)))
        };
        let lines = well.len().max(1);
        let mut gap = self.card_gap();
        if fixed(&says, &detail, gap) < lines.min(2) {
            detail.clear();
        }
        if fixed(&says, &detail, gap) == 0 {
            says.clear();
        }
        if fixed(&says, &detail, gap) == 0 {
            gap = 0;
        }
        let inner = fixed(&says, &detail, gap);
        let request = ask.card_request();
        let view = (tab.card.of == request).then_some(&tab.card);
        let open = view.is_some_and(|v| v.open);
        let total = well.len();
        let (shown, more) = if total == 0 {
            (0, false)
        } else if total <= WELL_WHOLE && inner >= total {
            (total, false)
        } else if total > WELL_WHOLE && inner >= 2 {
            // Under its rows, "… N more rows" and Show all, or opened, the count and Show less.
            let most = if open { WELL_OPEN } else { WELL_SHORT };
            ((inner - 1).min(most).min(total), true)
        } else {
            let most = if open { WELL_OPEN } else { WELL_WHOLE };
            (inner.min(most).min(total), false)
        };
        let top = if more && !open {
            0
        } else {
            view.map_or(0, |v| v.top).min(total - shown)
        };
        Some(AskLaid {
            heading: asked_heading(&name, ask),
            says,
            well,
            keys,
            marks,
            unshown,
            top,
            shown,
            more,
            open,
            detail,
            vague,
            gap,
            request,
            required,
            change,
            unnamed,
            cramped: shown == 0 && total > 0 && !unshown && !unnamed,
        })
    }

    /// The card's buttons' labels, each for exactly what the agent offers: Deny, or Always
    /// Deny where it offers only that; Always Allow; and Allow. Or the agent's ways to sign in,
    /// at most three.
    fn acp_card_labels(tab: &acp::Tab, allow: bool) -> Vec<String> {
        if let Some(ask) = &tab.acp.session.ask {
            return acp_choices(ask, allow)
                .into_iter()
                .map(|choice| choice.label().to_string())
                .collect();
        }
        if let Phase::SignIn(ways) = &tab.acp.session.phase {
            return ways.iter().take(3).map(|way| way.name.clone()).collect();
        }
        Vec::new()
    }

    /// The ACP ask under inbox `key`, as a row may answer it from a list (#172): the words it
    /// asks with, and what it offers once. Words only where they are the request word for
    /// word: a command to run, as the agent gave it (`listed_command`). Any other request, a
    /// diff, a path, other arguments or a title alone, has none, and takes Deny and Go to Tab
    /// from a list, never Allow (codex-106 on 6aaa16f3, 3; claude-1).
    pub(super) fn acp_list_asked(&self, key: &str) -> Option<crate::inbox::Asked> {
        let index = self.acp_asking(key)?;
        let tab = self.dock.sessions[index].acp.as_ref()?;
        let ask = tab.acp.session.ask.as_ref()?;
        // As its card says it, from the same words (claude-1; claude-desk's #185): the heading,
        // then the command.
        let words = listed_command(ask).map_or_else(Vec::new, |command| {
            let heading = asked_heading(&self.acp_agent_name(tab), ask);
            crate::inbox::asked_lines(vec![heading, command])
        });
        Some(crate::inbox::Asked {
            words,
            allow_once: ask.offers(Answer::Allow),
            reject_once: ask.offers(Answer::Deny),
        })
    }

    /// What the tab calls its agent: the name it was added under.
    fn acp_agent_name(&self, tab: &acp::Tab) -> String {
        let index = self
            .dock
            .sessions
            .iter()
            .position(|s| s.acp.as_deref().is_some_and(|t| std::ptr::eq(t, tab)));
        index.map_or_else(
            || tab.acp.session.agent_title.clone().unwrap_or_default(),
            |i| self.dock.sessions[i].name.clone(),
        )
    }

    /// The conversation as rows `width` columns wide.
    fn acp_lines(&self, tab: &acp::Tab, width: u16) -> Vec<Line> {
        let room = f32::from(width.max(4));
        let mut lines = Vec::new();
        let session = &tab.acp.session;
        // Before anything is said: what this is, where it works, and how it asks.
        if session.entries.is_empty() {
            lines.push(Line::Words(self.acp_agent_name(tab), Kind::Title));
            let folder = session
                .root
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().to_string());
            let said = format!(
                "Works in {folder}. It asks before it changes files, and Review shows what it \
                 changed."
            );
            for line in self.wrap_lines(&said, room) {
                lines.push(Line::Words(line, Kind::Note));
            }
        }
        let asked = session.ask.as_ref().and_then(|ask| ask.tool.clone());
        let working = session.phase == Phase::Working;
        let mut last_tool = false;
        for (nth, entry) in tab.acp.session.entries.iter().enumerate() {
            let tool = matches!(entry, Entry::Tool(_));
            // A gap between things, not inside a run of tool calls.
            if !lines.is_empty() && !(tool && last_tool) {
                lines.push(Line::Gap);
            }
            last_tool = tool;
            match entry {
                Entry::You(text) => {
                    for line in self.wrap_lines(text, room - 2.0) {
                        lines.push(Line::You(line));
                    }
                }
                Entry::Agent(text) => {
                    let size = 100;
                    let laid = crate::card_page::lay_out(
                        text.trim_start(),
                        room,
                        size,
                        &*self.view.measure,
                    );
                    lines.extend(laid.into_iter().map(|row| Line::Page(Box::new(row))));
                }
                Entry::Thought(text) => {
                    for line in self.wrap_lines(text, room) {
                        lines.push(Line::Words(line, Kind::Thought));
                    }
                }
                Entry::Note(text, tone) => {
                    let kind = if *tone == Tone::Error {
                        Kind::Error
                    } else {
                        Kind::Note
                    };
                    for line in self.wrap_lines(text, room) {
                        lines.push(Line::Words(line, kind));
                    }
                }
                Entry::Tool(call) => {
                    let path = call.paths.first().cloned();
                    let mark = match call.status {
                        _ if asked.as_deref() == Some(call.id.as_str()) => Mark::Asking,
                        ToolStatus::InProgress if working => Mark::Turning,
                        ToolStatus::InProgress | ToolStatus::Pending => Mark::Waiting,
                        ToolStatus::Completed => Mark::Done,
                        ToolStatus::Failed => Mark::Failed,
                    };
                    lines.push(Line::Tool(mark, call.title.clone(), path));
                    let mut output = call.output.clone();
                    for terminal in &call.terminals {
                        if let Some(printed) = tab.acp.run_output(terminal) {
                            if !output.is_empty() {
                                output.push('\n');
                            }
                            output.push_str(&printed);
                        }
                    }
                    let shown: Vec<&str> =
                        output.lines().filter(|l| !l.trim().is_empty()).collect();
                    let start = shown.len().saturating_sub(OUTPUT_ROWS);
                    for line in &shown[start..] {
                        lines.push(Line::Output(line.to_string()));
                    }
                }
                Entry::Plan(steps) => {
                    lines.push(Line::PlanHead);
                    for step in steps {
                        for (n, line) in self
                            .wrap_lines(&step.content, room - 2.24)
                            .into_iter()
                            .enumerate()
                        {
                            // What's under way settles once the turn ends.
                            let mark = match step.status.as_str() {
                                _ if n > 0 => None,
                                "completed" => Some(Mark::Done),
                                "in_progress" if working => Some(Mark::Current),
                                _ => Some(Mark::Waiting),
                            };
                            lines.push(Line::Step(mark, line));
                        }
                    }
                }
            }
            for (i, edit) in tab
                .edits
                .iter()
                .enumerate()
                .filter(|(_, edit)| edit.entry.saturating_sub(1) == nth)
            {
                if self.view.direct_desktop && tool {
                    lines.push(Line::Gap);
                }
                let name = file_name_of(&edit.path);
                if let Some(decision) = edit.decision {
                    lines.push(Line::Words(format!("{decision} · {name}"), Kind::Note));
                } else {
                    lines.push(Line::Words(name, Kind::Note));
                    lines.extend(
                        edit.preview
                            .iter()
                            .map(|(sign, line)| Line::Diff(*sign, line.clone())),
                    );
                    lines.push(Line::Review(i));
                }
            }
        }
        lines
    }

    /// Words broken into rows by words, keeping the lines they were written in.
    fn wrap_lines(&self, text: &str, room: f32) -> Vec<String> {
        text.lines()
            .flat_map(|line| {
                if line.trim().is_empty() {
                    vec![String::new()]
                } else {
                    self.wrap(line, room)
                }
            })
            .collect()
    }

    /// Draws the ACP agent's tab `index` in its body, `screen`.
    pub(super) fn draw_acp(
        &self,
        grid: &mut Grid,
        screen: Rect,
        index: usize,
        record: crate::rows_shown::Record,
    ) {
        let Some(session) = self.dock.sessions.get(index) else {
            return;
        };
        let Some(tab) = session.acp.as_deref() else {
            return;
        };
        let theme = &self.view.theme;
        grid.fill(screen, theme.sidebar);
        let places = self.acp_places(screen, tab);
        let first = grid.painted_so_far();
        self.draw_acp_talk(grid, places.talk, tab);
        // The card as drawn, recorded once the pane is done with its cells (`record_card`).
        let mut drawn_card = None;
        if let Some(card) = places.card {
            let laid = self.acp_asking_laid(tab, card.w, places.card_rows);
            // Rows read since the last frame are read before this one says what's left.
            if let Some(record) = record {
                let draws = record.draws();
                let look = (self.clock.now(), self.dialog_arm);
                // Mid-draw: this draw's own rows aren't in yet, and take none away.
                let drawing = draws.number();
                self.view
                    .ask_shown
                    .borrow_mut()
                    .commit(&draws, look, drawing);
            }
            let id = session_id(session);
            let (words_whole, reading) = self.draw_acp_card(grid, card, (tab, &id), laid.as_ref());
            drawn_card = Some((card, laid, words_whole, reading));
        }
        self.draw_acp_status(grid, screen, (places.status, places.unfit), tab);
        if let Some(y) = places.context {
            let labels = self.acp_context_labels(tab, places.field.w);
            self.draw_acp_actions(grid, places.field, y, &labels);
        }
        let keys = self.has_keys(Some(index));
        if places.composer {
            self.draw_acp_box(grid, places.field, tab, keys);
        }
        if self.view.direct_desktop {
            // At a 50 px row the native controls left 11 px over their
            // labels and 6 below descenders. Centre the ink in the button.
            for paint in &mut grid.paint[first..] {
                if matches!(
                    paint,
                    cellix_render::Paint::Text {
                        span_centred: true,
                        ..
                    }
                ) {
                    paint.lift(cellix_render::units(0.04));
                }
            }
            // The native controls supply their own fill, including the corners.
            grid.set_style(screen, |style| Style {
                bg: theme.sidebar.bg,
                ..style
            });
        }
        if let Some(drawn) = drawn_card {
            self.record_card(grid, (session, tab), drawn, record);
        }
    }

    /// Records the card asking as this draw leaves it, once the pane is done with its cells:
    /// taken before a Desktop window's own fill was set over the pane, no cell of it stood as
    /// drawn, so not a row was ever read and no Allow answered (claude-desk's find for 0.40).
    /// What's drawn over it later in the draw is found by `CardShown::check`.
    fn record_card(
        &self,
        grid: &mut Grid,
        (session, tab): (&Session, &acp::Tab),
        (card, laid, words_whole, reading): (
            Rect,
            Option<AskLaid>,
            bool,
            Option<super::team::Reading>,
        ),
        record: crate::rows_shown::Record,
    ) {
        let Some(record) = record else {
            return;
        };
        // Which request it asks, for its buttons to answer that one or none (0.39.2).
        let Some(ask) = &tab.acp.session.ask else {
            return;
        };
        let what = format!("{}\u{1f}{}", session_id(session), ask.card_request());
        let labels = Self::acp_card_labels(tab, laid.as_ref().is_none_or(AskLaid::allows));
        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let shown = (self.card_buttons_right(card, &refs).into_iter())
            .zip(&labels)
            .map(|((cells, x), label)| (answer_of(label), x, cells))
            .collect();
        let y = card.bottom().saturating_sub(2);
        let nudge = self.card_button_nudge();
        (self.view.ask_shown.borrow_mut()).drew(
            record,
            grid,
            (card, &what, words_whole),
            (y, nudge, shown),
            reading,
        );
    }

    fn draw_acp_talk(&self, grid: &mut Grid, talk: Rect, tab: &acp::Tab) {
        let theme = &self.view.theme;
        let lines = self.acp_lines(tab, talk.w);
        let rows = talk.h as usize;
        let last_top = lines.len().saturating_sub(rows);
        let top = last_top.saturating_sub(tab.back);
        let base = theme.sidebar;
        let dim = Style {
            fg: theme.gutter.fg,
            ..base
        };
        let right = talk.right();
        let look = (&*self.view.measure, theme);
        // What a reply's words stand on, as a page's: a table's box and lines, code's ground.
        let paged: Vec<(&crate::rendered::Row, f32)> = lines
            .iter()
            .skip(top)
            .take(rows)
            .enumerate()
            .filter_map(|(n, line)| match line {
                Line::Page(row) => Some((&**row, f32::from(talk.y) + n as f32)),
                _ => None,
            })
            .collect();
        let place = (f32::from(talk.x), f32::from(right), base.bg);
        crate::card_page::draw_blocks(grid, &paged, place, look);
        // What the person sent stands raised, as a card does, a run of its rows one block
        // reaching a little past them, the accent's bar its left edge.
        let shown: Vec<&Line> = lines.iter().skip(top).take(rows).collect();
        let mut n = 0;
        while n < shown.len() {
            let tool = matches!(shown[n], Line::Tool(..) | Line::Output(_));
            if !(matches!(shown[n], Line::You(_)) || self.view.direct_desktop && tool) {
                n += 1;
                continue;
            }
            let run = shown[n..]
                .iter()
                .take_while(|l| {
                    if tool {
                        matches!(l, Line::Tool(..) | Line::Output(_))
                    } else {
                        matches!(l, Line::You(_))
                    }
                })
                .count();
            cellix_components::acp::panel(
                grid,
                Rect::new(talk.x, talk.y + n as u16, talk.w, run as u16),
                tool,
                theme,
            );
            n += run;
        }
        let linked = |_: &crate::rendered::Glyph| false;
        for (n, line) in lines.iter().skip(top).take(rows).enumerate() {
            let y = talk.y + n as u16;
            let words = |grid: &mut Grid, text: &str, style: Style| {
                grid.label_at(
                    f32::from(talk.x + 2) + 0.24,
                    talk.x + 2,
                    y,
                    text,
                    style,
                    right,
                    100,
                );
            };
            match line {
                Line::Gap => {}
                Line::You(text) => {
                    let raised = Style {
                        bg: theme.popup,
                        ..base
                    };
                    if !self.view.direct_desktop {
                        grid.fill(Rect::new(talk.x, y, talk.w, 1), raised);
                    }
                    let bar = Style {
                        fg: theme.accent,
                        painted: true,
                        ..raised
                    };
                    grid.put_str(talk.x, y, "▎", bar, right);
                    grid.label(talk.x + 2, y, text, raised, right);
                }
                Line::Page(row) => {
                    let place = crate::card_page::Look {
                        x: f32::from(talk.x),
                        y,
                        right: f32::from(right),
                        ground: base.bg,
                        words: base.fg,
                        selected: None,
                        linked: &linked,
                    };
                    crate::card_page::draw_row(grid, row, &place, look);
                }
                Line::Words(text, kind) => {
                    let style = match kind {
                        Kind::Title => Style { bold: true, ..base },
                        Kind::Thought => Style {
                            italic: true,
                            ..dim
                        },
                        Kind::Note => dim,
                        Kind::Error => Style {
                            fg: theme.error,
                            ..base
                        },
                    };
                    grid.label(talk.x, y, text, style, right);
                }
                Line::Tool(mark, title, _) => {
                    mark.draw(grid, (talk.x, y), theme);
                    // The file it's about is a press away (`acp_mouse`).
                    words(grid, title, Style { bold: true, ..base });
                }
                Line::Output(text) => {
                    words(grid, text, dim);
                }
                Line::Diff(sign, text) => {
                    let fg = match sign {
                        '-' => theme.error,
                        '+' => theme.git_added,
                        _ => dim.fg,
                    };
                    grid.label(
                        talk.x,
                        y,
                        &format!("{sign} {text}"),
                        Style { fg, ..base },
                        right,
                    );
                }
                Line::Review(_) => {
                    self.draw_acp_actions(grid, talk, y, &["Keep".into(), "Discard".into()])
                }
                Line::PlanHead => {
                    let heading = Style { bold: true, ..dim };
                    grid.label_at(f32::from(talk.x), talk.x, y, "PLAN", heading, right, 80);
                }
                Line::Step(mark, text) => {
                    if let Some(mark) = mark {
                        mark.draw(grid, (talk.x, y), theme);
                    }
                    let style = if *mark == Some(Mark::Done) { dim } else { base };
                    words(grid, text, style);
                }
            }
        }
    }

    /// Where the status line's buttons stand, from the right, in row `y`.
    fn acp_status_places(&self, screen: Rect, y: u16, tab: &acp::Tab) -> Vec<(Rect, &'static str)> {
        let mut right = screen.right().saturating_sub(SIDE);
        let mut places = Vec::new();
        for label in acp_status_buttons(tab) {
            let cells = measures::button_cells(label, &*self.view.measure);
            let width = cells.chars().count() as u16;
            let x = right.saturating_sub(width);
            places.push((Rect::new(x, y, width, 1), *label));
            right = x.saturating_sub(1);
        }
        places
    }

    /// The line over the box: what's going on, and Stop while a turn runs, or Start Again
    /// once the agent has ended.
    fn draw_acp_status(
        &self,
        grid: &mut Grid,
        screen: Rect,
        (y, unfit): (u16, bool),
        tab: &acp::Tab,
    ) {
        let theme = &self.view.theme;
        let base = theme.sidebar;
        let dim = Style {
            fg: theme.gutter.fg,
            ..base
        };
        let left = screen.x + SIDE;
        let right = screen.right().saturating_sub(SIDE);
        let session = &tab.acp.session;
        let x = f32::from(left) + 0.5;
        let size = measures::WAIT_SPIN;
        let parts = acp_status_words(tab);
        match session.status() {
            Status::Running => grid.spinner(x, y, size, theme.accent, base),
            Status::NeedsYou => grid.dot(x, y, size, theme.attention, base),
            Status::Failed => grid.dot(x, y, size, theme.error, base),
            Status::Done => {}
        }
        // In the marks' column whether a mark stands before them or not, so the line doesn't
        // move as the state changes.
        let at = left + 2;
        let mut end = right;
        for (place, label) in self.acp_status_places(screen, y, tab) {
            let cells = measures::button_cells(label, &*self.view.measure);
            let hovered = (self.view.hover).is_some_and(|(hx, hy)| place.contains(hx, hy));
            // Start Again is the one way on once it has ended: filled, as Allow is.
            let (fill, fg) = if label == START_AGAIN {
                (theme.button, theme.button_text)
            } else {
                let quiet = theme.quiet_button(theme.sidebar.bg);
                let fill = if hovered {
                    theme.quiet_button(quiet)
                } else {
                    quiet
                };
                (fill, theme.text.fg)
            };
            let button = Style {
                fg,
                bg: fill,
                ..base
            };
            grid.large_button(place.x, y, &cells, label, fill, button);
            end = place.x.saturating_sub(2);
        }
        // The parts that fit before what ends the line, whole.
        let room = f32::from(end.saturating_sub(at));
        let mut words = String::new();
        for mut part in parts {
            // Beside two buttons in a narrow pane, shorter words before cut ones.
            if part == SAVING[0] {
                part = cellix_components::acp::saving(room, &*self.view.measure).into();
            }
            let longer = if words.is_empty() {
                part
            } else {
                format!("{words} · {part}")
            };
            let wide = self
                .view
                .measure
                .width(&longer, Font::default())
                .max(longer.chars().count() as f32);
            if !words.is_empty() && wide > room {
                break;
            }
            words = longer;
        }
        // A card with no room even for its buttons gives way to how to give it room: a press
        // there makes the pane taller (claude-1).
        if unfit && let Some(ask) = &session.ask {
            let link = Style {
                fg: theme.accent,
                ..base
            };
            grid.label(at, y, self.cramped_words(ask), link, end);
            return;
        }
        // What it's doing in the words' colour, the keys after it quietly.
        let (state, hints) = words.split_once(" · ").unwrap_or((words.as_str(), ""));
        grid.label(at, y, state, base, end);
        if !hints.is_empty() {
            let hints = format!(" · {hints}");
            let px = f32::from(at) + self.view.measure.width(state, Font::default());
            let cell = at + state.chars().count() as u16;
            grid.label_at(px, cell, y, &hints, dim, end, 100);
        }
    }

    fn draw_acp_box(&self, grid: &mut Grid, field: Rect, tab: &acp::Tab, keys: bool) {
        let (anchor, caret) = tab.input.ends();
        cellix_components::acp::Composer {
            name: &self.acp_agent_name(tab),
            ended: matches!(tab.acp.session.phase, Phase::Failed(_)),
            text: tab.input.text(),
            anchor,
            caret,
        }
        .draw(
            grid,
            field,
            keys,
            cellix_components::look::Look {
                theme: &self.view.theme,
                measure: &*self.view.measure,
            },
        );
    }

    /// The card asking the person: what the agent wants, a word on what it means, and the
    /// buttons, as the consent card stands.
    /// Draws the card asking the person, and says whether all it asks stood in the grid,
    /// whole or marked where it's cut, read back from its cells (claude-1's rule for 0.39.2).
    fn draw_acp_card(
        &self,
        grid: &mut Grid,
        area: Rect,
        (tab, session): (&acp::Tab, &str),
        laid: Option<&AskLaid>,
    ) -> (bool, Option<super::team::Reading>) {
        if let Some(laid) = laid {
            return self.draw_acp_asking(grid, area, (tab, session), laid);
        }
        (self.draw_acp_card_words(grid, area, tab), None)
    }

    /// The card asking to run something (`acp_asking_laid`): what it says stood whole, and
    /// the rows of its well this frame had in view, whole, for its reading (#185).
    fn draw_acp_asking(
        &self,
        grid: &mut Grid,
        area: Rect,
        (tab, session): (&acp::Tab, &str),
        laid: &AskLaid,
    ) -> (bool, Option<super::team::Reading>) {
        let theme = &self.view.theme;
        let lead = self.card_lead(area);
        let last = measures::DialogLast::Words;
        self.draw_card_led(grid, area, (lead, last, 0.0));
        let from = grid.painted_so_far();
        let base = Style {
            fg: theme.text.fg,
            bg: theme.popup,
            ..theme.bar
        };
        let strong = Style { bold: true, ..base };
        let dim = Style {
            fg: theme.popup_dim,
            ..base
        };
        let measure = &*self.view.measure;
        let bold = Font {
            bold: true,
            ..Font::default()
        };
        let right = area.right().saturating_sub(2);
        let x = area.x + 2;
        let mut y = area.y + 1;
        let room = right.saturating_sub(x);
        let heading = super::team::card_words(&laid.heading, room, measure, bold);
        grid.label(x, y, &heading, strong, right);
        let mut whole = heading == laid.heading && super::team::stands_in(grid, (x, y), &heading);
        y += 1;
        for line in &laid.says {
            grid.label(x, y, line, dim, right);
            whole &= super::team::stands_in(grid, (x, y), line);
            y += 1;
        }
        let labels = Self::acp_card_labels(tab, laid.allows());
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        let placed = self.card_buttons_right(area, &labels);
        let buttons_y = area.bottom().saturating_sub(2);
        // What's left to read: said beside the buttons where it fits, else in place of the
        // line saying what a command does, else under the opened well's rows, until it's all
        // read.
        // Read by the rows themselves: laid out again by a font, a zoom or a width, they're
        // other rows, and read again (claude-1, codex-106 on fb4f7872, 1).
        let key = format!(
            "{session}\u{1f}{}\u{1f}{:x}",
            laid.request,
            laid.rows_hash()
        );
        let total = laid.required;
        let unread = if laid.shown > 0 {
            (self.view.ask_shown.borrow()).unread(&key, total)
        } else {
            Vec::new()
        };
        let left = unread.len();
        // Where it offers no Allow, nothing waits on reading, so nothing says it does.
        let said = unread.first().filter(|_| laid.allows()).map(|first| {
            let rows = if left == 1 { "row" } else { "rows" };
            if tab.card.refused && tab.card.of == laid.request {
                let warn = Style {
                    fg: theme.warning(),
                    ..base
                };
                (
                    format!("Read {left} more {rows} to allow, from row {}", first + 1),
                    warn,
                )
            } else {
                (format!("Read {left} more {rows} to allow"), dim)
            }
        });
        let end = placed.first().map_or(right, |(_, at)| at.saturating_sub(2));
        let beside = said.as_ref().is_some_and(|(said, _)| {
            super::team::card_words(said, end.saturating_sub(x), measure, Font::default()) == *said
        });
        let in_place = said.as_ref().filter(|_| !beside && !laid.detail.is_empty());
        let in_foot = (said.as_ref())
            .filter(|_| !beside && in_place.is_none() && laid.more && laid.open)
            .map(|(said, style)| (said.as_str(), *style));
        let mut reading = None;
        if laid.shown > 0 {
            let rows = self.draw_acp_well(grid, area, y, laid, in_foot);
            reading = Some(super::team::Reading {
                key,
                rows,
                total,
                lit: left == 0,
            });
            y += laid.shown as u16 + u16::from(laid.more);
        }
        for (n, line) in laid.detail.iter().enumerate() {
            match in_place {
                Some((said, style)) if n == 0 => grid.label(x, y, said, *style, right),
                Some(_) => x,
                None => {
                    let end = grid.label(x, y, line, dim, right);
                    whole &= super::team::stands_in(grid, (x, y), line);
                    end
                }
            };
            y += 1;
        }
        for line in &laid.vague {
            grid.label(x, y, line, dim, right);
            whole &= super::team::stands_in(grid, (x, y), line);
            y += 1;
        }
        grid.lift_since(from, self.card_lift(last, lead));
        // Allow and Always Allow wait, with the dimmed words of buttons that can't act yet,
        // while rows are unread; Deny keeps its own (claude-1).
        let waiting: Vec<usize> = (labels.iter().enumerate())
            .filter(|(_, l)| left > 0 && matches!(**l, ALLOW | ALWAYS_ALLOW))
            .map(|(i, _)| i)
            .collect();
        // The main button is one that allows: Deny alone is never filled (claude-1).
        let allows_last = labels
            .last()
            .is_some_and(|l| matches!(*l, ALLOW | ALWAYS_ALLOW));
        let filled = (left == 0 && allows_last).then_some(labels.len().saturating_sub(1));
        let buttons = (&labels[..], filled);
        self.draw_card_buttons_waiting(grid, (buttons_y, 0.0), &placed, buttons, &waiting);
        if beside && let Some((said, style)) = &said {
            grid.label(x, buttons_y, said, *style, end);
        }
        // With no room for a row of what it asks, the card says why and how to get it, never
        // an empty band: a press makes the pane taller (claude-1).
        if laid.cramped
            && let Some(ask) = &tab.acp.session.ask
        {
            let link = Style {
                fg: theme.accent,
                ..base
            };
            let words = self.cramped_words(ask);
            let fits =
                super::team::card_words(words, end.saturating_sub(x), measure, Font::default());
            grid.label(x, buttons_y, &fits, link, end);
            whole &= fits == words;
        }
        (whole, reading)
    }

    /// The well of what will run, from row `y`: its rows in view in the code font, a row that
    /// goes on from the one before marked ↪, what stands for a hidden character in the warning
    /// colour, "… N more rows" and Show all under them where it's shut, and a bar where it
    /// scrolls. Says which rows stood in the grid whole.
    fn draw_acp_well(
        &self,
        grid: &mut Grid,
        area: Rect,
        y: u16,
        laid: &AskLaid,
        unread: Option<(&str, Style)>,
    ) -> Vec<usize> {
        use cellix_components::whole::SpanKind;
        let theme = &self.view.theme;
        let well = well_rect(area, y, laid);
        let painted = !self.view.measure.in_cells();
        let ground = Style {
            fg: theme.text.fg,
            bg: theme.well,
            painted,
            ..theme.bar
        };
        grid.fill(well, ground);
        if painted {
            let lead = self.card_lead(area);
            let inset = measures::columns(Self::card_room(), &*self.view.measure).unwrap_or(2.0);
            let left = f32::from(area.x) + lead + inset;
            let bounds = Bounds::cells(
                left,
                f32::from(well.y),
                f32::from(area.right()) - inset - left,
                f32::from(well.h),
            );
            grid.panel(bounds, 6, Some(theme.well), None);
        }
        let text_x = well.x + 3;
        let text_right = well.right().saturating_sub(2);
        let mut rows = Vec::new();
        for (i, line) in laid.well.iter().enumerate().skip(laid.top).take(laid.shown) {
            let row = y + (i - laid.top) as u16;
            if line.continues {
                let mark = Style {
                    fg: theme.popup_dim,
                    ..ground
                };
                grid.put_str(well.x + 1, row, WRAP_MARK, mark, text_x);
                self.well_text(
                    grid,
                    (f32::from(well.x + 1), row),
                    WRAP_MARK,
                    theme.popup_dim,
                    text_x,
                );
            } else if let Some(end) = laid.marks.get(i).copied().flatten() {
                // How a diff's line ends, beside it where its words can't be.
                let fg = theme.warning();
                grid.put_str(well.x + 1, row, end, Style { fg, ..ground }, text_x);
                self.well_text(grid, (f32::from(well.x + 1), row), end, fg, text_x);
            }
            let mut at = text_x;
            let mut before = String::new();
            // A field's name dimmed, its value and the command's rows as they are.
            let mut key = laid.keys.get(i).copied().unwrap_or(0);
            for span in &line.spans {
                let fg = match span.kind {
                    // The change's size, which opens the diffs: a link.
                    SpanKind::Text if laid.change == Some(i) => theme.accent,
                    SpanKind::Text => theme.text.fg,
                    _ => theme.warning(),
                };
                let cut = key.min(span.text.len());
                key -= cut;
                let named = matches!(span.kind, SpanKind::Text) && span.text.is_char_boundary(cut);
                let (name, rest) = if named {
                    span.text.split_at(cut)
                } else {
                    ("", span.text.as_str())
                };
                for (text, fg) in [(name, theme.popup_dim), (rest, fg)] {
                    if text.is_empty() {
                        continue;
                    }
                    at = grid.put_str(at, row, text, Style { fg, ..ground }, text_right);
                    let from = f32::from(text_x) + self.view.measure.width(&before, MONO);
                    self.well_text(grid, (from, row), text, fg, text_right);
                    before.push_str(text);
                }
            }
            if !line.cut && super::team::stands_in(grid, (text_x, row), &line.text()) {
                rows.push(i);
            }
        }
        let past = laid.well.len().saturating_sub(laid.top + laid.shown);
        if laid.more {
            let row = y + laid.shown as u16;
            let total = laid.well.len();
            let (words, toggle) = if laid.open {
                let words = unread.map_or_else(|| format!("{total} rows"), |(u, _)| u.to_string());
                (words, SHOW_LESS)
            } else {
                let rows = if past == 1 { "row" } else { "rows" };
                (format!("… {past} more {rows}"), SHOW_ALL)
            };
            let quiet = Style {
                fg: (unread.filter(|_| laid.open)).map_or(theme.popup_dim, |(_, style)| style.fg),
                bg: theme.well,
                ..theme.bar
            };
            // The toggle at the well's right, where it stands open or shut (claude-1).
            let font = self.view.measure.width(toggle, Font::default());
            let wide = font.max(super::team::grid_cells(toggle)).ceil() as u16;
            let toggle_x = text_right.saturating_sub(wide).max(text_x);
            grid.label(text_x, row, &words, quiet, toggle_x.saturating_sub(2));
            let link = Style {
                fg: theme.accent,
                bg: theme.well,
                ..theme.bar
            };
            grid.label(toggle_x, row, toggle, link, text_right);
        }
        if (laid.open || !laid.more) && laid.shown < laid.well.len() {
            cellix_components::acp::scroll_bar(
                grid,
                Rect::new(well.x, y, well.w, laid.shown as u16),
                laid.top,
                laid.well.len(),
                painted,
                theme,
            );
        }
        rows
    }

    /// Paints `text` in the code font over its cells, where the tier paints words.
    fn well_text(&self, grid: &mut Grid, (x, y): (f32, u16), text: &str, fg: Rgb, right: u16) {
        if self.view.measure.in_cells() {
            return;
        }
        grid.text_run((x, f32::from(y)), f32::from(right), text, (fg, false), MONO);
    }

    /// A press, a drag or the wheel on the card's well, its Show all or its Show less: says
    /// whether it took it. The wheel scrolls the well three rows a turn, opening it; a press on
    /// its bar, or a drag along it, scrolls it there (#185).
    fn acp_well_mouse(&mut self, index: usize, screen: Rect, mouse: MouseEvent) -> bool {
        let Some(tab) = self.dock.sessions.get(index).and_then(|s| s.acp.as_deref()) else {
            return false;
        };
        let places = self.acp_places(screen, tab);
        let Some(card) = places.card.filter(|card| card.contains(mouse.x, mouse.y)) else {
            return false;
        };
        let Some(laid) = self.acp_asking_laid(tab, card.w, places.card_rows) else {
            return false;
        };
        let total = laid.well.len();
        let y = laid.well_y(card);
        let well = well_rect(card, y, &laid);
        let on_well = laid.shown > 0 && well.contains(mouse.x, mouse.y);
        let request = laid.request.clone();
        let wheel = matches!(mouse.kind, MouseKind::ScrollUp | MouseKind::ScrollDown);
        if wheel && on_well && (laid.more || laid.shown < total) {
            let down = mouse.kind == MouseKind::ScrollDown;
            self.change_card_view(index, &request, |view| view.open = true);
            let Some(tab) = self.dock.sessions.get(index).and_then(|s| s.acp.as_deref()) else {
                return true;
            };
            let shown = self
                .acp_asking_laid(tab, card.w, places.card_rows)
                .map_or(laid.shown, |laid| laid.shown);
            let most = total.saturating_sub(shown);
            // Never past a row: a well of one or two rows steps by what it shows.
            let step = WHEEL_ROWS.min(shown).max(1);
            self.change_card_view(index, &request, |view| {
                view.top = if down {
                    (view.top + step).min(most)
                } else {
                    view.top.saturating_sub(step)
                };
            });
            return true;
        }
        if wheel {
            return false;
        }
        let press = mouse.kind == MouseKind::Left;
        // The words saying there's no room for what it asks make the pane taller.
        if press && laid.cramped && mouse.y == card.bottom().saturating_sub(2) {
            let labels = Self::acp_card_labels(tab, laid.allows());
            let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
            let placed = self.card_buttons_right(card, &labels);
            let end = placed
                .first()
                .map_or(card.right(), |(_, at)| at.saturating_sub(2));
            if mouse.x >= card.x + 2 && mouse.x < end {
                if self.view.maximized != Some(super::Maximized::Pane) {
                    self.toggle_maximized(super::Maximized::Pane);
                }
                return true;
            }
        }
        // The compact card's change: its diffs shown, or put away.
        if press
            && let Some(change) = laid.change
            && (laid.top..laid.top + laid.shown).contains(&change)
            && mouse.y == y + (change - laid.top) as u16
            && well.contains(mouse.x, mouse.y)
        {
            // Shown, the well opens at the change, so the diffs stand under it rather than
            // under "… N more rows"; put away, it shuts.
            self.change_card_view(index, &request, |view| {
                view.diffs = !view.diffs;
                view.open = view.diffs;
                view.top = if view.diffs { change } else { 0 };
            });
            return true;
        }
        // Show all, or Show less, on the row under the well's rows.
        let foot = y + laid.shown as u16;
        if press && laid.more && mouse.y == foot && well.contains(mouse.x, mouse.y) {
            let open = !laid.open;
            self.change_card_view(index, &request, |view| {
                view.open = open;
                view.top = 0;
            });
            return true;
        }
        // The bar, pressed or dragged along.
        let column = well.right().saturating_sub(1);
        let scrolls = (laid.open || !laid.more) && laid.shown > 0 && laid.shown < total;
        let on_bar = mouse.x == column && (y..y + laid.shown as u16).contains(&mouse.y);
        // A drag begun on it goes on past its ends, in its column of the card, and stops there;
        // one begun elsewhere, a selection, crosses it as it would anything (claude-1 on #185).
        let pressed = on_bar && mouse.kind == MouseKind::Left;
        let dragged = mouse.x == column
            && mouse.kind == MouseKind::Drag
            && self.view.drag == super::Drag::WellBar;
        if scrolls && (pressed || dragged) {
            if pressed {
                self.view.drag = super::Drag::WellBar;
            }
            // By where the pointer is, not its row: a well of one row runs from its first row
            // to its last down that one row, and a taller one from its first row's middle to
            // its last's (claude-1 on #185: in one row, a press by rows only gave the first).
            let along = mouse.fine_y - f32::from(y);
            let part = if laid.shown > 1 {
                (along - 0.5) / (laid.shown - 1) as f32
            } else {
                (along - 0.25) / 0.5
            };
            let most = total - laid.shown;
            let top = ((part.clamp(0.0, 1.0) * most as f32).round() as usize).min(most);
            self.change_card_view(index, &request, |view| view.top = top);
            return true;
        }
        false
    }

    /// Page Up and Page Down on a card whose well holds more than it shows: they scroll the
    /// well, a page less a row at a time, opening it, so every row is reached from the keys as
    /// from the wheel. Says whether it took the key; elsewhere they scroll the conversation.
    /// The width of the card the active agent's tab shows, for a test that lays out as it does.
    #[cfg(test)]
    pub(super) fn acp_card_width(&self) -> Option<u16> {
        let tab = self.dock.sessions.get(self.dock.active?)?.acp.as_deref()?;
        self.acp_places(self.dock_screen()?, tab)
            .card
            .map(|card| card.w)
    }

    /// What the active agent's card shows in its well, line by line, before it's wrapped.
    #[cfg(test)]
    pub(super) fn acp_card_lines(&self) -> Vec<String> {
        let Some(tab) = (self.dock.active)
            .and_then(|index| self.dock.sessions.get(index))
            .and_then(|session| session.acp.as_deref())
        else {
            return Vec::new();
        };
        (tab.acp.session.ask.as_ref()).map_or_else(Vec::new, |ask| self.will_run_of(tab, ask).lines)
    }

    pub(super) fn acp_well_key(&mut self, key: cellix_input::KeyEvent) -> bool {
        use cellix_input::Key;
        let down = match key.key {
            Key::PageDown => true,
            Key::PageUp => false,
            _ => return false,
        };
        let Some(index) = self.dock.active else {
            return false;
        };
        let Some(tab) = self.dock.sessions.get(index).and_then(|s| s.acp.as_deref()) else {
            return false;
        };
        let screen = self.dock_screen().unwrap_or_default();
        let places = self.acp_places(screen, tab);
        let Some(card) = places.card else {
            return false;
        };
        let Some(laid) = self.acp_asking_laid(tab, card.w, places.card_rows) else {
            return false;
        };
        let total = laid.well.len();
        if laid.shown == 0 || (laid.shown >= total && !laid.more) {
            return false;
        }
        let request = laid.request.clone();
        // Shut, it opens where it stands: its first page holds the rows "… N more" hid, which a
        // page on from there would pass unseen.
        let shut = laid.more && !laid.open;
        self.change_card_view(index, &request, |view| {
            if shut {
                view.top = 0;
            }
            view.open = true;
        });
        if shut && down {
            return true;
        }
        let Some(tab) = self.dock.sessions.get(index).and_then(|s| s.acp.as_deref()) else {
            return true;
        };
        let shown = (self.acp_asking_laid(tab, card.w, places.card_rows))
            .map_or(laid.shown, |laid| laid.shown)
            .max(1);
        let most = total.saturating_sub(shown);
        let step = shown.saturating_sub(1).max(1);
        self.change_card_view(index, &request, |view| {
            view.top = if down {
                (view.top + step).min(most)
            } else {
                view.top.saturating_sub(step)
            };
        });
        true
    }

    /// Changes how tab `index`'s card shows `request`, starting it over for another.
    fn change_card_view(
        &mut self,
        index: usize,
        request: &str,
        change: impl FnOnce(&mut acp::CardView),
    ) {
        let Some(tab) = self
            .dock
            .sessions
            .get_mut(index)
            .and_then(|s| s.acp.as_mut())
        else {
            return;
        };
        if tab.card.of != request {
            tab.card = acp::CardView {
                of: request.to_string(),
                ..acp::CardView::default()
            };
        }
        change(&mut tab.card);
    }

    /// The card asking the person, as before #185: a title and words under it.
    fn draw_acp_card_words(&self, grid: &mut Grid, area: Rect, tab: &acp::Tab) -> bool {
        let Some((asked, words)) = self.acp_card_words(tab, area.w) else {
            return false;
        };
        let theme = &self.view.theme;
        let lead = self.card_lead(area);
        let last = measures::DialogLast::Words;
        self.draw_card_led(grid, area, (lead, last, 0.0));
        let from = grid.painted_so_far();
        let base = Style {
            fg: theme.text.fg,
            bg: theme.popup,
            ..theme.bar
        };
        let strong = Style { bold: true, ..base };
        let dim = Style {
            fg: theme.popup_dim,
            ..base
        };
        let right = area.right().saturating_sub(2);
        // Cut, where they must be, with "…" on cells and pixels alike (0.39.2).
        let (room, measure) = (right.saturating_sub(area.x + 2), &*self.view.measure);
        let bold = Font {
            bold: true,
            ..Font::default()
        };
        let title = super::team::card_title(&asked, room, measure, bold);
        let line_end = grid.label(area.x + 2, area.y + 1, &title.line, strong, right);
        // The count of its further lines, quietly, apart from the words it asks.
        if !title.mark.is_empty() {
            let x = f32::from(area.x + 2) + measure.width(&title.line, bold);
            grid.label_at(x, line_end, area.y + 1, &title.mark, dim, right, 100);
        }
        let mut words_whole = title.whole
            && super::team::stands_in(grid, (area.x + 2, area.y + 1), &title.line)
            && super::team::stands_in(grid, (line_end, area.y + 1), &title.mark);
        for (i, line) in words.iter().enumerate() {
            let line = super::team::card_words(line, room, measure, Font::default());
            let y = area.y + 2 + i as u16;
            grid.label(area.x + 2, y, &line, dim, right);
            words_whole &= super::team::stands_in(grid, (area.x + 2, y), &line);
        }
        grid.lift_since(from, self.card_lift(last, lead));
        let labels = Self::acp_card_labels(tab, true);
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        let placed = self.card_buttons_right(area, &labels);
        let y = area.bottom().saturating_sub(2);
        let filled = Some(labels.len().saturating_sub(1));
        self.draw_card_buttons(grid, (y, 0.0), &placed, (&labels, filled));
        words_whole
    }

    fn review_acp_edit(&mut self, index: usize, edit: usize, keep: bool) -> Result<(), String> {
        let Some(tab) = self.dock.sessions[index].acp.as_mut() else {
            return Err("This edit has already been reviewed or is no longer available".into());
        };
        let Some(change) = tab.edits.get_mut(edit) else {
            return Err("This edit has already been reviewed or is no longer available".into());
        };
        if change.decision.is_some() {
            return Err("This edit has already been reviewed or is no longer available".into());
        }
        if keep {
            change.decision = Some("Kept");
            return Ok(());
        }
        let path = change.path.clone();
        let open = |e: &crate::editor::Editor| e.buffer.path().is_some_and(|p| same_file(p, &path));
        if self.editors.iter().any(|e| open(e) && e.buffer.is_dirty()) {
            return Err("Save or undo your edits to this file first".into());
        }
        if let Err(error) = change.discard(self.workspace.root()) {
            return Err(format!("Could not discard this edit. {error}"));
        }
        change.decision = Some("Discarded");
        for editor in self.editors.iter_mut().filter(|e| open(e)) {
            if path.exists() {
                let _ = editor.reload();
            }
        }
        if let Some(review) = self.review.as_mut() {
            review.refresh();
        }
        self.say("Discarded the agent’s edit");
        Ok(())
    }

    /// The same measured cells position each button and receive its press.
    fn acp_actions(&self, area: Rect, y: u16, labels: &[String]) -> Vec<(Rect, String)> {
        let mut x = area.x;
        let mut buttons = Vec::new();
        for word in labels {
            let cells = measures::button_cells(word, &*self.view.measure);
            let wide = cells.chars().count() as u16;
            if wide > area.right().saturating_sub(x) {
                break;
            }
            buttons.push((Rect::new(x, y, wide, 1), cells));
            x += wide + 1;
        }
        buttons
    }

    fn draw_acp_actions(&self, grid: &mut Grid, area: Rect, y: u16, labels: &[String]) {
        let theme = &self.view.theme;
        for ((cell, cells), word) in self.acp_actions(area, y, labels).into_iter().zip(labels) {
            let hovered = self.view.hover.is_some_and(|(x, y)| cell.contains(x, y));
            let (bg, fg) = if word == "Keep" {
                (theme.button, theme.button_text)
            } else {
                let base = theme.quiet_button(theme.sidebar.bg);
                (
                    if hovered {
                        theme.quiet_button(base)
                    } else {
                        base
                    },
                    theme.text.fg,
                )
            };
            grid.button(
                cell.x,
                y,
                &cells,
                word,
                bg,
                Style {
                    bg,
                    fg,
                    ..theme.sidebar
                },
            );
        }
    }

    fn acp_context_labels(&self, tab: &acp::Tab, width: u16) -> Vec<String> {
        let mut labels = Vec::new();
        let budget = width.saturating_sub(12) / tab.context.len().max(1) as u16;
        for path in &tab.context {
            let name = crate::context::elide(
                &file_name_of(path),
                f32::from(budget.saturating_sub(6)),
                &*self.view.measure,
            );
            labels.push(format!("{name} ×"));
        }
        if tab.context.len() < 2 {
            labels.push("+ File".into());
        }
        labels
    }

    fn change_acp_context(&mut self, index: usize, n: usize) {
        let file = self
            .editors
            .get(self.active())
            .and_then(|e| e.buffer.path());
        let Some(tab) = self.dock.sessions[index].acp.as_mut() else {
            return;
        };
        if n < tab.context.len() {
            tab.context.remove(n);
            return;
        }
        let Some(file) = file.and_then(|path| path.strip_prefix(self.workspace.root()).ok()) else {
            self.say("Open a workspace file to add it to this message");
            return;
        };
        if let Err(why) = tab.attach(file) {
            self.say(why);
        }
    }

    /// A press in ACP tab `index`, whose body is `screen`. Says whether it took it.
    pub(super) fn acp_mouse(&mut self, index: usize, screen: Rect, mouse: MouseEvent) -> bool {
        // The card's own: its well scrolls, opens and shuts, and its bar drags (#185).
        if self.acp_well_mouse(index, screen, mouse) {
            return true;
        }
        let Some(tab) = self.dock.sessions.get(index).and_then(|s| s.acp.as_deref()) else {
            return false;
        };
        let places = self.acp_places(screen, tab);
        match mouse.kind {
            MouseKind::ScrollUp | MouseKind::ScrollDown => {
                let lines = self.acp_lines(tab, places.talk.w).len();
                let most = lines.saturating_sub(places.talk.h as usize);
                if let Some(tab) = self.dock.sessions[index].acp.as_mut() {
                    tab.back = if mouse.kind == MouseKind::ScrollUp {
                        (tab.back + WHEEL_ROWS).min(most)
                    } else {
                        tab.back.saturating_sub(WHEEL_ROWS)
                    };
                }
                return true;
            }
            MouseKind::Left => {}
            _ => return screen.contains(mouse.x, mouse.y),
        }
        if !screen.contains(mouse.x, mouse.y) {
            return false;
        }
        self.dock.focused = true;
        // The card's buttons.
        if let Some(card) = places.card {
            let laid = self.acp_asking_laid(tab, card.w, places.card_rows);
            let labels = Self::acp_card_labels(tab, laid.as_ref().is_none_or(AskLaid::allows));
            let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
            let y = card.bottom().saturating_sub(2);
            let nudge = self.card_button_nudge();
            let (fine_x, fine_y) = mouse.at();
            let hit = self
                .card_buttons_right(card, &refs)
                .into_iter()
                .position(|(cells, x)| {
                    let width = cells.chars().count() as u16;
                    on_large_button((x, y), width, (fine_x - nudge, fine_y))
                });
            // The button the window showed under the pointer, on the request it showed, or
            // nothing: never one worked out from the layout since (codex-106's recheck of
            // 0.39.2).
            if let Some(ask) = &tab.acp.session.ask
                && card.contains(mouse.x, mouse.y)
            {
                let asks = format!(
                    "{}\u{1f}{}",
                    session_id(&self.dock.sessions[index]),
                    ask.card_request()
                );
                let look = (self.clock.now(), self.dialog_arm);
                // Allow and Always Allow grant: only on a card shown whole (claude-1's rule).
                let grants = |answer| matches!(answer, Answer::Allow | Answer::AlwaysAllow);
                let pressed = self.view.ask_shown.borrow_mut().pressed(
                    &self.view.draws.borrow(),
                    (mouse.y, (fine_x, fine_y)),
                    &asks,
                    look,
                    grants,
                );
                use super::team::CardPress;
                match pressed {
                    // Rows unread: nothing is allowed, and the well opens at the first of them.
                    CardPress::Unread { first, left } => {
                        let request = ask.card_request();
                        if let Some(tab) = self.dock.sessions[index].acp.as_mut() {
                            let diffs = tab.card.of == request && tab.card.diffs;
                            tab.card = acp::CardView {
                                of: request,
                                open: true,
                                top: first,
                                refused: true,
                                diffs,
                            };
                        }
                        let rows = if left == 1 { "row" } else { "rows" };
                        self.say(format!("Read the {left} {rows} left before allowing"));
                    }
                    CardPress::Ready => self.say(super::team::CARD_READY),
                    CardPress::Act(answer) => self.answer_acp(index, answer),
                    CardPress::Changed(shown) if shown || hit.is_some() => {
                        self.say(super::team::CARD_CHANGED);
                    }
                    CardPress::JustMoved => self.say(super::team::CARD_JUST_CAME),
                    CardPress::Moved => self.say(super::MOVED),
                    CardPress::Hidden => self.say(super::team::CARD_HIDDEN),
                    CardPress::Changed(_) | CardPress::Missed => {}
                }
                return true;
            }
            if let Some(hit) = hit {
                if let Phase::SignIn(ways) = &tab.acp.session.phase {
                    let way = ways.get(hit).map(|w| w.id.clone());
                    if let (Some(way), Some(tab)) = (way, self.dock.sessions[index].acp.as_mut()) {
                        tab.acp.session.sign_in(&way);
                        tab.acp.flush();
                    }
                }
                return true;
            }
            if card.contains(mouse.x, mouse.y) {
                return true;
            }
        }
        if places.context == Some(mouse.y) {
            let labels = self.acp_context_labels(tab, places.field.w);
            if let Some(n) = self
                .acp_actions(places.field, mouse.y, &labels)
                .iter()
                .position(|(r, _)| r.contains(mouse.x, mouse.y))
            {
                self.change_acp_context(index, n);
            }
            return true;
        }
        // Where its card has no room, the status line's words make the pane taller.
        if places.unfit && mouse.y == places.status && mouse.kind == MouseKind::Left {
            let buttons = self.acp_status_places(screen, places.status, tab);
            let bx = (buttons.last()).map_or(screen.right().saturating_sub(SIDE), |(r, _)| r.x);
            if mouse.x < bx.saturating_sub(1) {
                if self.view.maximized != Some(super::Maximized::Pane) {
                    self.toggle_maximized(super::Maximized::Pane);
                }
                return true;
            }
        }
        // The status line's buttons.
        let button = (self
            .acp_status_places(screen, places.status, tab)
            .into_iter())
        .find(|(place, _)| place.contains(mouse.x, mouse.y));
        if let Some((_, label)) = button {
            if label == START_AGAIN {
                self.restart_acp(index);
            } else if let Some(tab) = self.dock.sessions[index].acp.as_mut() {
                if label == STOP {
                    tab.stop();
                } else {
                    tab.acp.send_without();
                }
                tab.acp.flush();
            }
            return true;
        }
        // A tool call about a file opens it.
        if places.talk.contains(mouse.x, mouse.y) {
            let lines = self.acp_lines(tab, places.talk.w);
            let rows = places.talk.h as usize;
            let top = lines.len().saturating_sub(rows).saturating_sub(tab.back);
            let at = top + usize::from(mouse.y - places.talk.y);
            if let Some(Line::Review(edit)) = lines.get(at) {
                let labels = ["Keep".into(), "Discard".into()];
                if let Some(n) = self
                    .acp_actions(places.talk, mouse.y, &labels)
                    .iter()
                    .position(|(r, _)| r.contains(mouse.x, mouse.y))
                    && let Err(why) = self.review_acp_edit(index, *edit, n == 0)
                {
                    self.say(why);
                }
                return true;
            }
            if let Some(Line::Tool(_, _, Some(path))) = lines.get(at) {
                let path = PathBuf::from(path);
                let path = if path.is_absolute() {
                    path
                } else {
                    self.workspace.root().join(path)
                };
                if path.is_file()
                    && let Err(e) = self.open(&path)
                {
                    self.say(format!("Could not open {}: {e}", path.display()));
                }
            }
        }
        true
    }
}

#[cfg(test)]
thread_local! {
    /// What a test does the moment after an agent's read has been taken from the file or its
    /// buffer, before anything else: a save there is one the agent never saw.
    pub(super) static AFTER_READ: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        std::cell::RefCell::new(None);
}

#[cfg(test)]
fn after_read() {
    if let Some(then) = AFTER_READ.with(|hook| hook.borrow_mut().take()) {
        then();
    }
}

/// Whether two paths are one file: by name, once resolved, or by a hard link.
fn is_file(a: &Path, b: &Path) -> bool {
    same_file(a, b) || cellix_core::one_file(a, b)
}

/// Whether two paths name one file, as written or once resolved.
fn same_file(a: &Path, b: &Path) -> bool {
    a == b || matches!((dunce::canonicalize(a), dunce::canonicalize(b)), (Ok(x), Ok(y)) if x == y)
}

/// Takes the checkpoint a turn begins at, telling the tab how it goes. The tab decides when the
/// prompt goes, so nothing here holds it: a thread stuck on a disk is just not heard of again.
/// Says whether there's one.
fn checkpoint_turn(root: &Path, text: &str, tell: &crate::wake::Sender<acp::Told>) -> bool {
    let line = text.lines().next().unwrap_or("Prompt").trim();
    let mut label: String = line.chars().take(60).collect();
    if line.chars().count() > 60 {
        label.push('…');
    }
    let saved = cellix_review::checkpoint_told(root, &label, |turn| {
        let _ = tell.send(acp::Told::Naming(turn.clone()));
    });
    let is = matches!(saved, cellix_review::Saved::Yes(_));
    let _ = tell.send(acp::Told::Done(saved));
    is
}

/// Whether what a checkpoint had no time for is read once the prompt has gone. A test asks for
/// it, as the others' stand-ins for a slow git would go on past their end.
fn fills(root: &Path) -> bool {
    !cfg!(test) || root.join(".git/fills").exists()
}

/// Does what waits for the disk one after another, on a thread of its own, so nothing that
/// draws or sends waits for a disk that doesn't answer.
#[derive(Clone)]
pub(super) struct InOrder(std::sync::Arc<Queue>);

type Job = Box<dyn FnOnce() + Send>;

struct Queue {
    jobs: std::sync::Mutex<Option<std::sync::mpsc::Sender<Job>>>,
    /// Closed once all that was asked is done.
    done: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
}

impl InOrder {
    pub(super) fn new() -> Self {
        let (jobs, asked) = std::sync::mpsc::channel::<Job>();
        let (ending, done) = std::sync::mpsc::channel::<()>();
        let _ = std::thread::Builder::new()
            .name("in-order".into())
            .spawn(move || {
                let _ending = ending;
                for job in asked {
                    job();
                }
            });
        Self(std::sync::Arc::new(Queue {
            jobs: std::sync::Mutex::new(Some(jobs)),
            done: std::sync::Mutex::new(done),
        }))
    }

    /// Does `job` once all before it are done.
    pub(super) fn then(&self, job: impl FnOnce() + Send + 'static) {
        let jobs = self.0.jobs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(jobs) = &*jobs {
            let _ = jobs.send(Box::new(job));
        }
    }
}

/// What was asked is done before the last that could ask goes, as an editor that quits. A disk
/// that doesn't answer is waited for a second, no more: what's not written by then is lost.
impl Drop for Queue {
    fn drop(&mut self) {
        drop((self.jobs.get_mut().unwrap_or_else(|e| e.into_inner())).take());
        let done = self.done.get_mut().unwrap_or_else(|e| e.into_inner());
        let _ = done.recv_timeout(std::time::Duration::from_secs(1));
    }
}

/// What the agent is doing as news of an agent: the state and the words its hooks would give.
fn acp_state(name: &str, tab: &acp::Tab) -> (AgentState, String) {
    let session = &tab.acp.session;
    match session.status() {
        Status::Running => (AgentState::Working, "Working".to_string()),
        Status::NeedsYou => {
            let detail = match &session.ask {
                Some(ask) => format!("{name} asks: {}", ask.title),
                None => format!("{name} needs you to sign in"),
            };
            (AgentState::NeedsYou, detail)
        }
        Status::Failed => {
            let why = match &session.phase {
                Phase::Failed(why) => why.clone(),
                _ => "the turn failed".to_string(),
            };
            (AgentState::Idle, format!("Stopped: {why}"))
        }
        Status::Done => match tab.ended.as_deref() {
            None => (AgentState::Idle, "Ready".to_string()),
            Some("cancelled") => (AgentState::Idle, "Cancelled".to_string()),
            Some("refusal") => (
                AgentState::Idle,
                "Stopped: it declined to go on".to_string(),
            ),
            Some(_) => (AgentState::Idle, "Finished".to_string()),
        },
    }
}

/// What the line over the box says, in parts the first of which always shows and the rest
/// while they fit: what's going on, then the keys for it.
fn acp_status_words(tab: &acp::Tab) -> Vec<String> {
    let session = &tab.acp.session;
    let one = |words: &str| vec![words.to_string()];
    match &session.phase {
        Phase::Starting => one("Starting…"),
        Phase::SignIn(_) => one("Needs you to sign in"),
        Phase::Failed(_) => one("Ended"),
        Phase::Working if session.ask.is_some() => one("Waiting for your answer"),
        Phase::Working if session.is_cancelling() => one("Stopping…"),
        Phase::Working if tab.acp.held() == Some(acp::Held::Going) => {
            one("Sending without a checkpoint…")
        }
        Phase::Working if matches!(tab.acp.held(), Some(acp::Held::Said | acp::Held::Offered)) => {
            let mut parts = one(SAVING[0]);
            parts.push("Esc to take it back".to_string());
            match tab.queued.len() {
                0 => {}
                1 => parts.push("1 more waits".to_string()),
                n => parts.push(format!("{n} more wait")),
            }
            parts
        }
        Phase::Working => {
            // What waits to be sent is said first, then how long it has worked.
            let mut parts = vec![match tab.queued.len() {
                0 => "Working".to_string(),
                1 => "Working · 1 message waits".to_string(),
                n => format!("Working · {n} messages wait"),
            }];
            if let Some(at) = session.since {
                parts.push(crate::agents::ago(at));
            }
            parts.push("Esc to stop".to_string());
            parts
        }
        Phase::Ready => vec![
            "Enter to send".to_string(),
            "Shift+Enter for a new line".to_string(),
        ],
    }
}

/// The buttons at the status line's end, from the right: Stop while a turn runs, beside it
/// Send Without It once its prompt has waited a while for its checkpoint, and Start Again once
/// the agent has ended. Stop keeps its place as the other comes, so a press meant for it can't
/// send what it was to stop.
fn acp_status_buttons(tab: &acp::Tab) -> &'static [&'static str] {
    match (&tab.acp.session.phase, tab.acp.held()) {
        (Phase::Working, Some(acp::Held::Going)) => &[],
        (Phase::Working, _) if tab.acp.session.is_cancelling() => &[],
        (Phase::Working, Some(acp::Held::Offered)) => &[STOP, SEND_WITHOUT],
        (Phase::Working, _) => &[STOP],
        (Phase::Failed(_), _) => &[START_AGAIN],
        _ => &[],
    }
}

/// What an agent's ask asks, by its kind, as its card's heading and its row's first line say
/// it (claude-desk's #185, from the canvas).
pub(crate) fn asked_heading(name: &str, ask: &acp::Ask) -> String {
    let what = match ask.kind.as_str() {
        "execute" => "run a command",
        "edit" => "edit a file",
        "delete" => "delete a file",
        "move" => "move a file",
        "read" => "read a file",
        "fetch" => "fetch from the network",
        "search" => "search",
        _ => "use a tool",
    };
    format!("{name} asks to {what}")
}

/// The command an ask runs, where that's all it asks: an `execute` whose raw input is the
/// command, as a string, with at most the agent's description of it beside it, and nothing
/// else of what an answer would allow (no paths, no diff). Kept as the agent gave it: what a
/// row shows under its heading and what its Allow grants.
pub(crate) fn listed_command(ask: &acp::Ask) -> Option<String> {
    if ask.kind != "execute" {
        return None;
    }
    let empty = |key| {
        ask.field(key)
            .is_none_or(|v| v.is_null() || v == &serde_json::json!([]))
    };
    if !empty("locations") || !empty("content") {
        return None;
    }
    let input = ask.field("rawInput")?.as_object()?;
    if input
        .keys()
        .any(|key| key != "command" && key != "description")
    {
        return None;
    }
    let command = input.get("command")?.as_str()?;
    (!command.trim().is_empty()).then(|| command.to_string())
}

/// The card's title for what the agent asks: "Codex wants to edit README.md" where its tool
/// call's title starts with a word in capitals ("Edit README.md"), else with a colon before
/// what it said, as a command is.
fn wants_to(name: &str, title: &str) -> String {
    let mut letters = title.chars();
    match (letters.next(), letters.next()) {
        (Some(first), Some(second)) if first.is_uppercase() && second.is_lowercase() => {
            let rest: String = title.chars().skip(1).collect();
            format!("{name} wants to {}{rest}", first.to_lowercase())
        }
        _ => format!("{name} wants to: {title}"),
    }
}

/// Both kinds of window offer only the choices present in the request.
fn acp_choices(ask: &acp::Ask, allow: bool) -> Vec<Answer> {
    let mut choices = Vec::new();
    if ask.offers(Answer::Deny) {
        choices.push(Answer::Deny);
    } else if ask.offers(Answer::AlwaysDeny) {
        choices.push(Answer::AlwaysDeny);
    }
    // A card with no room for one row of what it asks offers Deny alone (#185).
    if allow && ask.offers(Answer::AlwaysAllow) {
        choices.push(Answer::AlwaysAllow);
    }
    if allow && ask.offers(Answer::Allow) {
        choices.push(Answer::Allow);
    }
    choices
}

fn acp_detail(ask: &acp::Ask, run: &WillRun) -> &'static str {
    match (ask.kind.as_str(), run.compact) {
        (_, Some(true)) => "Press the change to see it here. It's in Review too.",
        (_, Some(false)) => "File changes appear in Review.",
        ("execute", _) => "It runs a command as you.",
        ("fetch", _) => "It reads from the network.",
        _ => "It goes on once you answer.",
    }
}

/// The answer a frame card's button gives, by its label.
fn answer_of(label: &str) -> Answer {
    match label {
        ALLOW => Answer::Allow,
        ALWAYS_ALLOW => Answer::AlwaysAllow,
        ALWAYS_DENY => Answer::AlwaysDeny,
        _ => Answer::Deny,
    }
}

/// The most rows of what will run a card shows whole, the rows it shows shut when there are
/// more, and the most it shows opened, scrolling (claude-1's numbers for #185).
const WELL_WHOLE: usize = 6;
const WELL_SHORT: usize = 5;
const WELL_OPEN: usize = 8;
const SHOW_ALL: &str = "Show all";
const SHOW_LESS: &str = "Show less";
/// Marks a row of the well that goes on from the one before.
const WRAP_MARK: &str = "↪";
const MONO: Font = Font {
    mono: true,
    bold: false,
    italic: false,
    size: 100,
};

/// The cells of a well's rows of text at a card `width` wide: two in from the card's edges,
/// one more for the mark of a row going on and a space, and two for the bar and air.
fn well_text_room(width: u16) -> u16 {
    width.saturating_sub(4 + 3 + 2)
}

/// The well's place in a card at `area`, its first row `y`.
fn well_rect(area: Rect, y: u16, laid: &AskLaid) -> Rect {
    Rect::new(
        area.x + 2,
        y,
        area.w.saturating_sub(4),
        laid.shown as u16 + u16::from(laid.more),
    )
}

/// A card asking to run something, laid out (`App::acp_asking_laid`).
struct AskLaid {
    heading: String,
    says: Vec<String>,
    /// Some of what will run doesn't read back as itself: nothing may allow it.
    unshown: bool,
    /// Every row of what will run.
    well: Vec<cellix_components::whole::DrawnLine>,
    /// Each row's dimmed name, in bytes: a field's first row's "name:", else none.
    keys: Vec<usize>,
    /// Each row's mark in the gutter for how its line ends, on a diff's lines.
    marks: Vec<Option<&'static str>>,
    top: usize,
    shown: usize,
    /// A row under its rows: shut, "… N more rows" and Show all; opened, the count and Show
    /// less.
    more: bool,
    open: bool,
    /// What a command does, dropped first where the pane is short.
    detail: Vec<String>,
    /// That it didn't say exactly what will run.
    vague: Vec<String>,
    /// The gap over the buttons, gone where the pane is short.
    gap: u16,
    request: String,
    /// Of the well's rows, how many Allow waits for: an edit's diffs, shown on a press, come
    /// after and needn't be read (claude-1 on #185).
    required: usize,
    /// The compact card's row with the change's size, which a press opens and shuts.
    change: Option<usize>,
    /// The machine must be named and has no usable name.
    unnamed: bool,
    /// Not a row of its well has room: it says so, and a press makes the pane taller.
    cramped: bool,
}

impl AskLaid {
    fn height(&self) -> u16 {
        let well = if self.shown > 0 {
            self.shown as u16 + u16::from(self.more)
        } else {
            0
        };
        let words = self.says.len() + self.detail.len() + self.vague.len();
        let words = u16::try_from(words).unwrap_or(u16::MAX);
        (self.gap.saturating_add(4).saturating_add(words)).saturating_add(well)
    }

    /// Whether it may offer Allow: it has room for a row of what it asks, or asks nothing.
    fn allows(&self) -> bool {
        !self.unshown && !self.unnamed && (self.shown > 0 || self.well.is_empty())
    }

    /// Its well's rows as laid out, their words and marks in order, as one number.
    fn rows_hash(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        for (line, mark) in self.well.iter().zip(&self.marks).take(self.required) {
            line.text().hash(&mut hash);
            line.continues.hash(&mut hash);
            mark.hash(&mut hash);
        }
        hash.finish()
    }

    /// The first row of its well in a card at `card`.
    fn well_y(&self, card: Rect) -> u16 {
        card.y + 2 + u16::try_from(self.says.len()).unwrap_or(u16::MAX)
    }
}

/// What a card asking to run something shows in its well: everything the call carries that
/// could change what runs, never a field left out (#185; codex-106 and claude-1).
pub(crate) struct WillRun {
    /// The command with its arguments, or the address, first; then the working folder where it
    /// isn't the workspace's; then every other raw field as "name: value", nested values as
    /// JSON; then the places it names, and each diff whole.
    pub(crate) lines: Vec<String>,
    /// Which of `lines` are a field's "name: value", whose name is drawn dimmed.
    pub(crate) keyed: Vec<usize>,
    /// Which of `lines` end otherwise than in LF, and the mark the gutter shows for it.
    pub(crate) marks: Vec<(usize, &'static str)>,
    /// The agent's own words for it, where they aren't what will run: its claim.
    pub(crate) says: Option<String>,
    /// Asked with nothing raw of what it will do: its title stands in the well where nothing
    /// else does, and the card says it didn't say exactly.
    pub(crate) vague: bool,
    /// Of `lines`, how many Allow waits for: an edit's diffs, after them, needn't be read.
    pub(crate) required: Option<usize>,
    /// The compact card of an edit, a deletion or a move, and whether its diffs are given.
    pub(crate) compact: Option<bool>,
    /// The machine must be named and has no usable name: nothing may be allowed.
    pub(crate) unnamed: bool,
}

/// What `ask` will run, as its card shows it. An `execute`'s description is its words for the
/// command, not what runs, and stays out, as a row of the list leaves it (`listed_command`):
/// the two show the same.
/// Where an asked call runs: the workspace's folder, the folder the agent works in, and the
/// machine's name where the window is on another.
pub(crate) struct Place<'a> {
    pub(crate) workspace: &'a Path,
    pub(crate) agent: &'a Path,
    pub(crate) machine: Option<&'a str>,
    /// It must be named, and has no usable name: nothing may be allowed.
    pub(crate) unnamed: bool,
}

pub(crate) fn will_run(ask: &acp::Ask, place: &Place, diffs: bool) -> WillRun {
    use serde_json::Value;
    if let Some(compact) = compact(ask, place, diffs) {
        return compact;
    }
    let title = ask.title.trim().to_string();
    let main = match ask.kind.as_str() {
        "execute" => Some("command"),
        "fetch" => Some("url"),
        _ => None,
    };
    let raw = ask.field("rawInput").filter(|value| !value.is_null());
    let mut lines = Vec::new();
    let mut keyed = Vec::new();
    let mut marks = Vec::new();
    let mut given = false;
    // The command's own rows, which Cellix's rows of where it runs follow.
    let mut ran = 0;
    let mut runs_in: Option<&str> = None;
    match raw {
        Some(Value::Object(raw)) => {
            let mut used: Vec<&str> = Vec::new();
            if let Some(key) = main
                && let Some(value) = raw.get(key)
            {
                used.push(key);
                let mut line = match value {
                    Value::Array(words) => (words.iter())
                        .map(|word| shell_word(&value_words(word)))
                        .collect::<Vec<_>>()
                        .join(" "),
                    other => value_words(other),
                };
                if key == "command"
                    && let Some(args) = raw.get("args")
                {
                    used.push("args");
                    match args {
                        Value::Array(args) => {
                            for arg in args {
                                line.push(' ');
                                line.push_str(&shell_word(&value_words(arg)));
                            }
                        }
                        // A string, as a shell would read it after the command.
                        other => {
                            line.push(' ');
                            line.push_str(&value_words(other));
                        }
                    }
                }
                given = !line.trim().is_empty();
                lines.extend(line.split('\n').map(String::from));
                ran = lines.len();
            }
            if let Some(cwd) = raw.get("cwd") {
                used.push("cwd");
                match cwd.as_str() {
                    Some(cwd) => runs_in = Some(cwd),
                    None => field(&mut lines, &mut keyed, format!("cwd: {cwd}")),
                }
            }
            if ask.kind == "execute" && raw.contains_key("description") {
                used.push("description");
            }
            for (key, value) in raw {
                if !used.contains(&key.as_str()) {
                    field(
                        &mut lines,
                        &mut keyed,
                        format!("{key}: {}", value_words(value)),
                    );
                }
            }
        }
        Some(other) => {
            field(&mut lines, &mut keyed, format!("rawInput: {other}"));
            ran = lines.len();
        }
        None => {}
    }
    // A place or a diff of a shape not known stands as its JSON, never left out.
    match ask.field("locations") {
        None | Some(Value::Null) => {}
        Some(Value::Array(places)) => {
            for place in places {
                let known = place.as_object().is_some_and(|place| {
                    place.keys().all(|key| key == "path" || key == "line")
                        && place.get("path").is_some_and(Value::is_string)
                        && place.get("line").is_none_or(Value::is_u64)
                });
                let path = place.get("path").and_then(Value::as_str);
                match (known, path, place.get("line").and_then(Value::as_u64)) {
                    (true, Some(path), Some(line)) => {
                        field(&mut lines, &mut keyed, format!("location: {path}:{line}"));
                    }
                    (true, Some(path), None) => {
                        field(&mut lines, &mut keyed, format!("location: {path}"))
                    }
                    _ => field(&mut lines, &mut keyed, format!("location: {place}")),
                }
            }
        }
        Some(other) => field(&mut lines, &mut keyed, format!("locations: {other}")),
    }
    // ACP sends content as a list; acp.rs keeps all but text on how it's going, in the shape
    // it came. A diff stands as one, alone or listed; anything else as its JSON, never left
    // off, as Allow would allow it (codex-106; claude-1 on #185).
    let items: Vec<&Value> = match ask.field("content") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => items.iter().collect(),
        Some(item) => vec![item],
    };
    for item in items {
        if item.get("type").and_then(Value::as_str) != Some("diff") {
            field(&mut lines, &mut keyed, format!("content: {item}"));
            continue;
        }
        match Diff::of(item) {
            Some(diff) => diff.push(&mut lines, &mut keyed, &mut marks),
            None => field(&mut lines, &mut keyed, format!("diff: {item}")),
        }
    }
    let vague = match main {
        Some(_) => !given,
        None => raw.is_none(),
    };
    let says = if lines.is_empty() {
        lines.push(title.clone());
        ran = 1;
        None
    } else {
        let whole = lines.join("\n");
        (!title.is_empty() && title != whole.trim()).then_some(title)
    };
    // Where it runs, as Cellix says it, after the command: the workspace's folder always, with
    // the machine where the window is on another, and the folder the command runs in where
    // that isn't it. Rows like the rest, read before Allow lights (claude-1 after codex-106's
    // check of two checkouts named alike).
    let where_rows = where_rows(place, runs_in);
    let count = where_rows.len();
    keyed
        .iter_mut()
        .filter(|line| **line >= ran)
        .for_each(|line| *line += count);
    marks
        .iter_mut()
        .filter(|(line, _)| *line >= ran)
        .for_each(|(line, _)| *line += count);
    for (n, row) in where_rows.into_iter().enumerate() {
        lines.insert(ran + n, row);
        keyed.push(ran + n);
    }
    WillRun {
        lines,
        keyed,
        marks,
        says,
        vague,
        required: None,
        compact: None,
        unnamed: place.unnamed,
    }
}

/// Where a call runs, as Cellix says it: the workspace's folder always, with the machine's name
/// by the rule, and the folder it runs in, `runs_in` or the agent's, where that isn't it. One
/// place for every kind of card, so none goes without (claude-1 on #185).
fn where_rows(place: &Place, runs_in: Option<&str>) -> Vec<String> {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let home = home.as_deref();
    let mut rows = vec![match place.machine {
        Some(machine) => format!(
            "workspace: {} on {machine}",
            place_words(place.workspace, home)
        ),
        None => format!("workspace: {}", place_words(place.workspace, home)),
    }];
    let runs = runs_in.map_or(place.agent, Path::new);
    if runs != place.workspace {
        rows.push(format!("folder: {}", place_words(runs, home)));
    }
    rows
}

/// A diff as ACP gives it: a path, the text before where there was one, and after, as rows.
struct Diff {
    path: String,
    old: Vec<(String, Option<&'static str>)>,
    new: Vec<(String, Option<&'static str>)>,
}

impl Diff {
    /// The diff `item` is, in the shape known here, or none.
    fn of(item: &serde_json::Value) -> Option<Self> {
        use serde_json::Value;
        let text = |key| item.get(key).filter(|v| !v.is_null()).map(Value::as_str);
        let known = item.get("type").and_then(Value::as_str) == Some("diff")
            && item.as_object().is_some_and(|item| {
                (item.keys()).all(|k| matches!(k.as_str(), "type" | "path" | "oldText" | "newText"))
            })
            && item.get("path").is_some_and(Value::is_string)
            && text("oldText").is_none_or(|old| old.is_some())
            && text("newText").is_some_and(|new| new.is_some());
        known.then(|| Self {
            path: item.get("path").map_or_else(String::new, value_words),
            old: diff_rows(text("oldText").flatten(), '-'),
            new: diff_rows(text("newText").flatten(), '+'),
        })
    }

    /// Its file and counts, with the marks it uses named, then its rows, each line's ending
    /// marked in the gutter.
    fn push(
        self,
        lines: &mut Vec<String>,
        keyed: &mut Vec<usize>,
        marks: &mut Vec<(usize, &'static str)>,
    ) {
        let mut legend = String::new();
        for (mark, words) in [(CRLF_MARK, "CRLF"), (NO_END_MARK, "no line end")] {
            if (self.old.iter().chain(&self.new)).any(|(_, end)| *end == Some(mark)) {
                legend.push_str(&format!(" · {mark} {words}"));
            }
        }
        let (path, plus, minus) = (&self.path, self.new.len(), self.old.len());
        field(
            lines,
            keyed,
            format!("diff: {path} (+{plus} −{minus}){legend}"),
        );
        for (row, end) in self.old.into_iter().chain(self.new) {
            if let Some(end) = end {
                marks.push((lines.len(), end));
            }
            lines.push(row);
        }
    }
}

/// An edit, a deletion or a move whose call holds nothing but the places it names and their
/// diffs, as its compact card shows it: each file whole, where it is, and the size of the
/// change, from the call, never the agent's title. Its diffs follow when opened by a press on
/// the change, rows Allow doesn't wait for, as Review has them too: reading every diff before
/// each edit would wear people down to Always Allow (claude-1 on #185). The kind is the agent's
/// own word: a call holding anything else, a command under an "edit" or a field this doesn't
/// show, goes through the well like the rest.
fn compact(ask: &acp::Ask, place: &Place, diffs_shown: bool) -> Option<WillRun> {
    use serde_json::Value;
    if !matches!(ask.kind.as_str(), "edit" | "delete" | "move")
        || ask.field("rawInput").is_some_and(|raw| !raw.is_null())
    {
        return None;
    }
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let home = home.as_deref();
    let mut seen: Vec<&str> = Vec::new();
    let mut lines = Vec::new();
    match ask.field("locations") {
        None | Some(Value::Null) => {}
        Some(Value::Array(places)) => {
            for at in places {
                let known = (at.as_object())
                    .is_some_and(|at| at.keys().all(|key| key == "path" || key == "line"));
                let path = at.get("path").and_then(Value::as_str).filter(|_| known)?;
                let said = place_words(Path::new(path), home);
                lines.push(match at.get("line") {
                    None => format!("file: {said}"),
                    Some(line) => format!("file: {said}:{}", line.as_u64()?),
                });
                seen.push(path);
            }
        }
        Some(_) => return None,
    }
    let items: Vec<&Value> = match ask.field("content") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => items.iter().collect(),
        Some(item) => vec![item],
    };
    let mut diffs = Vec::new();
    for item in items {
        let diff = Diff::of(item)?;
        let path = item.get("path").and_then(Value::as_str)?;
        if !seen.contains(&path) {
            lines.push(format!("file: {}", place_words(Path::new(path), home)));
            seen.push(path);
        }
        diffs.push(diff);
    }
    if lines.is_empty() {
        return None;
    }
    let mut keyed: Vec<usize> = (0..lines.len()).collect();
    for row in where_rows(place, None) {
        field(&mut lines, &mut keyed, row);
    }
    let given = !diffs.is_empty();
    let (plus, minus) = (diffs.iter()).fold((0, 0), |(plus, minus), diff| {
        (plus + diff.new.len(), minus + diff.old.len())
    });
    let change = if given {
        format!("change: +{plus} −{minus}")
    } else {
        "change: the change isn't given".to_string()
    };
    field(&mut lines, &mut keyed, change);
    let required = lines.len();
    let mut marks = Vec::new();
    if diffs_shown {
        for diff in diffs {
            diff.push(&mut lines, &mut keyed, &mut marks);
        }
    }
    Some(WillRun {
        lines,
        keyed,
        marks,
        says: None,
        vague: false,
        required: Some(required),
        compact: Some(given),
        unnamed: place.unnamed,
    })
}

/// The gutter's mark for a diff's line that ends in CRLF.
const CRLF_MARK: &str = "␍";
/// The gutter's mark for a diff's last line with no line end after it.
const NO_END_MARK: &str = "∅";

/// A diff's side as rows, each marked with `sign`, and the mark for how each line ends where it
/// isn't LF: CRLF, or none after the last line. The marks stand in the gutter, where a file's
/// words never can, so nothing in a file looks like one (codex-106 on 01e0bb8b; claude-1). A CR
/// is part of the line ending only before an LF; a bare one at the end is the line's own.
fn diff_rows(text: Option<&str>, sign: char) -> Vec<(String, Option<&'static str>)> {
    let Some(text) = text.filter(|text| !text.is_empty()) else {
        return Vec::new();
    };
    let ends = text.ends_with('\n');
    let mut parts: Vec<&str> = text.split('\n').collect();
    if ends {
        parts.pop();
    }
    let last = parts.len() - 1;
    (parts.iter().enumerate())
        .map(|(n, part)| {
            let ended = n < last || ends;
            match part.strip_suffix('\r').filter(|_| ended) {
                Some(line) => (format!("{sign} {line}"), Some(CRLF_MARK)),
                None if !ended => (format!("{sign} {part}"), Some(NO_END_MARK)),
                None => (format!("{sign} {part}"), None),
            }
        })
        .collect()
}

/// Pushes a "name: value" row: a field's, whose name is drawn dimmed. The command's own rows
/// never are, so one that reads "folder: /tmp" can't pass for a field (claude-1 on #185).
fn field(lines: &mut Vec<String>, keyed: &mut Vec<usize>, line: String) {
    keyed.push(lines.len());
    lines.push(line);
}

/// Each drawn row's dimmed name, in bytes: a field's first row has its "name:", any other
/// row none. A line's first row is the one not marked `continues`.
fn row_keys(
    rows: &[cellix_components::whole::DrawnLine],
    lines: &[String],
    keyed: &[usize],
) -> Vec<usize> {
    let mut line = None;
    (rows.iter())
        .map(|row| {
            if row.continues {
                return 0;
            }
            let at = line.map_or(0, |at| at + 1);
            line = Some(at);
            match lines.get(at) {
                // Up to the colon: the split before the space is a grapheme's edge even where
                // the value starts with a combining mark (codex-106 on 01e0bb8b, 3).
                Some(text) if keyed.contains(&at) => text.find(": ").map_or(0, |end| end + 1),
                _ => 0,
            }
        })
        .collect()
}

/// Each drawn row's mark in the gutter: a line's first row has its line's, any other none.
fn row_marks(
    rows: &[cellix_components::whole::DrawnLine],
    marks: &[(usize, &'static str)],
) -> Vec<Option<&'static str>> {
    let mut line = None;
    (rows.iter())
        .map(|row| {
            if row.continues {
                return None;
            }
            let at = line.map_or(0, |at| at + 1);
            line = Some(at);
            (marks.iter())
                .find(|(of, _)| *of == at)
                .map(|(_, mark)| *mark)
        })
        .collect()
}

/// A folder as a shell would need it, whole, but the home folder said as "~": nothing else
/// is shortened, and the well wraps it, never cuts it.
fn place_words(path: &Path, home: Option<&Path>) -> String {
    if let Some(home) = home.filter(|home| home.parent().is_some())
        && let Ok(rest) = path.strip_prefix(home)
    {
        let rest = rest.to_string_lossy();
        return if rest.is_empty() {
            "~".to_string()
        } else {
            format!("~/{}", shell_word(&rest))
        };
    }
    shell_word(&path.to_string_lossy())
}

/// A value's words: a string as it is, anything else as JSON.
fn value_words(value: &serde_json::Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), String::from)
}

/// A word as a shell needs it written to stand for itself.
fn shell_word(word: &str) -> String {
    let plain = !word.is_empty()
        && (word.chars()).all(|c| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c));
    if plain {
        word.to_string()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

// Keep bursts of tool output and long drafts from filling every state batch.
// History is a suffix. The draft stays intact on the server even when the window
// only needs a neighborhood of its caret.
const DRAFT_BYTES: usize = 8192;
const TALK_BYTES: usize = 24576;

fn draft_window(text: &str, anchor: usize, caret: usize) -> (&str, u32, u32) {
    let start = text.ceil_char_boundary(
        caret
            .saturating_sub(DRAFT_BYTES / 2)
            .min(text.len().saturating_sub(DRAFT_BYTES)),
    );
    let end = text.floor_char_boundary(start + DRAFT_BYTES);
    (
        &text[start..end],
        (anchor.clamp(start, end) - start) as u32,
        (caret - start) as u32,
    )
}

impl acp::Tab {
    /// Only actual writes still attached to the part of the conversation
    /// being sent. Bound the total independently from the conversation.
    pub(crate) fn recent_edits(&self, count: usize) -> Vec<cellix_wire::state::program::Edit> {
        let session = &self.acp.session;
        let start = session.entries.len().saturating_sub(count);
        let mut left = TALK_BYTES;
        let mut out = Vec::new();
        for change in self.edits.iter().rev() {
            let Some(entry) = change
                .entry
                .saturating_sub(1)
                .checked_sub(start)
                .filter(|n| *n < count)
            else {
                continue;
            };
            let Some(path) = change.relative.to_str() else {
                continue;
            };
            if path.len() + 128 > left {
                break;
            }
            left -= path.len() + 128;
            let bytes = change
                .preview
                .iter()
                .map(|(_, s)| s.len() + 8)
                .sum::<usize>();
            let preview = if change.decision.is_some() {
                Vec::new()
            } else if bytes <= left {
                left -= bytes;
                change.preview.clone()
            } else {
                vec![(' ', "Large edit · Open the file to review".into())]
            };
            out.push(cellix_wire::state::program::Edit {
                id: change.id,
                entry: entry as u32,
                path: path.to_owned(),
                preview,
                decision: change.decision.map(str::to_owned),
            });
        }
        out.reverse();
        out
    }

    pub(crate) fn conversation(&self) -> cellix_wire::state::program::Conversation {
        use cellix_wire::state::program::{Conversation, Entry as Item, Progress};
        let session = &self.acp.session;
        let working = session.phase == Phase::Working;
        let asked = session.ask.as_ref().and_then(|ask| ask.tool.as_deref());
        let mut left = TALK_BYTES;
        let mut entries = Vec::new();
        let mut earlier = false;
        for entry in session.entries.iter().rev().take(64) {
            if left < 128 {
                break;
            }
            let mut take = |text: &str, limit: usize| {
                let amount = left.min(limit);
                if text.len() <= amount {
                    left -= text.len();
                    return text.to_string();
                }
                earlier = true;
                left -= amount;
                let start = text.ceil_char_boundary(text.len() - amount);
                format!("…{}", &text[start..])
            };
            entries.push(match entry {
                Entry::You(text) => Item::User(take(text, TALK_BYTES)),
                Entry::Agent(text) => Item::Reply(take(text, TALK_BYTES)),
                Entry::Thought(text) => Item::Thought(take(text, TALK_BYTES)),
                Entry::Note(text, Tone::Error) => Item::Error(take(text, TALK_BYTES)),
                Entry::Note(text, _) => Item::Note(take(text, TALK_BYTES)),
                Entry::Tool(call) => {
                    let state = match call.status {
                        _ if asked == Some(call.id.as_str()) => Progress::Asking,
                        ToolStatus::InProgress if working => Progress::Active,
                        ToolStatus::InProgress | ToolStatus::Pending => Progress::Waiting,
                        ToolStatus::Completed => Progress::Completed,
                        ToolStatus::Failed => Progress::Failed,
                    };
                    let title = take(&call.title, 1024);
                    let mut lines = Vec::new();
                    for terminal in call.terminals.iter().rev().take(OUTPUT_ROWS) {
                        if let Some(output) = self.acp.run_output(terminal) {
                            for line in output
                                .lines()
                                .rev()
                                .filter(|l| !l.trim().is_empty())
                                .take(OUTPUT_ROWS - lines.len())
                            {
                                lines.push(take(line, 1024));
                            }
                        }
                        if lines.len() == OUTPUT_ROWS {
                            break;
                        }
                    }
                    for line in call
                        .output
                        .lines()
                        .rev()
                        .filter(|l| !l.trim().is_empty())
                        .take(OUTPUT_ROWS - lines.len())
                    {
                        lines.push(take(line, 1024));
                    }
                    lines.reverse();
                    Item::Tool {
                        title,
                        state,
                        output: lines.join("\n"),
                    }
                }
                Entry::Plan(steps) => {
                    let mut plan = Vec::new();
                    for step in steps.iter().take(64) {
                        let state = match step.status.as_str() {
                            "completed" => Progress::Completed,
                            "in_progress" if working => Progress::Active,
                            _ => Progress::Waiting,
                        };
                        plan.push((state, take(&step.content, 1024)));
                    }
                    earlier |= steps.len() > plan.len();
                    Item::Plan(plan)
                }
            });
        }
        entries.reverse();
        let (anchor, caret) = self.input.ends();
        let (draft, anchor, caret) = draft_window(self.input.text(), anchor, caret);
        Conversation {
            folder: session
                .root
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
            status: acp_status_words(self),
            can_stop: acp_status_buttons(self).contains(&STOP),
            ended: matches!(session.phase, Phase::Failed(_)),
            earlier: earlier || entries.len() < session.entries.len(),
            entries,
            draft: draft.to_string(),
            anchor,
            caret,
            partial_draft: draft.len() < self.input.text().len(),
            controls: None,
            permission: None,
            edits: Vec::new(),
            send_without: None,
        }
    }
}

impl acp::Tab {
    pub(crate) fn checkpoint_offer(&self) -> Option<u64> {
        acp_status_buttons(self)
            .contains(&SEND_WITHOUT)
            .then_some(self.acp.hold.as_ref()?.id)
    }

    pub(crate) fn controls(&self, restarts: usize) -> cellix_wire::state::program::Controls {
        let sign_in = match &self.acp.session.phase {
            Phase::SignIn(ways) => ways
                .iter()
                .take(3)
                .map(|w| {
                    let name = w.name.trim();
                    if name.is_empty() || name.len() > 256 || name.chars().any(char::is_control) {
                        String::new()
                    } else {
                        super::team::card_visible(name)
                    }
                })
                .collect(),
            _ => Vec::new(),
        };
        cellix_wire::state::program::Controls {
            generation: restarts as u64,
            attached: self
                .context
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect(),
            sign_in,
        }
    }

    fn attach(&mut self, file: &Path) -> Result<(), &'static str> {
        if file.to_string_lossy().chars().any(char::is_control) {
            return Err("Choose a file without control characters in its name");
        }
        if self.context.iter().any(|path| path == file) {
            return Err("This file is already attached");
        }
        if self.context.len() >= 2 {
            return Err("Remove one of the attached files first");
        }
        self.context.push(file.to_owned());
        Ok(())
    }
}

impl App {
    /// Always describe the complete tool call, independently of another
    /// window's scroll position or whether it expanded an edit.
    pub(crate) fn acp_permission(
        &self,
        tab: &acp::Tab,
    ) -> Option<Box<cellix_wire::state::program::Permission>> {
        use cellix_wire::state::program::Permission;
        let ask = tab.acp.session.ask.as_ref()?;
        let name = self.acp_agent_name(tab);
        let mut run = self.acp_call(tab, ask, true);
        let mut heading = asked_heading(&name, ask);
        // Keep a hostile or simply very large request out of the head. Never
        // approve from a prefix, even if only an optional diff was omitted.
        let large = run.lines.len() > 2048
            || heading.len() > 512
            || run
                .lines
                .iter()
                .chain(&run.says)
                .map(String::len)
                .sum::<usize>()
                > 48 * 1024;
        let warning = if large {
            if heading.len() > 512 {
                heading = "Agent asks for permission".into();
            }
            run.lines.clear();
            run.keyed.clear();
            run.marks.clear();
            run.says = None;
            Some("This request is too large to show in full".into())
        } else if run.unnamed {
            Some("Cellix can't tell which machine this is".into())
        } else if run.vague {
            let what = if ask.kind == "execute" { "run" } else { "do" };
            Some(format!("{name} didn't say exactly what it will {what}"))
        } else {
            None
        };
        let detail = acp_detail(ask, &run);
        let choices = acp_choices(ask, !large && !run.unnamed && !run.lines.is_empty());
        Some(Box::new(Permission {
            request: ask.card_request(),
            heading,
            claim: run.says,
            required: run.required.unwrap_or(run.lines.len()).min(run.lines.len()) as u32,
            lines: run.lines,
            keyed: run.keyed.into_iter().map(|n| n as u32).collect(),
            marks: run
                .marks
                .into_iter()
                .map(|(i, m)| (i as u32, m.into()))
                .collect(),
            detail: detail.into(),
            warning,
            choices,
        }))
    }

    /// Only a program the window saw, still on that conversation. A file is
    /// resolved from its open document. Never take a path from a client alone.
    pub(crate) fn state_acp(
        &mut self,
        id: cellix_wire::state::ObjectId,
        chat: &cellix_wire::state::program::Conversation,
        since: Option<std::time::Instant>,
        press: cellix_wire::state::program::AcpPress,
    ) -> Result<(), String> {
        use cellix_wire::state::program::AcpPress;
        const MOVED: &str = "This conversation has changed";
        let index = self
            .dock
            .sessions
            .iter()
            .position(|s| s.object == id)
            .ok_or(MOVED)?;
        let session = &self.dock.sessions[index];
        let tab = session.acp.as_ref().ok_or(MOVED)?;
        let shown = chat.controls.as_ref().ok_or(MOVED)?;
        if tab.controls(session.restarts) != *shown {
            return Err(MOVED.into());
        }
        match press {
            AcpPress::SendWithout { hold, ms } => {
                if self.state_question().is_some()
                    || chat.send_without != Some(hold)
                    || tab.checkpoint_offer() != Some(hold)
                {
                    return Err(MOVED.into());
                }
                let visible = self.view.draws.borrow().seen_since(since.ok_or(MOVED)?);
                if !crate::rows_shown::stood(visible, self.state_clock(), self.dialog_arm)
                    || std::time::Duration::from_millis(ms.into()) < self.dialog_arm
                {
                    return Err("Wait for Send Without It to appear".into());
                }
                let tab = self.dock.sessions[index].acp.as_mut().ok_or(MOVED)?;
                tab.acp.send_without();
                tab.acp.flush();
            }
            AcpPress::Review { edit, keep, ms } => {
                if self.state_question().is_some()
                    || !chat
                        .edits
                        .iter()
                        .any(|e| e.id == edit && e.decision.is_none())
                {
                    return Err(MOVED.into());
                }
                let index_of = tab
                    .edits
                    .iter()
                    .position(|e| e.id == edit && e.decision.is_none())
                    .ok_or(MOVED)?;
                let visible = self.view.draws.borrow().seen_since(since.ok_or(MOVED)?);
                if !crate::rows_shown::stood(visible, self.state_clock(), self.dialog_arm)
                    || std::time::Duration::from_millis(ms.into()) < self.dialog_arm
                {
                    return Err("Read the edit before choosing".into());
                }
                self.review_acp_edit(index, index_of, keep)?;
            }
            AcpPress::Answer {
                request,
                choice,
                read,
                ms,
            } => {
                let sent = chat.permission.as_ref().ok_or(MOVED)?;
                if self.state_question().is_some()
                    || request != sent.request
                    || !sent.choices.contains(&choice)
                    || self.acp_permission(tab).as_ref() != Some(sent)
                    || (choice.grants() && (read == 0 || read != sent.required))
                {
                    return Err(MOVED.into());
                }
                let visible = self.view.draws.borrow().seen_since(since.ok_or(MOVED)?);
                if !crate::rows_shown::stood(visible, self.state_clock(), self.dialog_arm)
                    || std::time::Duration::from_millis(ms.into()) < self.dialog_arm
                {
                    return Err("Read the request before answering".into());
                }
                self.answer_acp(index, choice);
            }
            AcpPress::Restart if matches!(tab.acp.session.phase, Phase::Failed(_)) => {
                self.restart_acp(index);
            }
            AcpPress::SignIn { index: n, label } => {
                let n = n as usize;
                let Phase::SignIn(ways) = &tab.acp.session.phase else {
                    return Err(MOVED.into());
                };
                if label.is_empty() || shown.sign_in.get(n) != Some(&label) {
                    return Err(MOVED.into());
                }
                let method = ways.get(n).ok_or(MOVED)?.id.clone();
                let tab = self.dock.sessions[index].acp.as_mut().ok_or(MOVED)?;
                tab.acp.session.sign_in(&method);
                tab.acp.flush();
            }
            AcpPress::Attach { document, path } => {
                let file = self
                    .state_index(document)
                    .and_then(|i| self.editors[i].buffer.path())
                    .and_then(|p| p.strip_prefix(self.workspace.root()).ok())
                    .filter(|p| {
                        p.to_str() == Some(&path)
                            && !path.is_empty()
                            && p.components()
                                .all(|c| matches!(c, std::path::Component::Normal(_)))
                    })
                    .ok_or("Open a workspace file to add it to this message")?;
                self.dock.sessions[index]
                    .acp
                    .as_mut()
                    .ok_or(MOVED)?
                    .attach(file)?;
            }
            AcpPress::Remove(path) => {
                let n = shown
                    .attached
                    .iter()
                    .position(|p| p == &path)
                    .ok_or(MOVED)?;
                self.dock.sessions[index]
                    .acp
                    .as_mut()
                    .ok_or(MOVED)?
                    .context
                    .remove(n);
            }
            _ => return Err(MOVED.into()),
        }
        Ok(())
    }
}
