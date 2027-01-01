//! Built-in Vim belongs to the window, as on frames. A pane already keeps its
//! selection per file. Only the result of an edit crosses the link.

mod plan;

use cellix_input::{Command, Direction, Vim, VimAction, VimMode};
use cellix_wire::state::{Action, CaretStep, CaretsFrom, Lines, ObjectId, VIM_SINCE};
use cellix_wire::{ClientMsg, Input, WireCommand, key_event};

use super::{Out, Window};
use crate::state::replica::Replica;

#[derive(Debug, Default)]
pub(super) struct Part {
    keys: Option<Vim>,
    pub register: String,
    target: Option<(usize, ObjectId)>,
    goal: Option<usize>,
    marks: Vec<super::prediction::Mark>,
    /// Whether Vim's keys had something on its way when the carets were noted.
    waiting: bool,
    pub need: Option<(ObjectId, Lines)>,
    // An optimistic replacement still needs its removed bytes until the
    // splice arrives. Don't evict them as soon as the wait ends.
    pub pin: Option<(ObjectId, Lines, u64)>,
    // Undo and redo act on a particular revision. Don't send the next one,
    // or interpret later keys, until we have the result.
    history: Option<(u64, Command, usize)>,
}

impl Part {
    pub fn mode(&self) -> &'static str {
        match self.keys.as_ref().map(|k| k.mode) {
            Some(VimMode::Normal) => "NORMAL   ",
            Some(VimMode::Insert) => "INSERT   ",
            Some(VimMode::Visual) => "VISUAL   ",
            None => "",
        }
    }

    pub fn line(&self) -> Option<String> {
        self.keys.as_ref()?.command_line().map(|s| format!(":{s}"))
    }

    pub fn enabled(&self) -> bool {
        self.keys.is_some()
    }

    pub fn busy(&self) -> bool {
        self.history.is_some()
    }
}

/// The place of a byte, or of the letter it's inside.
fn place(doc: &super::Doc, at: u64) -> Option<super::Place> {
    (0..4).find_map(|back| doc.position_of(at.checked_sub(back)?))
}

impl Window {
    /// Notes where each pane's caret and selection are, in bytes of the text shown, so the
    /// next batch can move them past what someone else changed.
    pub(super) fn mark_carets(&mut self, replica: &Replica) {
        let mut marks = Vec::new();
        for (pane, shown) in self.panes.iter().enumerate() {
            let Some(id) = shown.doc else { continue };
            let predicted = self.prediction.waits(id).then(|| self.shown(replica, id));
            let Some(doc) = predicted.as_ref().map_or(replica.doc(id), Option::as_ref) else {
                continue;
            };
            let view = shown.view();
            if let Some(at) = doc.byte_at(view.caret.0, view.caret.1) {
                marks.push(super::prediction::Mark {
                    pane,
                    keys: pane == self.focus,
                    id,
                    at,
                    anchor: view.anchor.and_then(|(l, c)| doc.byte_at(l, c)),
                    refused: false,
                });
            }
        }
        self.vim.marks = marks;
        self.vim.waiting = self.vim.enabled() && (!self.prediction.is_empty() || self.vim.busy());
    }

    pub(super) fn vim_applied(&mut self, replica: &Replica, applied: &super::Applied) {
        let mut marks = std::mem::take(&mut self.vim.marks);
        self.prediction.applied(replica, applied, &mut marks);
        let vim = self.vim.enabled() && self.vim.waiting;
        self.carry_carets(replica, applied, &marks, vim);
        if let Some((id, _, serial)) = self.vim.pin
            && (serial <= replica.through || applied.dropped.contains(&id))
        {
            self.vim.pin = None;
            self.watched.remove(&id);
        }
        if let Some((id, _)) = self.vim.need
            && (applied.snapshot || applied.splices.iter().any(|s| s.id == id && s.by == 0))
        {
            self.cancel_vim_wait();
            self.said =
                Some("The file changed before its lines arrived. Try the Vim command again".into());
        }
        let mine = marks.into_iter().find(|m| vim && m.keys);
        let Some(m) = mine.filter(|m| self.file() == Some(m.id)) else {
            return;
        };
        if m.refused {
            self.cancel_vim_wait();
            self.vim.keys = Some(Vim::default());
            self.last_typed = None;
            self.suggesting = None;
        }
        if let Some(doc) = self.shown(replica, m.id)
            && let Some(head) = doc.position_of(m.at)
        {
            let pane = &mut self.panes[self.focus];
            let anchor = m.anchor.and_then(|a| doc.position_of(a)).unwrap_or(head);
            pane.place(anchor, false);
            pane.place(head, head != anchor);
            pane.show_caret();
        }
    }

