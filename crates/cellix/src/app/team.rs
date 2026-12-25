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

    /// Each agent's role as its host keeps it, read again about once a second: the folder's
    /// broker serves every agent's `cellix agent role` and keeps the link only there, so a
    /// Manage harness page open all the while said nobody was the role, and Give didn't offer
    /// it (#198). True when one changed.
    pub(super) fn reread_roles(&mut self) -> bool {
        const EVERY: std::time::Duration = std::time::Duration::from_secs(1);
        if self.roles_read.is_some_and(|at| at.elapsed() < EVERY) {
            return false;
        }
        self.roles_read = Some(Instant::now());
        // A lead's colour is given here, in what the person looks at, never by the broker.
        crate::team_core::reread_roles(&mut self.dock.sessions)
            | crate::team_core::colour_leads(&mut self.dock.sessions)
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
        for (name, key) in std::mem::take(&mut self.dock.ended_after_close) {
            self.team.ended_after_close(&name, key.as_deref());
        }
        self.team_effects();
        changed
    }

    /// The person's answer to the card in front: to the folder's broker, where it asked.
    pub(super) fn answer_consent(&mut self, choice: &str) {
        // A broker of before 0.39.2 answers the first card for the name, which may not be this
        // one: nothing is guessed (0.39.2).
        if self.team.remote && self.team.asking.front().is_some_and(|p| p.card == 0) {
            self.say(OLD_BROKER);
            return;
        }
        if self.team.remote {
            // The card stays until the broker says it took the answer (`Note::Unasked`): one
            // it refused, as already answered elsewhere, takes no card away that it still asks
            // (codex-106's recheck of 0.39.2).
            if let Some(key) = self.team.front_card() {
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
        #[cfg(test)]
        TOLD_BROKER.with(|told| told.borrow_mut().push(word.clone()));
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

    /// Keeps which tab a wish to start another came from: its agent's, by the name others reach
    /// it by, which no two here share. One without such a name has none that's known.
    fn asked_from(&mut self, key: &str, caller: Option<&str>) {
        let tab = (caller.and_then(|name| self.member_index(name)))
            .map(|index| self.dock.sessions[index].tab_key());
        self.inbox.remember_tab(key, tab);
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
                    occurrence: 0,
                    kind: Waits::Permission,
                    key: key.clone(),
                    title,
                    detail,
                    since: Instant::now(),
                    target: WaitTarget::Session(session),
                });
                self.asked_from(&key, caller.as_deref());
                self.team
                    .show_card(&mut self.dock.sessions, &key, start, caller);
            }
            Note::Unasked { key } => {
                self.inbox.drop_key(&key);
                self.team.drop_card(&mut self.dock.sessions, &key);
            }
            Note::Joined { socket } => self.join_member(&socket),
            Note::Always { on } => {
                if self.team.always != on {
                    self.team.always = on;
                    let _ = self.keep_state_said();
                }
            }
        }
    }

    /// Shows a session the folder's broker started, as a tab of its own or, for a helper,
    /// under its agent in the Agents list, without taking the keyboard or the pane.
    fn join_member(&mut self, socket: &Path) {
        // Its connection is the broker's to make, or a thread's, never this loop's. Only in this
        // workspace's own hold folder: the socket's own folder could be another's
        // (972979ce review, 5).
        #[cfg(unix)]
        if socket.parent() == Some(&crate::hold::folder_of(self.workspace.root())) {
            let name = crate::hold::job_beside(socket).map(|job| job.name);
            let found = [(name.unwrap_or_default(), socket.to_path_buf())];
            self.ledger.enter(&found, false);
            self.join_answered();
        }
        #[cfg(not(unix))]
        let _ = socket;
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
                        caller,
                        ..
                    } => {
                        self.inbox.note(Waiting {
                            kind: Waits::Permission,
                            key: key.clone(),
                            title,
                            detail,
                            since: Instant::now(),
                            target: WaitTarget::Session(session),
                            occurrence: 0,
                        });
                        self.asked_from(&key, caller.as_deref());
                    }
                    Effect::Answered(key) => self.inbox.drop_key(&key),
                    Effect::KeepAlways => {
                        let _ = self.keep_state_said();
                    }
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
            role: start.role.clone(),
            parent_key: (start.parent.as_deref())
                .and_then(|parent| crate::team_core::member_index(&self.dock.sessions, parent))
                .map(|index| self.dock.sessions[index].tab_key()),
            formerly: Vec::new(),
            under: None,
            lead: Default::default(),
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
        let sessions = &self.dock.sessions;
        let own = sessions.iter().position(|s| std::ptr::eq(s, session));
        // Where the person put it, while that one runs: shown so, and only shown (#250).
        let index = crate::team_core::shown_under(sessions, own?)?;
        Self::row_key(&sessions[index])
    }

    /// Rows for helpers that haven't said anything through hooks yet, or never will, as a
    /// command doesn't, and for agents with helpers that haven't: they stand where they
    /// belong all the same, doing what Cellix knows.
    pub(super) fn helper_rows(&self) -> Vec<crate::agents::Row> {
        use crate::agents::Row;
        let sessions = &self.dock.sessions;
        let has_helpers = |s: &Session| {
            let mut children = (0..sessions.len())
                .filter_map(|i| crate::team_core::shown_under(sessions, i).map(|p| &sessions[p]));
            children.any(|p| std::ptr::eq(p, s))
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
            // One kept as the agent that started it can't be reached stands on its own, to say
            // so; one sent to the background has its row here too, as what brings it back.
            let placed = self.parent_row(s).is_some()
                || has_helpers(s)
                || s.parent_unreached
                || (!s.tabbed && s.member.is_some());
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
                let (name, title) =
                    name_and_title(session.called(), (&session.label(), session.titled()));
                Some(Row {
                    icon: session.icon(),
                    name,
                    urgency,
                    since: None,
                    detail: (session.unreached_line())
                        .unwrap_or_else(|| doing.detail().to_string()),
                    session: Self::row_key(session)?,
                    parent: self.parent_row(session),
                    usage: session.usage.clone(),
                    warn: session.parent_unreached,
                    title,
                    family: Default::default(),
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

    pub(super) fn draw_consent(&self, grid: &mut Grid, record: crate::rows_shown::Record) {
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
        let bold = Font {
            bold: true,
            ..Font::default()
        };
        // Cut, where it must be, with "…" on cells and pixels alike (`card_title`).
        let asked = format!("{} wants to start {}", start.by, start.what());
        let measure = &*self.view.measure;
        let title = card_title(&asked, right.saturating_sub(area.x + 4), measure, bold);
        let mut cell = grid.label(area.x + 4, area.y + 1, &title.line, strong, right);
        let mut x = f32::from(area.x + 4) + measure.width(&title.line, bold);
        // The count of its further lines, quietly: apart from the words it asks, so a command
        // whose own words end the same way doesn't read as counted.
        let line_end = cell;
        if !title.mark.is_empty() {
            cell = grid.label_at(x, cell, area.y + 1, &title.mark, dim, right, 100);
            x += measure.width(&title.mark, Font::default());
        }
        // Which agent asked, by its tab's name, quietly after the sentence, where there's room
        // for some of it: cut short at a letter with "…", never mid-letter, on either tier.
        if start.tab.is_some() {
            let room = (f32::from(right) - x).min(f32::from(right.saturating_sub(cell)));
            let width =
                |words: &str| (measure.width(words, Font::default())).max(grid_cells(words));
            let which = start.which();
            let tail = crate::agent_task::fit(&which, room, width);
            if tail.chars().count() > " · …".chars().count() + 2 {
                grid.label_at(x, cell, area.y + 1, &tail, dim, right, 100);
            }
        }
        // Whether all it asks stands in the grid, whole or marked where it's cut, read back
        // from its cells once all of its row is drawn: a card that doesn't grants nothing
        // (claude-1's rule for 0.39.2).
        let mut words_whole = title.whole
            && stands_in(grid, (area.x + 4, area.y + 1), &title.line)
            && stands_in(grid, (line_end, area.y + 1), &title.mark);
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
                let line = card_words(
                    line,
                    right.saturating_sub(area.x + 4),
                    measure,
                    Font::default(),
                );
                grid.label(area.x + 4, y, &line, base, right);
                words_whole &= stands_in(grid, (area.x + 4, y), &line);
            } else {
                let line = card_words(
                    line,
                    right.saturating_sub(area.x + 2),
                    measure,
                    Font::default(),
                );
                grid.label(area.x + 2, y, &line, dim, right);
                words_whole &= stands_in(grid, (area.x + 2, y), &line);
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
        // Which question it asks, and its buttons as drawn: a press answers that question
        // with the button the window showed, or nothing (0.39.2).
        if let (Some(card), Some(record)) = (self.front_card_number(), record) {
            let shown = (self.consent_buttons(area).into_iter().enumerate())
                .map(|(i, (cells, x))| (i, x, cells))
                .collect();
            (self.view.consent_shown.borrow_mut()).drew(
                record,
                grid,
                (area, &card, words_whole),
                (y, nudge, shown),
                None,
            );
        }
    }

    /// The consent card's number in front, as the card shows it.
    fn front_card_number(&self) -> Option<String> {
        self.team.asking.front().map(|p| p.card.to_string())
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
        // Whether a button stands there now: only to say why nothing was done.
        let on_one = self.consent_buttons(area).into_iter().any(|(cells, x)| {
            let width = cells.chars().count() as u16;
            on_large_button((x, y), width, (fine_x - nudge, fine_y))
        });
        // The button the window showed under the pointer, on the card it showed, or nothing:
        // one that came to the front just before takes no answer meant for another, nor one
        // before it can have been read, and a resize moves no press onto another button
        // (codex-106's recheck of 0.39.2).
        let now = self.front_card_number().unwrap_or_default();
        let look = (self.clock.now(), self.dialog_arm);
        // Allow and Always Allow Here grant: only on a card shown whole (claude-1's rule).
        let grants = |index: usize| CONSENT_BUTTONS[index] != "Deny";
        let pressed = self.view.consent_shown.borrow_mut().pressed(
            &self.view.draws.borrow(),
            (mouse.y, (fine_x, fine_y)),
            &now,
            look,
            grants,
        );
        match pressed {
            CardPress::Act(index) => self.answer_consent(CONSENT_BUTTONS[index]),
            CardPress::Changed(shown) if shown || on_one => self.say(CARD_CHANGED),
            CardPress::Moved => self.say(super::MOVED),
            CardPress::JustMoved => self.say(CARD_JUST_CAME),
            CardPress::Hidden => self.say(CARD_HIDDEN),
            // The consent card keeps no reading: nothing on it waits to be read.
            CardPress::Changed(_)
            | CardPress::Missed
            | CardPress::Unread { .. }
            | CardPress::Ready => {}
        }
        true
    }
}

#[cfg(test)]
thread_local! {
    /// What this thread's apps told their brokers, for a test to read what an answer sent.
    pub(super) static TOLD_BROKER: std::cell::RefCell<Vec<cellix_agent::route::Word>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// What a press on Allow drawn dimmed says, its rows all read since.
pub(super) const CARD_READY: &str = "Nothing was done: Allow wasn't lit yet. Press it again";

/// What the person is told when they answer a card a broker of before 0.39.2 asked.
pub(super) const OLD_BROKER: &str = "Nothing was done: an older Cellix runs this folder and can't tell this question from another for the same name. Restart it to answer";

/// What the person is told when a card's button is pressed on another question than the one
/// the window showed.
pub(super) const CARD_CHANGED: &str =
    "Nothing was done: the question changed just before the press";

/// What the person is told when a card's button is pressed on a question that came up too
/// lately to have been read.
pub(crate) const CARD_JUST_CAME: &str =
    "Nothing was done: that question just came up. Press again once you've read it";

/// What the person is told when they press a button that grants something on a card the
/// window didn't show whole: cut short at its edge, or under something else.
pub(crate) const CARD_HIDDEN: &str = "Nothing was done: this question wasn't all in view. Make the window larger, or answer what covers it, then press again";

/// A card that asks the person something, as their window showed it: each line it took,
/// which question it asked, whether the whole card stood on the frame, and its buttons as
/// drawn. A press answers that question with the button the window showed under the
/// pointer, or nothing: never one worked out from the layout since. One that grants anything
/// acts only where the whole card stood on the frame, in the grid, uncovered and its buttons
/// whole; Deny where its own label stood whole (claude-1's rule for 0.39.2).
#[derive(Debug)]
pub(super) struct CardShown<B = usize> {
    rows: crate::rows_shown::RowsShown<CardSeen<B>>,
    /// The draw going on, by its number, and the cards it has drawn so far: several may be
    /// drawn in one.
    drawing: (u64, Vec<CardDrawn<B>>),
    /// The rows of what a card asks that have stood in view, whole, on a frame shown long
    /// enough to be read, by what it asks at its width (`Reading::key`): the latest few.
    read: Vec<(String, std::collections::BTreeSet<usize>)>,
}

/// How many cards' reading is remembered: one per agent tab asking, and some.
const READ_KEPT: usize = 8;

/// The rows of what a card asks that a draw had in view, whole, of how many (#185): a card
/// whose request is longer than it shows grants nothing until each row has stood in view on a
/// frame shown long enough to be read. A change to the request or to the card's width, which
/// lays its rows out again, is another `key`, and starts the reading over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Reading {
    pub(super) key: String,
    pub(super) rows: Vec<usize>,
    pub(super) total: usize,
    /// Allow and Always Allow were drawn lit: every row read before this draw.
    pub(super) lit: bool,
}

/// A card as one draw showed it, on each of its lines.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct CardSeen<B> {
    what: String,
    /// The whole card stood on the frame: all it asks read back from its cells, whole or
    /// marked where cut, every cell of it in the grid, nothing over it, and every button inside
    /// it. Words the card itself cuts short with "…", as a long command's,
    /// are as it always shows them.
    whole: bool,
    /// Its buttons' row, how far right of their cells they were painted, and each button as
    /// (which, column, width, whether its own cells stood whole on the frame).
    buttons: ButtonsSeen<B>,
    /// The rows of a long request it had in view, where it reads one out in rows.
    reading: Option<Reading>,
}

/// A card's buttons' row, how far right of their cells they were painted, and each button as
/// (which, column, width, whether its own cells stood whole on the frame).
type ButtonsSeen<B> = (u16, f32, Vec<(B, u16, u16, bool)>);

/// A card as drawn, before the draw is done: what was over it is known only then.
#[derive(Debug)]
struct CardDrawn<B> {
    area: Rect,
    what: String,
    /// Its buttons' row, how far right of their cells they were painted, and each button as
    /// (which, column, width).
    buttons: (u16, f32, Vec<(B, u16, u16)>),
    /// All it asks stood in the grid as it drew it, whole or marked where cut.
    words_whole: bool,
    reading: Option<Reading>,
    /// Its cells as it drew them, row by row; None for one off the grid.
    cells: Vec<Option<cellix_render::Cell>>,
    /// Where the grid's paint stood once it was drawn (`Grid::mark_paint`): what's painted
    /// after, a dragged tab or a tip on pixels, covers it without changing a cell of it.
    mark: usize,
}

impl<B> Default for CardShown<B> {
    fn default() -> Self {
        Self {
            rows: crate::rows_shown::RowsShown::default(),
            drawing: (0, Vec::new()),
            read: Vec::new(),
        }
    }
}

/// How a press on a card goes.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum CardPress<B> {
    /// The window showed this question, and this button under the pointer, long enough.
    Act(B),
    /// It showed another question there, or none: whether it showed a button under the
    /// pointer.
    Changed(bool),
    /// It showed this question and a button there, too briefly to have been read.
    JustMoved,
    /// The screen may have had another button there by then, or the card elsewhere: a frame
    /// painted since the one a press goes by isn't acknowledged yet.
    Moved,
    /// It showed this question, and no button under the pointer.
    Missed,
    /// It showed this button, but not all of what it answers: cut short by the window's edge,
    /// or under something else.
    Hidden,
    /// It showed this button, whole, on a request some rows of which never stood in view long
    /// enough to be read: the first of them, and how many (#185).
    Unread { first: usize, left: usize },
    /// It showed this button dimmed, its rows unread then, though all are read by now: it
    /// answers only a press on a frame that drew it lit (claude-1, codex-106 on #185, 4).
    Ready,
}

impl<B: Copy + PartialEq> CardShown<B> {
    /// The draw going on shows the card at `area`, asking `what`, drawn in `grid` already,
    /// with `buttons` along its row `y`, painted `nudge` right of their cells, each as (which,
    /// column, its cells).
    pub(super) fn drew(
        &mut self,
        record: &crate::rows_shown::Recording,
        grid: &mut Grid,
        (area, what, words_whole): (Rect, &str, bool),
        (y, nudge, buttons): (u16, f32, Vec<(B, u16, String)>),
        reading: Option<Reading>,
    ) {
        let number = record.draws().number();
        if self.drawing.0 != number {
            self.drawing = (number, Vec::new());
        }
        let (width, height) = (grid.width(), grid.height());
        let mut cells = Vec::new();
        for row in area.y..area.bottom() {
            for column in area.x..area.right() {
                let on = column < width && row < height;
                cells.push(on.then(|| grid.cell(column, row).clone()));
            }
        }
        let buttons = (buttons.into_iter())
            .map(|(b, x, label)| (b, x, label.chars().count() as u16))
            .collect();
        self.drawing.1.push(CardDrawn {
            area,
            what: what.to_string(),
            buttons: (y, nudge, buttons),
            words_whole,
            reading,
            cells,
            mark: grid.mark_paint(),
        });
        // Recorded once the draw is done (`check`), when what was drawn over it is known: a
        // record of it now, not yet whole, would start its time again in a window that shows
        // each draw as it's made.
    }

    /// The draw going on is done, as `grid` shows it: each card it drew stands whole where
    /// nothing drew over it since, and each button where its own cells do.
    pub(super) fn check(&mut self, record: &crate::rows_shown::Recording, grid: &Grid) {
        if self.drawing.0 == record.draws().number() {
            self.record(record, grid);
        }
    }

    fn record(&mut self, record: &crate::rows_shown::Recording, grid: &Grid) {
        let mut lines = Vec::new();
        for card in &self.drawing.1 {
            let area = card.area;
            let at = |column: u16, row: u16| {
                let index =
                    usize::from(row - area.y) * usize::from(area.w) + usize::from(column - area.x);
                card.cells.get(index).cloned().flatten()
            };
            // Whether the cell at (column, row) of the card stands as it was drawn.
            let stands = |column: u16, row: u16| {
                let inside = column >= area.x
                    && column < area.right()
                    && row >= area.y
                    && row < area.bottom();
                inside
                    .then(|| at(column, row))
                    .flatten()
                    .is_some_and(|drawn| {
                        column < grid.width()
                            && row < grid.height()
                            && *grid.cell(column, row) == drawn
                    })
            };
            // Whether anything painted after the card inks the box from (left, top) to (right,
            // bottom), in cells, shrunk by a unit: paint over it covers it, though no cell of it
            // changed; a line along its edge, or a sheet's border round it, doesn't
            // (`Paint::inks_in`).
            let later = grid.paint_since(card.mark);
            let painted_over = |(left, top): (f32, f32), (right, bottom): (f32, f32)| {
                let (left, right) = (cellix_render::units(left), cellix_render::units(right));
                let (top, bottom) = (cellix_render::units(top), cellix_render::units(bottom));
                let inside = (left + 1, top + 1, right - 1, bottom - 1);
                later.iter().any(|paint| paint.inks_in(inside))
            };
            let (y, nudge, drawn) = &card.buttons;
            let buttons: Vec<(B, u16, u16, bool)> = (drawn.iter())
                .map(|(b, x, w)| {
                    let whole = (*x..x + w).all(|column| stands(column, *y));
                    let from = (f32::from(*x) + nudge, f32::from(*y));
                    let to = (f32::from(x + w) + nudge, f32::from(*y) + 1.0);
                    (*b, *x, *w, whole && *w > 0 && !painted_over(from, to))
                })
                .collect();
            let every_cell = (area.y..area.bottom())
                .all(|row| (area.x..area.right()).all(|column| stands(column, row)));
            let covered = painted_over(
                (f32::from(area.x), f32::from(area.y)),
                (f32::from(area.right()), f32::from(area.bottom())),
            );
            let whole = card.words_whole
                && every_cell
                && !covered
                && !buttons.is_empty()
                && buttons.iter().all(|(_, _, _, whole)| *whole);
            let seen = CardSeen {
                what: card.what.clone(),
                whole,
                buttons: (*y, *nudge, buttons),
                reading: card.reading.clone(),
            };
            let rows = area.bottom().min(grid.height());
            for row in area.y..rows {
                lines.push((row, seen.clone()));
            }
        }
        self.rows.note(record, lines);
    }

    /// Forgets what the window was shown: drawn at another size, it stands elsewhere now, so
    /// a press waits for a frame shown at the new one.
    pub(super) fn forget(&mut self) {
        // What was read stays read: a width that changes lays the rows out again, which is
        // another key, and a height alone changes nothing that was shown.
        let read = std::mem::take(&mut self.read);
        *self = Self::default();
        self.read = read;
    }

    /// Takes as read the rows of each card the window shows that stood, whole, long enough by
    /// `now` to have been read (#185).
    pub(super) fn commit(
        &mut self,
        draws: &crate::rows_shown::Draws,
        (now, arm): (Instant, std::time::Duration),
        drawing: u64,
    ) {
        let stood: Vec<Reading> = (self.rows.rows_before(draws, drawing).into_iter())
            .filter(|(_, seen, since)| seen.whole && crate::rows_shown::stood(*since, now, arm))
            .filter_map(|(_, seen, _)| seen.reading.clone())
            .collect();
        for reading in stood {
            let at = self.read.iter().position(|(key, _)| *key == reading.key);
            let mut rows = at.map_or_else(Default::default, |at| self.read.remove(at).1);
            rows.extend(reading.rows);
            self.read.push((reading.key, rows));
            if self.read.len() > READ_KEPT {
                self.read.remove(0);
            }
        }
    }

    /// Whether a row of a card the window shows has stood long enough by `now` to be read and
    /// isn't counted yet: the tick draws again then, so the count and Allow catch up without a
    /// key or a move (the tour's long card said "15 rows unread" with eight in view).
    pub(super) fn reads_waiting(
        &mut self,
        draws: &crate::rows_shown::Draws,
        (now, arm): (Instant, std::time::Duration),
    ) -> bool {
        let stood: Vec<Reading> = (self.rows.rows(draws).into_iter())
            .filter(|(_, seen, since)| seen.whole && crate::rows_shown::stood(*since, now, arm))
            .filter_map(|(_, seen, _)| seen.reading.clone())
            .collect();
        stood.iter().any(|reading| {
            let unread = self.unread(&reading.key, reading.total);
            reading.rows.iter().any(|row| unread.contains(row))
        })
    }

    /// The rows of the request `key`, of `total`, not yet read.
    pub(super) fn unread(&self, key: &str, total: usize) -> Vec<usize> {
        let read = self
            .read
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, rows)| rows);
        (0..total)
            .filter(|row| read.is_none_or(|read| !read.contains(row)))
            .collect()
    }

    /// How a press on row `y`, at `fine` on the window, on a card asking `asks` now goes, by
    /// the frame the window showed: the button it had there, hit where it was painted, on
    /// that question, for `arm` by `now`. A button that `grants` acts only where the whole
    /// card stood on that frame and on each painted since, and any only where its own cells
    /// stood whole.
    pub(super) fn pressed(
        &mut self,
        draws: &crate::rows_shown::Draws,
        (y, fine): (u16, (f32, f32)),
        asks: &str,
        (now, arm): (Instant, std::time::Duration),
        grants: impl Fn(B) -> bool,
    ) -> CardPress<B> {
        let Some((seen, since)) = self.rows.at(draws, y).map(|(s, t)| (s.clone(), t)) else {
            return CardPress::Changed(false);
        };
        let earlier: Vec<(CardSeen<B>, Instant)> = (self.rows.before(draws, y).into_iter())
            .map(|(was, at)| (was.clone(), at))
            .collect();
        let (row, nudge, buttons) = &seen.buttons;
        let hit = (buttons.iter())
            .find(|(_, x, w, _)| on_large_button((*x, *row), *w, (fine.0 - *nudge, fine.1)));
        if seen.what != asks {
            return CardPress::Changed(hit.is_some());
        }
        let under = |seen: &CardSeen<B>| {
            let (row, nudge, buttons) = &seen.buttons;
            (buttons.iter())
                .find(|(_, x, w, _)| on_large_button((*x, *row), *w, (fine.0 - *nudge, fine.1)))
                .map(|(button, .., whole)| (seen.what.clone(), *button, *whole))
        };
        let was = under(&seen);
        let moved = (self.rows.painted(draws).into_iter()).any(|rows| {
            let row = rows.and_then(|rows| rows.iter().find(|(at, ..)| *at == y));
            row.and_then(|(_, seen, _)| under(seen)) != was
        });
        if moved {
            return CardPress::Moved;
        }
        let Some((button, _, _, whole)) = hit else {
            return CardPress::Missed;
        };
        // Any frame painted since may be the one the person pressed on: a grant needs the whole
        // card in each, and its button as lit (codex-review on ada17e45f, 3).
        let lit = |seen: &CardSeen<B>| seen.reading.as_ref().is_none_or(|r| r.lit);
        let hidden_since = || {
            (self.rows.painted(draws).into_iter().flatten())
                .filter_map(|rows| rows.iter().find(|(at, ..)| *at == y))
                .any(|(_, now, _)| !now.whole || lit(&seen) && !lit(now))
        };
        if !whole || grants(*button) && (!seen.whole || hidden_since()) {
            return CardPress::Hidden;
        }
        let this = *hit.expect("hit");
        let button = this.0;
        // A button keeps the time it has stood where the question, its place and its answer
        // stayed the same while another part of its row changed: lighting Allow restarts
        // Allow's time alone, and Deny pressed on that frame answers (claude-1, for 0.39.2's
        // promise). A button that grants counts only frames where the card stood whole and
        // it was lit or dimmed as now.
        let lit = |seen: &CardSeen<B>| seen.reading.as_ref().map(|r| r.lit);
        let mut stood_since = since;
        for (was, at) in &earlier {
            let same = was.what == seen.what
                && was.buttons.0 == *row
                && was.buttons.1 == *nudge
                && was.buttons.2.contains(&this)
                && (!grants(button) || (was.whole && lit(was) == lit(&seen)));
            if !same {
                break;
            }
            stood_since = *at;
        }
        if !crate::rows_shown::stood(stood_since, now, arm) {
            return CardPress::JustMoved;
        }
        if grants(button)
            && let Some(reading) = &seen.reading
        {
            self.commit(draws, (now, arm), u64::MAX);
            let left = self.unread(&reading.key, reading.total);
            if let Some(first) = left.first() {
                return CardPress::Unread {
                    first: *first,
                    left: left.len(),
                };
            }
            if !reading.lit {
                return CardPress::Ready;
            }
        }
        CardPress::Act(button)
    }
}

