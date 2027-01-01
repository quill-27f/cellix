//! While a program starts, no input belongs to the file behind the
//! palette or to a previously selected terminal. Release it only for the
//! matching launch acknowledgment.

use cellix_wire::state::{Action, Outcome, Reply};
use cellix_wire::{Input, Key, Mods, MouseKind, Paste};

use super::{Applied, Out, Replica, Window, program, question};

enum Held {
    Key(Key, Mods),
    Paste(Paste),
}

pub(super) struct Launch {
    serial: u64,
    held: Vec<Held>,
    bytes: usize,
    overflow: bool,
}

impl std::fmt::Debug for Launch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Launch")
            .field("serial", &self.serial)
            .field("count", &self.held.len())
            .finish()
    }
}

impl Launch {
    pub fn new(serial: u64) -> Self {
        Self {
            serial,
            held: Vec::new(),
            bytes: 0,
            overflow: false,
        }
    }

    /// Bound a slow launch. Never send a partial command after an overflow.
    fn push(&mut self, held: Held, bytes: usize) {
        self.bytes = self.bytes.saturating_add(bytes);
        if self.held.len() >= 4096 || self.bytes > 16 * 1024 * 1024 {
            self.overflow = true;
            self.held.clear();
        }
        if !self.overflow {
            self.held.push(held);
        }
    }

    pub fn paste(&mut self, paste: Paste) {
        let bytes = match &paste {
            Paste::Text(s) => s.len(),
            Paste::Picture(p) => p.bytes.len(),
            Paste::Paths(p) => p.iter().map(String::len).sum(),
            Paste::Files(f) => f.iter().map(|x| x.bytes.len() + x.name.len()).sum(),
        };
        self.push(Held::Paste(paste), bytes);
    }

    /// A deliberate press elsewhere returns control to the visible window.
    pub fn hold(&mut self, input: &Input) -> bool {
        match input {
            Input::Key { key, mods, .. } => self.push(Held::Key(*key, *mods), 0),
            Input::Text(text) => {
                for key in program::typed_keys(text) {
                    self.push(Held::Key(key, Mods::default()), 0);
                    if self.overflow {
                        break;
                    }
                }
            }
            Input::Mouse {
                kind: MouseKind::Left | MouseKind::Right | MouseKind::Middle,
                ..
            } => return false,
            Input::Mouse { .. } => {}
        }
        true
    }
}

impl Window {
    pub(super) fn launch_reply(&mut self, reply: &Reply) {
        self.closing.take_if(|serial| *serial == reply.serial);
        if matches!(
            reply.outcome,
            Outcome::Rejected | Outcome::Conflict | Outcome::Unknown
        ) && self
            .launching
            .as_ref()
            .is_some_and(|p| p.serial == reply.serial)
        {
            self.launching = None;
        }
    }

    pub(super) fn finish_launch(&mut self, replica: &mut Replica, applied: &Applied) -> Vec<Out> {
        let Some(launch) = self.launching.take_if(|p| p.serial <= replica.through) else {
            return Vec::new();
        };
        if launch.overflow {
            self.said = Some("Too much input while opening the terminal. Nothing sent".into());
            return Vec::new();
        }
        if launch.held.is_empty() {
            return Vec::new();
        }
        let target = applied.launched.filter(|&(id, serial)| {
            serial == launch.serial
                && self.side.focused
                && self.side.active == Some(id)
                && question::asked(replica).is_none()
                && replica
                    .shell
                    .programs
                    .iter()
                    .any(|p| p.id == id && !p.exited)
        });
        let Some((id, _)) = target else {
            self.said =
                Some("Terminal launch wasn't confirmed. Nothing typed ahead was sent".into());
            return Vec::new();
        };
        let mut out = Vec::new();
        for held in launch.held {
            match held {
                Held::Key(key, mods) => {
                    out.extend(self.act_on(replica, id, Action::Key { key, mods }))
                }
                Held::Paste(paste) => out.extend(self.paste_program(replica, id, paste)),
            }
        }
        out
    }
}
