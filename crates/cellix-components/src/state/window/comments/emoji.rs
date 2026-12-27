//! Search and pick without sending a key or paste to the document or agent.
use super::*;
use crate::emoji::Picker;
use cellix_input::Command;

impl Part {
    pub(super) fn remember(&mut self, emoji: &'static str) {
        self.recent_emoji.retain(|used| *used != emoji);
        self.recent_emoji.insert(0, emoji);
        self.recent_emoji.truncate(crate::emoji::QUICK.len());
    }

    pub(super) fn insert_emoji(&mut self, emoji: &'static str) {
        if let Some(writing) = self.writing.as_mut() {
            writing.draft.text.insert(emoji);
            self.reveal = true;
            self.remember(emoji);
        }
    }

    pub(super) fn take_suggestion(&mut self, index: usize, measure: &dyn Measure) {
        if let Some(emoji) = self
            .writing
            .as_mut()
            .and_then(|w| w.suggest(index, measure))
        {
            self.remember(emoji);
        }
    }
}

impl Window {
    pub(super) fn comment_emoji_input(
        &mut self,
        mut picker: Picker,
        input: &Input,
        measure: &dyn Measure,
    ) -> Vec<Out> {
        let mut out = Vec::new();
        match input {
            Input::Key { key: Key::Esc, .. } => return out,
            Input::Key {
                key: Key::Enter,
                repeat,
                ..
            } => {
                if !repeat && let Some(emoji) = picker.current() {
                    self.comments.insert_emoji(emoji);
                    return out;
                }
            }
            Input::Key { key, mods, .. } => {
                let event = cellix_wire::key_event(*key, *mods);
                match self.bindings.command(event) {
                    Some(command @ (Command::Copy | Command::Cut)) => {
                        if let Some(selected) = picker.query.selected() {
                            out.push(Out::Clipboard(selected.to_owned()));
                            if command == Command::Cut {
                                picker.paste("");
                            }
                        }
                    }
                    _ if picker.edit(event) => {}
                    _ if matches!(event.key, cellix_input::Key::Char(_))
                        && (event.mods.ctrl || event.mods.alt) => {}
                    _ => picker.key(event.key),
                }
            }
            Input::Text(text) => picker.paste(text),
            Input::Mouse {
                kind,
                x,
                y,
                steps,
                mods,
                ..
            } => {
                let at = (*x as u16, *y as u16);
                match kind {
                    MouseKind::ScrollUp | MouseKind::ScrollDown => {
                        let by = 3 * isize::from((*steps).max(1));
                        picker.scroll(if *kind == MouseKind::ScrollUp {
                            -by
                        } else {
                            by
                        });
                    }
                    MouseKind::Left | MouseKind::Drag => {
                        let drag = *kind == MouseKind::Drag;
                        if drag && !self.comments.emoji_drag {
                            self.comments.emoji = Some(picker);
                            return out;
                        }
                        if let Some(byte) = picker.place((*x, at.1), measure, drag) {
                            self.comments.emoji_drag = true;
                            let field = &mut picker.query;
                            if drag || mods.shift {
                                field.select(field.ends().0, byte);
                            } else {
                                match self.count_press(at) {
                                    1 => field.set_caret(byte),
                                    2 => field.select_word_at(byte),
                                    _ => field.select_line_at(byte),
                                }
                            }
                        } else if let Some(index) = picker.at(at.0, at.1) {
                            picker.selected = index;
                            if let Some(emoji) = picker.current() {
                                self.comments.insert_emoji(emoji);
                                return out;
                            }
                        } else if !picker.area().contains(at.0, at.1) {
                            return out;
                        }
                    }
                    MouseKind::Up => self.comments.emoji_drag = false,
                    _ => {}
                }
            }
        }
        self.comments.emoji = Some(picker);
        out
    }
}
