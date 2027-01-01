//! Multiple selections for one pane. Each operation continues the serial
//! sent immediately before it, including keys typed faster than the link.
use super::{Applied, Out, Place, Replica, Window};
use cellix_input::Command;
use cellix_wire::state::{Action, CaretStep, CaretsFrom, ObjectId};
use cellix_wire::{Input, Key, MouseKind};

#[derive(Debug)]
pub(super) struct Multiple {
    id: ObjectId,
    pane: usize,
    pub serial: u64,
    confirmed: Option<u64>,
}

pub(super) fn track_command(command: Command, on: bool) -> Option<CaretStep> {
    Some(match command {
        Command::ToggleTracking => CaretStep::Track(!on),
        Command::NextChange | Command::PreviousChange => CaretStep::StepChange {
            forward: command == Command::NextChange,
        },
        Command::AcceptChange
        | Command::RejectChange
        | Command::AcceptAllChanges
        | Command::RejectAllChanges => CaretStep::SettleChange {
            accept: matches!(command, Command::AcceptChange | Command::AcceptAllChanges),
            all: matches!(
                command,
                Command::AcceptAllChanges | Command::RejectAllChanges
            ),
        },
        _ => return None,
    })
}

pub(super) fn command(command: Command) -> Option<CaretStep> {
    Some(match command {
        Command::SelectNextMatch => CaretStep::Next,
        Command::SelectAllMatches => CaretStep::All,
        Command::AddCursorAbove => CaretStep::Above,
        Command::AddCursorBelow => CaretStep::Below,
        _ => return None,
    })
}

impl Window {
    pub(super) fn tracking(&self, replica: &Replica) -> bool {
        self.suggestion_count(replica).is_some()
    }

    pub(super) fn suggestion_count(&self, replica: &Replica) -> Option<u32> {
        let doc = self.file()?;
        replica
            .shell
            .tracked
            .iter()
            .find_map(|&(id, count)| (id == doc).then_some(count))
    }

    pub(super) fn clear_carets(&mut self) {
        if let Some(m) = self.multiple.take()
            && let Some(pane) = self.panes.get_mut(m.pane)
        {
            pane.additional.clear();
        }
    }

    pub(super) fn caret_step(&mut self, replica: &Replica, step: CaretStep) -> Vec<Out> {
        let Some(id) = self.file() else {
            return Vec::new();
        };
        let from = if let Some(m) = &self.multiple {
            if m.id != id || m.pane != self.focus {
                self.clear_carets();
                return Vec::new();
            }
            CaretsFrom::After(m.serial)
        } else {
            let view = self.panes[self.focus].view();
            let at = |p: Place| {
                replica
                    .doc(id)
                    .filter(|d| d.known && self.pending() == 0)?
                    .byte_at(p.0, p.1)
            };
            let Some((anchor, head)) = at(view.anchor.unwrap_or(view.caret)).zip(at(view.caret))
            else {
                self.said = Some("Waiting for the file before selecting matches".into());
                return Vec::new();
            };
            CaretsFrom::Selection { anchor, head }
        };
        self.caret_step_from(replica, id, from, step)
    }

    pub(super) fn caret_step_from(
        &mut self,
        replica: &Replica,
        id: ObjectId,
        from: CaretsFrom,
        step: CaretStep,
    ) -> Vec<Out> {
        self.suggesting = None;
        let out = self.act_on(replica, id, Action::Carets { from, step });
        self.expect_carets(id);
        out
    }

    pub(super) fn expect_carets(&mut self, id: ObjectId) {
        self.multiple = Some(Multiple {
            id,
            pane: self.focus,
            serial: self.serial,
            confirmed: None,
        });
    }

