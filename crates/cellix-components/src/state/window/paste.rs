//! A state window owns its paste destination. The server may have to store
//! bytes first, but it never chooses a destination from another view's focus.

use cellix_render::Measure;
use cellix_wire::state::{Action, ObjectId};
use cellix_wire::{ClientMsg, Dropped, Paste, STORE_PASTE_SINCE};

use super::{Hit, Out, Place, Replica, Window, question};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Program(ObjectId),
    Document {
        id: ObjectId,
        pane: usize,
        caret: Place,
        anchor: Option<Place>,
        whole: Option<u64>,
    },
}

#[derive(Debug, Default)]
pub(super) struct Pastes {
    next: u64,
    waiting: Vec<(u64, Target)>,
}

fn joined(paths: &[String]) -> String {
    paths
        .iter()
        .map(|p| crate::terminal::shell_escaped(p))
        .collect::<Vec<_>>()
        .join(" ")
}

impl Window {
    fn paste_target(&self, replica: &Replica) -> Option<Target> {
        if question::asked(replica).is_some()
            || self.comments.writing.is_some()
            || self.project.focused()
            || self.palette.is_open()
            || self.go_to.is_some()
            || self.discard_prompt()
            || self.plan.feedback.is_some()
            || self.plan.choosing.is_some()
            || self.menu.is_some()
        {
            return None;
        }
        if self.side.focused && self.layout().side.is_some() {
            return self.side.active.map(Target::Program);
        }
        if self.over().is_some()
            || self.finding.as_ref().is_some_and(|f| f.focused)
            || !self.waiting.is_empty()
        {
            return None;
        }
        let id = self.active()?;
        let view = self.panes[self.focus].view();
        Some(Target::Document {
            id,
            pane: self.focus,
            caret: view.caret,
            anchor: view.anchor,
            whole: view.whole,
        })
    }

    /// The clipboard as read by this window, before anything is sent to the server.
    pub fn paste_data(
        &mut self,
        replica: &mut Replica,
        paste: Paste,
        measure: &dyn Measure,
    ) -> Vec<Out> {
        self.said = None;
        if let Paste::Text(text) = paste {
            return self.paste(replica, &text, measure);
        }
        if self.keeps_paste() {
            return Vec::new();
        }
        if let Some(launch) = self.launching.as_mut() {
            launch.paste(paste);
            return Vec::new();
        }
        let Some(target) = self.paste_target(replica) else {
            if let Paste::Paths(paths) = paste {
                return self.paste(replica, &joined(&paths), measure);
            }
            self.said = Some("Choose a file or terminal before pasting files".into());
            return Vec::new();
        };
        self.paste_at(replica, target, paste)
    }

