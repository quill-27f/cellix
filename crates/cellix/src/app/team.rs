//! Agents starting, messaging and waiting for each other, as `cellix agent` asks: the app's
//! side of `crate::team_core`. The team's calls run there, on the app's own tabs when no
//! broker holds them; here is what only the app can do for it: start a tab, say a line, show
//! the card that asks whether an agent may start, and the rows the Agents list shows.

use std::time::Instant;

use cellix_agent::AgentEvent;
use cellix_agent::team::Asked;

use super::*;
pub(crate) use crate::team_core::{Doing, Team, urgency};
use crate::team_core::{Effect, Start, Step};

/// The consent card's buttons, the last the one to press.
pub(super) const CONSENT_BUTTONS: [&str; 3] = ["Deny", "Always Allow Here", "Allow"];
/// The widest the consent card stands.
const CONSENT_WIDTH: u16 = 64;
/// What a helper's row in the Agents list is named by before its hooks say its session.
pub(crate) const MEMBER_ROW: &str = "member:";

impl App {
    /// The session other agents call `name`.
    pub(crate) fn member_index(&self, name: &str) -> Option<usize> {
        crate::team_core::member_index(&self.dock.sessions, name)
    }

    /// What a session about to start is among the agents here: a name for others to reach it
    /// by, and its kind. Shells and the browser are nobody's to message.
    pub(super) fn member_for(&self, display: &str, argv: &[String]) -> Option<crate::hold::Member> {
        self.team.member_for(&self.dock.sessions, display, argv)
    }

    /// What the agent in tab `index` is doing.
    pub(crate) fn doing(&self, index: usize) -> Doing {
        self.team.doing(&self.dock.sessions, index)
    }

    /// Takes in what an agent's hooks said, for the session it runs in.
    pub(super) fn heard_from(&mut self, event: &AgentEvent) {
        self.team.heard_from(&mut self.dock.sessions, event);
        self.team_effects();
    }

    /// Takes in what the program in tab `index` said of itself (OSC 7501), as its hooks' word
    /// would be: `clear` takes back what it said.
    pub(super) fn heard_report(&mut self, index: usize, event: &AgentEvent, clear: bool) {
        self.team
            .heard_report(&mut self.dock.sessions, index, event, clear);
        self.team_effects();
    }

    /// Answers a call from `cellix agent`, at once or once it can.
    pub(crate) fn team_call(&mut self, asked: Asked, reply: Sender<String>) {
        // A read gives what an agent last said from its transcript, wherever its agent keeps
        // it: found here, as the tab finds it.
        if let cellix_agent::team::Call::Read { name, .. } = &asked.call
            && let Some(index) = self.member_index(name)
        {
            self.resolve_transcript(index);
        }
        let root = self.workspace.root().to_path_buf();
        self.team
            .team_call(&mut self.dock.sessions, &root, asked, reply);
        self.team_effects();
    }

    /// Whether a call, a card or a note is under way, or an agent was just given a message:
    /// what moves those on is timed, so the loop keeps looking as often as it did.
    pub(super) fn team_soon(&self) -> bool {
        self.team.team_soon(&self.dock.sessions)
    }

    /// Moves every call under way on, and answers those that are done. Returns whether the
    /// screen may have changed.
    pub(super) fn poll_team(&mut self) -> bool {
        let gone = std::mem::take(&mut self.dock.gone);
        let changed = self.team.poll_team(&mut self.dock.sessions, gone);
        self.team_effects();
        changed
    }

    /// The person's answer to the card in front: to the folder's broker, where it asked.
    pub(super) fn answer_consent(&mut self, choice: &str) {
        if self.team.remote {
            if let Some(key) = self.team.take_card(&mut self.dock.sessions) {
                self.inbox.drop_key(&key);
                self.tell_broker(cellix_agent::route::Word::Consent {
                    key,
                    choice: choice.to_string(),
                });
            }
            return;
        }
        self.team.consent_answered(&mut self.dock.sessions, choice);
        self.team_effects();
    }

    /// Tells the folder's broker, where this app is attached to one.
    pub(super) fn tell_broker(&self, word: cellix_agent::route::Word) {
        #[cfg(unix)]
        if let Some(words) = &self.broker {
            words.tell(word);
        }
        #[cfg(not(unix))]
        let _ = word;
    }

    /// Whether the person said agents here may always start others.
    pub fn agents_may_start(&self) -> bool {
        self.team.always
    }

    /// Attaches the team to the folder's broker, which runs it from now on: this app only
    /// shows what it says.
    #[cfg(unix)]
    pub fn attach_team(&mut self, words: cellix_agent::route::Words) {
        self.broker = Some(words);
        self.team.remote = true;
    }

    /// What the folder's broker says of its own accord.
    pub(super) fn broker_note(&mut self, note: cellix_agent::route::Note) {
        use cellix_agent::route::Note;
        match note {
            Note::Said { text } => self.say(text),
            Note::Consent {
                key,
                title,
                detail,
                session,
                caller,
                start,
            } => {
                let Ok(start) = serde_json::from_value::<Start>(start) else {
                    return;
                };
                self.inbox.note(Waiting {
                    kind: Waits::Permission,
                    key,
                    title,
                    detail,
                    since: Instant::now(),
                    target: WaitTarget::Session(session),
                });
                self.team.show_card(&mut self.dock.sessions, start, caller);
            }
            Note::Unasked { key } => {
                self.inbox.drop_key(&key);
                self.team.drop_card(&mut self.dock.sessions, &key);
            }
            Note::Joined { socket } => self.join_member(&socket),
            Note::Always { on } => {
                if self.team.always != on {
                    self.team.always = on;
                    self.keep_state();
                }
            }
        }
    }

    /// Shows a session the folder's broker started, as a tab of its own or, for a helper,
    /// under its agent in the Agents list, without taking the keyboard or the pane.
    fn join_member(&mut self, socket: &Path) {
        let known = |s: &Session| s.socket().is_some_and(|known| known == socket);
        if self.dock.sessions.iter().any(known) {
            return;
        }
        // Only in this workspace's own hold folder: the socket's own folder could be another's
        // (972979ce review, 5).
        let folder = crate::hold::folder_of(self.workspace.root());
        let Ok(held) = crate::hold::Held::connect_in(socket, &folder) else {
            return;
        };
        let Some(job) = crate::hold::job_beside(socket) else {
            return;
        };
        let size = self.session_size().unwrap_or((80, 24));
        if let Ok(mut session) = Session::join(&job.name, held, size, self.cell_size()) {
            session.member = job.member;
            session.tabbed = session.member.as_ref().is_none_or(|m| m.parent.is_none());
            self.dock.sessions.push(session);
        }
    }

    /// Tells the folder's broker how the person is typing in each agent's session, as it
    /// changes, so a message to one waits while they type there.
    pub(super) fn tell_broker_typing(&mut self) {
        if !self.team.remote {
            return;
        }
        let mut said = Vec::new();
        for session in &self.dock.sessions {
            let Some(name) = session.called() else {
                continue;
            };
            let now = (session.typed.last, session.typed.draft);
            if self.typing_told.get(name) != Some(&now) {
                said.push((name.to_string(), now));
            }
        }
        for (name, (last, draft)) in said {
            let ago_ms = last.map_or(u64::MAX, |at| at.elapsed().as_millis() as u64);
            self.typing_told.insert(name.clone(), (last, draft));
            self.tell_broker(cellix_agent::route::Word::Typed {
                name,
                ago_ms,
                draft,
            });
        }
    }

    /// Does what the team left for the app: a line in the status bar, a start waiting on the
    /// person with what else waits for them, a tab started.
    fn team_effects(&mut self) {
        loop {
            let effects = self.team.take_effects();
            if effects.is_empty() {
                return;
            }
            for effect in effects {
                match effect {
                    Effect::Say(text) => self.say(text),
                    Effect::Asking {
                        key,
                        title,
                        detail,
                        session,
                        ..
                    } => self.inbox.note(Waiting {
                        kind: Waits::Permission,
                        key,
                        title,
                        detail,
                        since: Instant::now(),
                        target: WaitTarget::Session(session),
                    }),
                    Effect::Answered(key) => self.inbox.drop_key(&key),
                    Effect::KeepAlways => self.keep_state(),
                    Effect::Launch(start) => {
                        let started = self.start_member(&start);
                        let name = start.name.clone();
                        self.team.launched(&mut self.dock.sessions, &name, started);
                    }
                }
            }
        }
    }

    /// Starts an agent or command in a session of its own, without taking the keyboard or the
    /// pane from what the person is doing.
    fn start_member(&mut self, start: &Start) -> io::Result<()> {
        let (display, mut env, mut argv) = if start.agent() {
            let (env, launch) = self.agent_launch(&start.kind);
            let display = crate::agents::display_name(&start.kind).to_string();
            (display, env, launch)
        } else {
            let mut env = Vec::new();
            if let Some(path) = cellix_on_path() {
                env.push(format!("PATH={path}"));
            }
            (start.name.clone(), env, start.program.clone())
        };
        // Its work went in with the start itself, as its last argument: Claude Code takes
        // its first prompt that way, and owns its startup, its trust question and submitting
        // it (`team_core::Start::task_arg`).
        if start.task_arg {
            argv.extend(start.task.clone());
        }
        env.push(format!("{}={}", cellix_agent::team::NAME_VAR, start.name));
        // An agent catching a project up for Compass has its notes marked as the catch-up's.
        env.extend(start.env.iter().cloned());
        let member = crate::hold::Member {
            name: start.name.clone(),
            kind: start.kind.clone(),
            parent: start.parent.clone(),
            outlive: start.outlive,
            away: None,
        };
        let index = self.spawn_session(&display, &argv, &env, &start.folder, Some(member))?;
        // A helper has no tab of its own: it stands under its agent in the Agents list, and
        // is looked at there, over the pane.
        self.dock.sessions[index].tabbed = start.parent.is_none();
        Ok(())
    }

    /// What names a member's row in the Agents list: its agent's own session, once its hooks
    /// have said, or else its name.
    fn row_key(session: &Session) -> Option<String> {
        let called = session.called()?;
        Some(
            session
                .agent_session
                .clone()
                .unwrap_or_else(|| format!("{MEMBER_ROW}{called}")),
        )
    }

    /// The row a helper stands under in the Agents list: the agent that started it.
    pub(super) fn parent_row(&self, session: &Session) -> Option<String> {
        let parent = session.member.as_ref()?.parent.as_deref()?;
        let index = self.member_index(parent)?;
        Self::row_key(&self.dock.sessions[index])
    }

