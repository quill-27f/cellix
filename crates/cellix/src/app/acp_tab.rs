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
/// How far the box's outline stands outside its rows, as the commit message's.
const BOX_ROOM: f32 = 0.12;
/// How many of a tool's last lines of output show under it.
const OUTPUT_ROWS: usize = 3;
/// The rows a wheel's notch scrolls the conversation.
const WHEEL_ROWS: usize = 3;
pub(super) const ALLOW: &str = "Allow";
pub(super) const DENY: &str = "Deny";
pub(super) const ALWAYS_ALLOW: &str = "Always Allow";
pub(super) const ALWAYS_DENY: &str = "Always Deny";
pub(super) const STOP: &str = "Stop";
pub(super) const START_AGAIN: &str = "Start Again";
/// The hint in the box while nothing is written.
const HINT: &str = "Message";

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

/// The mark before a tool call or a step, one meaning each wherever it stands.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    /// Under way: turning, in the accent.
    Turning,
    /// What's being done now, in a plan: the accent's dot.
    Current,
    /// Not begun, or left: a quiet dot.
    Waiting,
    /// What the card asks the person about: the attention colour's dot.
    Asking,
    Done,
    Failed,
}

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
    /// The line saying what's going on.
    status: u16,
    context: Option<u16>,
    /// The box to write in: its rows.
    field: Rect,
}