    /// Drops follow the surface under the pointer, even with the keys in another pane.
    pub fn drop_items(
        &mut self,
        replica: &mut Replica,
        at: (f32, f32),
        items: &[Dropped],
    ) -> Vec<Out> {
        self.said = None;
        if items.is_empty()
            || self.launching.is_some()
            || self.keeps_paste()
            || question::asked(replica).is_some()
            || self.comments.writing.is_some()
            || self.project.focused()
            || self.palette.is_open()
            || self.go_to.is_some()
            || self.discard_prompt()
            || self.plan.feedback.is_some()
            || self.plan.choosing.is_some()
            || self.menu.is_some()
        {
            return Vec::new();
        }
        if !(0.0..f32::from(self.size.0)).contains(&at.0)
            || !(0.0..f32::from(self.size.1)).contains(&at.1)
        {
            return Vec::new();
        }
        let (x, y) = (at.0 as u16, at.1 as u16);
        let target = match self.hit(x, y) {
            Some(Hit::Program(id)) => Some(Target::Program(id)),
            _ if self
                .layout()
                .side
                .is_some_and(|side| side.body.contains(x, y)) =>
            {
                self.side.active.map(Target::Program)
            }
            Some(Hit::Text { pane, line, column }) => {
                self.focus = pane;
                self.side.focused = false;
                if let Some(find) = &mut self.finding {
                    find.focused = false;
                }
                self.panes[pane].place((line, column), false);
                self.clamp(replica);
                self.paste_target(replica)
            }
            _ => None,
        };
        let Some(target) = target else {
            self.said = Some("Drop on a file or terminal".into());
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut paths = Vec::new();
        let mut files = Vec::new();
        for item in items {
            match item {
                Dropped::Text(text) => {
                    out.extend(self.paste_at(replica, target, Paste::Text(text.clone())))
                }
                Dropped::Path(path) => paths.push(path.clone()),
                Dropped::File(file) => files.push(file.clone()),
            }
        }
        if !paths.is_empty() {
            out.extend(self.paste_at(replica, target, Paste::Paths(paths)));
        }
        if !files.is_empty() {
            let target = match target {
                Target::Program(_) => target,
                _ => self.paste_target(replica).unwrap_or(target),
            };
            out.extend(self.paste_at(replica, target, Paste::Files(files)));
        }
        out
    }

    pub(super) fn paste_program(
        &mut self,
        replica: &mut Replica,
        id: ObjectId,
        paste: Paste,
    ) -> Vec<Out> {
        if !replica
            .shell
            .programs
            .iter()
            .any(|tab| tab.id == id && !tab.exited)
        {
            return Vec::new();
        }
        if let Some(part) = self.programs.iter_mut().find(|p| p.id == id) {
            part.at_screen();
        }
        self.paste_at(replica, Target::Program(id), paste)
    }

    fn paste_at(&mut self, replica: &mut Replica, target: Target, paste: Paste) -> Vec<Out> {
        let text = match paste {
            Paste::Text(text) => text,
            Paste::Paths(paths) => {
                let names = joined(&paths);
                if matches!(target, Target::Program(_)) && names.chars().any(char::is_control) {
                    self.said =
                        Some("A file name contains a control character. Nothing pasted".into());
                    return Vec::new();
                }
                names
            }
            Paste::Picture(_) | Paste::Files(_) => {
                if replica.minor < STORE_PASTE_SINCE {
                    self.said =
                        Some("Update the server to paste pictures and files in this window".into());
                    return Vec::new();
                }
                if self.pastes.waiting.len() >= super::WAITING_MOST {
                    self.said = Some("Wait for the other files to finish uploading".into());
                    return Vec::new();
                }
                self.pastes.next += 1;
                let number = self.pastes.next;
                self.pastes.waiting.push((number, target));
                return vec![Out::Send(ClientMsg::StorePaste { number, paste })];
            }
        };
        if text.is_empty() {
            return Vec::new();
        }
        match target {
            Target::Program(id) => self.act_on(replica, id, Action::Paste(text)),
            Target::Document { .. } => {
                self.document_input(replica, &cellix_wire::Input::Text(text))
            }
        }
    }

    pub(crate) fn stored_paste(
        &mut self,
        replica: &mut Replica,
        number: u64,
        paths: Vec<String>,
        warning: Option<String>,
    ) -> Vec<Out> {
        let Some(index) = self.pastes.waiting.iter().position(|(id, _)| *id == number) else {
            return Vec::new();
        };
        let (_, target) = self.pastes.waiting.remove(index);
        if paths.is_empty() {
            self.said = warning;
            return Vec::new();
        }
        if matches!(target, Target::Document { .. }) && self.paste_target(replica) != Some(target) {
            self.said = Some("The selection changed. Files kept in .cellix/pasted".into());
            return Vec::new();
        }
        let out = self.paste_at(replica, target, Paste::Paths(paths));
        // Desktop can split one large drop across messages. Advance only
        // the requests made at the same selection, never one in another tab.
        if matches!(target, Target::Document { .. })
            && let Some(after) = self.paste_target(replica)
        {
            for (_, destination) in &mut self.pastes.waiting {
                if *destination == target {
                    *destination = after;
                }
            }
        }
        if let Some(why) = warning {
            self.said = Some(why);
        }
        out
    }
}
