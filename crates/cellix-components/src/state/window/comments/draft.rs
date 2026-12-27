//! An unsent draft belongs to this window. A refusal, lost connection or
//! replacement of the original card must never discard the person's words.
use super::*;
use cellix_input::Command;
use cellix_wire::comments::{Card, Write};
use cellix_wire::state::{Outcome, Reply};
use threads::Draft;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Writing {
    pub(super) original: Card,
    pub(super) draft: Draft,
    mode: Write,
    pending: Option<(u64, String, String)>,
    stale: bool,
}

impl Writing {
    pub(super) fn hint(&self, shown: &Shown) -> Option<&'static str> {
        if self.pending.is_some() {
            Some("Saving…")
        } else if !self.current(shown) {
            Some("Comment changed. Copy draft or press Esc.")
        } else {
            None
        }
    }

    pub(super) fn suggest(&mut self, index: usize, measure: &dyn Measure) -> Option<&'static str> {
        if !measure.shows_emoji() {
            return None;
        }
        let found = threads::suggested(&self.draft, threads::View::default());
        let field = &mut self.draft.text;
        let caret = field.caret();
        if let Some((emoji, _)) = found.get(index)
            && let Some((colon, _)) = crate::emoji::open_code(field, caret)
        {
            field.replace(colon, caret, emoji);
            return Some(emoji);
        }
        None
    }

    fn current(&self, shown: &Shown) -> bool {
        !self.stale
            && shown
                .card(self.original.thread.id)
                .is_some_and(|c| c.revision == self.original.revision)
    }

    pub(crate) fn disconnected(mut self) -> Self {
        self.stale = true;
        self.pending = None;
        self
    }
}

impl Window {
    pub(crate) fn begin_comment(&mut self, replica: &Replica, id: u32, revision: u64, mode: Write) {
        if replica.minor < cellix_wire::comments::WRITE_SINCE {
            self.said = Some("Update Cellix to write replies here".into());
            return;
        }
        let Some(card) = replica
            .comments
            .as_ref()
            .and_then(|s| s.card(id))
            .filter(|card| card.revision == revision)
        else {
            self.said = Some("That comment has changed. Check it again".into());
            return;
        };
        let Some(draft) = Draft::on_card(&card.thread, mode) else {
            self.said = Some("These words can't be edited".into());
            return;
        };
        self.side.focused = true;
        self.comments.lit = Some(id);
        self.comments.reveal = true;
        self.comments.draft_number += 1;
        self.comments.can_attach = replica.minor >= cellix_wire::comments::BROWSE_SINCE;
        self.comments.writing = Some(Writing {
            original: card.clone(),
            draft,
            mode,
            pending: None,
            stale: false,
        });
    }

    fn stop_writing(&mut self) {
        self.comments.writing = None;
        self.comments.pictures.clear_draft();
        self.comments.emoji = None;
        self.comments.reveal = false;
        self.side.focused = self.compact();
    }

    fn send_comment(&mut self, replica: &Replica) -> Vec<Out> {
        if self.pastes.attaching(self.comments.draft_number) {
            self.said = Some(super::super::paste::WAIT_FOR_PICTURE.into());
            return Vec::new();
        }
        let Some(writing) = self.comments.writing.as_ref() else {
            return Vec::new();
        };
        if writing.pending.is_some() {
            return Vec::new();
        }
        let Some(shown) = replica.comments.as_ref().filter(|s| writing.current(s)) else {
            self.said = Some("Comment changed. Copy your draft or press Esc to cancel".into());
            return Vec::new();
        };
        let text = writing.draft.text.text().to_owned();
        if text.trim().is_empty() {
            self.said = Some("Enter some text or press Esc to cancel".into());
            return Vec::new();
        }
        let press = cellix_wire::comments::Press::Write {
            mode: writing.mode,
            text: text.clone(),
            kind: (writing.mode == Write::Edit
                && writing.draft.kind != writing.original.thread.kind)
                .then(|| writing.draft.kind.clone()),
        };
        let out = self.comment_action(replica, shown, writing.original.thread.id, press);
        if !out.is_empty()
            && let Some(writing) = self.comments.writing.as_mut()
        {
            writing.pending = Some((self.serial, text, writing.draft.kind.clone()));
        }
        out
    }

    pub(crate) fn comment_reply(&mut self, reply: &Reply) {
        let Some(writing) = self.comments.writing.as_mut() else {
            return;
        };
        if !writing
            .pending
            .as_ref()
            .is_some_and(|(serial, ..)| *serial == reply.serial)
        {
            return;
        }
        let (_, sent, kind) = writing.pending.take().unwrap();
        if reply.outcome != Outcome::Done {
            self.said = reply.correction.clone();
            return;
        }
        if writing.draft.text.text() != sent || writing.draft.kind != kind {
            writing.stale = true;
            self.said = Some("Earlier words saved. Copy your new draft before leaving".into());
        } else {
            self.stop_writing();
        }
    }

