//! Whole-file questions the command palette and the conflict cards ask on
//! the input thread for small files. A rope snapshot is cheap to hand off.
//! Only one scan per editor can run, even during a burst of typing.
use super::{Change, Editor, Rc, Rect, Selection, changes};
use cellix_review::conflict::{Conflict, conflicts};
use std::sync::mpsc::{self, Receiver};

struct Found {
    revision: u64,
    conflicts: Vec<Conflict>,
    suggestions: Vec<Change>,
}

// Windows that different views of one editor can have on screen together.
// A single last-window cache would make two scrolled clients repaint each other.
type Window = (usize, Rc<[super::Span]>);

struct Jump {
    line: usize,
    column: usize,
    length: usize,
    area: Rect,
    centred: bool,
}

#[derive(Default)]
pub(super) struct Scan {
    jump: Option<Jump>,
    pending: Option<Receiver<Found>>,
    colours: std::cell::RefCell<(u64, Vec<Window>)>,
    simple: std::cell::Cell<Option<(u64, usize, bool)>>,
    revision: Option<u64>,
    conflicts: Rc<Vec<Conflict>>,
}

impl Editor {
    /// A link can open a file at a line the reader hasn't reached yet.
    pub(crate) fn jump_to(
        &mut self,
        line: usize,
        column: usize,
        length: usize,
        area: Rect,
        centred: bool,
    ) {
        if self.buffer.incomplete() && line >= self.buffer.rope().len_lines().saturating_sub(1) {
            self.restore_view = None;
            self.scan.jump = Some(Jump {
                line,
                column,
                length,
                area,
                centred,
            });
            return;
        }
        let start = self.buffer.position(line, column);
        self.selections.set_single(Selection {
            anchor: start,
            head: (start + length).min(self.buffer.rope().len_chars()),
            goal: None,
        });
        if centred {
            self.reveal_centred(area);
        } else {
            self.reveal(area);
        }
    }

    pub(crate) fn poll_read(&mut self) -> std::io::Result<bool> {
        if !self.buffer.poll_load()? {
            return Ok(false);
        }
        if self.buffer.is_dirty() || self.selections.primary().head != 0 || self.top != 0 {
            self.restore_view = None;
            self.scan.jump = None;
        }
        if self.buffer.incomplete() {
            // The tail may already have arrived with the prefix.
            crate::wake::poke();
        } else if let Some(j) = self.scan.jump.take() {
            self.jump_to(j.line, j.column, j.length, j.area, j.centred);
        } else if let Some((cursor, top)) = self.restore_view.take() {
            self.selections.set_single(Selection::cursor(
                cursor.min(self.buffer.rope().len_chars()),
            ));
            self.top = top;
        }
        Ok(true)
    }

    pub(super) fn simple_line(&self, line: usize) -> bool {
        if !self.hints.is_empty() {
            return false;
        }
        let revision = self.buffer.revision();
        if let Some((r, l, simple)) = self.scan.simple.get()
            && r == revision
            && l == line
        {
            return simple;
        }
        let row = self.buffer.rope().line(line);
        let simple = row
            .slice(..self.line_len(line))
            .chunks()
            .all(|s| s.bytes().all(|b| (32..=126).contains(&b)));
        self.scan.simple.set(Some((revision, line, simple)));
        simple
    }

    pub(super) fn keep_colours(&self, revision: u64, spans: Vec<super::Span>) {
        let mut colours = self.scan.colours.borrow_mut();
        if colours.0 != revision {
            colours.0 = revision;
            colours.1.clear();
        }
        if colours.1.len() == 8 {
            colours.1.remove(0);
        }
        colours.1.push((self.asked.get().1, spans.into()));
        self.asked.set((u64::MAX, 0));
    }

    pub(super) fn large_colours(
        &self,
        first_line: usize,
        path: &std::path::Path,
    ) -> Rc<[super::Span]> {
        let rope = self.buffer.rope();
        let start = rope.line_to_char(first_line);
        let left = self.left();
        let at = if left > 4096 && self.simple_line(first_line) {
            start + left.min(self.line_len(first_line))
        } else {
            start
        };
        (self.colour_window(at, path)).map_or_else(Rc::default, |(_, spans)| spans)
    }

    /// The window of a large file's colours that holds char `at`, by the char it starts at,
    /// once the worker has it; asked of it otherwise, one window at a time.
    pub(super) fn colour_window(
        &self,
        at: usize,
        path: &std::path::Path,
    ) -> Option<(usize, Rc<[super::Span]>)> {
        let rope = self.buffer.rope();
        let revision = self.buffer.revision();
        let from = (at / 8192).saturating_sub(1) * 8192;
        let colours = self.scan.colours.borrow();
        if colours.0 == revision
            && let Some((_, spans)) = colours.1.iter().find(|(offset, _)| *offset == from)
        {
            return Some((from, spans.clone()));
        }
        // One request at a time for this revision. A finished window wakes
        // every view, including one still waiting for its own colours.
        if self.asked.get().0 != revision {
            self.asked.set((revision, from));
            let to = rope.len_chars().min(from + super::MAX_INLINE_HIGHLIGHT);
            self.worker.get_or_init(super::Worker::default).request_at(
                path,
                rope.slice(from..to).to_string(),
                revision,
                rope.char_to_byte(from),
            );
        }
        None
    }

    pub(crate) fn large_conflicts(&self) -> Rc<Vec<Conflict>> {
        if self.scan.revision == Some(self.buffer.revision()) {
            self.scan.conflicts.clone()
        } else {
            Rc::default()
        }
    }

    pub(crate) fn poll_scan(&mut self) -> bool {
        if self.buffer.incomplete() || !self.large() {
            return false;
        }
        let revision = self.buffer.revision();
        if self.scan.revision == Some(revision) {
            return false;
        }
        if let Some(pending) = &self.scan.pending {
            match pending.try_recv() {
                Ok(found) if found.revision == revision => {
                    self.scan.pending = None;
                    self.scan.revision = Some(revision);
                    self.scan.conflicts = Rc::new(found.conflicts);
                    self.suggestions
                        .replace(Some((revision, found.suggestions.into())));
                    return true;
                }
                Err(mpsc::TryRecvError::Empty) => return false,
                _ => self.scan.pending = None,
            }
        }
        let (send, receive) = mpsc::channel();
        self.scan.pending = Some(receive);
        let rope = self.buffer.rope().clone();
        let writing = self.has_page() && self.dialect().is_writing();
        let syntax = self.syntax();
        std::thread::spawn(move || {
            // Even across a chunk boundary one half of a seven-character
            // marker contains three signs. Ordinary comparisons need no copy.
            let conflict = rope.chunks().any(|s| s.contains("<<<"));
            let marks = writing && rope.chunks().any(|s| s.contains(['{', '\\']));
            let text = if conflict || marks {
                rope.to_string()
            } else {
                String::new()
            };
            let found = Found {
                revision,
                conflicts: if conflict {
                    conflicts(&text)
                } else {
                    Vec::new()
                },
                suggestions: if marks {
                    changes::find(&text, syntax)
                } else {
                    Vec::new()
                },
            };
            if send.send(found).is_ok() {
                crate::wake::poke();
            }
        });
        false
    }
}