impl App {
    /// Starts an agent that speaks the Agent Client Protocol in a tab of the side pane, by
    /// its name and its command line.
    pub(crate) fn start_acp(&mut self, name: &str, command: &str) {
        let root = self.workspace.root().to_path_buf();
        let argv = acp::split_command(command);
        self.dock.open = true;
        let member = self.member_for(name, &argv);
        let started = acp::Acp::start(argv, &root);
        let size = self.session_size().unwrap_or((80, 24));
        let mut session = Session::acp(name, acp::Tab::new(started), size, self.cell_size());
        session.agent_session = Some(session_id(&session));
        session.member = member;
        self.dock.sessions.push(session);
        let index = self.dock.sessions.len() - 1;
        self.show_started_session(name, index);
        self.poll_acp();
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
                    let (done, hold) = crate::wake::channel::<()>();
                    tab.acp.hold = Some(hold);
                    let (root, id, agent) = (root.clone(), id.clone(), agent.clone());
                    std::thread::spawn(move || {
                        checkpoint_turn(&root, &id, &agent, &text);
                        drop(done);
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
                // The file is read once, before the agent is given anything: what it's given
                // where the file isn't open, and what Cellix keeps of the disk either way, so a
                // save after this is one it hasn't seen, and its write is refused.
                let disk = std::fs::read(&path);
                let open = self
                    .editors
                    .iter()
                    .find(|e| e.buffer.path().is_some_and(|p| same_file(p, &path)))
                    .map(|e| e.buffer.text());
                let text = match (open, &disk) {
                    (Some(text), _) => Ok(text),
                    (None, Ok(bytes)) => std::str::from_utf8(bytes)
                        .map(str::to_owned)
                        .map_err(|e| format!("{} couldn't be read: {e}", path.display())),
                    (None, Err(e)) => Err(format!("{} couldn't be read: {e}", path.display())),
                };
                #[cfg(test)]
                after_read();
                if let Ok(text) = &text {
                    let bytes = disk.as_deref().ok().map(acp::Bytes::of);
                    self.acp_saw(index, &path, bytes);
                    self.acp_given(index, &path, acp::Bytes::of(text.as_bytes()));
                }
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
                let refused = (self.acp_typed_since(index, &path))
                    .or_else(|| self.acp_changed_since(index, &path));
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
                    .and_then(|()| std::fs::write(&path, &content));
                let written = match written {
                    Ok(()) => {
                        // As it landed: written byte for byte, no line endings changed.
                        self.acp_saw(index, &path, Some(acp::Bytes::of(content.as_bytes())));
                        self.acp_given(index, &path, acp::Bytes::of(content.as_bytes()));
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

    /// Keeps `path` as the agent in tab `index` now knows it on disk.
    fn acp_saw(&mut self, index: usize, path: &Path, bytes: Option<acp::Bytes>) {
        if let Some(tab) = self.dock.sessions[index].acp.as_mut() {
            tab.on_disk.retain(|(p, _)| !same_file(p, path));
            tab.on_disk.push((path.to_path_buf(), bytes));
        }
    }

    /// Keeps what the agent in tab `index` was given of `path`, or wrote to it.
    fn acp_given(&mut self, index: usize, path: &Path, text: acp::Bytes) {
        if let Some(tab) = self.dock.sessions[index].acp.as_mut() {
            tab.given.retain(|(p, _)| !same_file(p, path));
            tab.given.push((path.to_path_buf(), text));
        }
    }

    /// Why the agent in tab `index` mayn't write `path`: it's open with unsaved edits the agent
    /// wasn't given, typed since its read or with no read at all, and the write would leave the
    /// file and the buffer telling two stories, the person's words in neither (#138). A buffer
    /// with no unsaved edits follows the file, so only the disk's check below applies to it.
    fn acp_typed_since(&self, index: usize, path: &Path) -> Option<String> {
        let open = (self.editors.iter())
            .find(|e| e.buffer.path().is_some_and(|p| same_file(p, path)))
            .filter(|e| e.buffer.is_dirty())?;
        let given = (self.dock.sessions[index].acp.as_ref())
            .and_then(|tab| tab.given.iter().find(|(p, _)| same_file(p, path)))
            .map(|(_, given)| *given);
        if given == Some(acp::Bytes::of(open.buffer.text().as_bytes())) {
            return None;
        }
        let name = path.strip_prefix(self.workspace.root()).unwrap_or(path);
        Some(match given {
            Some(_) => format!(
                "{} was edited in Cellix since you read it: read it again first",
                name.display()
            ),
            None => format!(
                "{} has unsaved edits in Cellix: read it first",
                name.display()
            ),
        })
    }

    /// Why the agent in tab `index` mayn't write `path`: it changed on disk since the agent
    /// read it, and the write would erase that. A file it never read is written as before.
    fn acp_changed_since(&self, index: usize, path: &Path) -> Option<String> {
        let tab = self.dock.sessions[index].acp.as_ref()?;
        let (_, known) = tab.on_disk.iter().find(|(p, _)| same_file(p, path))?;
        if std::fs::read(path).ok().as_deref().map(acp::Bytes::of) == *known {
            return None;
        }
        let name = path.strip_prefix(self.workspace.root()).unwrap_or(path);
        Some(format!(
            "{} changed on disk since you read it: read it again first",
            name.display()
        ))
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
        let Some(tab) = self.dock.sessions[index].acp.as_mut() else {
            return;
        };
        let mut entries = std::mem::take(&mut tab.acp.session.entries);
        let command = tab.acp.command.clone();
        tab.acp.stop();
        tab.acp = acp::Acp::start(command, &root);
        entries.push(Entry::Note("Started again.".to_string(), Tone::Quiet));
        entries.append(&mut tab.acp.session.entries);
        tab.acp.session.entries = entries;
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
        let card = self
            .acp_card_height(tab, screen.w.saturating_sub(2))
            .map(|height| {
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
            status,
            context,
            field,
        }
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
                "execute" => "It runs a command here, as you.",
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
    fn acp_card_height(&self, tab: &acp::Tab, width: u16) -> Option<u16> {
        let (_, words) = self.acp_card_words(tab, width)?;
        Some(words.len() as u16 + 4 + self.card_gap())
    }

    /// The card's buttons' labels, each for exactly what the agent offers: Deny, or Always
    /// Deny where it offers only that; Always Allow; and Allow. Or the agent's ways to sign in,
    /// at most three.
    fn acp_card_labels(tab: &acp::Tab) -> Vec<String> {
        if let Some(ask) = &tab.acp.session.ask {
            let mut labels = Vec::new();
            if ask.offers(Answer::Deny) {
                labels.push(DENY.to_string());
            } else if ask.offers(Answer::AlwaysDeny) {
                labels.push(ALWAYS_DENY.to_string());
            }
            if ask.offers(Answer::AlwaysAllow) {
                labels.push(ALWAYS_ALLOW.to_string());
            }
            if ask.offers(Answer::Allow) {
                labels.push(ALLOW.to_string());
            }
            return labels;
        }
        if let Phase::SignIn(ways) = &tab.acp.session.phase {
            return ways.iter().take(3).map(|way| way.name.clone()).collect();
        }
        Vec::new()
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
    pub(super) fn draw_acp(&self, grid: &mut Grid, screen: Rect, index: usize) {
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
        if let Some(card) = places.card {
            let words_whole = self.draw_acp_card(grid, card, tab);
            // Which request it asks, for its buttons to answer that one or none (0.39.2).
            if let Some(ask) = &tab.acp.session.ask {
                let what = format!("{}\u{1f}{}", session_id(session), ask.request());
                let labels = Self::acp_card_labels(tab);
                let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
                let shown = (self.card_buttons_right(card, &refs).into_iter())
                    .zip(&labels)
                    .map(|((cells, x), label)| (answer_of(label), x, cells))
                    .collect();
                let y = card.bottom().saturating_sub(2);
                let nudge = self.card_button_nudge();
                let draws = self.view.draws.borrow();
                (self.view.ask_shown.borrow_mut()).drew(
                    &draws,
                    grid,
                    (card, &what, words_whole),
                    (y, nudge, shown),
                );
            }
        }
        self.draw_acp_status(grid, screen, places.status, tab);
        if let Some(y) = places.context {
            let labels = self.acp_context_labels(tab, places.field.w);
            self.draw_acp_actions(grid, places.field, y, &labels);
        }
        let keys = self.has_keys(Some(index));
        self.draw_acp_box(grid, places.field, tab, keys);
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
            let from = f32::from(talk.y) + n as f32;
            let inset = if tool { -0.75 } else { 0. };
            let block = Bounds::cells(
                f32::from(talk.x) + inset,
                from - 0.18,
                f32::from(talk.w) - 2. * inset,
                run as f32 + 0.36,
            );
            let start = grid.painted_so_far();
            let fill = if tool {
                theme.quiet_button(theme.sidebar.bg)
            } else {
                theme.popup
            };
            grid.panel(block, 12, Some(fill), None);
            grid.tag_since(
                start,
                cellix_render::RegionKind::Card,
                block,
                cellix_render::region::key(("acp", block, tool)),
            );
            if !tool {
                let bar = Bounds::cells(f32::from(talk.x), from - 0.18, 0.14, run as f32 + 0.36);
                grid.panel(bar, 0, Some(theme.accent), None);
            }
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
                    self.draw_acp_mark(grid, (talk.x, y), *mark);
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
                        self.draw_acp_mark(grid, (talk.x, y), *mark);
                    }
                    let style = if *mark == Some(Mark::Done) { dim } else { base };
                    words(grid, text, style);
                }
            }
        }
    }

    /// A tool call's or a step's mark in the column before its words, every kind centred on
    /// one line down the column (the ui-expert: the ✓ stood 6 px left of the dots).
    fn draw_acp_mark(&self, grid: &mut Grid, (x, y): (u16, u16), mark: Mark) {
        let theme = &self.view.theme;
        let base = theme.sidebar;
        let size = measures::WAIT_SPIN;
        let at = f32::from(x);
        match mark {
            Mark::Turning => grid.spinner(at + 0.45, y, size, theme.accent, base),
            Mark::Current => grid.dot(at + 0.4, y, size, theme.accent, base),
            Mark::Waiting => grid.dot(at + 0.4, y, size, theme.gutter.fg, base),
            Mark::Asking => grid.dot(at + 0.4, y, size, theme.attention, base),
            Mark::Done => grid.glyph(at + 0.22, y, Icon::Check, theme.git_added, "✓", base),
            Mark::Failed => grid.glyph(at + 0.22, y, Icon::CircleX, theme.error, "✗", base),
        }
    }

    /// The line over the box: what's going on, and Stop while a turn runs, or Start Again
    /// once the agent has ended.
    fn draw_acp_status(&self, grid: &mut Grid, screen: Rect, y: u16, tab: &acp::Tab) {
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
        let end = match acp_status_button(tab) {
            Some(label) => {
                let cells = measures::button_cells(label, &*self.view.measure);
                let width = cells.chars().count() as u16;
                let bx = right.saturating_sub(width);
                let hovered = self
                    .view
                    .hover
                    .is_some_and(|(hx, hy)| hy == y && hx >= bx && hx < bx + width);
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
                grid.large_button(bx, y, &cells, label, fill, button);
                bx.saturating_sub(2)
            }
            None => right,
        };
        // The parts that fit before what ends the line, whole.
        let room = f32::from(end.saturating_sub(at));
        let mut words = String::new();
        for part in parts {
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

    /// The box to write in: an outlined well, as the commit message's, its words wrapped, the
    /// caret where they're written.
    fn draw_acp_box(&self, grid: &mut Grid, field: Rect, tab: &acp::Tab, keys: bool) {
        let theme = &self.view.theme;
        let measure = &*self.view.measure;
        let ended = matches!(tab.acp.session.phase, Phase::Failed(_));
        let edge = if keys && !ended {
            theme.accent
        } else {
            theme.field_line()
        };
        let tall = f32::from(field.h) + BOX_ROOM * 2.0;
        let outline = Bounds::cells(
            f32::from(field.x),
            f32::from(field.y) - BOX_ROOM,
            f32::from(field.w),
            tall,
        );
        let writing = Style {
            bg: theme.text.bg,
            ..theme.text
        };
        grid.fill(field, writing);
        let from = grid.painted_so_far();
        grid.panel(outline, 22, Some(theme.text.bg), Some(edge));
        grid.tag_since(
            from,
            cellix_render::RegionKind::Field,
            outline,
            cellix_render::region::key(("acp-input", field.x)),
        );
        let text = tab.input.text();
        let words_end = field.right().saturating_sub(1);
        if text.is_empty() {
            let quiet = Style {
                fg: theme.gutter.fg,
                ..writing
            };
            let name = self.acp_agent_name(tab);
            // Ended, nothing typed reaches it until it starts again, and the box says so.
            let hint = if ended {
                "Start again to send".to_string()
            } else {
                format!("{HINT} {name}")
            };
            grid.label(field.x + 1, field.y, &hint, quiet, words_end);
        }
        let rows = self.acp_box_rows(tab, field.w);
        let caret = tab.input.caret();
        let on = rows
            .iter()
            .rposition(|(start, _)| *start <= caret)
            .unwrap_or(0);
        let shown = (on + 1).saturating_sub(field.h as usize);
        let selection = tab.input.selection().filter(|_| keys);
        let x = field.x + 1;
        for (offset, &(start, end)) in rows.iter().skip(shown).take(field.h as usize).enumerate() {
            let y = field.y + offset as u16;
            let row = &text[start..end];
            let mark = |grid: &mut Grid, drawn| {
                if let Some((a, b)) = selection {
                    let range = (a.clamp(start, end) - start, b.clamp(start, end) - start);
                    crate::palette::box_selection(
                        grid,
                        (f32::from(x), x, y),
                        row,
                        range,
                        (100, words_end, crate::palette::ROWS_SELECTION_INSET),
                        writing.bg,
                        (measure, theme),
                        drawn,
                    );
                }
            };
            mark(grid, false);
            grid.label(x, y, row, writing, words_end);
            mark(grid, true);
        }
        if keys {
            let (start, end) = rows.get(on).copied().unwrap_or_default();
            let before = &text[start..caret.clamp(start, end)];
            let mut at = f32::from(x) + measure.width(before, Font::default());
            if !measure.in_cells() {
                let row = &text[start..end];
                let advances = measure.advances(row, Font::default());
                at += crate::palette::caret_nudge_in(
                    row,
                    &advances,
                    before.chars().count(),
                    selection.is_some(),
                )
                .unwrap_or(-0.2);
            }
            grid.set_caret(at, field.y + (on - shown) as u16, 0.62);
        }
    }

    /// The card asking the person: what the agent wants, a word on what it means, and the
    /// buttons, as the consent card stands.
    /// Draws the card asking the person, and says whether all it asks stood in the grid,
    /// whole or marked where it's cut, read back from its cells (claude-1's rule for 0.39.2).
    fn draw_acp_card(&self, grid: &mut Grid, area: Rect, tab: &acp::Tab) -> bool {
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
        let labels = Self::acp_card_labels(tab);
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        let placed = self.card_buttons_right(area, &labels);
        let y = area.bottom().saturating_sub(2);
        let filled = Some(labels.len().saturating_sub(1));
        self.draw_card_buttons(grid, (y, 0.0), &placed, (&labels, filled));
        words_whole
    }

    fn review_acp_edit(&mut self, index: usize, edit: usize, keep: bool) {
        let Some(tab) = self.dock.sessions[index].acp.as_mut() else {
            return;
        };
        let Some(change) = tab.edits.get_mut(edit) else {
            return;
        };
        if change.decision.is_some() {
            return;
        }
        if keep {
            change.decision = Some("Kept");
            return;
        }
        let path = change.path.clone();
        let open = |e: &crate::editor::Editor| e.buffer.path().is_some_and(|p| same_file(p, &path));
        if self.editors.iter().any(|e| open(e) && e.buffer.is_dirty()) {
            self.say("Save or undo your edits to this file first");
            return;
        }
        if let Err(error) = change.discard(self.workspace.root()) {
            self.say(format!("Could not discard this edit. {error}"));
            return;
        }
        change.decision = Some("Discarded");
        for editor in self.editors.iter_mut().filter(|e| open(e)) {
            if path.exists() {
                let _ = editor.reload();
            }
        }
        if let Some(review) = &mut self.review {
            review.refresh();
        }
        self.say("Discarded the agent’s edit");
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
        if file.to_string_lossy().chars().any(char::is_control) {
            self.say("Choose a file without control characters in its name");
            return;
        }
        if tab.context.iter().any(|path| path == file) {
            self.say("This file is already attached");
            return;
        }
        tab.context.push(file.to_owned());
    }

    /// A press in ACP tab `index`, whose body is `screen`. Says whether it took it.
    pub(super) fn acp_mouse(&mut self, index: usize, screen: Rect, mouse: MouseEvent) -> bool {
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
            let labels = Self::acp_card_labels(tab);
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
                    ask.request()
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
                    CardPress::Act(answer) => self.answer_acp(index, answer),
                    CardPress::Changed(shown) if shown || hit.is_some() => {
                        self.say(super::team::CARD_CHANGED);
                    }
                    CardPress::JustMoved => self.say(super::team::CARD_JUST_CAME),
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
        // The status line's button.
        if mouse.y == places.status
            && let Some(label) = acp_status_button(tab)
        {
            let cells = measures::button_cells(label, &*self.view.measure);
            let width = cells.chars().count() as u16;
            let right = screen.right().saturating_sub(SIDE);
            let bx = right.saturating_sub(width);
            if mouse.x >= bx && mouse.x < bx + width {
                if label == STOP {
                    if let Some(tab) = self.dock.sessions[index].acp.as_mut() {
                        tab.acp.session.cancel();
                        tab.acp.flush();
                    }
                } else {
                    self.restart_acp(index);
                }
                return true;
            }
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
                {
                    self.review_acp_edit(index, *edit, n == 0);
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

/// Whether two paths name one file, as written or once resolved.
fn same_file(a: &Path, b: &Path) -> bool {
    a == b || matches!((dunce::canonicalize(a), dunce::canonicalize(b)), (Ok(x), Ok(y)) if x == y)
}

/// Takes the checkpoint a turn begins at and logs its prompt, as an agent's prompt hook does,
/// so Review puts what the turn changes down to this agent.
fn checkpoint_turn(root: &Path, session: &str, agent: &str, text: &str) {
    use cellix_review::{tasks, threads};
    let line = text.lines().next().unwrap_or("Prompt").trim();
    let mut label: String = line.chars().take(60).collect();
    if line.chars().count() > 60 {
        label.push('…');
    }
    let threads = threads::load(root)
        .map(|t| threads::next_id(&t) - 1)
        .unwrap_or(0);
    let event = tasks::Event::Prompt {
        at: tasks::now(),
        session: session.to_string(),
        agent: agent.to_string(),
        text: tasks::clip_prompt(text),
        commit: None,
        threads,
    };
    tasks::checkpoint_prompt(root, &label, Some((root, event)));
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

/// The button at the status line's end: Stop while a turn runs, Start Again once the agent
/// has ended.
fn acp_status_button(tab: &acp::Tab) -> Option<&'static str> {
    match tab.acp.session.phase {
        Phase::Working if !tab.acp.session.is_cancelling() => Some(STOP),
        Phase::Failed(_) => Some(START_AGAIN),
        _ => None,
    }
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

/// The answer a card's button gives, by its label.
fn answer_of(label: &str) -> Answer {
    match label {
        ALLOW => Answer::Allow,
        ALWAYS_ALLOW => Answer::AlwaysAllow,
        ALWAYS_DENY => Answer::AlwaysDeny,
        _ => Answer::Deny,
    }
}