    /// Take all input while writing. Scrolling and caret placement stay
    /// local, and a paste, including newlines, never submits the form.
    pub(crate) fn comment_draft_input(
        &mut self,
        replica: &Replica,
        input: &Input,
        measure: &dyn Measure,
    ) -> Vec<Out> {
        if let Some(picker) = self.comments.emoji.take() {
            return self.comment_emoji_input(picker, input, measure);
        }
        let mut out = Vec::new();
        if !self.side.shows(Panel::Comments) || self.layout().side.is_none() {
            self.side.show(Panel::Comments, true);
        }
        match input {
            Input::Key { key: Key::Esc, .. } => self.stop_writing(),
            Input::Key {
                key: Key::Enter,
                mods,
                repeat,
            } if !mods.shift && !mods.alt => {
                if !repeat {
                    return self.send_comment(replica);
                }
            }
            Input::Key { key: Key::Tab, .. } => {
                self.comments.take_suggestion(0, measure);
                self.comments.reveal = true;
            }
            Input::Key { key, mods, .. } => {
                let event = cellix_wire::key_event(*key, *mods);
                let command = self.bindings.command(event);
                let field = &mut self.comments.writing.as_mut().unwrap().draft.text;
                if *key == Key::Enter {
                    field.insert("\n");
                } else if matches!(command, Some(Command::Copy | Command::Cut)) {
                    if let Some(selected) = field.selected() {
                        out.push(Out::Clipboard(selected.to_owned()));
                        if command == Some(Command::Cut) {
                            field.delete_selection();
                        }
                    }
                } else {
                    field.key_as(event, command);
                    if *key == Key::Char(':')
                        && measure.shows_emoji()
                        && let Some(emoji) = crate::emoji::close_code_in(field)
                    {
                        self.comments.remember(emoji);
                    }
                }
                self.comments.reveal = true;
            }
            Input::Text(text) => {
                self.comments
                    .writing
                    .as_mut()
                    .unwrap()
                    .draft
                    .text
                    .insert(text);
                self.comments.reveal = true;
            }
            Input::Mouse {
                kind: MouseKind::ScrollUp | MouseKind::ScrollDown,
                steps,
                ..
            } => {
                self.comments.scroll(
                    matches!(
                        input,
                        Input::Mouse {
                            kind: MouseKind::ScrollDown,
                            ..
                        }
                    ),
                    3 * usize::from((*steps).max(1)),
                );
            }
            Input::Mouse {
                kind: kind @ (MouseKind::Left | MouseKind::Drag),
                x,
                y,
                mods,
                ..
            } => {
                let Some(area) = self.layout().side else {
                    return out;
                };
                let pane = panel(area);
                let Some(shown) = &replica.comments else {
                    return out;
                };
                if !pane.contains(*x as u16, *y as u16) {
                    return out;
                }
                let (hit, at, origin) = self.comments.with_list(
                    shown,
                    path(self, replica).as_deref(),
                    self.compact(),
                    (area, measure),
                    |list| {
                        let top = self.comments.top;
                        let hit = (*kind == MouseKind::Left)
                            .then(|| threads::hit(pane, list, top, (*x, *y as u16, *y), measure))
                            .flatten();
                        let position = (*x as u16, *y as u16);
                        let origin = if matches!(hit, Some(Press::Emoji | Press::AddPicture)) {
                            threads::emoji_origin(pane, list, top, position, measure)
                        } else {
                            position
                        };
                        (
                            hit,
                            threads::input_place(pane, list, top, (*x, *y as u16), measure, false),
                            origin,
                        )
                    },
                );
                match hit {
                    Some(Press::Send) => return self.send_comment(replica),
                    Some(Press::Cancel) => self.stop_writing(),
                    Some(Press::DraftKind(kind)) => {
                        let draft = &mut self.comments.writing.as_mut().unwrap().draft;
                        draft.kind = if draft.kind == kind {
                            String::new()
                        } else {
                            kind.into()
                        };
                    }
                    Some(Press::Suggested(index)) => {
                        self.comments.take_suggestion(index, measure);
                        self.comments.reveal = true;
                    }
                    Some(Press::Quick(index)) => {
                        if let Some(&emoji) =
                            crate::emoji::quick(&self.comments.recent_emoji).get(index)
                        {
                            self.comments.insert_emoji(emoji);
                        }
                    }
                    Some(Press::AddPicture) if self.comments.can_attach => {
                        self.card_menu(
                            origin,
                            vec![
                                Item::new("From This Project…", LinkPick::ProjectPicture),
                                Item::new("Paste from Clipboard", LinkPick::ClipboardPicture),
                            ],
                            measure,
                        );
                    }
                    Some(Press::Emoji) => {
                        let screen = Rect::new(0, 0, self.size.0, self.size.1);
                        let first = crate::emoji::quick(&self.comments.recent_emoji);
                        let picker = crate::emoji::Picker::new(origin, screen, &first);
                        self.comments.emoji_drag = false;
                        self.comments.emoji = Some(if measure.in_cells() {
                            picker.named()
                        } else {
                            picker
                        });
                    }
                    _ => {
                        if let Some(at) = at {
                            let extend = *kind == MouseKind::Drag || mods.shift;
                            let clicks = if extend {
                                0
                            } else {
                                self.count_press((*x as u16, *y as u16))
                            };
                            let text = &mut self.comments.writing.as_mut().unwrap().draft.text;
                            match clicks {
                                0 => text.select(text.ends().0, at),
                                2 => text.select_word_at(at),
                                3 => text.select_line_at(at),
                                _ => text.set_caret(at),
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        out
    }
}
