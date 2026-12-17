use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use ropey::Rope;

use crate::selection::{Selection, Selections, is_word, line_len};

/// How many changes the journal keeps, and how many bytes of their text.
const JOURNAL_MOST: usize = 1024;
const JOURNAL_BYTES: usize = 1 << 20;

/// One change of the text in UTF-8 bytes, as a window holding part of it applies it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Splice {
    /// The revision it made. One revision can make several, applied in order.
    pub revision: u64,
    pub at: usize,
    pub remove: usize,
    pub insert: String,
    /// Lines in the text after it, as `Rope::len_lines` counts them.
    pub lines: usize,
}

#[derive(Clone, Debug)]
struct Edit {
    at: usize,
    removed: String,
    inserted: String,
}

#[derive(Clone, Debug)]
struct Txn {
    edits: Vec<Edit>,
    before: Selections,
    after: Selections,
    typing: bool,
}

/// A text document with undo history and an optional file behind it.
#[derive(Clone, Debug, Default)]
pub struct Buffer {
    rope: Rope,
    loading: Option<crate::loading::Loading>,
    path: Option<PathBuf>,
    undo: Vec<Txn>,
    redo: Vec<Txn>,
    /// History length at the last save, or None once that state is unreachable.
    saved_at: Option<usize>,
    disk_mtime: Option<SystemTime>,
    revision: u64,
    /// The latest changes, for windows that hold part of the text (`splices_since`).
    journal: std::collections::VecDeque<Splice>,
    journal_bytes: usize,
    /// Changes after this revision are all in the journal.
    journal_floor: u64,
    /// Shown, never changed: edits do nothing, as on a copy of an agent's transcript. It can
    /// still be read again from disk.
    pub read_only: bool,
}

impl Buffer {
    pub fn from_text(text: &str) -> Self {
        Self {
            rope: Rope::from_str(text),
            saved_at: Some(0),
            ..Self::default()
        }
    }

    pub fn open(path: &Path) -> io::Result<Self> {
        let mut buffer = Self::from_text(&fs::read_to_string(path)?);
        buffer.disk_mtime = fs::metadata(path)?.modified().ok();
        buffer.path = Some(path.to_path_buf());
        Ok(buffer)
    }

    /// Reads the prefix first and the remainder in the background. Until both
    /// arrive no save, including autosave, can replace the original with a prefix.
    pub fn opening(path: &Path, wake: fn()) -> io::Result<Self> {
        let file = fs::File::open(path)?;
        Ok(Self {
            path: Some(path.to_owned()),
            disk_mtime: file.metadata()?.modified().ok(),
            loading: Some(crate::loading::Loading::start(file, wake)?),
            ..Self::from_text("")
        })
    }

    pub fn incomplete(&self) -> bool {
        self.loading.is_some()
    }

    /// The new text comes after any edits already made. Their character
    /// offsets and undo records still refer to the same part of the rope.
    pub fn poll_load(&mut self) -> io::Result<bool> {
        let Some(piece) = crate::loading::Loading::take(&mut self.loading)? else {
            return Ok(false);
        };
        self.rope.append(piece);
        self.revision += 1;
        self.forget_journal();
        Ok(true)
    }

    /// Opens a file through something that reads it into other text, like a notebook.
    pub fn open_as(path: &Path, text: &str) -> io::Result<Self> {
        let mut buffer = Self::from_text(text);
        buffer.disk_mtime = fs::metadata(path)?.modified().ok();
        buffer.path = Some(path.to_path_buf());
        Ok(buffer)
    }

    pub fn rope(&self) -> &Rope {
        &self.rope
    }

    /// The changes made after `revision`, in order, or none when the journal doesn't reach
    /// back that far, as after a reload: the text is then to be read again.
    pub fn splices_since(&self, revision: u64) -> Option<impl Iterator<Item = &Splice>> {
        (revision >= self.journal_floor && revision <= self.revision)
            .then(|| self.journal.iter().filter(move |s| s.revision > revision))
    }