/// How many cells `text` takes in the grid, as `Grid::put_str` lays it: grapheme by grapheme,
/// so words the grid shapes otherwise than their letters count, as Arabic's لا, are counted
/// as it draws them.
pub(super) fn grid_cells(text: &str) -> f32 {
    use unicode_segmentation::UnicodeSegmentation;
    use unicode_width::UnicodeWidthStr;
    text.graphemes(true)
        .map(UnicodeWidthStr::width)
        .sum::<usize>() as f32
}

/// What a card asks, as the grid can show it: a tab as "⇥", and every other control character
/// by its picture ("␛" for escape), as the grid draws them, so the card lays out, paints and
/// reads back the same words; a tab the grid drew as a space refused every approval (claude-1
/// and codex-106, for 0.39.2).
pub(super) fn card_visible(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\t' => '⇥',
            '\0'..='\u{1f}' => char::from_u32(0x2400 + c as u32).unwrap_or('\u{fffd}'),
            '\u{7f}' => '\u{2421}',
            c if c.is_control() => '\u{fffd}',
            c => c,
        })
        .collect()
}

/// `text` as a card shows it in `room` cells from where it starts, on cells and on pixels
/// alike: made visible (`card_visible`), whole where it fits both, else cut in the middle with
/// "…", so its start and its end (a command's last flag, a path's file) both show and no cut
/// goes unmarked (claude-1 and codex-106, for 0.39.2).
pub(super) fn card_words(text: &str, room: u16, measure: &dyn Measure, font: Font) -> String {
    let text = card_visible(text);
    let width = |words: &str| measure.width(words, font).max(grid_cells(words));
    let room = f32::from(room);
    if width(&text) <= room {
        return text;
    }
    let letters: Vec<char> = text.chars().collect();
    let mut keep = (letters.len().saturating_sub(1)).min(room.ceil() as usize);
    while keep > 0 {
        let head: String = letters[..keep.div_ceil(2)].iter().collect();
        let tail: String = letters[letters.len() - keep / 2..].iter().collect();
        let line = format!("{}…{}", head.trim_end(), tail.trim_start());
        if width(&line) <= room {
            return line;
        }
        keep -= 1;
    }
    if width("…") <= room {
        "…".to_string()
    } else {
        String::new()
    }
}