    /// Rows for helpers that haven't said anything through hooks yet, or never will, as a
    /// command doesn't, and for agents with helpers that haven't: they stand where they
    /// belong all the same, doing what Cellix knows.
    pub(super) fn helper_rows(&self) -> Vec<crate::agents::Row> {
        use crate::agents::Row;
        let has_helpers = |s: &Session| {
            let called = s.called();
            let mut members = self.dock.sessions.iter().filter_map(|c| c.member.as_ref());
            called.is_some_and(|name| members.any(|m| m.parent.as_deref() == Some(name)))
        };
        // Its own row stands for it once its hooks have said something. Linked to its
        // conversation by what Claude Code writes of its process isn't that: from a linked
        // worktree its hooks never reached this Cellix (#124), and seven helpers stood in
        // neither list (to-do #128).
        let reported = |s: &Session| {
            let id = s.agent_session.as_deref();
            id.is_some_and(|id| self.agents.running.iter().any(|e| e.session == id))
        };
        let helpers = self.dock.sessions.iter().enumerate().filter(|(_, s)| {
            let placed = self.parent_row(s).is_some() || has_helpers(s);
            !s.exited && !reported(s) && placed
        });
        helpers
            .filter_map(|(index, session)| {
                let doing = self.doing(index);
                // Waiting on the person's answer to the card that asks for it, it asks.
                let urgency = if session.card {
                    crate::agents::Urgency::NeedsYou
                } else {
                    urgency(&doing)
                };
                Some(Row {
                    icon: session.icon(),
                    // A helper by the name it was given; its agent by its tab's.
                    name: match self.parent_row(session) {
                        Some(_) => session.called()?.to_string(),
                        None => session.label(),
                    },
                    urgency,
                    since: None,
                    detail: doing.detail().to_string(),
                    session: Self::row_key(session)?,
                    parent: self.parent_row(session),
                    usage: session.usage.clone(),
                    warn: false,
                })
            })
            .collect()
    }

    /// Whether the consent card shows.
    pub(super) fn asking_consent(&self) -> bool {
        !self.team.asking.is_empty() && self.nothing_over()
    }

    /// The consent card's place: in the side pane a row under its tabs, a column in from
    /// each side, or in the window's corner with no pane.
    pub(super) fn consent_area(&self) -> Option<Rect> {
        let Step::Consent(start) = &self.team.asking.front()?.step else {
            return None;
        };
        let (x, width, top) = match self.dock_area().filter(|a| a.w >= 30) {
            // A column in from each side, however wide the pane is: capped, it stood at the
            // pane's left with its right side open.
            Some(pane) => (pane.x + 1, pane.w.saturating_sub(2), Some(pane.y + 2)),
            None => {
                let width = CONSENT_WIDTH.min(self.view.size.0.saturating_sub(4));
                (self.view.size.0.saturating_sub(width + 2), width, None)
            }
        };
        let height = self.consent_lines(start, width).len() as u16 + 4 + self.card_gap();
        let y = top.unwrap_or_else(|| self.view.size.1.saturating_sub(height + 2));
        Some(Rect::new(x, y, width, height))
    }

    /// The card's words under its title: the task quoted, then what starting it means.
    fn consent_lines(&self, start: &Start, width: u16) -> Vec<(String, bool)> {
        // From after the bar to two columns short of the card's edge.
        let room = f32::from(width.saturating_sub(6));
        let mut lines = Vec::new();
        let quoted = match &start.task {
            Some(task) => {
                let task = task.split_whitespace().collect::<Vec<_>>().join(" ");
                format!("as {}: \"{task}\"", start.name)
            }
            None => format!("as {}", start.name),
        };
        // Keep the filename visible on an ordinary task. Leave room for
        // the cost and buttons even when an agent sends a whole prompt.
        let limit = self.view.size.1.saturating_sub(12).clamp(1, 5) as usize;
        let quote = threads::wrap(&quoted, room, &*self.view.measure);
        for (i, line) in quote.iter().take(limit).enumerate() {
            if i + 1 == limit && quote.len() > limit {
                lines.push((
                    cut_to(&quote[i..=i + 1].join(" "), room, &*self.view.measure),
                    true,
                ));
            } else {
                lines.push((line.clone(), true));
            }
        }
        let cost = if start.agent() {
            "It runs as you do, in this folder, and costs its own tokens."
        } else {
            "It runs as you do, in this folder."
        };
        let note = match &start.place {
            None => cost.to_string(),
            Some(place) => cost.replace("in this folder", &format!("in {place}")),
        };
        for line in self.wrap(&note, f32::from(width.saturating_sub(4))) {
            lines.push((line, false));
        }
        lines
    }

    /// The buttons along the card's foot, at its right end, as (cells, x).
    fn consent_buttons(&self, area: Rect) -> Vec<(String, u16)> {
        self.card_buttons_right(area, &CONSENT_BUTTONS)
    }

    pub(super) fn draw_consent(&self, grid: &mut Grid) {
        if !self.asking_consent() {
            return;
        }
        let (Some(area), Some(Step::Consent(start))) = (
            self.consent_area(),
            self.team.asking.front().map(|p| &p.step),
        ) else {
            return;
        };
        let theme = &self.view.theme;
        // Its words 24 px in from its edge, as every card's (`card_lead`).
        let lead = self.card_lead(area);
        let last = measures::DialogLast::Words;
        self.draw_card_led(grid, area, (lead, last, 0.0));
        // Its words raised over its buttons as a dialog's are (`card_lift`).
        let words = grid.painted_so_far();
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
        let kind = start
            .parent
            .as_deref()
            .and_then(|p| self.member_index(p))
            .and_then(|i| self.dock.sessions[i].member.as_ref())
            .map_or("command", |m| m.kind.as_str());
        let (icon, fallback) = crate::agents::mark_of(kind);
        let colour = crate::dock::icon_colour(icon, theme);
        let title_from = grid.painted_so_far();
        grid.glyph(
            f32::from(area.x + 2),
            area.y + 1,
            icon,
            colour,
            fallback,
            base,
        );
        let title = format!("{} wants to start {}", start.by, start.what());
        grid.label(area.x + 4, area.y + 1, &title, strong, right);
        // Which agent asked, by its tab's name, quietly after the sentence, where there's room
        // for some of it: cut short at a letter with "…", never mid-letter.
        if start.tab.is_some() {
            let bold = Font {
                bold: true,
                ..Font::default()
            };
            let x = f32::from(area.x + 4) + self.view.measure.width(&title, bold);
            let cell = area.x + 4 + title.chars().count() as u16;
            let width = |words: &str| self.view.measure.width(words, Font::default());
            let which = start.which();
            let tail = crate::agent_task::fit(&which, f32::from(right) - x, width);
            if tail.chars().count() > " · …".chars().count() + 2 {
                grid.label_at(x, cell, area.y + 1, &tail, dim, right, 100);
            }
        }
        // The agent's mark stands taller than the title's capitals: down 4 px, so the mark is
        // as far under the card's top as the buttons are over its foot. It stood 20 px under it.
        let down = measures::rows(4.0, &*self.view.measure).unwrap_or(0.0);
        grid.lift_since(title_from, -down);
        for (i, (line, quoted)) in self.consent_lines(start, area.w).iter().enumerate() {
            let y = area.y + 2 + i as u16;
            if *quoted {
                // A quote, with the accent's bar before it.
                let bar = Style {
                    fg: theme.accent,
                    painted: true,
                    ..base
                };
                grid.put_str(area.x + 2, y, "▎", bar, right);
                let bounds =
                    Bounds::cells(f32::from(area.x) + 2.3, f32::from(y) + 0.12, 0.14, 0.76);
                grid.panel(bounds, 0, Some(theme.accent), None);
                grid.label(area.x + 4, y, line, base, right);
            } else {
                grid.label(area.x + 2, y, line, dim, right);
            }
        }
        grid.lift_since(words, self.card_lift(last, lead));
        let y = area.bottom().saturating_sub(2);
        // As far in from the card's right edge as its words are from its left
        // (`card_button_nudge`). They ended 33 px from the edge where the words start 24 in.
        let buttons = grid.painted_so_far();
        let nudge = self.card_button_nudge();
        let (px, py) = self.view.pointer;
        for (i, (cells, x)) in self.consent_buttons(area).iter().enumerate() {
            let label = CONSENT_BUTTONS[i];
            let width = cells.chars().count() as u16;
            let hovered =
                self.view.hover.is_some() && on_large_button((*x, y), width, (px - nudge, py));
            // Allow is the answer; Always Allow Here and Deny are the one quiet kind every
            // other action is. Deny was only its words, a third kind beside them.
            let fill = if label == "Allow" {
                theme.button
            } else {
                theme.secondary(theme.popup, hovered)
            };
            let fg = if label == "Allow" {
                theme.button_text
            } else {
                theme.text.fg
            };
            let style = Style {
                fg,
                bg: fill,
                ..base
            };
            grid.large_button(*x, y, cells, label, fill, style);
        }
        grid.nudge_since(buttons, nudge);
    }

    /// A press on the consent card. Returns whether the card took it.
    pub(super) fn click_consent(&mut self, mouse: MouseEvent) -> bool {
        if !self.asking_consent() {
            return false;
        }
        let Some(area) = self.consent_area() else {
            return false;
        };
        if !area.contains(mouse.x, mouse.y) {
            return false;
        }
        let y = area.bottom().saturating_sub(2);
        // Where they're painted, right of their cells (`card_button_nudge`).
        let nudge = self.card_button_nudge();
        let (fine_x, fine_y) = mouse.at();
        let hit = self
            .consent_buttons(area)
            .into_iter()
            .position(|(cells, x)| {
                let width = cells.chars().count() as u16;
                on_large_button((x, y), width, (fine_x - nudge, fine_y))
            });
        if let Some(index) = hit {
            self.answer_consent(CONSENT_BUTTONS[index]);
        }
        true
    }
}

/// `text` cut with an ellipsis to fit `room` cells, its closing quote kept.
fn cut_to(text: &str, room: f32, measure: &dyn Measure) -> String {
    let font = Font::default();
    if measure.width(text, font) <= room {
        return text.to_string();
    }
    let mut cut: String = text.to_string();
    while !cut.is_empty() && measure.width(&format!("{cut}…\""), font) > room {
        cut.pop();
    }
    let cut = cut.trim_end().trim_end_matches(['.', ',', ';', ':']);
    format!("{cut}…\"")
}