    /// Notes a change just made at byte `at`, at the current revision.
    fn note(&mut self, at: usize, removed: &str, inserted: &str) {
        let splice = Splice {
            revision: self.revision,
            at,
            remove: removed.len(),
            insert: inserted.to_string(),
            lines: self.rope.len_lines(),
        };
        self.journal_bytes += splice.insert.len();
        self.journal.push_back(splice);
        while self.journal.len() > JOURNAL_MOST || self.journal_bytes > JOURNAL_BYTES {
            let Some(gone) = self.journal.pop_front() else {
                break;
            };
            self.journal_bytes -= gone.insert.len();
            self.journal_floor = gone.revision;
        }
    }

    /// The text changed in a way not kept as splices.
    fn forget_journal(&mut self) {
        self.journal.clear();
        self.journal_bytes = 0;
        self.journal_floor = self.revision;
    }

    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    /// Changes whenever the text does, so views can cache derived data.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn set_path(&mut self, path: PathBuf) {
        self.path = Some(path);
    }

    pub fn is_dirty(&self) -> bool {
        self.saved_at != Some(self.undo.len())
    }

    pub fn save(&mut self) -> io::Result<()> {
        self.save_as(&self.rope.to_string())
    }

    /// Saves `text` as what this buffer stands for on disk.
    pub fn save_as(&mut self, text: &str) -> io::Result<()> {
        if self.incomplete() {
            return Err(io::Error::other("The file hasn't finished loading"));
        }
        let path = self
            .path
            .as_ref()
            .ok_or_else(|| io::Error::other("buffer has no file"))?;
        // Write beside the target and rename, so a crash can't truncate the file.
        let tmp = path.with_extension("cellix-tmp");
        fs::write(&tmp, text)?;
        if let Ok(meta) = fs::metadata(path) {
            fs::set_permissions(&tmp, meta.permissions())?;
        }
        fs::rename(&tmp, path)?;
        self.disk_mtime = fs::metadata(path)?.modified().ok();
        self.saved_at = Some(self.undo.len());
        Ok(())
    }

    /// True when the file on disk is newer than what this buffer loaded or saved.
    pub fn changed_on_disk(&self) -> bool {
        if self.incomplete() {
            return false;
        }
        let Some(path) = &self.path else { return false };
        let on_disk = fs::metadata(path).and_then(|m| m.modified()).ok();
        on_disk.is_some() && on_disk != self.disk_mtime
    }

    /// Treats the file on disk as seen, so its change is reported once.
    pub fn acknowledge_disk(&mut self) {
        if let Some(path) = &self.path {
            self.disk_mtime = fs::metadata(path).and_then(|m| m.modified()).ok();
        }
    }

    /// Replaces the contents from disk. The reload itself can be undone.
    pub fn reload(&mut self, selections: &mut Selections) -> io::Result<()> {
        let path = self
            .path
            .clone()
            .ok_or_else(|| io::Error::other("buffer has no file"))?;
        let text = fs::read_to_string(&path)?;
        self.reload_as(selections, text)
    }

    /// Replaces the contents with what the file on disk comes to.
    pub fn reload_as(&mut self, selections: &mut Selections, text: String) -> io::Result<()> {
        let path = self
            .path
            .clone()
            .ok_or_else(|| io::Error::other("buffer has no file"))?;
        self.loading = None;
        let before = selections.clone();
        self.push_edits(
            vec![Edit {
                at: 0,
                removed: self.rope.to_string(),
                inserted: String::new(),
            }],
            before.clone(),
        );
        self.rope = Rope::from_str(&text);
        self.revision += 1;
        self.forget_journal();
        let txn = self.undo.last_mut().expect("just pushed");
        txn.edits[0].inserted = text;
        selections.clamp(self.rope.len_chars());
        txn.after = selections.clone();
        self.saved_at = Some(self.undo.len());
        self.disk_mtime = fs::metadata(&path)?.modified().ok();
        Ok(())
    }

    /// Puts back edits that weren't saved, as one change that can be undone, so the buffer
    /// holds them and is unsaved again.
    pub fn restore_unsaved(&mut self, selections: &mut Selections, text: &str) {
        if self.loading.take().is_none() && self.rope == text {
            return;
        }
        let before = selections.clone();
        self.push_edits(
            vec![Edit {
                at: 0,
                removed: self.rope.to_string(),
                inserted: text.to_string(),
            }],
            before,
        );
        self.rope = Rope::from_str(text);
        self.revision += 1;
        self.forget_journal();
        selections.clamp(self.rope.len_chars());
        if let Some(txn) = self.undo.last_mut() {
            txn.after = selections.clone();
        }
    }

    fn push_edits(&mut self, edits: Vec<Edit>, before: Selections) {
        self.redo.clear();
        if self.saved_at.is_some_and(|at| at > self.undo.len()) {
            self.saved_at = None;
        }
        self.undo.push(Txn {
            edits,
            after: before.clone(),
            before,
            typing: false,
        });
    }

    /// Replaces each selection's range with what `text` returns for it.
    fn edit_each(
        &mut self,
        selections: &mut Selections,
        typing: bool,
        range: impl Fn(&Selection, &Rope) -> (usize, usize),
        text: impl Fn(usize) -> String,
    ) {
        if self.read_only {
            return;
        }
        self.revision += 1;
        let before = selections.clone();
        let mut edits = Vec::new();
        let mut placed = Vec::new();
        let mut shift = 0isize;
        for (i, s) in before.iter().enumerate() {
            let (start, end) = range(s, &self.rope);
            let at = (start as isize + shift) as usize;
            let removed: String = self.rope.slice(at..at + (end - start)).to_string();
            let inserted = text(i);
            let byte = self.rope.char_to_byte(at);
            self.rope.remove(at..at + (end - start));
            self.rope.insert(at, &inserted);
            self.note(byte, &removed, &inserted);
            let new_len = inserted.chars().count();
            placed.push(Selection::cursor(at + new_len));
            shift += new_len as isize - (end - start) as isize;
            edits.push(Edit {
                at,
                removed,
                inserted,
            });
        }
        selections.replace_all(placed);
        let merge = typing
            && self
                .undo
                .last()
                .is_some_and(|last| last.typing && last.after == before)
            && self.redo.is_empty()
            && self.saved_at != Some(self.undo.len());
        if merge {
            let last = self.undo.last_mut().expect("checked above");
            last.edits.extend(edits);
            last.after = selections.clone();
        } else {
            self.push_edits(edits, before);
            let last = self.undo.last_mut().expect("just pushed");
            last.after = selections.clone();
            last.typing = typing;
        }
    }

    /// Inserts typed text. Consecutive typing undoes as one step, except that a
    /// newline or space ends the current word's group.
    pub fn type_text(&mut self, selections: &mut Selections, text: &str) {
        let keeps_group = !text.contains(['\n', ' ']);
        let (owned, chars) = (text.to_string(), keeps_group);
        self.edit_each(
            selections,
            chars,
            |s, _| (s.start(), s.end()),
            |_| owned.clone(),
        );
    }

    /// Replaces each selection with `text`, as one undo step.
    pub fn replace(&mut self, selections: &mut Selections, text: &str) {
        let owned = text.to_string();
        self.edit_each(
            selections,
            false,
            |s, _| (s.start(), s.end()),
            |_| owned.clone(),
        );
    }

    /// Replaces each selection with its own text. `texts` must match their count.
    pub fn replace_each(&mut self, selections: &mut Selections, texts: &[String]) {
        assert_eq!(texts.len(), selections.len());
        self.edit_each(
            selections,
            false,
            |s, _| (s.start(), s.end()),
            |i| texts[i].clone(),
        );
    }

    pub fn delete_backward(&mut self, selections: &mut Selections) {
        self.edit_each(
            selections,
            false,
            |s, _| {
                if s.is_empty() {
                    (s.head.saturating_sub(1), s.head)
                } else {
                    (s.start(), s.end())
                }
            },
            |_| String::new(),
        );
    }

    pub fn delete_forward(&mut self, selections: &mut Selections) {
        self.edit_each(
            selections,
            false,
            |s, rope| {
                if s.is_empty() {
                    (s.head, (s.head + 1).min(rope.len_chars()))
                } else {
                    (s.start(), s.end())
                }
            },
            |_| String::new(),
        );
    }

    /// Replaces a char range directly, such as for an LSP rename or a rejected hunk.
    pub fn replace_range(
        &mut self,
        selections: &mut Selections,
        start: usize,
        end: usize,
        text: &str,
    ) {
        if self.read_only {
            return;
        }
        let owned = text.to_string();
        let one = Selections::single(Selection {
            anchor: start,
            head: end,
            goal: None,
        });
        let mut scratch = one;
        self.edit_each(
            &mut scratch,
            false,
            |s, _| (s.start(), s.end()),
            |_| owned.clone(),
        );
        self.undo.last_mut().expect("just pushed").before = selections.clone();
        selections.clamp(self.rope.len_chars());
        self.undo.last_mut().expect("just pushed").after = selections.clone();
    }

    /// Makes several changes as one undo step, as saving does to tidy a file. `edits` are
    /// (start, end, text) in chars of the text as it is, in order and apart. Selections move
    /// with the text around them.
    pub fn edit_ranges(&mut self, selections: &mut Selections, edits: &[(usize, usize, String)]) {
        if edits.is_empty() {
            return;
        }
        self.revision += 1;
        let before = selections.clone();
        let mut done = Vec::new();
        // From the end, so each range still means what it did.
        for (start, end, text) in edits.iter().rev() {
            let removed = self.rope.slice(*start..*end).to_string();
            let byte = self.rope.char_to_byte(*start);
            self.rope.remove(*start..*end);
            self.rope.insert(*start, text);
            self.note(byte, &removed, text);
            if start == end {
                selections.insert_after(*start, text.chars().count());
            } else {
                selections.shift((*start, *end), text.chars().count());
            }
            done.push(Edit {
                at: *start,
                removed,
                inserted: text.clone(),
            });
        }
        self.push_edits(done, before);
        self.undo.last_mut().expect("just pushed").after = selections.clone();
    }

    /// The char index of a line and column, clamped to the text.
    pub fn position(&self, line: usize, column: usize) -> usize {
        let line = line.min(self.rope.len_lines().saturating_sub(1));
        self.rope.line_to_char(line) + column.min(line_len(&self.rope, line))
    }

    /// Selects the word under a cursor, or the next match of the selected text. This is
    /// the Ctrl+D behaviour.
    pub fn select_next_match(&self, selections: &mut Selections) {
        let primary = selections.primary();
        if primary.is_empty() {
            let (start, end) = self.word_at(primary.head);
            if start < end {
                selections.set_single(Selection {
                    anchor: start,
                    head: end,
                    goal: None,
                });
            }
            return;
        }
        let needle = self.rope.slice(primary.start()..primary.end()).to_string();
        let haystack = self.rope.to_string();
        let byte_from = self.rope.char_to_byte(primary.end());
        let found = haystack[byte_from..]
            .find(&needle)
            .map(|i| i + byte_from)
            .or_else(|| haystack.find(&needle));
        if let Some(byte) = found {
            let start = self.rope.byte_to_char(byte);
            selections.add(Selection {
                anchor: start,
                head: start + needle.chars().count(),
                goal: None,
            });
        }
    }

    pub fn word_at(&self, at: usize) -> (usize, usize) {
        let len = self.rope.len_chars();
        let (mut start, mut end) = (at, at);
        while start > 0 && is_word(self.rope.char(start - 1)) {
            start -= 1;
        }
        while end < len && is_word(self.rope.char(end)) {
            end += 1;
        }
        (start, end)
    }

    /// Changes a char range as part of the last edit, so one undo takes back both: for what
    /// an edit sets off, as a numbered list counting again once an item goes. Selections
    /// after the range move with it. Refused, returning false, when the last edit isn't the
    /// newest state, as after an undo, or when it was saved.
    pub fn amend(
        &mut self,
        selections: &mut Selections,
        (start, end): (usize, usize),
        text: &str,
    ) -> bool {
        let saved = self.saved_at == Some(self.undo.len());
        if self.read_only || !self.redo.is_empty() || self.undo.is_empty() || saved {
            return false;
        }
        let removed = self.rope.slice(start..end).to_string();
        self.revision += 1;
        let byte = self.rope.char_to_byte(start);
        self.rope.remove(start..end);
        self.rope.insert(start, text);
        self.note(byte, &removed, text);
        selections.shift((start, end), text.chars().count());
        let last = self.undo.last_mut().expect("checked above");
        last.edits.push(Edit {
            at: start,
            removed,
            inserted: text.to_string(),
        });
        last.after = selections.clone();
        last.typing = false;
        true
    }

    pub fn undo(&mut self, selections: &mut Selections) -> bool {
        let Some(txn) = self.undo.pop() else {
            return false;
        };
        self.revision += 1;
        for e in txn.edits.iter().rev() {
            let byte = self.rope.char_to_byte(e.at);
            self.rope.remove(e.at..e.at + e.inserted.chars().count());
            self.rope.insert(e.at, &e.removed);
            self.note(byte, &e.inserted, &e.removed);
        }
        *selections = txn.before.clone();
        selections.clamp(self.rope.len_chars());
        self.redo.push(txn);
        true
    }

    pub fn redo(&mut self, selections: &mut Selections) -> bool {
        let Some(txn) = self.redo.pop() else {
            return false;
        };
        self.revision += 1;
        for e in &txn.edits {
            let byte = self.rope.char_to_byte(e.at);
            self.rope.remove(e.at..e.at + e.removed.chars().count());
            self.rope.insert(e.at, &e.inserted);
            self.note(byte, &e.removed, &e.inserted);
        }
        *selections = txn.after.clone();
        selections.clamp(self.rope.len_chars());
        self.undo.push(txn);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &Selections) -> usize {
        s.primary().head
    }

    /// The text at `from`, with the journal's changes since applied in bytes.
    fn replayed(buffer: &Buffer, mut text: String, from: u64) -> Option<String> {
        for s in buffer.splices_since(from)? {
            text.replace_range(s.at..s.at + s.remove, &s.insert);
            assert_eq!(Rope::from_str(&text).len_lines(), s.lines);
        }
        Some(text)
    }

    /// A window holding the text of an earlier revision catches up from the journal, in
    /// bytes, through typing, several cursors, tidying, undo and redo; past a reload it can't.
    #[test]
    fn the_journal_replays_every_change_in_bytes() {
        let mut buffer = Buffer::from_text("héllo\nwörld\n");
        let mut sel = Selections::single(Selection::cursor(1));
        let r0 = buffer.revision();
        let t0 = buffer.text();
        buffer.type_text(&mut sel, "ü");
        buffer.type_text(&mut sel, "\n");
        sel.add(Selection::cursor(9));
        buffer.type_text(&mut sel, "世");
        buffer.delete_backward(&mut sel);
        let mid = buffer.revision();
        let t_mid = buffer.text();
        buffer.edit_ranges(&mut sel, &[(0, 2, "HE".into()), (5, 6, String::new())]);
        assert!(buffer.undo(&mut sel));
        assert!(buffer.redo(&mut sel));
        assert!(buffer.undo(&mut sel));
        assert!(buffer.undo(&mut sel));
        sel = Selections::single(Selection::cursor(2));
        buffer.type_text(&mut sel, "x");
        assert!(buffer.amend(&mut sel, (0, 1), "Q"));
        assert_eq!(replayed(&buffer, t0, r0).as_deref(), Some(&*buffer.text()));
        assert_eq!(
            replayed(&buffer, t_mid, mid).as_deref(),
            Some(&*buffer.text())
        );
        assert_eq!(buffer.splices_since(buffer.revision()).unwrap().count(), 0);
        assert!(buffer.splices_since(buffer.revision() + 1).is_none());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f");
        fs::write(&path, "disk\n").unwrap();
        buffer.set_path(path);
        let before = buffer.revision();
        buffer.reload(&mut sel).unwrap();
        assert!(buffer.splices_since(before).is_none());
        assert_eq!(buffer.splices_since(buffer.revision()).unwrap().count(), 0);
    }

    #[test]
    fn a_progressive_read_keeps_split_characters_and_never_saves_a_prefix() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log");
        for tail in ["✎\nlast", "\r\nlast", "abc", ""] {
            let text = "a".repeat(16 * 1024 - 1) + tail;
            fs::write(&path, &text).unwrap();
            let mut buffer = Buffer::opening(&path, || {}).unwrap();
            let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while buffer.incomplete() {
                assert!(buffer.save_as("prefix").is_err());
                buffer.poll_load().unwrap();
                assert!(std::time::Instant::now() < end);
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            assert_eq!(buffer.text(), text);
            assert!(!buffer.is_dirty());
            assert_eq!(buffer.rope().len_lines(), text.lines().count());
            assert_eq!(fs::read_to_string(&path).unwrap(), text);
        }
        let mut bad = vec![b'a'; 17 * 1024];
        bad.push(255);
        fs::write(&path, &bad).unwrap();
        let mut buffer = Buffer::opening(&path, || {}).unwrap();
        let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while buffer.poll_load().is_ok() {
            assert!(std::time::Instant::now() < end);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(buffer.save().is_err());
        assert_eq!(fs::read(&path).unwrap(), bad);
    }

    #[test]
    fn a_read_only_buffer_takes_no_edits() {
        let mut b = Buffer::from_text("kept");
        b.read_only = true;
        let mut s = Selections::single(Selection::cursor(4));
        b.type_text(&mut s, "!");
        b.delete_backward(&mut s);
        b.replace_range(&mut s, 0, 4, "gone");
        assert_eq!(b.text(), "kept");
        assert!(!b.is_dirty());
        assert!(!b.undo(&mut s));
    }

    #[test]
    fn undo_redo_round_trip() {
        let mut b = Buffer::from_text("hello");
        let mut s = Selections::single(Selection::cursor(5));
        b.replace(&mut s, " world");
        assert_eq!(b.text(), "hello world");
        b.delete_backward(&mut s);
        assert_eq!(b.text(), "hello worl");
        assert!(b.undo(&mut s));
        assert!(b.undo(&mut s));
        assert_eq!(b.text(), "hello");
        assert_eq!(at(&s), 5);
        assert!(!b.is_dirty());
        assert!(b.redo(&mut s));
        assert!(b.redo(&mut s));
        assert_eq!(b.text(), "hello worl");
        assert!(!b.redo(&mut s));
    }

    #[test]
    fn typing_groups_until_a_space() {
        let mut b = Buffer::from_text("");
        let mut s = Selections::default();
        for c in ["a", "b", " ", "c"] {
            b.type_text(&mut s, c);
        }
        assert_eq!(b.text(), "ab c");
        b.undo(&mut s);
        assert_eq!(b.text(), "ab ");
        b.undo(&mut s);
        assert_eq!(b.text(), "ab");
        b.undo(&mut s);
        assert_eq!(b.text(), "");
    }

    #[test]
    fn multicursor_types_at_each_cursor() {
        let mut b = Buffer::from_text("foo\nfoo\nfoo\n");
        let mut s = Selections::default();
        b.select_next_match(&mut s);
        b.select_next_match(&mut s);
        b.select_next_match(&mut s);
        assert_eq!(s.len(), 3);
        b.type_text(&mut s, "bar");
        assert_eq!(b.text(), "bar\nbar\nbar\n");
        b.undo(&mut s);
        assert_eq!(b.text(), "foo\nfoo\nfoo\n");
    }

    #[test]
    fn dirty_state_follows_save_point() {
        let mut b = Buffer::from_text("x");
        let mut s = Selections::default();
        assert!(!b.is_dirty());
        b.replace(&mut s, "y");
        assert!(b.is_dirty());
        b.undo(&mut s);
        assert!(!b.is_dirty());
    }

    #[test]
    fn multibyte_text_edits_by_char() {
        let mut b = Buffer::from_text("héllo");
        let mut s = Selections::single(Selection::cursor(2));
        b.delete_backward(&mut s);
        assert_eq!(b.text(), "hllo");
        b.undo(&mut s);
        assert_eq!(b.text(), "héllo");
    }

    #[test]
    fn an_amended_edit_undoes_as_one() {
        let mut buffer = Buffer::from_text("1. a\n2. b\n3. c\n");
        let mut selections = Selections::single(Selection {
            anchor: 5,
            head: 10,
            goal: None,
        });
        buffer.replace(&mut selections, "");
        assert_eq!(buffer.text(), "1. a\n3. c\n");
        assert!(buffer.amend(&mut selections, (5, 6), "2"));
        assert_eq!(buffer.text(), "1. a\n2. c\n");
        assert_eq!(
            selections.primary().head,
            5,
            "the caret stays at the line's start"
        );
        buffer.undo(&mut selections);
        assert_eq!(buffer.text(), "1. a\n2. b\n3. c\n");
        // After an undo the last edit isn't the newest, so nothing is added to it.
        assert!(!buffer.amend(&mut selections, (0, 1), "9"));
        buffer.redo(&mut selections);
        assert_eq!(buffer.text(), "1. a\n2. c\n");
    }
}