    /// Keeps each pane's caret and selection on the words they were on when someone else
    /// changed the text, without moving what's in view. Vim's own, while it waits, are its.
    fn carry_carets(
        &mut self,
        replica: &Replica,
        applied: &super::Applied,
        marks: &[super::prediction::Mark],
        vim: bool,
    ) {
        for m in marks.iter().filter(|m| !(vim && m.keys)) {
            let theirs = applied.splices.iter().any(|s| s.by == 0 && s.id == m.id);
            if !(theirs || m.refused) || self.panes.get(m.pane).and_then(|p| p.doc) != Some(m.id) {
                continue;
            }
            if let Some(doc) = self.shown(replica, m.id)
                && let Some(caret) = place(&doc, m.at)
            {
                let anchor = m.anchor.and_then(|a| place(&doc, a));
                self.panes[m.pane].carry(caret, anchor);
            }
        }
    }

    pub(super) fn vim_setting(&mut self, replica: &Replica) {
        let on = replica.minor >= VIM_SINCE && replica.shell.vim;
        if self.vim.enabled() != on {
            self.cancel_vim_wait();
            self.vim.keys = on.then(Vim::default);
            self.last_typed = None;
        }
    }

    pub(super) fn vim_target(&mut self) {
        if !self.vim.enabled() {
            return;
        }
        let target = self.file().map(|id| (self.focus, id));
        if self.vim.target != target {
            if self.vim.need.is_some() {
                self.cancel_vim_wait();
                self.said = Some("The file left its pane. Vim command cancelled".into());
            }
            self.vim.target = target;
            self.vim.goal = None;
            self.vim.history = None;
            if self
                .vim
                .keys
                .as_ref()
                .is_some_and(|k| k.mode != VimMode::Insert)
            {
                self.vim.keys = Some(Vim::default());
            }
        }
    }

    pub(super) fn cancel_vim_wait(&mut self) {
        if let Some((id, _)) = self.vim.need.take() {
            self.watched.remove(&id);
            self.vim.keys = Some(Vim::default());
        }
        self.vim.history = None;
        self.waiting.clear();
        self.waiting_for = None;
    }

    pub(super) fn vim_history(&mut self, replica: &mut Replica) -> Vec<Out> {
        if let Some((serial, command, left)) = self.vim.history
            && serial <= replica.through
        {
            self.vim.history = None;
            if left != 0 {
                return self.history_step(replica, command, left);
            }
        }
        Vec::new()
    }

    fn history_step(&mut self, replica: &mut Replica, command: Command, times: usize) -> Vec<Out> {
        let out = self.key_command(replica, command).unwrap_or_default();
        if !out.is_empty() {
            self.vim.history = Some((self.serial, command, times - 1));
        }
        out
    }

    /// The parser can change mode as it completes an operator. Commit that change
    /// together with the text, so cc waiting for lines still waits in Normal.
    pub(super) fn vim_input(&mut self, replica: &mut Replica, input: &Input) -> Option<Vec<Out>> {
        let Input::Key { key, mods, .. } = input else {
            return None;
        };
        let id = self.file()?;
        let mut next = self.vim.keys.clone()?;
        let action = next.key_bounded(key_event(*key, *mods), plan::MOST_LINES);
        if matches!(action, Some(VimAction::Passthrough)) {
            self.vim.goal = None;
            return None;
        }
        self.last_typed = None;
        self.suggesting = None;
        let out = match action {
            None => {
                self.said = Some("That Vim count or command is too large".into());
                Vec::new()
            }
            Some(VimAction::Commands(commands)) => {
                match self.vim_commands(replica, id, &commands) {
                    Ok(out) => out,
                    Err(plan::Need::Lines(lines)) => {
                        self.vim.need = Some((id, lines));
                        self.blocked = true;
                        return Some(Vec::new());
                    }
                    Err(plan::Need::TooLarge) => {
                        self.said = Some("Too much text for one Vim command. Select less".into());
                        next = Vim::default();
                        Vec::new()
                    }
                }
            }
            _ => Vec::new(),
        };
        if self.blocked {
            return Some(out);
        }
        if let Some((_, lines)) = self.vim.need.take() {
            if self.prediction.is_empty() {
                self.watched.remove(&id);
            } else {
                self.vim.pin = Some((id, lines, self.serial));
            }
        }
        self.vim.keys = Some(next);
        Some(out)
    }

    fn vim_commands(
        &mut self,
        replica: &mut Replica,
        id: ObjectId,
        commands: &[Command],
    ) -> Result<Vec<Out>, plan::Need> {
        use Command::*;
        let mut out = Vec::new();
        // Undo is revision checked. Close can ask about unsaved text only
        // after the window has been told that this particular tab is dirty.
        if !self.prediction.is_empty()
            && commands.iter().any(|c| matches!(c, Undo | Redo | CloseTab))
        {
            self.blocked = true;
            return Ok(out);
        }
        match commands.first().copied() {
            None => {}
            Some(command @ (Undo | Redo)) => {
                out = self.history_step(replica, command, commands.len())
            }
            Some(Quit) => out.push(Out::Send(ClientMsg::Command(WireCommand::RequestQuit))),
            Some(Save | CloseTab | FindInFile) => {
                for &command in commands {
                    out.extend(self.key_command(replica, command).unwrap_or_default());
                }
            }
            Some(Cancel) => {
                self.clear_carets();
                let pane = &mut self.panes[self.focus];
                pane.place(pane.view().caret, false);
            }
            Some(_) => return self.vim_edit(replica, id, commands),
        }
        Ok(out)
    }

