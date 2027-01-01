//! A language server answers later. Ask from the local caret and only
//! open its answer if this same view still wants to go there.
use super::{Applied, Out, Place, Replica, Window};
use cellix_wire::state::{Action, Definition, ObjectId, SHELL};

#[derive(Debug)]
pub(super) struct Jump {
    pub serial: u64,
    pane: usize,
    origin: ObjectId,
    revision: u64,
    from: Place,
    target: Option<Definition>,
    waiting_for_line: Option<ObjectId>,
}

impl Window {
    pub(super) fn ask_definition(&mut self, replica: &Replica) -> Vec<Out> {
        let Some(id) = self.file() else {
            return Vec::new();
        };
        let from = self.panes[self.focus].view().caret;
        let Some((revision, at)) = replica
            .doc(id)
            .filter(|doc| doc.known && self.pending() == 0)
            .and_then(|doc| Some((doc.head.revision, doc.byte_at(from.0, from.1)?)))
        else {
            self.said = Some("Waiting for the file before looking up its definition".into());
            return Vec::new();
        };
        let out = self.act_on(replica, id, Action::Definition { at });
        self.definition = Some(Jump {
            serial: self.serial,
            pane: self.focus,
            origin: id,
            revision,
            from,
            target: None,
            waiting_for_line: None,
        });
        self.said = Some("Looking for the definition…".into());
        out
    }

    pub(super) fn follow_definition(&mut self, replica: &Replica, applied: &Applied) -> Vec<Out> {
        let Some(mut jump) = self.definition.take() else {
            return Vec::new();
        };
        if applied.snapshot || self.focus != jump.pane || self.side.focused || self.pending() != 0 {
            return Vec::new();
        }
        if let Some(opened) = jump.waiting_for_line {
            if self.file() != Some(opened) {
                return Vec::new();
            }
        } else if self.file() != Some(jump.origin)
            || self.panes[self.focus].view().caret != jump.from
            || replica
                .doc(jump.origin)
                .is_none_or(|d| d.head.revision != jump.revision)
        {
            self.said = None;
            return Vec::new();
        }
        if jump.target.is_none() {
            let Some((_, result)) = applied
                .definition
                .as_ref()
                .filter(|(serial, _)| *serial == jump.serial)
            else {
                self.definition = Some(jump);
                return Vec::new();
            };
            let to = match result {
                Ok(to) => to,
                Err(why) => {
                    self.said = Some(why.clone());
                    return Vec::new();
                }
            };
            jump.target = Some(to.clone());
            if !replica.shell.tabs.iter().any(|t| t.path == to.path) {
                let out = self.act_on(replica, SHELL, Action::Open(to.path.clone()));
                jump.serial = self.serial;
                self.definition = Some(jump);
                return out;
            }
        }
        let to = jump.target.as_ref().unwrap();
        let Some(id) = replica
            .shell
            .tabs
            .iter()
            .find(|t| t.path == to.path)
            .map(|t| t.id)
        else {
            if replica.through < jump.serial {
                self.definition = Some(jump);
            } else {
                self.said = Some("Could not open the definition".into());
            }
            return Vec::new();
        };
        let doc = replica.doc(id).filter(|d| d.known);
        let line = doc.map_or(to.line, |d| to.line.min(d.head.lines.saturating_sub(1)));
        if jump.waiting_for_line.is_none() {
            self.mark_jump(replica);
        }
        self.pick(Some(id));
        let pane = &mut self.panes[self.focus];
        let column = doc.and_then(|d| d.line(line)).map(|text| {
            if to.utf16 {
                let mut left = to.column as usize;
                text.chars()
                    .take_while(|c| {
                        let Some(rest) = left.checked_sub(c.len_utf16()) else {
                            return false;
                        };
                        left = rest;
                        true
                    })
                    .count()
            } else {
                to.column as usize
            }
        });
        pane.place((line, column.unwrap_or(0)), false);
        pane.show_caret();
        if column.is_some() {
            self.said = None;
        } else {
            jump.waiting_for_line = Some(id);
            self.definition = Some(jump);
        }
        Vec::new()
    }
}