/// The fewest cells a card's title may have and the card still grant: in fewer, too little of
/// what it asks shows to be read, and the card says to make the window larger (claude-1's floor
/// for 0.39.2).
pub(super) const TITLE_FLOOR: u16 = 24;

/// A card's title as it shows it: its first line, and the count of the lines past it, drawn
/// quietly after it, apart from the words it asks.
pub(super) struct CardTitle {
    pub(super) line: String,
    /// " … 2 more lines", or nothing for a title of one line.
    pub(super) mark: String,
    /// All of it shows, its first line whole or marked where cut and every further line
    /// counted, in at least `TITLE_FLOOR` cells: a card whose title isn't grants nothing.
    pub(super) whole: bool,
}

/// A card's title as it shows it in `room` cells: its first line, cut as `card_words` cuts,
/// and the lines past it counted ("… 2 more lines"), laid out first so the count is never
/// cut, so a command of several lines never reads as its first. Whether all of it shows is
/// said, never guessed from the words: a command's own "+2" counts nothing.
pub(super) fn card_title(title: &str, room: u16, measure: &dyn Measure, font: Font) -> CardTitle {
    let mut lines = title.lines();
    let first = lines.next().unwrap_or("");
    let more = lines.count();
    let floor = room >= TITLE_FLOOR;
    if more == 0 {
        let line = card_words(first, room, measure, font);
        return CardTitle {
            line,
            mark: String::new(),
            whole: floor,
        };
    }
    let mark = format!(" … {more} more line{}", if more == 1 { "" } else { "s" });
    let marked = measure.width(&mark, font).max(grid_cells(&mark)).ceil() as u16;
    if floor && room >= marked + 4 {
        return CardTitle {
            line: card_words(first, room - marked, measure, font),
            mark,
            whole: true,
        };
    }
    CardTitle {
        line: card_words(first, room, measure, font),
        mark: String::new(),
        whole: false,
    }
}