    fn vim_edit(
        &mut self,
        replica: &Replica,
        id: ObjectId,
        commands: &[Command],
    ) -> Result<Vec<Out>, plan::Need> {
        let mut view = self.panes[self.focus].view();
        let Some(doc) = self.shown(replica, id).filter(|d| d.known) else {
            let line = view.caret.0;
            return Err(plan::Need::Lines(Lines::new(
                line.saturating_sub(1),
                line.saturating_add(2),
            )));
        };
        // A tracked change is placed by the workspace, including the
        // markup. Wait for its caret before starting the next motion.
        if self.tracking(replica)
            && self
                .multiple
                .as_ref()
                .is_some_and(|m| m.serial > replica.through)
        {
            self.blocked = true;
            return Ok(Vec::new());
        }
        let last = doc.head.lines.saturating_sub(1);
        let mut commands = commands;
        let mut goal = self.vim.goal;
        if let [
            Command::Move(direction @ (Direction::Up | Direction::Down), extend),
            ..,
        ] = commands
        {
            let count = commands.iter().take_while(|c| **c == commands[0]).count();
            let pane = &mut self.panes[self.focus];
            let to = if let Some(rows) = pane.wrapped_rows(&doc) {
                let by = if *direction == Direction::Up {
                    -(count as i64)
                } else {
                    count as i64
                };
                Some(plan::vertical(&doc, rows, view.caret, by, &mut goal)?)
            } else if count == commands.len() {
                // With one row per line only the landing line is needed.
                let count = count as u32;
                let col = *goal.get_or_insert(view.caret.1);
                let line = view.caret.0;
                let hidden = pane.hidden();
                Some(match direction {
                    Direction::Up if count > hidden.row(line) => (0, 0),
                    Direction::Up => (hidden.line(hidden.row(line) - count), col),
                    _ if count > hidden.row(last).saturating_sub(hidden.row(line)) => {
                        (hidden.line(hidden.row(last)), usize::MAX)
                    }
                    _ => (hidden.line(hidden.row(line) + count), col),
                })
            } else {
                None
            };
            if let Some(to) = to {
                commands = &commands[count..];
                if commands.is_empty() {
                    self.vim.goal = goal;
                    pane.place(to, *extend);
                    pane.show_caret();
                    return Ok(Vec::new());
                }
                // dj, yk and cj operate on this selection. Keep the actual
                // pane untouched until the entire edit is ready.
                view.anchor = extend.then_some(view.anchor.unwrap_or(view.caret));
                view.caret = to;
            }
        }
        // gg, G and :number don't need the intervening text.
        let jump = match commands {
            [Command::Move(Direction::Top, false), ..] => {
                let line = (commands.len() - 1) as u32;
                Some((
                    (line.min(last), if line > last { usize::MAX } else { 0 }),
                    false,
                ))
            }
            [Command::Move(Direction::Bottom, extend), ..]
                if commands.iter().all(|c| *c == commands[0]) =>
            {
                Some(((last, usize::MAX), *extend))
            }
            _ => None,
        };
        if let Some((to, extend)) = jump {
            self.vim.goal = None;
            self.panes[self.focus].place(to, extend);
            self.panes[self.focus].show_caret();
            return Ok(Vec::new());
        }
        let page = replica
            .shell
            .tabs
            .iter()
            .find(|t| t.id == id)
            .is_some_and(|t| cellix_core::opens_as_page(std::path::Path::new(&t.path)));
        let level = self.level(replica);
        let register = &self.vim.register;
        let plan = plan::plan(&doc, view, goal, commands, register, !page, level)?;
        let mut out = Vec::new();
        if let Some((at, end, insert)) = plan.edit {
            if self.tracking(replica) {
                // Use the ordinary Track Changes path with the complete range.
                // A raw edit would be refused, and could never be a suggestion.
                let from = CaretsFrom::Selection {
                    anchor: at,
                    head: end,
                };
                out = self.act_on(
                    replica,
                    id,
                    Action::Carets {
                        from,
                        step: CaretStep::Insert(insert),
                    },
                );
                self.expect_carets(id);
            } else {
                out = self.edit(replica, false, |_, _, _| Some((at, end, insert)));
                if self.blocked {
                    return Ok(out);
                }
            }
        }
        if let Some(text) = plan.copy {
            self.vim.register.clone_from(&text);
            out.push(Out::Clipboard(text));
        }
        self.vim.goal = plan.goal;
        let (a, b) = plan.selection;
        let pane = &mut self.panes[self.focus];
        pane.place(a, false);
        pane.place(b, a != b);
        pane.show_caret();
        Ok(out)
    }
}