    pub(super) fn take_carets(&mut self, replica: &Replica, applied: &Applied) {
        let Some(m) = &self.multiple else {
            return;
        };
        if applied.snapshot
            || self.file() != Some(m.id)
            || self.focus != m.pane
            || self.side.focused
        {
            self.clear_carets();
            return;
        }
        let answer = applied
            .carets
            .as_ref()
            .filter(|a| a.serial == m.serial && a.id == m.id);
        let revision = answer.map(|a| a.revision).or(m.confirmed);
        if let Some(want) = revision
            && replica.doc(m.id).is_none_or(|d| d.head.revision != want)
        {
            self.clear_carets();
            let pane = &mut self.panes[self.focus];
            pane.place(pane.view().caret, false);
            self.said = Some("File changed. Select the matches again".into());
            return;
        }
        let Some(answer) = answer else {
            return;
        };
        let Some(primary) = answer.spans.get(answer.primary as usize) else {
            self.clear_carets();
            return;
        };
        let place = |(line, col): (u32, u32)| (line, col as usize);
        let pane = &mut self.panes[self.focus];
        pane.place(place(primary.from), false);
        pane.place(place(primary.to), primary.from != primary.to);
        pane.show_caret();
        pane.additional = answer
            .spans
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != answer.primary as usize)
            .map(|(_, m)| (place(m.from.min(m.to)), place(m.from.max(m.to))))
            .collect();
        if pane.additional.is_empty() {
            self.multiple = None;
        } else if let Some(m) = &mut self.multiple {
            m.confirmed = revision;
        }
    }

    pub(super) fn caret_input(&mut self, replica: &Replica, input: &Input) -> Option<Vec<Out>> {
        let multiple = self.multiple.is_some();
        // A page writes its own suggestions.
        if !multiple && (!self.tracking(replica) || self.page_marks(replica)) {
            return None;
        }
        let step = match input {
            Input::Text(text) => CaretStep::Insert(text.clone()),
            Input::Mouse {
                kind: MouseKind::Left | MouseKind::Drag,
                ..
            } => {
                self.clear_carets();
                return None;
            }
            Input::Mouse { .. } => return None,
            Input::Key { key, mods, .. } => {
                let shortcut = self.bindings.command(cellix_wire::key_event(*key, *mods));
                if matches!(shortcut, Some(Command::Copy | Command::Cut)) {
                    return Some(self.caret_step(
                        replica,
                        CaretStep::Clipboard {
                            cut: shortcut == Some(Command::Cut),
                        },
                    ));
                }
                if let Some(step) = shortcut.and_then(command) {
                    return Some(self.caret_step(replica, step));
                }
                let ctrl = mods.ctrl || mods.cmd;
                match key {
                    Key::Esc if multiple => {
                        self.clear_carets();
                        let pane = &mut self.panes[self.focus];
                        pane.place(pane.view().caret, false);
                        return Some(Vec::new());
                    }
                    Key::Char(c) if !ctrl && !mods.alt => CaretStep::Insert(c.to_string()),
                    Key::Backspace | Key::Delete if !ctrl && !mods.alt => CaretStep::Delete {
                        forward: *key == Key::Delete,
                    },
                    Key::Enter
                        if !ctrl
                            && !self.tracking(replica)
                            && replica.minor >= cellix_wire::state::NEWLINE_SINCE =>
                    {
                        CaretStep::Newline
                    }
                    Key::Enter if !ctrl => CaretStep::Insert("\n".into()),
                    Key::Tab if !ctrl => CaretStep::Insert(self.level(replica).unit()),
                    Key::Left | Key::Right | Key::Home | Key::End | Key::Up | Key::Down
                        if multiple && !mods.alt =>
                    {
                        CaretStep::Move {
                            key: *key,
                            ctrl,
                            extend: mods.shift,
                        }
                    }
                    _ => {
                        if !matches!(
                            shortcut,
                            Some(Command::Save | Command::Copy | Command::CommandPalette)
                        ) {
                            self.clear_carets();
                        }
                        return None;
                    }
                }
            }
        };
        Some(self.caret_step(replica, step))
    }
}