/// Whether row `y` of `grid` shows `line` whole from column `x`: what a card drew there, read
/// back from its cells. Where it doesn't, the card wasn't shown whole (claude-1's rule for
/// 0.39.2).
pub(super) fn stands_in(grid: &Grid, (x, y): (u16, u16), line: &str) -> bool {
    if y >= grid.height() {
        return false;
    }
    let mut shown = String::new();
    for column in x..grid.width() {
        shown.push_str(&grid.cell(column, y).symbol);
    }
    shown.starts_with(line.trim_end())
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

/// An agent's row's name and its quiet second part: the name other agents reach it by, then
/// what its tab is called where that says more than which program it is (`titled`) and isn't
/// the name again; with no such name, its tab's (#199).
pub(super) fn name_and_title(
    called: Option<&str>,
    (label, titled): (&str, bool),
) -> (String, String) {
    match called {
        Some(called) if titled && label != called => (called.to_string(), label.to_string()),
        Some(called) => (called.to_string(), String::new()),
        None => (label.to_string(), String::new()),
    }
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
        crate::test_program::write_program(&fake, FAKE).unwrap();
        let mut app = App::new(dir.path().to_path_buf(), (240, 40));
        // As a window on the folder reads what was kept before it writes.
        app.restore_state();
        let fake = fake.display().to_string();
        app.agent_program = Some(fake.clone());
        app.team.quiet = Duration::from_millis(100);
        // Every card test again as Desktop's window draws (claude-1 for 0.40).
        app.view.direct_desktop = std::env::var_os("CELLIX_TEST_DIRECT_DESKTOP").is_some();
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
            role: None,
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

    /// A message whose text the agent had no room for is entered by nothing, and its sender hears
    /// that it didn't go; so does one whose Enter alone was refused.
    #[test]
    fn a_message_that_wasnt_taken_is_answered_and_not_entered() {
        let (_dir, mut app, fake) = project();
        let _lead = lead(&mut app, &fake);
        let index = app.member_index("claude-1").unwrap();
        let budget = crate::dock::Budget::of(&mut app.dock.sessions[index]);
        let mut told = |room: usize| {
            budget.room(room);
            let sending = call(&mut app, &Caller::default(), send("claude-1", "carry on"));
            let said = answered(&mut app, &sending);
            let (got, refused) = budget.took();
            (said, got, refused)
        };
        let (said, whole, _) = told(1 << 20);
        assert_eq!(said.code, code::OK, "{said:?}");
        assert!(
            whole.contains("carry on") && whole.ends_with('\r'),
            "{whole:?}"
        );
        // Room for an Enter.
        let (said, got, refused) = told(1);
        assert_eq!(said.code, code::FAILED, "{said:?}");
        assert!(said.error.contains("so this wasn't sent"), "{said:?}");
        assert_eq!((got.as_str(), refused), ("", 1));
        let (said, got, refused) = told(whole.len() - 1);
        assert_eq!(said.code, code::FAILED, "{said:?}");
        assert!(said.error.contains("press Enter there"), "{said:?}");
        assert_eq!((got.as_str(), refused), (whole.trim_end_matches('\r'), 1));
    }

    /// `send`, with so many seconds to go in by.
    fn send_by(name: &str, text: &str, timeout: u64) -> Call {
        Call::Send {
            name: name.into(),
            text: text.into(),
            wait: false,
            force: false,
            timeout,
        }
    }

    /// Polls long enough for any Enter that's due.
    fn settle(app: &mut App) {
        let until = Instant::now() + Duration::from_millis(400);
        while Instant::now() < until {
            app.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Of two messages sent at once each has its own Enter: the second's text waits for the
    /// first's, or they'd go as one and a bare Enter behind them. One refused has none, whichever
    /// it was, and with both refused there's none to send what the person had begun.
    #[test]
    fn two_messages_at_once_are_entered_one_by_one() {
        const ROOM: usize = 1 << 20;
        let (_dir, mut app, fake) = project();
        let _lead = lead(&mut app, &fake);
        let index = app.member_index("claude-1").unwrap();
        let budget = crate::dock::Budget::of(&mut app.dock.sessions[index]);
        // The room there is as each is sent, and after: what had gone in before any Enter, which
        // of them were taken, and what went in then.
        let mut sends = |rooms: [usize; 2], after: usize| {
            let sending =
                [("the first", rooms[0]), ("the second", rooms[1])].map(|(text, room)| {
                    budget.room(room);
                    call(&mut app, &Caller::default(), send("claude-1", text))
                });
            let before = budget.took();
            budget.room(after);
            let taken = sending.map(|sending| answered(&mut app, &sending).code == code::OK);
            settle(&mut app);
            (before, taken, budget.took())
        };
        let nothing = (String::new(), 0);
        let refused = (String::new(), 2);
        assert_eq!(sends([0, 0], ROOM), (refused, [false, false], nothing));
        let ((second, refused), taken, then) = sends([0, ROOM], ROOM);
        assert!(
            second.contains("the second") && !second.contains('\r'),
            "{second:?}"
        );
        assert_eq!((refused, taken), (1, [false, true]));
        assert_eq!(then, ("\r".to_string(), 0));
        let first = second.replace("the second", "the first");
        // Room for the first's Enter, and none for the second's text behind it.
        let (before, taken, then) = sends([ROOM, 0], 1);
        assert_eq!((before, taken), ((first.clone(), 0), [true, false]));
        assert_eq!(then, ("\r".to_string(), 1));
        let (before, taken, then) = sends([ROOM, ROOM], ROOM);
        assert_eq!((before, taken), ((first, 0), [true, true]));
        assert_eq!(then, (format!("\r{second}\r"), 0));
    }

    /// Where a message's Enter alone is refused its text stands there, and a message that waited
    /// for that turn isn't typed behind it, though there's room again: its Enter would send both.
    #[test]
    fn a_message_behind_one_that_wasnt_entered_isnt_typed() {
        let (_dir, mut app, fake) = project();
        let _lead = lead(&mut app, &fake);
        let index = app.member_index("claude-1").unwrap();
        let budget = crate::dock::Budget::of(&mut app.dock.sessions[index]);
        budget.room(1 << 20);
        budget.refuse_enter();
        let sending = ["the first", "the second"]
            .map(|text| call(&mut app, &Caller::default(), send("claude-1", text)));
        let [first, second] = sending.map(|sending| answered(&mut app, &sending));
        assert_eq!((first.code, second.code), (code::FAILED, code::FAILED));
        assert!(first.error.contains("press Enter there"), "{first:?}");
        assert!(second.error.contains("nothing was typed"), "{second:?}");
        settle(&mut app);
        let (got, refused) = budget.took();
        assert!(
            got.contains("the first") && !got.contains("the second") && !got.contains('\r'),
            "{got:?}"
        );
        assert_eq!(refused, 1);
    }

    /// A message waiting behind another ends at its own deadline: at once with none, and with
    /// the turn come free only as its time was up. The one before it, typed in time, is entered.
    #[test]
    fn a_message_behind_another_doesnt_go_in_late() {
        let (_dir, mut app, fake) = project();
        let _lead = lead(&mut app, &fake);
        let index = app.member_index("claude-1").unwrap();
        let budget = crate::dock::Budget::of(&mut app.dock.sessions[index]);
        budget.room(1 << 20);
        for timeout in [0, 1] {
            let first = send_by("claude-1", "the first", 0);
            let first = call(&mut app, &Caller::default(), first);
            let second = send_by("claude-1", "the second", timeout);
            let second = call(&mut app, &Caller::default(), second);
            assert_eq!(second.try_recv().is_ok(), timeout == 0);
            // Nothing polls meanwhile: the turn comes free in the poll that finds it late.
            std::thread::sleep(Duration::from_millis(1100 * timeout));
            assert_eq!(answered(&mut app, &first).code, code::OK);
            if timeout > 0 {
                let late = answered(&mut app, &second);
                assert_eq!(late.code, code::FAILED, "{late:?}");
                assert!(late.error.contains("nothing was typed"), "{late:?}");
            }
            settle(&mut app);
            let (got, refused) = budget.took();
            assert!(
                got.contains("the first") && !got.contains("the second"),
                "{got:?}"
            );
            assert_eq!((got.matches('\r').count(), refused), (1, 0), "{got:?}");
        }
    }

    /// The Enter of a message goes to the session its text went to: ended meanwhile, with
    /// another of its name started or not, neither gets a bare one. A message that waited behind
    /// it was for that session as well, and isn't typed into the other.
    #[test]
    fn a_message_isnt_entered_in_another_session_of_its_name() {
        for followed in [true, false] {
            let (dir, mut app, fake) = project();
            let _lead = lead(&mut app, &fake);
            app.start_session("Claude Code", &[fake], &[], dir.path());
            shows_in(&mut app, "claude-2", "fake agent up");
            let first = app.member_index("claude-1").unwrap();
            let second = app.member_index("claude-2").unwrap();
            let budgets = [first, second].map(|index| {
                let budget = crate::dock::Budget::of(&mut app.dock.sessions[index]);
                budget.room(1 << 20);
                budget
            });
            let sending = ["the first", "the second"]
                .map(|text| call(&mut app, &Caller::default(), send("claude-1", text)));
            let (typed, _) = budgets[0].took();
            assert!(typed.contains("the first") && !typed.contains("the second"));
            app.dock.sessions[first].exited = true;
            if followed {
                let member = app.dock.sessions[second].member.as_mut().unwrap();
                member.name = "claude-1".into();
            }
            let whys = ["was entered", "went in"];
            for (sending, why) in sending.iter().zip(whys) {
                let said = answered(&mut app, sending);
                assert_eq!(said.code, code::FAILED, "{said:?}");
                let why = format!("closed before the message {why}");
                assert!(said.error.contains(&why), "{said:?}");
            }
            settle(&mut app);
            for budget in &budgets {
                assert_eq!(budget.took(), (String::new(), 0));
            }
        }
    }

    /// A message that's empty, or blank once what can't be typed is out of it, is refused,
    /// whoever sends it: nothing of it would go but its Enter, which would send what the person
    /// had begun, or from an agent only the words that say whose it is.
    #[test]
    fn a_message_of_control_characters_alone_is_refused() {
        let (dir, mut app, fake) = project();
        let _lead = lead(&mut app, &fake);
        app.start_session("Claude Code", &[fake], &[], dir.path());
        shows_in(&mut app, "claude-2", "fake agent up");
        let named = Caller {
            name: Some("claude-2".into()),
            held: None,
            agent: true,
        };
        let index = app.member_index("claude-1").unwrap();
        let budget = crate::dock::Budget::of(&mut app.dock.sessions[index]);
        budget.room(1 << 20);
        for from in [Caller::default(), named] {
            for text in ["", " \n", "\u{1b}", "\u{1b} \u{3}\n"] {
                let sending = call(&mut app, &from, send("claude-1", text));
                let said = answered(&mut app, &sending);
                assert_eq!(said.code, code::USAGE, "{said:?}");
                assert_eq!(budget.took(), (String::new(), 0), "{text:?}");
            }
        }
    }

    /// A start's card says more than a row can (the task, where it runs, its program by
    /// name): its row takes Deny and Go to Tab, never Allow (codex-106 on 6aaa16f3, 3).
    #[test]
    fn a_starts_row_takes_deny_but_not_allow() {
        // The on state, which 0.40 ships off (`ROW_ALLOWS`).
        let _on = crate::app::RowAllows::set(true);
        use cellix_wire::ListOutcome;
        let (dir, mut app, fake) = project();
        let lead = lead(&mut app, &fake);
        let reviewer = run(dir.path(), "reviewer", "codex", Some("Review alpha.txt"));
        let _started = call(&mut app, &lead, reviewer);
        let key = (app.inbox.items.iter())
            .find(|w| w.key.starts_with("start:reviewer#"))
            .map(|w| (w.key.clone(), w.occurrence));
        let (key, occurrence) = key.expect("it waits in the inbox");
        let listed = app.listed_key(&key);
        let asked = app.list_asked(&listed);
        assert!(
            asked.words.is_empty() && asked.allow_once && asked.reject_once,
            "{asked:?}"
        );
        let shown = asked.shown();
        let answer = app.answer_shown(&listed, occurrence, true, shown, 400, true);
        assert_eq!(answer, ListOutcome::NotWhole);
        assert!(app.team.front_card().is_some(), "it still asks");
    }

    /// Two windows of a team whose broker owns a start each mirror its card: neither row
    /// answers it, so two can't both pass their own checks (codex-106 on 6aaa16f3, 8).
    #[test]
    fn two_broker_mirrors_of_a_start_both_refuse_a_rows_answer() {
        use cellix_wire::ListOutcome;
        for _ in 0..2 {
            let (_dir, mut app, _fake) = project();
            // A window whose folder's broker runs the team keeps only what it shows.
            app.team.remote = true;
            let start = Start {
                name: "helper".into(),
                kind: "codex".into(),
                program: vec!["codex".into()],
                folder: app.workspace.root().to_path_buf(),
                task: None,
                task_arg: false,
                parent: None,
                outlive: false,
                by: "Claude Code".into(),
                tab: None,
                place: None,
                env: Vec::new(),
                note: None,
                role: None,
            };
            app.broker_note(cellix_agent::route::Note::Consent {
                key: "start:helper#1".into(),
                title: "wants to start helper".into(),
                detail: String::new(),
                session: "claude-1".into(),
                caller: None,
                start: serde_json::to_value(&start).unwrap(),
            });
            let listed = app.listed_key("start:helper#1");
            let asked = app.list_asked(&listed);
            assert!(!asked.answers(), "{asked:?}");
            let occurrence = (app.inbox.items.iter())
                .find(|w| w.key == "start:helper#1")
                .map_or(0, |w| w.occurrence);
            for allow in [true, false] {
                let answer = app.answer_shown(&listed, occurrence, allow, asked.shown(), 400, true);
                assert_eq!(answer, ListOutcome::Refused);
            }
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
        let asked = app
            .inbox
            .items
            .iter()
            .find(|w| w.key.starts_with("start:reviewer#"));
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
        let card =
            |app: &App| (app.inbox.items.iter()).any(|w| w.key.starts_with("start:reviewer#"));
        assert!(card(&app));
        let at = find(&screen(&app), "[Allow]");
        click(&mut app, at);
        assert!(!screen(&app).text().contains("wants to start"));
        assert!(!card(&app));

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
        let agent = row_after(&grid, "WORKING", "claude-1");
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
        let agent = row_after(&grid, "NEEDS YOU 1", "claude-1");
        let helper = row_after(&grid, "NEEDS YOU 1", "reviewer");
        assert_eq!(helper, agent + 1, "{}", grid.text());
        let row = grid.row_text(helper);
        assert!(
            row.contains('└')
                && row.contains("helper")
                && row.contains(crate::above::approval_word()),
            "{row}"
        );
        assert!(!grid.text().contains("WORKING"), "{}", grid.text());
        // Working again, it's under its agent in "WORKING 1".
        says(&mut app, "reviewer", AgentState::Working, "Working");
        let grid = screen(&app);
        let agent = row_after(&grid, "WORKING 1", "claude-1");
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
        let agent = row_after(&grid, "WORKING", "claude-1");
        let helper = row_after(&grid, "WORKING", "claude-2");
        assert_eq!(helper, agent + 1, "{}", grid.text());
        assert!(grid.row_text(helper).contains('└'), "{}", grid.text());
        // Its hooks report: the same row, once.
        says_in(&mut app, "claude-2", "conv-2", AgentState::Working);
        let grid = screen(&app);
        let row = |y: &u16| grid.row_text(*y).contains("claude-2 helper");
        assert_eq!((0..grid.height()).filter(row).count(), 1, "{}", grid.text());
        let helper = row_after(&grid, "WORKING", "claude-2");
        assert_eq!(helper, row_after(&grid, "WORKING", "claude-1") + 1);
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
        let agent = row_after(&grid, "WORKING 1", "claude-1");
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
        let row = rows.iter().find(|r| r.name == "claude-1");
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
        let waits = (app.inbox.items.iter()).find(|w| w.key.starts_with("start:codex-rev#"));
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
        assert!(
            !app.inbox
                .items
                .iter()
                .any(|w| w.key.starts_with("start:codex-rev#"))
        );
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

    /// Cellix's own question, whether an agent may start another, isn't answered from its row
    /// in Notifications in 0.39.2 (`above::LISTS_ANSWER`): the row opens the card, which
    /// answers it, and once it has gone, the row's Open says so. Its key names the card,
    /// numbered where it was queued (to-do 63, claude-5 for 0.39.2).
    #[test]
    #[cfg(unix)]
    fn the_card_in_front_is_opened_from_notifications_not_answered() {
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
        let row = (listed.iter()).find(|r| r.item.key.starts_with("start:codex-rev#"));
        let row = row.unwrap_or_else(|| panic!("{listed:?}")).clone();
        assert!(!row.answerable, "no list answers");
        // An Answer naming it, as a window of before would send, answers nothing.
        app.answer_from_list(&row.item.key, true);
        unanswered(&mut app, &asked, Duration::from_millis(50));
        assert_eq!(app.team.asking.len(), 1, "still asked");
        assert!(app.member_index("codex-rev").is_none(), "nothing started");
        // Its Open lands on the card, which answers.
        app.attend(&row.item.key);
        let deny = find(&screen(&app), "[Deny]");
        click(&mut app, deny);
        let heard = answered(&mut app, &asked);
        assert_eq!(heard.code, code::DENIED, "{heard:?}");
        assert!(app.team.asking.is_empty(), "the card went");
        app.poll();
        assert!(!app.inbox.items.iter().any(|w| w.key.starts_with("start:")));
        // Opened once it has gone, the row says so.
        app.attend(&row.item.key);
        assert_eq!(app.message.borrow().as_str(), crate::inbox::GONE);
    }

    /// Two agents ask to start the same name through the folder's broker. Each request is a
    /// card of its own, under a key the broker's queue numbered, in the broker and in the
    /// window it asks through; the window's answer carries that key back, and the broker takes
    /// it only for the card it has in front. An answer for the second never answers the first,
    /// and one for a card already answered never answers the next under the name (codex-106's
    /// review of 0.39.2, 1).
    #[test]
    #[cfg(unix)]
    fn two_callers_asking_for_one_name_each_get_their_own_card_and_answer() {
        let (dir, mut broker, fake) = project();
        let lead = lead(&mut broker, &fake);
        says(&mut broker, "claude-1", AgentState::Working, "Working");
        let first = call(
            &mut broker,
            &lead,
            run(dir.path(), "codex-rev", "codex", Some("A")),
        );
        let other = Caller {
            name: None,
            held: None,
            agent: true,
        };
        let second = call(
            &mut broker,
            &other,
            run(dir.path(), "codex-rev", "codex", Some("B")),
        );
        unanswered(&mut broker, &first, Duration::from_millis(100));
        unanswered(&mut broker, &second, Duration::from_millis(10));
        // The notes the broker tells its windows, one a card.
        let notes: Vec<cellix_agent::route::Note> = (broker.team.asking.iter())
            .map(|p| {
                let Step::Consent(start) = &p.step else {
                    panic!("a card");
                };
                cellix_agent::route::Note::Consent {
                    key: p.card_key().unwrap(),
                    title: format!("wants to start {}", start.name),
                    detail: String::new(),
                    session: "claude-1".into(),
                    caller: p.caller.clone(),
                    start: serde_json::to_value(start).unwrap(),
                }
            })
            .collect();
        assert_eq!(notes.len(), 2, "a card each");
        let keys: Vec<String> = (broker.team.asking.iter())
            .filter_map(crate::team_core::Pending::card_key)
            .collect();
        assert_ne!(keys[0], keys[1], "under keys of their own");
        // A window attached to the broker shows both, the first in front, as the broker has.
        let window_dir = tempfile::tempdir().unwrap();
        let mut window = App::new(window_dir.path().to_path_buf(), (100, 30));
        window.team.remote = true;
        for note in notes {
            window.broker_note(note);
        }
        assert_eq!(window.team.asking.len(), 2, "a card each in the window too");
        assert_eq!(window.team.front_card(), broker.team.front_card());
        // An answer for the second, while the first is in front, answers nothing.
        let sessions = &mut broker.dock.sessions;
        assert!(!broker.team.answer_card(sessions, &keys[1], "Allow"));
        broker.team_effects();
        unanswered(&mut broker, &first, Duration::from_millis(50));
        assert!(
            broker.member_index("codex-rev").is_none(),
            "nothing started"
        );
        // The window's answer to its card in front reaches that one.
        let key = window.team.take_card(&mut window.dock.sessions).unwrap();
        assert_eq!(key, keys[0]);
        assert!(
            broker
                .team
                .answer_card(&mut broker.dock.sessions, &key, "Deny")
        );
        broker.team_effects();
        assert_eq!(answered(&mut broker, &first).code, code::DENIED);
        // Sent again late, it answers nothing: the second is in front now.
        assert!(
            !broker
                .team
                .answer_card(&mut broker.dock.sessions, &key, "Allow")
        );
        assert_eq!(broker.team.front_card().as_deref(), Some(keys[1].as_str()));
        unanswered(&mut broker, &second, Duration::from_millis(50));
    }

    /// The consent card's buttons answer the card the window showed, or nothing: a card that
    /// came to the front after that frame, as the one shown was answered elsewhere, takes no
    /// press meant for it; drawn, it takes none in its first `DIALOG_ARM` (claude-5, for
    /// 0.39.2).
    #[test]
    #[cfg(unix)]
    fn the_consent_card_answers_only_the_question_it_showed() {
        let (dir, mut app, fake) = project();
        let clock = app.stop_clock();
        app.arm_dialogs();
        let lead = lead(&mut app, &fake);
        says(&mut app, "claude-1", AgentState::Working, "Working");
        let rev = call(&mut app, &lead, run(dir.path(), "codex-rev", "codex", None));
        let two = call(&mut app, &lead, run(dir.path(), "codex-two", "codex", None));
        unanswered(&mut app, &rev, Duration::from_millis(100));
        let deny = find(&screen(&app), "[Deny]");
        clock.advance(crate::app::DIALOG_ARM);
        // Answered on its card in another window: the next card comes to the front.
        app.answer_consent("Deny");
        assert_eq!(answered(&mut app, &rev).code, code::DENIED);
        let front = app.team.front_card().unwrap_or_default();
        assert!(front.starts_with("start:codex-two#"), "{front}");
        click(&mut app, deny);
        unanswered(&mut app, &two, Duration::from_millis(50));
        assert_eq!(app.message.borrow().as_str(), CARD_CHANGED);
        // Drawn, 100 ms on: not yet.
        assert_eq!(find(&screen(&app), "[Deny]"), deny);
        clock.advance(Duration::from_millis(100));
        click(&mut app, deny);
        unanswered(&mut app, &two, Duration::from_millis(50));
        assert_eq!(app.message.borrow().as_str(), CARD_JUST_CAME);
        // Once it has stood there, its own Deny answers it.
        clock.advance(crate::app::DIALOG_ARM);
        screen(&app);
        click(&mut app, deny);
        assert_eq!(answered(&mut app, &two).code, code::DENIED);
        assert!(app.team.asking.is_empty());
    }

    /// The button a grid shows under column `x` of row `y`, of the card's three.
    fn button_at(grid: &Grid, (x, y): (u16, u16)) -> Option<&'static str> {
        let row = grid.row_text(y);
        ["[Always Allow Here]", "[Allow]", "[Deny]"]
            .into_iter()
            .find(|label| {
                row.find(label).is_some_and(|at| {
                    let from = row[..at].chars().count() as u16;
                    (from..from + label.chars().count() as u16).contains(&x)
                })
            })
    }

    /// A card asking for codex-rev, drawn as a server's window draws (shown once acknowledged),
    /// shown and stood: the app, the call, the shown grid, and where its Deny is.
    fn card_shown(
        clock_arm: bool,
    ) -> (
        tempfile::TempDir,
        App,
        crate::clock::Clock,
        Receiver<String>,
        (u16, u16),
    ) {
        let (dir, mut app, fake) = project();
        let clock = app.stop_clock();
        if clock_arm {
            app.arm_dialogs();
        }
        let lead = lead(&mut app, &fake);
        says(&mut app, "claude-1", AgentState::Working, "Working");
        let rev = call(&mut app, &lead, run(dir.path(), "codex-rev", "codex", None));
        unanswered(&mut app, &rev, Duration::from_millis(100));
        app.client_windows = true;
        let shown = screen(&app);
        let number = app.draw_number();
        app.draw_made(number, true);
        app.draw_shown(app.views.current, number);
        let deny = find(&shown, "[Deny]");
        clock.advance(crate::app::DIALOG_ARM);
        (dir, app, clock, rev, deny)
    }

    /// A width at which the card's layout puts another button where Deny was: drawn there,
    /// its frame not yet shown.
    fn another_button_under(app: &mut App, deny: (u16, u16), resize: bool) -> &'static str {
        let h = app.size().1;
        for w in (100..app.size().0).rev() {
            if resize {
                app.handle(Event::Resize(w, h));
            } else {
                app.view.size = (w, h);
            }
            let grid = screen(app);
            if let Some(other) = button_at(&grid, (deny.0 + 1, deny.1)).filter(|b| *b != "[Deny]") {
                return other;
            }
        }
        panic!("no width puts another button where Deny was");
    }

    /// codex-106's case for 0.39.2: the card shown and stood, then laid out at another width
    /// before a frame of that is shown (a server's window resized, its new frame not yet
    /// acknowledged). That frame may be on the screen, with Always Allow Here or Allow where
    /// Deny was: a press there is neither's, and says it moved (codex-review on b5b3bd992, 1;
    /// it was Deny's, by claude-5, a). Shown, Deny is where it stands now.
    #[test]
    #[cfg(unix)]
    fn the_consent_card_takes_the_button_the_shown_frame_had_under_the_pointer() {
        let (_dir, mut app, clock, rev, deny) = card_shown(true);
        let other = another_button_under(&mut app, deny, false);
        click(&mut app, deny);
        unanswered(&mut app, &rev, Duration::from_millis(50));
        assert_eq!(*app.message.borrow(), super::super::MOVED, "{other}");
        assert!(!app.team.always, "{other} took it");
        let deny = find(&shown_now(&mut app), "[Deny]");
        clock.advance(crate::app::DIALOG_ARM);
        click(&mut app, deny);
        let heard = answered(&mut app, &rev);
        assert_eq!(heard.code, code::DENIED, "{other} took it: {heard:?}");
        assert!(!app.team.always, "{other} took it");
        assert!(app.member_index("codex-rev").is_none(), "{other} took it");
    }

    /// What the window draws now, shown as a server's window shows it once it acknowledges it.
    fn shown_now(app: &mut App) -> Grid {
        let grid = screen(app);
        let number = app.draw_number();
        app.draw_made(number, true);
        app.draw_shown(app.views.current, number);
        grid
    }

    /// A press in the middle of cell `(x, y)`.
    fn press_cell(app: &mut App, (x, y): (u16, u16)) {
        for kind in [MouseKind::Left, MouseKind::Up] {
            app.handle(Event::Mouse(MouseEvent {
                kind,
                x,
                y,
                fine_x: f32::from(x) + 0.5,
                fine_y: f32::from(y) + 0.5,
                mods: Mods::default(),
            }));
        }
    }

    /// Presses every cell of the card that `grid` shows, but a whole Deny's: the first answer
    /// one of them took, and where, if one did.
    fn press_all_but_deny(app: &mut App, grid: &Grid, said: &Receiver<String>) -> Option<String> {
        let area = app.consent_area()?;
        for y in area.y..area.bottom().min(grid.height()) {
            for x in area.x..area.right().min(grid.width()) {
                if button_at(grid, (x, y)) == Some("[Deny]") {
                    continue;
                }
                press_cell(app, (x, y));
                app.poll();
                if let Ok(line) = said.try_recv() {
                    return Some(format!("({x}, {y}) took {line}"));
                }
                if !app.asking_consent() || app.team.always {
                    return Some(format!("({x}, {y}) answered the card"));
                }
            }
        }
        None
    }

    /// A card cut short at the window's side grants nothing: a press on what shows of Always
    /// Allow Here, or anywhere on the card but a whole Deny, answers nothing and says how to
    /// see the card (codex-106's 19 columns, claude-1's rule for 0.39.2).
    #[test]
    #[cfg(unix)]
    fn a_card_cut_short_at_its_side_grants_nothing_and_says_how_to_see_it() {
        let (_dir, mut app, clock, rev, _) = card_shown(true);
        let h = app.size().1;
        app.handle(Event::Resize(19, h));
        let grid = shown_now(&mut app);
        clock.advance(crate::app::DIALOG_ARM);
        let text = grid.text();
        assert!(
            text.contains("[Always") && !text.contains("[Always Allow Here]"),
            "Always Allow Here isn't cut short:\n{text}"
        );
        let always = find(&grid, "[Always");
        press_cell(&mut app, (always.0 + 1, always.1));
        unanswered(&mut app, &rev, Duration::from_millis(50));
        assert_eq!(app.message.borrow().as_str(), CARD_HIDDEN);
        let took = press_all_but_deny(&mut app, &grid, &rev);
        assert!(took.is_none(), "{took:?}\n{text}");
        assert!(!app.team.always);
    }

    /// A window too short for the whole card draws what fits of it, and grants nothing from
    /// it at any height: drawing it read a row past the grid's end (codex-106's recheck of
    /// 0.39.2).
    #[test]
    #[cfg(unix)]
    fn a_card_cut_short_by_the_windows_foot_draws_and_grants_nothing() {
        let (_dir, mut app, clock, rev, _) = card_shown(true);
        let (w, tall) = app.size();
        let mut cut = 0;
        for h in (2..tall).rev() {
            app.handle(Event::Resize(w, h));
            let grid = shown_now(&mut app);
            clock.advance(crate::app::DIALOG_ARM);
            let area = app.consent_area().expect("the card");
            if area.bottom() <= h {
                continue;
            }
            cut += 1;
            let took = press_all_but_deny(&mut app, &grid, &rev);
            assert!(took.is_none(), "{h} rows: {took:?}\n{}", grid.text());
        }
        assert!(cut > 3, "no height cut the card short");
        for w in (20..240).rev().step_by(7) {
            app.handle(Event::Resize(w, 12));
            shown_now(&mut app);
        }
        unanswered(&mut app, &rev, Duration::from_millis(50));
        assert!(!app.team.always);
    }

    /// A window told of a card asking to start `program`, `wide` columns wide, drawn with
    /// `measure` (`None` for cells): the title as its cells show it, and as it's painted.
    fn consent_title_shown(
        program: &[&str],
        wide: u16,
        measure: Option<std::rc::Rc<dyn Measure>>,
    ) -> (String, String, String) {
        consent_title_with_tab(program, None, wide, measure)
    }

    /// The same, asked from a tab named `tab`, whose name the title's row shows after it.
    fn consent_title_with_tab(
        program: &[&str],
        tab: Option<&str>,
        wide: u16,
        measure: Option<std::rc::Rc<dyn Measure>>,
    ) -> (String, String, String) {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(dir.path().to_path_buf(), (wide, 30));
        if let Some(measure) = measure {
            app.set_measure(measure);
        }
        app.team.remote = true;
        let start = Start {
            name: "helper".into(),
            kind: "command".into(),
            program: program.iter().map(|w| w.to_string()).collect(),
            folder: dir.path().to_path_buf(),
            task: None,
            task_arg: false,
            parent: None,
            outlive: false,
            by: "Claude Code".into(),
            tab: tab.map(str::to_string),
            place: None,
            env: Vec::new(),
            role: None,
            note: None,
        };
        let whole = format!("Claude Code wants to start {}", start.what());
        app.broker_note(cellix_agent::route::Note::Consent {
            key: "start:helper#1".into(),
            title: "wants to start helper".into(),
            detail: String::new(),
            session: "claude-1".into(),
            caller: None,
            start: serde_json::to_value(&start).unwrap(),
        });
        let grid = screen(&app);
        let area = app.consent_area().expect("the card");
        let row: Vec<char> = grid.row_text(area.y + 1).chars().collect();
        let from = usize::from(area.x + 4).min(row.len());
        let to = usize::from(area.right()).min(row.len());
        let cells: String = row[from..to].iter().collect();
        let cells = cells.trim_end().to_string();
        // The title as painted: the same words as its cells, or the longest painted text its
        // cells start with (its first line, where the count is painted on its own), or what
        // was painted in their place, to show where they differ.
        let texts: Vec<&String> = (grid.paint.iter())
            .filter_map(|paint| match paint {
                cellix_render::Paint::Text { text, .. } if text.starts_with('C') => Some(text),
                _ => None,
            })
            .collect();
        let painted = (texts.iter().find(|text| ***text == cells))
            .or_else(|| {
                (texts.iter().filter(|text| cells.starts_with(text.as_str())))
                    .max_by_key(|text| text.len())
            })
            .or(texts.first())
            .map_or_else(String::new, |text| text.to_string());
        (whole, cells, painted)
    }

    /// Cells, and a font measured as a picture-drawing terminal draws.
    fn both_tiers() -> [Option<std::rc::Rc<dyn Measure>>; 2] {
        [
            None,
            Some(std::rc::Rc::new(cellix_render::FontMeasure::new(17, 36))),
        ]
    }

    /// A long command's card shows it cut with "…" at every width, on cells and pixels alike,
    /// never a bare part of it that reads as the whole command: its own cut counts as shown, so
    /// Allow still works on it (claude-1 and codex-106, for 0.39.2).
    #[test]
    fn a_long_commands_title_is_marked_where_it_is_cut_on_cells_and_pixels() {
        let program = [
            "sh",
            "-c",
            "echo helper-ready; while read -r line; do echo answered-$line; done",
            "--keep",
        ];
        for measure in both_tiers() {
            let mut cut = 0;
            for w in (12..140).rev().step_by(3) {
                let (whole, cells, painted) = consent_title_shown(&program, w, measure.clone());
                assert_eq!(
                    cells, painted,
                    "{w} columns: the tiers show the title alike"
                );
                if cells != whole {
                    cut += 1;
                    assert!(
                        cells.contains('…'),
                        "{w} columns: {cells:?} is cut with no \"…\""
                    );
                }
            }
            assert!(cut > 0, "the command was never cut");
        }
    }

    /// Two commands that differ only past the cut both show the mark, and their ends, where
    /// they differ; a command that just fits shows none, and one letter more shows it (claude-1,
    /// for 0.39.2).
    #[test]
    fn commands_that_differ_past_the_cut_show_the_mark_and_their_ends() {
        let long = "echo one two three four five six seven eight nine ten; sleep 1";
        for measure in both_tiers() {
            let (_, read, painted_read) =
                consent_title_shown(&["sh", "-c", long, "--mode=read"], 70, measure.clone());
            let (_, write, painted_write) =
                consent_title_shown(&["sh", "-c", long, "--mode=write"], 70, measure.clone());
            for (cells, painted) in [(&read, &painted_read), (&write, &painted_write)] {
                assert!(cells.contains('…'), "{cells:?}");
                assert_eq!(cells, painted);
            }
            assert!(read.ends_with("--mode=read"), "{read:?}");
            assert!(write.ends_with("--mode=write"), "{write:?}");
            // The longest command that fits whole, and one letter more.
            let fits = (1..80)
                .map(|n| "x".repeat(n))
                .take_while(|word| {
                    let (whole, cells, _) = consent_title_shown(&[word], 70, measure.clone());
                    cells == whole
                })
                .last()
                .expect("a short command fits");
            let (whole, cells, painted) = consent_title_shown(&[&fits], 70, measure.clone());
            assert_eq!(cells, whole);
            assert_eq!(painted, whole);
            let more = format!("{fits}x");
            let (_, cells, painted) = consent_title_shown(&[&more], 70, measure.clone());
            assert!(
                cells.contains('…') && painted.contains('…'),
                "{cells:?} {painted:?}"
            );
        }
    }

    /// Words the grid shapes into more cells than their letters count, as Arabic's لا, keep
    /// their last letter beside the asking tab's name: the card is laid out in the grid's own
    /// cells (codex-106, for 0.39.2).
    #[test]
    fn a_title_keeps_its_last_letter_as_the_grid_lays_it() {
        for measure in both_tiers() {
            let (_, cells, _) =
                consent_title_with_tab(&["echo", "لاX"], Some("helper"), 120, measure);
            assert!(cells.contains("لاX"), "{cells:?}");
            assert!(cells.contains("helper"), "{cells:?}");
        }
    }

    /// A card reads back what it drew before a press on it grants: words the grid laid out
    /// otherwise than the card meant, or cut with no mark, count as not shown whole (claude-1's
    /// rule for 0.39.2). Here they read back as meant, beside the asking tab's name, so Allow
    /// acts.
    #[test]
    fn a_card_whose_words_read_back_whole_takes_allow() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(dir.path().to_path_buf(), (120, 30));
        let clock = app.stop_clock();
        app.arm_dialogs();
        app.team.remote = true;
        let start = Start {
            name: "helper".into(),
            kind: "command".into(),
            program: vec!["echo".into(), "لاX".into()],
            folder: dir.path().to_path_buf(),
            task: None,
            task_arg: false,
            parent: None,
            outlive: false,
            by: "Claude Code".into(),
            tab: Some("helper".into()),
            place: None,
            env: Vec::new(),
            role: None,
            note: None,
        };
        app.broker_note(cellix_agent::route::Note::Consent {
            key: "start:helper#1".into(),
            title: "wants to start helper".into(),
            detail: String::new(),
            session: "claude-1".into(),
            caller: None,
            start: serde_json::to_value(&start).unwrap(),
        });
        app.client_windows = true;
        let grid = shown_now(&mut app);
        clock.advance(crate::app::DIALOG_ARM);
        let allow = find(&grid, "[Allow]");
        press_cell(&mut app, (allow.0 + 2, allow.1));
        let said = app.message.borrow().clone();
        assert!(
            !said.starts_with("Nothing was done"),
            "{said}\n{}",
            grid.text()
        );
    }

    /// A title in under 24 cells is never counted as shown whole, and words of the command's
    /// own that read like a count never stand in for one: codex-106's "x +2" (claude-1's floor
    /// for 0.39.2).
    #[test]
    fn a_title_too_narrow_or_counting_in_its_own_words_is_not_counted() {
        let dir = tempfile::tempdir().unwrap();
        let app = App::new(dir.path().to_path_buf(), (80, 24));
        let measure = &*app.view.measure;
        let title = "Bot wants to: x +2\nsecond\nthird";
        for room in 1..TITLE_FLOOR {
            let shown = card_title(title, room, measure, Font::default());
            assert!(
                !shown.whole,
                "{room} cells: {:?}{:?}",
                shown.line, shown.mark
            );
        }
        for room in TITLE_FLOOR..80 {
            let shown = card_title(title, room, measure, Font::default());
            assert!(shown.whole, "{room} cells");
            assert_eq!(shown.mark, " … 2 more lines");
        }
        // One line whose own words end like a count: counted as one line, its words its own.
        let own = "Bot wants to: echo … 2 more lines";
        let shown = card_title(own, 60, measure, Font::default());
        assert!(shown.whole && shown.mark.is_empty(), "{:?}", shown.mark);
    }

    /// A command with a tab inside shows it as "⇥", and its card takes Allow at full width:
    /// no honest approval is refused for a character the grid draws otherwise (codex-106 and
    /// claude-1, for 0.39.2).
    #[test]
    fn a_command_with_a_tab_inside_shows_it_and_takes_allow() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(dir.path().to_path_buf(), (120, 30));
        let clock = app.stop_clock();
        app.arm_dialogs();
        app.team.remote = true;
        let start = Start {
            name: "helper".into(),
            kind: "command".into(),
            program: vec!["sh".into(), "-c".into(), "echo\tok".into()],
            folder: dir.path().to_path_buf(),
            task: None,
            task_arg: false,
            parent: None,
            outlive: false,
            by: "Claude Code".into(),
            tab: None,
            place: None,
            env: Vec::new(),
            role: None,
            note: None,
        };
        app.broker_note(cellix_agent::route::Note::Consent {
            key: "start:helper#1".into(),
            title: "wants to start helper".into(),
            detail: String::new(),
            session: "claude-1".into(),
            caller: None,
            start: serde_json::to_value(&start).unwrap(),
        });
        app.client_windows = true;
        let grid = shown_now(&mut app);
        clock.advance(crate::app::DIALOG_ARM);
        assert!(grid.text().contains("echo⇥ok"), "{}", grid.text());
        let allow = find(&grid, "[Allow]");
        TOLD_BROKER.with(|told| told.borrow_mut().clear());
        press_cell(&mut app, (allow.0 + 2, allow.1));
        let said = app.message.borrow().clone();
        assert!(
            !said.starts_with("Nothing was done"),
            "{said}\n{}",
            grid.text()
        );
        // The exact answer: Allow, for this card, told to the broker (codex-106's to-do).
        let told = TOLD_BROKER.with(|told| told.borrow().clone());
        let allowed = told.iter().any(|word| {
            matches!(word, cellix_agent::route::Word::Consent { key, choice }
                if key == "start:helper#1" && choice == "Allow")
        });
        assert!(allowed, "{told:?}");
    }

    /// The count of a title's hidden lines is never cut: shortened to "+2" where its words
    /// don't fit, and the first line gets what's left (codex-106, for 0.39.2).
    #[test]
    fn a_titles_hidden_line_count_is_never_cut() {
        let dir = tempfile::tempdir().unwrap();
        let app = App::new(dir.path().to_path_buf(), (80, 24));
        let title = "Fake ACP wants to run sh -c 'a long first line of the command'\nsecond\nthird";
        for room in TITLE_FLOOR..80 {
            let shown = card_title(title, room, &*app.view.measure, Font::default());
            assert!(shown.whole, "{room} cells");
            assert_eq!(
                shown.mark, " … 2 more lines",
                "{room} cells: {:?}",
                shown.line
            );
        }
    }

    /// A command of several lines shows its first, and says how many more it hides, on cells
    /// and pixels alike (claude-1, for 0.39.2).
    #[test]
    fn a_command_of_several_lines_says_how_many_more_it_has() {
        for measure in both_tiers() {
            let (_, cells, painted) = consent_title_shown(
                &["sh", "-c", "echo ready\nread line\necho $line"],
                120,
                measure,
            );
            assert!(cells.contains("echo ready"), "{cells:?}");
            assert!(cells.contains("… 2 more lines"), "{cells:?}");
            assert!(!cells.contains("read line"), "{cells:?}");
            // The count is painted on its own, quietly, after the line.
            assert_eq!(cells, format!("{painted} … 2 more lines"));
        }
    }

    /// A resize drops what the window was shown: until a frame at the new size is shown, a
    /// press on the card answers nothing, and once it is, the card stands its time again
    /// before one does (claude-5, b).
    #[test]
    #[cfg(unix)]
    fn after_a_resize_the_consent_card_waits_for_a_frame_shown_at_the_new_size() {
        let (_dir, mut app, clock, rev, deny) = card_shown(true);
        another_button_under(&mut app, deny, true);
        click(&mut app, deny);
        unanswered(&mut app, &rev, Duration::from_millis(50));
        assert!(!app.team.always);
        assert_eq!(app.message.borrow().as_str(), CARD_CHANGED);
        // Shown at the new size: its own Deny, once it has stood there.
        let grid = screen(&app);
        let number = app.draw_number();
        app.draw_made(number, true);
        app.draw_shown(app.views.current, number);
        let deny = find(&grid, "[Deny]");
        click(&mut app, deny);
        unanswered(&mut app, &rev, Duration::from_millis(50));
        assert_eq!(app.message.borrow().as_str(), CARD_JUST_CAME);
        clock.advance(crate::app::DIALOG_ARM);
        click(&mut app, deny);
        assert_eq!(answered(&mut app, &rev).code, code::DENIED);
    }

    /// A window attached to a broker: cards it's told of stand in the queue's order, whatever
    /// order they're told in, as a window that comes is told them again; and its answer leaves
    /// its card up until the broker says it took it, so a refused answer never takes a card
    /// away that the broker still asks (codex-106's recheck of 0.39.2; claude-5, c).
    #[test]
    #[cfg(unix)]
    fn a_window_keeps_the_queues_order_and_its_card_until_the_broker_takes_the_answer() {
        let (dir, mut broker, fake) = project();
        let lead = lead(&mut broker, &fake);
        says(&mut broker, "claude-1", AgentState::Working, "Working");
        let _first = call(
            &mut broker,
            &lead,
            run(dir.path(), "codex-rev", "codex", Some("A")),
        );
        let _second = call(
            &mut broker,
            &lead,
            run(dir.path(), "codex-two", "codex", Some("B")),
        );
        unanswered(&mut broker, &_first, Duration::from_millis(100));
        let notes: Vec<cellix_agent::route::Note> = (broker.team.asking.iter())
            .map(|p| {
                let Step::Consent(start) = &p.step else {
                    panic!("a card");
                };
                cellix_agent::route::Note::Consent {
                    key: p.card_key().unwrap(),
                    title: format!("wants to start {}", start.name),
                    detail: String::new(),
                    session: "claude-1".into(),
                    caller: p.caller.clone(),
                    start: serde_json::to_value(start).unwrap(),
                }
            })
            .collect();
        let front = broker.team.front_card();
        let window_dir = tempfile::tempdir().unwrap();
        let mut window = App::new(window_dir.path().to_path_buf(), (100, 30));
        window.team.remote = true;
        // Told the second first, as a map hands them out.
        for note in notes.into_iter().rev() {
            window.broker_note(note);
        }
        assert_eq!(window.team.front_card(), front, "the queue's front first");
        // Its answer leaves the card up until the broker takes it.
        window.answer_consent("Deny");
        assert_eq!(window.team.front_card(), front, "still asked");
        let key = front.clone().unwrap();
        assert!(window.inbox.has(&key), "still listed");
        window.broker_note(cellix_agent::route::Note::Unasked { key: key.clone() });
        assert_ne!(window.team.front_card(), front, "gone once taken");
        assert!(!window.inbox.has(&key));
    }

    /// Go to Tab on a request queued behind another doesn't land on the other's card without a
    /// word: it says another comes first, and which (claude-5, d).
    #[test]
    #[cfg(unix)]
    fn go_to_tab_on_a_queued_card_says_another_comes_first() {
        let (dir, mut app, fake) = project();
        let lead = lead(&mut app, &fake);
        says(&mut app, "claude-1", AgentState::Working, "Working");
        let first = call(&mut app, &lead, run(dir.path(), "codex-rev", "codex", None));
        let _second = call(&mut app, &lead, run(dir.path(), "codex-two", "codex", None));
        unanswered(&mut app, &first, Duration::from_millis(100));
        app.poll();
        let listed = app.inbox_listed();
        let row = |name: &str| {
            let prefix = format!("start:{name}#");
            let row = listed.iter().find(|r| r.item.key.starts_with(&prefix));
            row.unwrap_or_else(|| panic!("{listed:?}")).item.key.clone()
        };
        app.attend(&row("codex-two"));
        let said = app.message.borrow().clone();
        assert!(said.starts_with("Another question comes first"), "{said:?}");
        assert!(said.contains("codex-rev"), "{said:?}");
        // The one in front opens with no such word.
        app.message.borrow_mut().clear();
        app.attend(&row("codex-rev"));
        assert!(
            !app.message.borrow().starts_with("Another"),
            "{:?}",
            app.message.borrow()
        );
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
    /// a mark and a word in its colour, and Open in Tab a quiet button.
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
            .expect("Open in Tab, a quiet button");
        assert!(from < keep.x, "who started it stops short of Open in Tab");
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
    /// panes, what's typed reaches it, and Open in Tab gives it a pane of its own.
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
        // By the name other agents reach it by (#199).
        let agent = (1..grid.height()).find(|y| list(&grid, *y).contains("claude-1"));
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
            text.contains("fake agent up") && text.contains("[Open in Tab]"),
            "{text}"
        );
        for c in "yes".chars() {
            app.handle(Event::Key(KeyEvent::plain(Key::Char(c))));
        }
        app.handle(Event::Key(KeyEvent::plain(Key::Enter)));
        shows_in(&mut app, "codex-1", "got: yes");

        // Open in Tab: a pane of its own, counted as a session.
        let at = find(&screen(&app), "[Open in Tab]");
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
        // it, Open in Tab and ×, and its terminal, live.
        let row = row_after(&grid, "WORKING", "reviewer");
        let x = grid.row_text(row).find("reviewer").unwrap() as u16;
        click(&mut app, (x, row));
        let text = screen(&app).text();
        assert!(text.contains("· from Claude Code"), "{text}");
        assert!(text.contains("[Open in Tab]"), "{text}");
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
        assert!(!screen(&app).text().contains("Open in Tab"));

        // It opened over its agent's tab, which stays in front. Kept as a tab from there, it
        // has one, in front.
        assert_eq!(app.dock.active, Some(0));
        app.run(Command::ListAgents);
        let grid = screen(&app);
        let row = row_after(&grid, "WORKING", "reviewer");
        click(&mut app, (x, row));
        assert!(app.peek.is_some());
        let at = find(&screen(&app), "[Open in Tab]");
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
                role: None,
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
        // On its own now, with a tab of its own. What started it stays recorded, as its job
        // has it, so its starter brought back would have it under it again (#199).
        let index = app.member_index("kept").unwrap();
        let sessions = &app.dock.sessions;
        assert_eq!(
            crate::team_core::parent_index(sessions, index),
            None,
            "on its own now"
        );
        assert!(sessions[index].tabbed, "with a tab of its own");
        let member = sessions[index].member.as_ref().unwrap();
        assert_eq!(
            member.parent.as_deref(),
            Some("claude-1"),
            "its record unchanged"
        );
    }
}