/// PATH with the folder Cellix runs from in front, so what it starts finds `cellix`.
fn cellix_on_path() -> Option<String> {
    let folder = crate::hold::own_program().ok()?.parent()?.to_path_buf();
    path_with(&folder, &std::env::var_os("PATH")?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cellix_agent::AgentState;
    use cellix_agent::team::{Answer, Call, Caller, Children, code};
    use cellix_input::Mods;
    use std::sync::mpsc::{Receiver, channel};
    use std::time::Duration;

    /// How long a test waits on a program in a terminal, on a machine that may be busy.
    const BACKGROUND: Duration = Duration::from_secs(30);

    /// A stand-in for an agent: says it's up, then answers each line it's given, as an agent
    /// takes a prompt. It never reports through hooks itself; the tests say what its hooks
    /// would, and a real run of them is proved with the real binary in `tests/pty.rs`.
    const FAKE: &str = "#!/bin/sh\nprintf 'fake agent up\\n'\n\
        while IFS= read -r line; do printf 'got: %s\\n' \"$line\"; done\n";

    fn project() -> (tempfile::TempDir, App, String) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("alpha.txt"), "first line\n").unwrap();
        let fake = dir.path().join("fake-agent");
        std::fs::write(&fake, FAKE).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::Permissions::from_mode(0o755);
            std::fs::set_permissions(&fake, mode).unwrap();
        }
        let mut app = App::new(dir.path().to_path_buf(), (240, 40));
        let fake = fake.display().to_string();
        app.agent_program = Some(fake.clone());
        app.team.quiet = Duration::from_millis(100);
        (dir, app, fake)
    }

    fn screen(app: &App) -> Grid {
        let mut grid = Grid::new(app.size().0, app.size().1, app.background());
        app.draw(&mut grid);
        grid
    }

    fn find(grid: &Grid, text: &str) -> (u16, u16) {
        for y in 0..grid.height() {
            if let Some(i) = grid.row_text(y).find(text) {
                return (grid.row_text(y)[..i].chars().count() as u16, y);
            }
        }
        panic!("{text:?} not on screen:\n{}", grid.text());
    }

    fn click(app: &mut App, (x, y): (u16, u16)) {
        for kind in [MouseKind::Left, MouseKind::Up] {
            app.handle(Event::Mouse(MouseEvent {
                kind,
                x: x + 1,
                y,
                fine_x: f32::from(x + 1),
                fine_y: f32::from(y) + 0.5,
                mods: Mods::default(),
            }));
        }
    }

    fn call(app: &mut App, from: &Caller, call: Call) -> Receiver<String> {
        let (reply, answered) = channel();
        let asked = Asked {
            from: from.clone(),
            call,
        };
        app.serve(Request::Team { asked, reply });
        answered
    }

    fn answered(app: &mut App, said: &Receiver<String>) -> Answer {
        let deadline = Instant::now() + BACKGROUND;
        loop {
            if let Ok(line) = said.try_recv() {
                return serde_json::from_str(&line).unwrap();
            }
            assert!(Instant::now() < deadline, "no answer came");
            app.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Polls for `time`, and says the call is still unanswered.
    fn unanswered(app: &mut App, said: &Receiver<String>, time: Duration) {
        let until = Instant::now() + time;
        while Instant::now() < until {
            app.poll();
            if let Ok(line) = said.try_recv() {
                panic!("answered too soon: {line}");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// What the agent called `name` shows, its rows run together, as a long line wraps.
    fn lines_of(app: &App, name: &str) -> String {
        let index = app.member_index(name).expect("that agent");
        app.dock.sessions[index].lines().concat()
    }

    /// Waits for `want` on the screen of the agent called `name`.
    fn shows_in(app: &mut App, name: &str, want: &str) {
        let deadline = Instant::now() + BACKGROUND;
        loop {
            app.poll();
            let text = lines_of(app, name);
            if text.contains(want) {
                return;
            }
            assert!(Instant::now() < deadline, "no {want:?} in {name}:\n{text}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// What `name`'s hooks would say.
    fn says(app: &mut App, name: &str, state: AgentState, detail: &str) {
        app.serve(Request::Agent(AgentEvent {
            session: format!("s-{name}"),
            agent: "Codex".into(),
            state,
            detail: detail.into(),
            folder: String::new(),
            pid: None,
            transcript: String::new(),
            name: name.into(),
            prompt: String::new(),
            by: None,
        }));
    }

    fn run(root: &Path, name: &str, program: &str, task: Option<&str>) -> Call {
        Call::Run {
            name: Some(name.into()),
            cwd: root.display().to_string(),
            program: vec![program.into()],
            task: task.map(str::to_string),
            task_arg: false,
            outlive_parent: false,
            env: Vec::new(),
        }
    }

    fn send(name: &str, text: &str) -> Call {
        Call::Send {
            name: name.into(),
            text: text.into(),
            wait: false,
            force: false,
            timeout: 30,
        }
    }

    /// An agent the person started, which then starts another.
    fn lead(app: &mut App, fake: &str) -> Caller {
        let root = app.workspace.root().to_path_buf();
        app.start_session("Claude Code", &[fake.to_string()], &[], &root);
        shows_in(app, "claude-1", "fake agent up");
        Caller {
            name: Some("claude-1".into()),
            held: None,
            agent: true,
        }
    }

    /// The sentence that asks is the agent's, with its tab's name after it, quietly, where the
    /// tab is named by its work: "Claude Code wants to start Codex · Review the queue", where it
    /// read "Review the queue wants to start Codex" (0.12.0's last review, 170). The inbox says
    /// the same, which one on its quiet line, and so does the bar once it's started (171).
    #[test]
    #[cfg(unix)]
    fn an_agent_named_by_its_work_is_still_the_one_that_asks() {
        let (dir, mut app, fake) = project();
        let lead = lead(&mut app, &fake);
        app.dock.sessions[0].topic = Some("Review the queue".into());
        assert_eq!(
            app.dock.sessions[0].label(),
            "Review the queue",
            "its tab's name"
        );
        let reviewer = run(dir.path(), "reviewer", "codex", Some("Review alpha.txt"));
        let _started = call(&mut app, &lead, reviewer);
        let grid = screen(&app);
        let text = grid.text();
        let said = "Claude Code wants to start Codex · Review the queue";
        assert!(text.contains(said), "{text}");
        assert!(!text.contains("queue wants"), "{text}");
        // The sentence in the words' colour, which one quietly after it.
        let (x, y) = find(&grid, said);
        assert_eq!(grid.cell(x, y).style.fg, app.view.theme.text.fg);
        let (x, y) = find(&grid, "· Review the queue");
        assert_eq!(grid.cell(x + 2, y).style.fg, app.view.theme.popup_dim);
        let asked = app.inbox.items.iter().find(|w| w.key == "start:reviewer");
        let asked = asked.expect("it waits in the inbox");
        assert_eq!(asked.title, "Claude Code wants to start Codex");
        assert!(
            asked.detail.starts_with("Review the queue · "),
            "{}",
            asked.detail
        );
        let at = find(&screen(&app), "[Allow]");
        click(&mut app, at);
        assert_eq!(
            *app.message.borrow(),
            "Claude Code started reviewer (Codex) · Review the queue"
        );
    }

    #[test]
    #[cfg(unix)]
    fn plain_console_consent_shows_the_file_before_asking_to_start() {
        let (dir, mut app, fake) = project();
        let caller = lead(&mut app, &fake);
        app.handle(Event::Resize(100, 40));
        let task = "Review the changes in src/queue.rs. Leave each finding with cellix suggest.";
        let request = run(dir.path(), "reviewer", "codex", Some(task));
        let _pending = call(&mut app, &caller, request);
        let text = screen(&app).text();
        for words in ["src/queue.rs", "suggest.\"", "[Deny]", "[Allow]"] {
            assert!(
                text.contains(words),
                "{words} missing on the consent card:\n{text}"
            );
        }
        app.answer_consent("Deny");
    }

    #[test]
    #[cfg(unix)]
    fn agents_start_message_and_wait_for_each_other() {
        let (dir, mut app, fake) = project();
        // The stand-in runs, before anything relies on it.
        let lead = lead(&mut app, &fake);

        // An agent starting another asks the person first, in a card that says who, what and
        // what it costs. Nothing starts before they answer.
        let task = "Review alpha.txt";
        let reviewer = run(dir.path(), "reviewer", "codex", Some(task));
        let started = call(&mut app, &lead, reviewer);
        let text = screen(&app).text();
        assert!(text.contains("Claude Code wants to start Codex"), "{text}");
        assert!(text.contains("as reviewer: \"Review alpha.txt\""), "{text}");
        assert!(text.contains("and costs its own"), "{text}");
        for button in ["[Deny]", "[Always Allow Here]", "[Allow]"] {
            assert!(text.contains(button), "no {button}: {text}");
        }
        assert!(app.member_index("reviewer").is_none());
        // It waits with the rest of what waits for the person, to reach them from anywhere.
        assert!(app.inbox.has("start:reviewer"));
        let at = find(&screen(&app), "[Allow]");
        click(&mut app, at);
        assert!(!screen(&app).text().contains("wants to start"));
        assert!(!app.inbox.has("start:reviewer"));

        // It starts in a tab of its own without taking the keyboard, and its task waits for
        // it to say it's ready.
        assert_eq!(app.dock.active, Some(0), "the lead stays in front");
        shows_in(&mut app, "reviewer", "fake agent up");
        unanswered(&mut app, &started, Duration::from_millis(300));
        assert!(!lines_of(&app, "reviewer").contains("got:"));
        says(&mut app, "reviewer", AgentState::Idle, "Ready");
        let answer = answered(&mut app, &started);
        assert_eq!(answer.code, code::OK, "{answer:?}");
        let out = json!({"name": "reviewer", "kind": "codex", "started": true, "task_sent": true});
        assert_eq!(answer.out, out);
        // Between agents, a message says who sent it.
        let tagged = "got: <cellix from=\"claude-1\">Review alpha.txt</cellix>";
        shows_in(&mut app, "reviewer", tagged);
        let listed = call(&mut app, &lead, Call::Ls);
        let list = answered(&mut app, &listed).out;
        let entries = list.as_array().unwrap();
        let reviewer = entries.iter().find(|a| a["name"] == "reviewer");
        let reviewer = reviewer.expect("listed");
        assert_eq!(reviewer["kind"], "codex");
        assert_eq!(reviewer["parent"], "claude-1");

        // A wait lasts until it stops working, and is over at once when it isn't.
        says(&mut app, "reviewer", AgentState::Working, "Working");
        let wait = Call::Wait {
            name: Some("reviewer".into()),
            children: None,
            timeout: 30,
        };
        let waiting = call(&mut app, &lead, wait.clone());
        unanswered(&mut app, &waiting, Duration::from_millis(300));
        says(&mut app, "reviewer", AgentState::Idle, "Finished");
        let done = answered(&mut app, &waiting);
        assert_eq!(done.out["state"], "done", "{done:?}");
        let again = call(&mut app, &lead, wait.clone());
        assert!(again.try_recv().is_ok(), "already done: no wait");

        // While it asks the person something, a message would answer it, so it's held with
        // nothing typed, and refused if they haven't answered by the send's deadline.
        says(&mut app, "reviewer", AgentState::NeedsYou, "Allow Bash?");
        let hasty = Call::Send {
            name: "reviewer".into(),
            text: "carry on".into(),
            wait: false,
            force: false,
            timeout: 1,
        };
        let refusing = call(&mut app, &lead, hasty);
        unanswered(&mut app, &refusing, Duration::from_millis(400));
        let refused = answered(&mut app, &refusing);
        assert_eq!(refused.code, code::ASKING, "{refused:?}");
        assert!(refused.error.contains("Allow Bash?"), "{refused:?}");
        let waited = call(&mut app, &lead, wait);
        let waited = answered(&mut app, &waited);
        assert_eq!(waited.out["state"], "asking", "a wait ends on a question");
        std::thread::sleep(Duration::from_millis(300));
        app.poll();
        assert!(!lines_of(&app, "reviewer").contains("carry on"));
        // One that comes meanwhile goes in once they've answered: as a helper's report to a
        // lead that's waiting on leave to run a command of its own.
        let holding = call(&mut app, &lead, send("reviewer", "the report"));
        unanswered(&mut app, &holding, Duration::from_millis(400));
        assert!(!lines_of(&app, "reviewer").contains("the report"));
        says(&mut app, "reviewer", AgentState::Working, "Working");
        let held = answered(&mut app, &holding);
        assert_eq!(held.out["sent"], "reviewer", "{held:?}");
        shows_in(&mut app, "reviewer", "the report");

        // The person has begun a prompt in it: the next message waits until they clear it.
        says(&mut app, "reviewer", AgentState::Working, "Working");
        app.dock.active = app.member_index("reviewer");
        app.dock.focused = true;
        app.dock.front = Front::Session;
        for c in "half".chars() {
            app.handle(Event::Key(KeyEvent::plain(Key::Char(c))));
        }
        let sending = call(&mut app, &lead, send("reviewer", "next please"));
        unanswered(&mut app, &sending, Duration::from_millis(500));
        assert!(!lines_of(&app, "reviewer").contains("next please"));
        let clear = KeyEvent {
            key: Key::Char('u'),
            mods: Mods {
                ctrl: true,
                ..Mods::default()
            },
        };
        app.handle(Event::Key(clear));
        let sent = answered(&mut app, &sending);
        assert_eq!(sent.out, json!({"sent": "reviewer"}));
        let next = "got: <cellix from=\"claude-1\">next please</cellix>";
        shows_in(&mut app, "reviewer", next);

        // With no transcript, its screen is what it said.
        let read = Call::Read {
            name: "reviewer".into(),
            lines: Some(3),
        };
        let reading = call(&mut app, &lead, read);
        let said = answered(&mut app, &reading).out;
        assert!(said.as_str().unwrap().contains("got:"), "{said}");

        // And it can be stopped.
        let stop = Call::Stop {
            name: "reviewer".into(),
        };
        let stopping = call(&mut app, &lead, stop);
        assert_eq!(answered(&mut app, &stopping).code, code::OK);
        let deadline = Instant::now() + BACKGROUND;
        let going = |app: &App| {
            let index = app.member_index("reviewer");
            index.is_some_and(|i| app.doing(i) != Doing::Exited)
        };
        while going(&app) {
            assert!(Instant::now() < deadline, "it went on");
            app.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
        let missing = call(&mut app, &lead, send("nobody", "hi"));
        assert_eq!(answered(&mut app, &missing).code, code::NOT_FOUND);
    }

    #[test]
    #[cfg(unix)]
    fn a_person_starts_and_messages_without_being_asked_or_tagged() {
        let (dir, mut app, fake) = project();
        let person = Caller::default();
        // A command, which says nothing of itself, is ready once its output stops.
        let helper = run(dir.path(), "helper", &fake, Some("hello"));
        let started = call(&mut app, &person, helper);
        assert!(!app.asking_consent(), "the person needn't ask themselves");
        let answer = answered(&mut app, &started);
        assert_eq!(answer.out["task_sent"], true, "{answer:?}");
        shows_in(&mut app, "helper", "fake agent up");
        shows_in(&mut app, "helper", "got: hello");
        let sending = call(&mut app, &person, send("helper", "more"));
        assert_eq!(answered(&mut app, &sending).code, code::OK);
        shows_in(&mut app, "helper", "got: more");
        assert!(!lines_of(&app, "helper").contains("<cellix"));
        // A name is a name of one.
        let twice = call(&mut app, &person, run(dir.path(), "helper", &fake, None));
        let twice = answered(&mut app, &twice);
        assert_eq!(twice.code, code::USAGE, "{twice:?}");
    }

    #[test]
    #[cfg(unix)]
    fn the_person_can_deny_an_agent_starting_another_or_always_allow_it_here() {
        let (dir, mut app, fake) = project();
        let lead = lead(&mut app, &fake);
        let denied = call(&mut app, &lead, run(dir.path(), "one", "codex", None));
        let at = find(&screen(&app), "[Deny]");
        click(&mut app, at);
        let answer = answered(&mut app, &denied);
        assert_eq!(answer.code, code::DENIED, "{answer:?}");
        assert!(app.member_index("one").is_none(), "nothing started");

        let allowed = call(&mut app, &lead, run(dir.path(), "two", "codex", None));
        let at = find(&screen(&app), "[Always Allow Here]");
        click(&mut app, at);
        assert!(app.member_index("two").is_some());
        says(&mut app, "two", AgentState::Idle, "Ready");
        assert_eq!(answered(&mut app, &allowed).code, code::OK);

        // Remembered with the folder, so the next Cellix here doesn't ask either.
        let mut next = App::new(dir.path().to_path_buf(), (240, 40));
        next.agent_program = Some(fake.clone());
        next.restore_state();
        let lead = super::tests::lead(&mut next, &fake);
        let third = call(&mut next, &lead, run(dir.path(), "three", "codex", None));
        assert!(!next.asking_consent(), "asked again");
        assert!(next.member_index("three").is_some());
        says(&mut next, "three", AgentState::Idle, "Ready");
        assert_eq!(answered(&mut next, &third).code, code::OK);
        let _ = std::fs::remove_dir_all(crate::hold::folder_of(dir.path()));
    }

    /// The row of the screen that says `words` after the row that says `after`.
    fn row_after(grid: &Grid, after: &str, words: &str) -> u16 {
        let from = (0..grid.height()).find(|y| grid.row_text(*y).contains(after));
        let from = from.unwrap_or_else(|| panic!("no {after:?}: {}", grid.text()));
        (from..grid.height())
            .find(|y| grid.row_text(*y).contains(words))
            .unwrap_or_else(|| panic!("no {words:?} after {after:?}: {}", grid.text()))
    }

    #[test]
    #[cfg(unix)]
    fn a_helper_stands_under_the_agent_that_started_it_in_the_agents_list() {
        let (dir, mut app, fake) = project();
        app.team.always = true;
        let lead = lead(&mut app, &fake);
        says(&mut app, "claude-1", AgentState::Working, "Working");
        let started = call(&mut app, &lead, run(dir.path(), "reviewer", "codex", None));
        shows_in(&mut app, "reviewer", "fake agent up");
        // Before its hooks say anything it stands under its agent, by the name it was given,
        // a step in, with a line bent round from its agent's mark and the word for what it is.
        app.run(Command::ListAgents);
        let grid = screen(&app);
        let agent = row_after(&grid, "WORKING", "Claude Code");
        let helper = row_after(&grid, "WORKING", "reviewer");
        assert_eq!(helper, agent + 1, "{}", grid.text());
        let row = grid.row_text(helper);
        assert!(row.contains('└') && row.contains("helper"), "{row}");
        // Once it reports, it's the same row, and it stays under its agent whatever it does:
        // standing in a section of its own, it read as one more agent (0.11.0's release
        // review, 172). Asking the person, it brings its agent up to "NEEDS YOU", its own row
        // with the chip that asks; the heading counts the agent, not its helper.
        says(&mut app, "reviewer", AgentState::Idle, "Ready");
        assert_eq!(answered(&mut app, &started).code, code::OK);
        says(&mut app, "reviewer", AgentState::NeedsYou, "Allow Bash?");
        app.poll();
        let grid = screen(&app);
        let agent = row_after(&grid, "NEEDS YOU 1", "Claude Code");
        let helper = row_after(&grid, "NEEDS YOU 1", "reviewer");
        assert_eq!(helper, agent + 1, "{}", grid.text());
        let row = grid.row_text(helper);
        assert!(
            row.contains('└') && row.contains("helper") && row.contains("needs you"),
            "{row}"
        );
        assert!(!grid.text().contains("WORKING"), "{}", grid.text());
        // Working again, it's under its agent in "WORKING 1".
        says(&mut app, "reviewer", AgentState::Working, "Working");
        let grid = screen(&app);
        let agent = row_after(&grid, "WORKING 1", "Claude Code");
        let helper = row_after(&grid, "WORKING 1", "reviewer");
        assert_eq!(helper, agent + 1, "{}", grid.text());
        assert!(!grid.text().contains("NEEDS YOU"), "{}", grid.text());
    }

    /// What a Claude Code helper's hooks would say, under the conversation Claude Code itself
    /// wrote of its process.
    fn says_in(app: &mut App, name: &str, conversation: &str, state: AgentState) {
        app.serve(Request::Agent(AgentEvent {
            session: conversation.into(),
            agent: "Claude Code".into(),
            state,
            detail: "Working".into(),
            folder: String::new(),
            pid: None,
            transcript: String::new(),
            name: name.into(),
            prompt: String::new(),
            by: None,
        }));
    }

    /// A Claude Code helper is linked to its conversation by what Claude Code writes of its
    /// process, before its hooks say anything, and whether they ever reach this Cellix or not:
    /// from a linked worktree they didn't (to-do #124). Linked and unheard, it stood in
    /// neither list, as no helper row stands for an agent whose hooks report and no reported
    /// row was there for it: seven helpers were nowhere in the Agents list (to-do #128). It
    /// stands under its agent, one row, before and after its hooks say something, and a press
    /// on it shows it.
    #[test]
    #[cfg(unix)]
    fn a_claude_helper_stands_under_its_agent_before_and_after_its_hooks_report() {
        let (dir, mut app, fake) = project();
        app.team.always = true;
        let lead = lead(&mut app, &fake);
        says(&mut app, "claude-1", AgentState::Working, "Working");
        let _started = call(&mut app, &lead, run(dir.path(), "claude-2", "claude", None));
        shows_in(&mut app, "claude-2", "fake agent up");
        // As Claude Code's own record of its process links it (`Session::take_registered`).
        let index = app.member_index("claude-2").expect("started");
        app.dock.sessions[index].hold_conversation("conv-2");
        app.run(Command::ListAgents);
        let grid = screen(&app);
        let agent = row_after(&grid, "WORKING", "Claude Code");
        let helper = row_after(&grid, "WORKING", "claude-2");
        assert_eq!(helper, agent + 1, "{}", grid.text());
        assert!(grid.row_text(helper).contains('└'), "{}", grid.text());
        // Its hooks report: the same row, once.
        says_in(&mut app, "claude-2", "conv-2", AgentState::Working);
        let grid = screen(&app);
        let row = |y: &u16| grid.row_text(*y).contains("claude-2 helper");
        assert_eq!((0..grid.height()).filter(row).count(), 1, "{}", grid.text());
        let helper = row_after(&grid, "WORKING", "claude-2");
        assert_eq!(helper, row_after(&grid, "WORKING", "Claude Code") + 1);
        // A press on it shows its screen, and what's typed reaches it.
        let x = grid.row_text(helper).find("claude-2").unwrap();
        let x = grid.row_text(helper)[..x].chars().count() as u16;
        click(&mut app, (x, helper));
        assert_eq!(app.peek.as_deref(), Some("claude-2"));
        assert!(screen(&app).text().contains("fake agent up"));
        for c in "hello".chars() {
            app.handle(Event::Key(KeyEvent::plain(Key::Char(c))));
        }
        app.handle(Event::Key(KeyEvent::plain(Key::Enter)));
        shows_in(&mut app, "claude-2", "got: hello");
    }

    /// A helper's row and peek's header say one state, and the section counts agents: ready,
    /// its row under its working agent has the done dot peek shows, its name bright and regular,
    /// under "WORKING 1", where it stood in "IDLE 1" with no mark by its hook's word while peek
    /// said "● done", and before that under "WORKING 2" (0.11.0's release review, 172, 173).
    /// The line bent round to one under its agent is one that can be seen, and starts clear
    /// of the mark over it.
    #[test]
    #[cfg(unix)]
    fn a_helpers_row_mark_section_and_peek_say_one_state() {
        let (dir, mut app, fake) = project();
        app.team.always = true;
        let lead = lead(&mut app, &fake);
        says(&mut app, "claude-1", AgentState::Working, "Working");
        let started = call(&mut app, &lead, run(dir.path(), "reviewer", "codex", None));
        shows_in(&mut app, "reviewer", "fake agent up");
        says(&mut app, "reviewer", AgentState::Idle, "Ready");
        assert_eq!(answered(&mut app, &started).code, code::OK);
        app.run(Command::ListAgents);
        let grid = screen(&app);
        let agent = row_after(&grid, "WORKING 1", "Claude Code");
        let helper = row_after(&grid, "WORKING 1", "reviewer");
        assert_eq!(helper, agent + 1, "{}", grid.text());
        let row = grid.row_text(helper);
        assert!(row.contains('└') && row.contains("helper"), "{row}");
        assert!(!grid.text().contains("DONE"), "{}", grid.text());
        assert!(!grid.text().contains("IDLE"), "{}", grid.text());
        let x = grid.row_text(helper).find("reviewer").unwrap();
        let x = grid.row_text(helper)[..x].chars().count() as u16;
        let name = grid.cell(x, helper).style;
        // At regular weight under its agent's bold name: as bold, it read as its equal
        // (0.11.0's review of `next`, 172).
        assert!(!name.bold, "regular, under its agent");
        assert_eq!(
            name.fg, app.view.theme.sidebar.fg,
            "in the words' own colour"
        );
        // Ready, it has the done dot peek's header shows for it: with nothing at its end it
        // stood under a heading that counted it as working.
        let dot = grid.row_text(helper).chars().position(|c| c == '●');
        let dot = dot.expect("its own mark") as u16;
        assert_eq!(grid.cell(dot, helper).style.fg, app.view.theme.git_added);
        // And peek's header says "● done" in that colour, where it said "done" in grey.
        let x = grid.row_text(helper).find("reviewer").unwrap() as u16;
        click(&mut app, (x, helper));
        let grid = screen(&app);
        let (_, head) = find(&grid, "done");
        let header = grid.row_text(head);
        let word = header[..header.find("done").unwrap()].chars().count() as u16;
        let dot = (0..word).rev().find(|x| grid.cell(*x, head).symbol == "●");
        let dot = dot.unwrap_or_else(|| panic!("a dot before done: {header}"));
        assert_eq!(grid.cell(dot, head).style.fg, app.view.theme.git_added);
        assert_eq!(grid.cell(word, head).style.fg, app.view.theme.git_added);
        // Closed, and the list in front again: peek opened over its agent's tab.
        click(&mut app, (2, 20));
        app.run(Command::ListAgents);
        // Its turn over, it has its own done dot, still under its agent.
        says(&mut app, "reviewer", AgentState::Working, "Working");
        says(&mut app, "reviewer", AgentState::Idle, "Finished");
        let grid = screen(&app);
        let helper = row_after(&grid, "WORKING 1", "reviewer");
        assert!(grid.row_text(helper).contains('●'), "{}", grid.text());
        assert!(grid.row_text(helper).contains('└'), "{}", grid.text());
        // Working, under its agent: with pictures, the line to it is stronger than a hairline
        // and starts under the agent's mark, not on it.
        says(&mut app, "reviewer", AgentState::Working, "Working");
        app.set_measure(std::rc::Rc::new(cellix_render::FontMeasure::new(17, 37)));
        let grid = screen(&app);
        let helper = row_after(&grid, "WORKING 1", "reviewer");
        let name = grid.row_text(helper).find("reviewer").unwrap();
        let name = grid.row_text(helper)[..name].chars().count() as u16;
        assert!(
            !grid.cell(name, helper).style.bold,
            "regular, under its agent's bold name"
        );
        let lines: Vec<(Bounds, Rgb)> = grid
            .paint
            .iter()
            .filter_map(|p| match p {
                cellix_render::Paint::Hairline { bounds, color } => Some((*bounds, *color)),
                _ => None,
            })
            .filter(|(b, _)| b.w == 0 && b.y < i32::from(helper) * 64 + 32)
            .filter(|(b, _)| b.y + b.h > i32::from(helper) * 64)
            .collect();
        let (down, color) = lines.first().copied().expect("the line down to it");
        assert_ne!(
            color, app.view.theme.border,
            "stronger than the sheet's hairline"
        );
        assert!(
            down.y >= i32::from(helper) * 64 - 4,
            "under the mark: {down:?}"
        );
    }

    /// While the card asks whether an agent may start another, the agent waits on the answer,
    /// and its tab and its workspace's chip say it needs the person: its tab turned and the
    /// chip said "working" while the card asked (0.11.0's release review, 170). Answered,
    /// it's back to what its hooks say.
    #[test]
    #[cfg(unix)]
    fn an_agent_waiting_on_the_card_needs_the_person() {
        use crate::dock::TabMark;
        let (dir, mut app, fake) = project();
        let lead = lead(&mut app, &fake);
        says(&mut app, "claude-1", AgentState::Working, "Working");
        app.dock.sessions[0].doing = crate::dock::Doing::Working;
        assert_eq!(app.dock.sessions[0].mark(), Some(TabMark::Working));
        let started = call(&mut app, &lead, run(dir.path(), "reviewer", "codex", None));
        let grid = screen(&app);
        assert!(grid.text().contains("wants to start"), "{}", grid.text());
        assert_eq!(
            app.dock.sessions[0].mark(),
            Some(TabMark::NeedsYou { question: false })
        );
        assert_eq!(app.tile_state(), super::super::TileState::NeedsYou);
        // On its tab, the dot in the colour of what needs the person, where the spinner was.
        let y = app.dock_area().unwrap().y;
        let dot = (0..grid.width()).find(|x| grid.cell(*x, y).symbol == "◉");
        let dot = dot.unwrap_or_else(|| panic!("a dot: {}", grid.row_text(y)));
        assert_eq!(grid.cell(dot, y).style.fg, app.view.theme.approval);
        // And its row in the Agents list.
        let rows = app.agent_rows();
        let row = rows.iter().find(|r| r.name == "Claude Code");
        let row = row.unwrap_or_else(|| panic!("its row: {rows:?}"));
        assert_eq!(row.urgency, crate::agents::Urgency::NeedsYou, "{rows:?}");
        // Answered, it's working again: its tab turns.
        let at = find(&screen(&app), "[Allow]");
        click(&mut app, at);
        assert_eq!(app.dock.sessions[0].mark(), Some(TabMark::Working));
        assert_ne!(app.tile_state(), super::super::TileState::NeedsYou);
        drop(started);
    }

    /// The person's Terminal tab is there for agents to read: `cellix agent ls` lists it as
    /// "terminal", and `read` gives what it shows. Typing in it or stopping it is refused, with
    /// what to do instead: it's the person's shell. From the user: "Agent cannot access the
    /// terminal from cellix", which had no name an agent could use.
    #[test]
    #[cfg(unix)]
    fn agents_read_the_persons_terminal_but_dont_type_in_it() {
        let (dir, mut app, fake) = project();
        let lead = lead(&mut app, &fake);
        says(&mut app, "claude-1", AgentState::Working, "Working");
        let shell = ["sh", "-c", "echo build failed at line 9; sleep 30"];
        let shell: Vec<String> = shell.iter().map(|w| w.to_string()).collect();
        app.start_session(crate::agents::SHELL.0, &shell, &[], dir.path());
        let listed = call(&mut app, &lead, Call::Ls);
        let listed = answered(&mut app, &listed).out;
        let listed = listed.as_array().unwrap();
        let terminal = listed.iter().find(|a| a["name"] == "terminal");
        let terminal = terminal.unwrap_or_else(|| panic!("listed: {listed:?}"));
        assert_eq!(terminal["kind"], "terminal", "{terminal}");
        let deadline = Instant::now() + BACKGROUND;
        loop {
            app.poll();
            let read = Call::Read {
                name: "terminal".into(),
                lines: None,
            };
            let read = call(&mut app, &lead, read);
            let read = answered(&mut app, &read);
            assert_eq!(read.code, 0, "{read:?}");
            if read
                .out
                .as_str()
                .is_some_and(|t| t.contains("build failed at line 9"))
            {
                break;
            }
            assert!(Instant::now() < deadline, "never read it: {read:?}");
            std::thread::sleep(Duration::from_millis(20));
        }
        let typed = call(&mut app, &lead, send("terminal", "rm -rf build"));
        let typed = answered(&mut app, &typed);
        assert_eq!(typed.code, code::USAGE, "{typed:?}");
        assert!(typed.error.contains("person's own terminal"), "{typed:?}");
        let stop = Call::Stop {
            name: "terminal".into(),
        };
        let stopped = call(&mut app, &lead, stop);
        let stopped = answered(&mut app, &stopped);
        assert_eq!(stopped.code, code::USAGE, "{stopped:?}");
        let terminal = app
            .dock
            .sessions
            .iter()
            .find(|s| s.member.is_none())
            .unwrap();
        assert!(!terminal.exited, "still running");
    }

    /// An agent's ask to start another, made while the person is elsewhere, waits for them as
    /// long as it takes. Past the 90 seconds its call waits, the card, the Notifications entry
    /// and the workspace's tile, which is what the bar shows of a workspace behind the one in
    /// front, still say it needs them; the call hears that it does and not to ask again, and
    /// asking again is the same card. Allowed late, the agent starts and the one that asked is
    /// told in its tab; said no to late, it's told that. From the person, 13 December 2026:
    /// the lead's ask timed out unseen, and every review it wanted stayed blocked.
    #[test]
    #[cfg(unix)]
    fn an_ask_unanswered_past_its_wait_stays_and_can_be_allowed_later() {
        use super::super::TileState;
        let (dir, mut app, fake) = project();
        let lead = lead(&mut app, &fake);
        says(&mut app, "claude-1", AgentState::Working, "Working");
        let review = run(dir.path(), "codex-rev", "codex", Some("Review the diff"));
        let asked = call(&mut app, &lead, review.clone());
        unanswered(&mut app, &asked, Duration::from_millis(100));
        // Its 90 seconds pass with the person in another workspace.
        for waiting in app.team.asking.iter_mut() {
            waiting.until = Instant::now();
        }
        let heard = answered(&mut app, &asked);
        assert_eq!(heard.code, code::DENIED, "{heard:?}");
        for words in ["hasn't answered yet", "The ask stays", "tells you here"] {
            assert!(heard.error.contains(words), "{words:?}: {heard:?}");
        }
        assert!(heard.error.contains("Don't ask again"), "{heard:?}");
        // Still asked, wherever the person is: the card, Notifications and the tile.
        for _ in 0..5 {
            app.poll();
        }
        assert!(screen(&app).text().contains("wants to start"));
        let waits = (app.inbox.items.iter()).find(|w| w.key == "start:codex-rev");
        assert!(waits.is_some_and(|w| w.kind.needs_you()), "{waits:?}");
        assert_eq!(app.tile_state(), TileState::NeedsYou);
        assert!(app.member_index("codex-rev").is_none(), "nothing started");
        // Asked again: the same card, and the call hears it at once.
        let again = call(&mut app, &lead, review);
        let heard = answered(&mut app, &again);
        assert!(heard.error.contains("hasn't answered yet"), "{heard:?}");
        assert_eq!(app.team.asking.len(), 1, "one card");
        // Allowed now: it starts, and the lead is told in its tab.
        let at = find(&screen(&app), "[Allow]");
        click(&mut app, at);
        let deadline = Instant::now() + BACKGROUND;
        while app.member_index("codex-rev").is_none() {
            assert!(Instant::now() < deadline, "it never started");
            app.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
        shows_in(
            &mut app,
            "claude-1",
            "The person allowed starting Codex as codex-rev",
        );
        assert!(!app.inbox.items.iter().any(|w| w.key == "start:codex-rev"));
        // Said no to late, the lead hears that too.
        let other = call(&mut app, &lead, run(dir.path(), "codex-two", "codex", None));
        for waiting in app.team.asking.iter_mut() {
            waiting.until = Instant::now();
        }
        answered(&mut app, &other);
        let at = find(&screen(&app), "[Deny]");
        click(&mut app, at);
        shows_in(
            &mut app,
            "claude-1",
            "The person said no to starting Codex as codex-two",
        );
        assert!(app.member_index("codex-two").is_none());
        assert_ne!(app.tile_state(), TileState::NeedsYou);
    }

    /// Cellix's own question, whether an agent may start another, is answered from its row in
    /// Notifications as from its card: the row is the card in front's, and Deny there says no
    /// to it (to-do 63). An agent's own question has no such row: it goes to its tab.
    #[test]
    #[cfg(unix)]
    fn the_card_in_front_is_answered_from_notifications() {
        let (dir, mut app, fake) = project();
        let lead = lead(&mut app, &fake);
        says(&mut app, "claude-1", AgentState::Working, "Working");
        let asked = call(
            &mut app,
            &lead,
            run(dir.path(), "codex-rev", "codex", Some("Review")),
        );
        unanswered(&mut app, &asked, Duration::from_millis(100));
        app.poll();
        let listed = app.inbox_listed();
        let row = (listed.iter()).find(|r| r.item.key == "start:codex-rev");
        assert!(row.is_some_and(|r| r.answerable), "{listed:?}");
        // A key that isn't the card in front answers nothing.
        app.answer_from_list("start:someone-else", true);
        assert_eq!(app.team.asking.len(), 1, "still asked");
        app.answer_from_list("start:codex-rev", false);
        let heard = answered(&mut app, &asked);
        assert_eq!(heard.code, code::DENIED, "{heard:?}");
        assert!(app.team.asking.is_empty(), "the card went");
        app.poll();
        assert!(!app.inbox.has("start:codex-rev"));
        assert_eq!(app.needing_you(), 0);
        assert!(app.member_index("codex-rev").is_none(), "nothing started");
    }

    /// With the side pane filling the window, the card asking whether an agent may start
    /// another still shows over it, and its buttons answer it. From the user: the card "stayed
    /// behind where the right pane was full screen", in sight only once the pane was restored,
    /// as the full window's drawing ended before the card's.
    #[test]
    #[cfg(unix)]
    fn the_asking_card_shows_over_the_pane_filling_the_window() {
        let (dir, mut app, fake) = project();
        let lead = lead(&mut app, &fake);
        says(&mut app, "claude-1", AgentState::Working, "Working");
        app.toggle_maximized(super::super::Maximized::Pane);
        assert_eq!(app.view.maximized, Some(super::super::Maximized::Pane));
        let started = call(&mut app, &lead, run(dir.path(), "reviewer", "codex", None));
        let grid = screen(&app);
        assert!(grid.text().contains("wants to start"), "{}", grid.text());
        let at = find(&grid, "[Deny]");
        click(&mut app, at);
        let after = screen(&app).text();
        assert!(!after.contains("wants to start"), "{after}");
        assert_eq!(app.view.maximized, Some(super::super::Maximized::Pane));
        drop(started);
    }

    /// The panels painted on the grid, as (bounds, fill, border).
    fn panels(grid: &Grid) -> Vec<(Bounds, Option<Rgb>, Option<Rgb>)> {
        grid.paint
            .iter()
            .filter_map(|p| match p {
                Paint::Panel {
                    bounds,
                    fill,
                    border,
                    ..
                } => Some((*bounds, *fill, *border)),
                _ => None,
            })
            .collect()
    }

    /// The asking card and peek stand over the side pane a column from its sheet's edge on
    /// both sides, where they stood 6 px from it on the left and 15 on the right. On the
    /// asking card only Allow is filled, Deny and Always Allow Here quiet buttons alike.
    /// Peek's header has its parts 8 px apart and nothing cut while there's room, the state
    /// a mark and a word in its colour, and Keep as Tab a quiet button.
    #[test]
    #[cfg(unix)]
    fn cards_over_the_side_pane_stand_alike_on_both_sides() {
        let (dir, mut app, fake) = project();
        let lead = lead(&mut app, &fake);
        says(&mut app, "claude-1", AgentState::Working, "Working");
        app.set_measure(std::rc::Rc::new(cellix_render::FontMeasure::new(17, 37)));
        let started = call(&mut app, &lead, run(dir.path(), "reviewer", "codex", None));
        let pane = app.dock_area().unwrap();
        let unit = |cells: f32| (cells * 64.0).round() as i32;
        // The sheet starts half way into the pane's first column, and ends with its last.
        let (sheet, end) = (unit(f32::from(pane.x) + 0.5), unit(f32::from(pane.right())));
        let grid = screen(&app);
        let theme = &app.view.theme;
        let card = panels(&grid)
            .into_iter()
            .find(|(_, fill, border)| *fill == Some(theme.popup) && border.is_some())
            .map(|(bounds, ..)| bounds)
            .expect("the asking card");
        assert_eq!(
            card.x - sheet,
            end - (card.x + card.w),
            "{card:?} in {pane:?}"
        );
        assert_eq!(card.x - sheet, 64, "a column from the sheet's edge");
        let quiet = theme.quiet_button(theme.popup);
        let fills: Vec<Rgb> = panels(&grid)
            .into_iter()
            .filter(|(b, _, _)| b.y > card.y && b.y < card.y + card.h && b.w < card.w / 2)
            // Not the quote's bar, which is the accent too.
            .filter(|(b, _, _)| b.w >= 128)
            .filter_map(|(_, fill, _)| fill)
            .filter(|fill| *fill == quiet || *fill == theme.button)
            .collect();
        assert_eq!(
            fills,
            [quiet, quiet, theme.button],
            "Deny, Always Allow Here, Allow"
        );
        // Its buttons end 24 px of its ground in from its right, past its line and the blended
        // pixel inside it, as its words' ink starts from its left (`card_button_nudge`): they
        // ended 33 px in where the words start 24 in.
        let allow = panels(&grid)
            .into_iter()
            .filter(|(b, fill, _)| *fill == Some(theme.button) && b.y > card.y && b.w >= 128)
            .map(|(bounds, ..)| bounds)
            .next()
            .expect("Allow");
        let words = grid
            .paint
            .iter()
            .find_map(|p| match p {
                cellix_render::Paint::Text { x, text, .. } if text.contains("wants to start") => {
                    Some(*x)
                }
                _ => None,
            })
            .expect("its title");
        // The title follows the mark, a column and a half after the text's edge.
        let text_edge = words - unit(2.0);
        let room = crate::measures::CARD_INSET + crate::app::CARD_LINE_INK;
        let inset = unit(crate::measures::columns(room, &*app.view.measure).unwrap());
        assert!(
            ((card.x + card.w) - (allow.x + allow.w) - inset).abs() <= 2,
            "{} in at the right, {} at the left",
            (card.x + card.w) - (allow.x + allow.w),
            text_edge - card.x
        );

        app.answer_consent("Allow");
        shows_in(&mut app, "reviewer", "fake agent up");
        says(&mut app, "reviewer", AgentState::Working, "Working");
        assert_eq!(answered(&mut app, &started).code, code::OK);
        app.open_peek("reviewer");
        let grid = screen(&app);
        let theme = &app.view.theme;
        let edge = panels(&grid)
            .into_iter()
            .find(|(_, fill, border)| fill.is_none() && *border == Some(theme.popup_border))
            .map(|(bounds, ..)| bounds)
            .expect("peek's card");
        assert_eq!(
            edge.x - sheet,
            end - (edge.x + edge.w),
            "{edge:?} in {pane:?}"
        );
        // Its header: who started it whole, and what it's doing in the accent.
        let texts: Vec<(i32, String, Rgb)> = grid
            .paint
            .iter()
            .filter_map(|p| match p {
                Paint::Text {
                    x, y, text, color, ..
                } if *y == edge.y => Some((*x, text.clone(), *color)),
                _ => None,
            })
            .collect();
        let said = |words: &str| {
            texts
                .iter()
                .find(|(_, text, _)| text == words)
                .cloned()
                .unwrap_or_else(|| panic!("no {words:?} in {texts:?}"))
        };
        let (_, _, colour) = said("working");
        assert_eq!(colour, theme.accent);
        let (from, ..) = said("· from Claude Code");
        let (name, ..) = said("reviewer");
        assert!(name < from);
        let card_row = |b: &Bounds| b.y >= edge.y && b.y < edge.y + 64;
        let keep = panels(&grid)
            .into_iter()
            .find(|(b, fill, _)| card_row(b) && *fill == Some(quiet))
            .map(|(bounds, ..)| bounds)
            .expect("Keep as Tab, a quiet button");
        assert!(from < keep.x, "who started it stops short of Keep as Tab");
        // Its × as far from the card's right edge as the helper's mark is from its left, to
        // their ink: it stood 46 px in against the mark's 24 (0.11.0's release check, 173).
        let icon = |which: Icon| {
            grid.paint.iter().find_map(|p| match p {
                Paint::Icon { bounds, icon, .. } if *icon == which && card_row(bounds) => {
                    Some(*bounds)
                }
                _ => None,
            })
        };
        let px = |units: i32| units as f32 / 64.0 * 17.0;
        // A square as tall as its bounds on the line of 37 px: Codex's hexagon's ink starts
        // 2.7 of its 24 in, and the ×'s ends 5.6 before its end.
        let side = |b: Bounds| b.h as f32 / 64.0 * 37.0;
        let mark = icon(Icon::AgentCodex).expect("the helper's mark");
        let close = icon(Icon::Close).expect("its ×");
        let left = px(mark.x) + side(mark) * 2.7 / 24.0 - px(edge.x);
        let right = px(edge.x + edge.w) - (px(close.x) + side(close) * (1.0 - 5.6 / 24.0));
        assert!(
            (left - right).abs() <= 2.0,
            "{left} px before the mark, {right} after the ×"
        );
    }

    #[test]
    #[cfg(unix)]
    fn a_wrapper_of_a_known_agent_is_that_agent_once_its_hooks_say_so() {
        let (dir, mut app, fake) = project();
        app.team.always = true;
        let lead = lead(&mut app, &fake);
        // A script that runs Claude Code on another model, as `claude-ds` does: by its name,
        // a command.
        let wrapper = dir.path().join("claude-ds");
        std::fs::copy(&fake, &wrapper).unwrap();
        let wrapper = wrapper.display().to_string();
        let task = Some("Send pong to the lead");
        let started = call(&mut app, &lead, run(dir.path(), "ds", &wrapper, task));
        shows_in(&mut app, "ds", "fake agent up");
        // Its hooks are Claude Code's, and say so.
        app.serve(Request::Agent(AgentEvent {
            session: "s-ds".into(),
            agent: "Claude Code".into(),
            state: AgentState::Idle,
            detail: "Ready".into(),
            folder: String::new(),
            pid: None,
            transcript: String::new(),
            name: "ds".into(),
            prompt: String::new(),
            by: None,
        }));
        let answer = answered(&mut app, &started);
        assert_eq!(answer.out["kind"], "claude", "{answer:?}");
        assert_eq!(answer.out["task_sent"], true, "{answer:?}");
        // So what an agent sends it says who sent it, and it knows whom to answer: untagged,
        // a helper on DeepSeek had no name to send its result back to.
        shows_in(
            &mut app,
            "ds",
            "got: <cellix from=\"claude-1\">Send pong to the lead</cellix>",
        );
        let sent = call(&mut app, &lead, send("ds", "and then stop"));
        assert_eq!(answered(&mut app, &sent).code, code::OK);
        shows_in(
            &mut app,
            "ds",
            "got: <cellix from=\"claude-1\">and then stop</cellix>",
        );
        let listed = call(&mut app, &lead, Call::Ls);
        let list = answered(&mut app, &listed).out;
        let ds = list.as_array().unwrap().iter().find(|a| a["name"] == "ds");
        assert_eq!(ds.expect("listed")["kind"], "claude");
    }

    /// Desktop's agents layout: Desktop paints the workspace's grid with no Workspaces layer
    /// round it, so the workspace draws the list itself, down the left under the header, each
    /// helper a step in under its agent. The person saw four panes and no way to their agents
    /// (to-do #129), and a press on a helper's row opened peek where nothing drew it, so a
    /// helper asking for permission couldn't be answered (#128). Its screen shows over the
    /// panes, what's typed reaches it, and Keep as Tab gives it a pane of its own.
    #[test]
    #[cfg(unix)]
    fn desktop_lists_agents_and_their_helpers_beside_the_panes_and_opens_a_helper() {
        let (dir, mut app, fake) = project();
        app.team.always = true;
        app.view.desktop = true;
        app.view.direct_desktop = true;
        let lead = lead(&mut app, &fake);
        says(&mut app, "claude-1", AgentState::Working, "Working");
        let started = call(&mut app, &lead, run(dir.path(), "codex-1", "codex", None));
        shows_in(&mut app, "codex-1", "fake agent up");
        says(&mut app, "codex-1", AgentState::Idle, "Ready");
        assert_eq!(answered(&mut app, &started).code, code::OK);
        says(&mut app, "codex-1", AgentState::NeedsYou, "Allow Bash?");
        app.run(Command::Layout(2));
        assert!(app.agents_layout() && app.own_rail());
        let grid = screen(&app);
        let rail = app.agents_rail();
        assert!(rail >= 20, "a list beside the panes: {rail}");
        assert!(app.dock_area().unwrap().x >= rail, "the panes beside it");
        // The header counts its helper, in words that agree with the count.
        let header = grid.row_text(0);
        assert!(header.contains("1 session · 1 helper"), "{header}");
        // Its agent, and the helper a step in right under it, in the list.
        let list = |grid: &Grid, y: u16| {
            grid.row_text(y)
                .chars()
                .take(rail.into())
                .collect::<String>()
        };
        let agent = (1..grid.height()).find(|y| list(&grid, *y).contains("Claude Code"));
        let agent = agent.unwrap_or_else(|| panic!("no agent in the list:\n{}", grid.text()));
        let helper = list(&grid, agent + 1);
        assert!(
            helper.contains("codex-1") && helper.contains('└'),
            "{}",
            grid.text()
        );

        // A press on it shows its screen over the panes, and what's typed reaches it.
        let x = helper.find("codex-1").unwrap();
        let x = helper[..x].chars().count() as u16;
        click(&mut app, (x, agent + 1));
        assert_eq!(app.peek.as_deref(), Some("codex-1"));
        let text = screen(&app).text();
        assert!(
            text.contains("fake agent up") && text.contains("[Keep as Tab]"),
            "{text}"
        );
        for c in "yes".chars() {
            app.handle(Event::Key(KeyEvent::plain(Key::Char(c))));
        }
        app.handle(Event::Key(KeyEvent::plain(Key::Enter)));
        shows_in(&mut app, "codex-1", "got: yes");

        // Keep as Tab: a pane of its own, counted as a session.
        let at = find(&screen(&app), "[Keep as Tab]");
        click(&mut app, (at.0 + 1, at.1));
        let index = app.member_index("codex-1").unwrap();
        assert!(app.dock.sessions[index].tabbed);
        assert!(app.peek.is_none());
        let header = screen(&app).row_text(0);
        assert!(
            header.contains("2 sessions") && !header.contains("helper"),
            "{header}"
        );
    }

    /// Desktop's list of more agents than its window has rows for: a press on the bar at the
    /// foot, under the list, opens nothing, and the wheel scrolls the list three rows a notch
    /// as the terminal's does, so the helpers past its foot can be reached. The press took the
    /// first hidden row, and the wheel was swallowed (Codex's review of batch 2, 13).
    #[test]
    #[cfg(unix)]
    fn desktop_scrolls_its_agents_list_and_takes_presses_only_on_its_rows() {
        let (dir, mut app, fake) = project();
        app.team.always = true;
        app.view.desktop = true;
        app.view.direct_desktop = true;
        app.handle(Event::Resize(160, 12));
        let lead = lead(&mut app, &fake);
        says(&mut app, "claude-1", AgentState::Working, "Working");
        let helpers: Vec<String> = (1..=11).map(|n| format!("h{n:02}")).collect();
        for name in &helpers {
            let started = call(&mut app, &lead, run(dir.path(), name, "codex", None));
            shows_in(&mut app, name, "fake agent up");
            says(&mut app, name, AgentState::Idle, "Ready");
            assert_eq!(answered(&mut app, &started).code, code::OK);
        }
        app.run(Command::Layout(2));
        assert!(app.own_rail());
        let x = 6;
        let foot = app.size().1 - 1;
        // The list's rows end over the bar at the foot, and the last helper isn't among them.
        let grid = screen(&app);
        let listed = |grid: &Grid, name: &str| {
            (1..foot).any(|y| {
                grid.row_text(y)
                    .chars()
                    .take(20)
                    .collect::<String>()
                    .contains(name)
            })
        };
        assert!(!listed(&grid, "h11"), "{}", grid.text());
        // A press on the bar under the list opens nothing.
        click(&mut app, (x, foot));
        assert!(app.peek.is_none(), "{:?} opened from the foot", app.peek);
        // The branch on that bar, under the list's columns, takes its press: Switch Branch
        // opens (Codex's review of batch 3, 9: the list took every press in its columns).
        app.branch = Some("main".into());
        let (at, _) = app.status_branch().unwrap();
        assert!(
            at + 1 < app.agents_rail(),
            "the branch at {at} isn't under the list"
        );
        click(&mut app, (at + 1, foot));
        assert!(
            matches!(app.view.overlay, Overlay::Palette(_)),
            "the branch didn't open Switch Branch: {}",
            screen(&app).text()
        );
        app.view.overlay = Overlay::None;
        // The wheel brings the last helper up, and a press on it opens it.
        for _ in 0..2 {
            app.handle(Event::Mouse(MouseEvent {
                kind: MouseKind::ScrollDown,
                x,
                y: 3,
                fine_x: f32::from(x),
                fine_y: 3.5,
                mods: Mods::default(),
            }));
        }
        let grid = screen(&app);
        assert!(listed(&grid, "h11"), "{}", grid.text());
        let y = (1..foot)
            .find(|y| grid.row_text(*y).contains("h11"))
            .unwrap();
        click(&mut app, (x, y));
        assert_eq!(app.peek.as_deref(), Some("h11"));
    }

    #[test]
    #[cfg(unix)]
    fn a_helper_has_no_tab_and_peek_shows_it_live_over_the_pane() {
        let (dir, mut app, fake) = project();
        app.team.always = true;
        let lead = lead(&mut app, &fake);
        says(&mut app, "claude-1", AgentState::Working, "Working");
        let started = call(&mut app, &lead, run(dir.path(), "reviewer", "codex", None));
        shows_in(&mut app, "reviewer", "fake agent up");
        says(&mut app, "reviewer", AgentState::Working, "Working");
        assert_eq!(answered(&mut app, &started).code, code::OK);

        // It has no tab of its own: the pane's row has the lead's and the list's.
        app.run(Command::ListAgents);
        let grid = screen(&app);
        let pane = app.dock_area().unwrap();
        let tabs = &grid.row_text(pane.y);
        assert!(
            tabs.contains("Claude Code") && !tabs.contains("Codex"),
            "{tabs}"
        );

        // A press on its row opens it over the pane: who it is, what it's doing, who started
        // it, Keep as Tab and ×, and its terminal, live.
        let row = row_after(&grid, "WORKING", "reviewer");
        let x = grid.row_text(row).find("reviewer").unwrap() as u16;
        click(&mut app, (x, row));
        let text = screen(&app).text();
        assert!(text.contains("· from Claude Code"), "{text}");
        assert!(text.contains("[Keep as Tab]"), "{text}");
        assert!(text.contains("working"), "{text}");
        assert!(text.contains("fake agent up"), "{text}");
        // The keyboard is its while it's open.
        for c in "hello".chars() {
            app.handle(Event::Key(KeyEvent::plain(Key::Char(c))));
        }
        app.handle(Event::Key(KeyEvent::plain(Key::Enter)));
        shows_in(&mut app, "reviewer", "got: hello");
        let deadline = Instant::now() + BACKGROUND;
        while !screen(&app).text().contains("got: hello") {
            assert!(Instant::now() < deadline, "{}", screen(&app).text());
            app.poll();
            std::thread::sleep(Duration::from_millis(10));
        }

        // A press outside it closes it, and nothing else happens.
        click(&mut app, (2, 20));
        assert!(app.peek.is_none());
        assert!(!screen(&app).text().contains("Keep as Tab"));

        // It opened over its agent's tab, which stays in front. Kept as a tab from there, it
        // has one, in front.
        assert_eq!(app.dock.active, Some(0));
        app.run(Command::ListAgents);
        let grid = screen(&app);
        let row = row_after(&grid, "WORKING", "reviewer");
        click(&mut app, (x, row));
        assert!(app.peek.is_some());
        let at = find(&screen(&app), "[Keep as Tab]");
        click(&mut app, at);
        assert!(app.peek.is_none());
        let index = app.member_index("reviewer").unwrap();
        assert!(app.dock.sessions[index].tabbed);
        assert_eq!(app.dock.active, Some(index));
        let grid = screen(&app);
        assert!(grid.row_text(pane.y).contains("Codex"), "{}", grid.text());
    }

    #[test]
    #[cfg(unix)]
    fn a_ctrl_click_on_an_agents_name_in_a_terminal_looks_at_it() {
        let (dir, mut app, fake) = project();
        app.team.always = true;
        let lead = lead(&mut app, &fake);
        let started = call(&mut app, &lead, run(dir.path(), "reviewer", "codex", None));
        shows_in(&mut app, "reviewer", "fake agent up");
        says(&mut app, "reviewer", AgentState::Idle, "Ready");
        assert_eq!(answered(&mut app, &started).code, code::OK);

        // The helper tells the lead something, which comes with its name.
        let reviewer = Caller {
            name: Some("reviewer".into()),
            held: None,
            agent: true,
        };
        let told = call(&mut app, &reviewer, send("claude-1", "see alpha.txt"));
        assert_eq!(answered(&mut app, &told).code, code::OK);
        let tag = "from=\"reviewer\">";
        shows_in(&mut app, "claude-1", tag);
        let deadline = Instant::now() + BACKGROUND;
        while !screen(&app).text().contains(tag) {
            assert!(Instant::now() < deadline, "{}", screen(&app).text());
            app.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(app.dock.active, Some(0));
        let ctrl_click = |app: &mut App, (x, y): (u16, u16)| {
            let mods = Mods {
                ctrl: true,
                ..Mods::default()
            };
            for kind in [MouseKind::Left, MouseKind::Up] {
                app.handle(Event::Mouse(MouseEvent {
                    kind,
                    x,
                    y,
                    fine_x: f32::from(x) + 0.5,
                    fine_y: f32::from(y) + 0.5,
                    mods,
                }));
            }
        };

        // A plain press on its name does what a press in a terminal does, and no more.
        let (x, y) = find(&screen(&app), tag);
        let name = (x + 7, y);
        click(&mut app, name);
        assert!(app.peek.is_none());

        // Ctrl+click on its name opens it in peek, over the lead's tab.
        ctrl_click(&mut app, name);
        assert_eq!(app.peek.as_deref(), Some("reviewer"));
        let text = screen(&app).text();
        assert!(text.contains("· from Claude Code"), "{text}");
        assert_eq!(app.dock.active, Some(0));
        click(&mut app, (2, 20));
        assert!(app.peek.is_none());

        // Other words are as they were: a file's name still opens the file.
        let (x, y) = find(&screen(&app), "alpha.txt<");
        ctrl_click(&mut app, (x + 1, y));
        assert!(app.peek.is_none());
        let opened = app
            .editor_mut()
            .and_then(|e| e.buffer.path().map(Path::to_path_buf));
        assert!(opened.is_some_and(|p| p.ends_with("alpha.txt")));
    }

    /// Polls for `time`, and says `name` never showed `unwanted`.
    fn never_shows(app: &mut App, name: &str, unwanted: &str, time: Duration) {
        let until = Instant::now() + time;
        while Instant::now() < until {
            app.poll();
            let text = lines_of(app, name);
            assert!(!text.contains(unwanted), "{unwanted:?} in {name}:\n{text}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    #[cfg(unix)]
    fn a_parent_hears_of_its_children_waits_for_them_and_takes_them_with_it() {
        let (dir, mut app, fake) = project();
        app.team.always = true;
        let lead = lead(&mut app, &fake);
        let start = |app: &mut App, name: &str, outlive_parent: bool| {
            let child = Call::Run {
                name: Some(name.into()),
                cwd: dir.path().display().to_string(),
                program: vec!["codex".into()],
                task: None,
                task_arg: false,
                outlive_parent,
                env: Vec::new(),
            };
            let started = call(app, &lead, child);
            shows_in(app, name, "fake agent up");
            says(app, name, AgentState::Idle, "Ready");
            assert_eq!(answered(app, &started).code, code::OK);
        };
        start(&mut app, "one", false);
        start(&mut app, "two", false);
        start(&mut app, "kept", true);

        // A wait on its children: the next to stop, then all of them.
        for name in ["one", "two", "kept"] {
            says(&mut app, name, AgentState::Working, "Working");
        }
        let children = |which| Call::Wait {
            name: None,
            children: Some(which),
            timeout: 30,
        };
        let any = call(&mut app, &lead, children(Children::Any));
        unanswered(&mut app, &any, Duration::from_millis(300));
        says(&mut app, "one", AgentState::Idle, "Finished");
        let news = answered(&mut app, &any);
        let list = news.out["children"].as_array().unwrap().clone();
        let one = list.iter().find(|c| c["name"] == "one").expect("one");
        assert_eq!(one["state"], "done", "{news:?}");
        let all = call(&mut app, &lead, children(Children::All));
        unanswered(&mut app, &all, Duration::from_millis(300));
        // Nothing is typed into a parent about a child it's waiting on: the wait tells it.
        says(&mut app, "two", AgentState::NeedsYou, "Allow Bash?");
        says(&mut app, "kept", AgentState::Idle, "Finished");
        let over = answered(&mut app, &all);
        assert_eq!(over.out["reason"], "children", "{over:?}");
        never_shows(
            &mut app,
            "claude-1",
            "needs you",
            Duration::from_millis(500),
        );

        // Not waiting, it's told as a note when a child needs the person.
        says(&mut app, "two", AgentState::Working, "Working");
        says(&mut app, "two", AgentState::NeedsYou, "Allow Bash?");
        let note = "got: <cellix>two needs you (permission). See: cellix agent read two</cellix>";
        shows_in(&mut app, "claude-1", note);

        // While the parent asks the person something itself, no note goes in, and once it's
        // back at work the note it missed does.
        says(&mut app, "claude-1", AgentState::NeedsYou, "Allow Edit?");
        says(&mut app, "one", AgentState::Idle, "Stopped: rate limit");
        never_shows(
            &mut app,
            "claude-1",
            "one stopped",
            Duration::from_millis(500),
        );
        says(&mut app, "claude-1", AgentState::Working, "Working");
        let failed = "got: <cellix>one stopped on an error (rate limit). See: cellix agent read one</cellix>";
        shows_in(&mut app, "claude-1", failed);

        // Children end with their parent, but one started to outlive it, which is its own now.
        let stop = Call::Stop {
            name: "claude-1".into(),
        };
        let stopping = call(&mut app, &Caller::default(), stop);
        assert_eq!(answered(&mut app, &stopping).code, code::OK);
        let running = |app: &App, name: &str| {
            let index = app.member_index(name);
            index.is_some_and(|i| app.doing(i) != Doing::Exited)
        };
        let deadline = Instant::now() + BACKGROUND;
        while running(&app, "one") || running(&app, "two") {
            assert!(Instant::now() < deadline, "the children went on");
            app.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(running(&app, "kept"));
        let index = app.member_index("kept").unwrap();
        let member = app.dock.sessions[index].member.as_ref().unwrap();
        assert_eq!(member.parent, None, "on its own now");
    }
}
