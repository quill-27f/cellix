use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use ropey::Rope;

use crate::selection::{Selection, Selections, is_word, line_len};

/// How many changes the journal keeps, and how many bytes of their text.
const JOURNAL_MOST: usize = 1024;
const JOURNAL_BYTES: usize = 1 << 20;
/// How long a reload looks for what changed. Past it the rest is taken as one change, which
/// costs carets their words and windows more text, never the text itself.
const COMPARE: std::time::Duration = std::time::Duration::from_millis(60);

/// The file on disk as a buffer last read, wrote or was told of it: enough to know whether
/// anything has written it since (#138). Its modified time and length can match after a real
/// change, a same-length edit within the clock's grain or a tool that puts the time back, so
/// its inode and change time count too; and where those differ, its bytes decide: the same
/// bytes written again are no change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnDisk {
    /// No file was there.
    Absent,
    /// A file, and the hash of its bytes where they were read or written whole.
    File { stat: Stat, bytes: Option<u64> },
}

/// What the system says of a file without reading it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stat {
    modified: Option<SystemTime>,
    len: u64,
    /// Its device and inode: another file put in its place has others.
    id: (u64, u64),
    /// When it, or what the system keeps of it, last changed: a write moves it, and putting
    /// the modified time back does too.
    changed: (i64, i64),
}

impl Stat {
    fn of(meta: &fs::Metadata) -> Self {
        #[cfg(unix)]
        let (id, changed) = {
            use std::os::unix::fs::MetadataExt;
            ((meta.dev(), meta.ino()), (meta.ctime(), meta.ctime_nsec()))
        };
        #[cfg(not(unix))]
        let (id, changed) = ((0, 0), (0, 0));
        Self {
            modified: meta.modified().ok(),
            len: meta.len(),
            id,
            changed,
        }
    }
}

impl OnDisk {
    /// The file at `path` read whole: its stat taken before its bytes, so a write during the
    /// read leaves a stat that differs from the file's after it.
    pub fn read(path: &Path) -> io::Result<(Self, Vec<u8>)> {
        let mut file = fs::File::open(path)?;
        let stat = Stat::of(&file.metadata()?);
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        let bytes_hash = Some(content_hash(&bytes));
        Ok((
            Self::File {
                stat,
                bytes: bytes_hash,
            },
            bytes,
        ))
    }

    /// Its bytes' `content_hash`, where they were read.
    fn hash(&self) -> Option<u64> {
        match self {
            Self::File { bytes, .. } => *bytes,
            Self::Absent => None,
        }
    }

    /// The file at `path` by its stat alone, or Absent.
    fn stat(path: &Path) -> io::Result<Self> {
        match fs::metadata(path) {
            Ok(meta) => Ok(Self::File {
                stat: Stat::of(&meta),
                bytes: None,
            }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::Absent),
            Err(e) => Err(e),
        }
    }

    /// Whether `path` holds this file still: the same stat, or other stat and the same bytes,
    /// in which case the stat it has now, to keep (`Ok(Some)`); `Ok(None)` where it doesn't.
    fn still(&self, path: &Path) -> io::Result<Option<Self>> {
        let now = Self::stat(path)?;
        match (self, now) {
            (Self::Absent, Self::Absent) => Ok(Some(Self::Absent)),
            (Self::File { stat, bytes }, Self::File { stat: now, .. }) if *stat == now => {
                Ok(Some(Self::File {
                    stat: now,
                    bytes: *bytes,
                }))
            }
            (
                Self::File {
                    bytes: Some(known), ..
                },
                Self::File { .. },
            ) => {
                let (read, _) = Self::read(path)?;
                Ok(
                    matches!(read, Self::File { bytes: Some(b), .. } if b == *known)
                        .then_some(read),
                )
            }
            _ => Ok(None),
        }
    }
}

/// A save refused: the file on disk isn't the one the buffer last knew, so writing would
/// erase what changed it (#138). Its caller asks the person.
#[derive(Debug)]
pub struct ChangedOnDisk {
    /// It's gone from disk.
    pub deleted: bool,
}

impl std::fmt::Display for ChangedOnDisk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.deleted {
            "it was deleted on disk"
        } else {
            "it changed on disk"
        })
    }
}

impl std::error::Error for ChangedOnDisk {}

impl ChangedOnDisk {
    /// The refusal `error` carries, if it's one.
    pub fn of(error: &io::Error) -> Option<&Self> {
        error.get_ref()?.downcast_ref()
    }
}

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

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct Edit {
    at: usize,
    removed: String,
    inserted: String,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct Txn {
    edits: Vec<Edit>,
    before: Selections,
    after: Selections,
    typing: bool,
}

/// A buffer's undo and redo history, as kept with its unsaved text so a workspace started
/// again can undo past where it left off (`Buffer::history`, `Buffer::restore_history`).
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct History {
    undo: Vec<Txn>,
    redo: Vec<Txn>,
    saved_at: Option<usize>,
}

/// About what one step's own record and one selection cost when written, beside its text.
const STEP_COST: usize = 64;

/// What writing `txns` costs, about: their text, each step and each selection.
fn cost(txns: &[Txn]) -> usize {
    txns.iter()
        .map(|t| {
            let text: usize = (t.edits.iter())
                .map(|e| e.removed.len() + e.inserted.len() + STEP_COST)
                .sum();
            text + (t.before.len() + t.after.len() + 1) * STEP_COST
        })
        .sum()
}

/// Replaces `from` with `to` at `at` in `rope`, where `from` is there: or says it can't, and
/// leaves it. Never past the end, whatever the numbers.
fn swap(rope: &mut Rope, at: usize, from: &str, to: &str) -> bool {
    let Some(end) = at.checked_add(from.chars().count()) else {
        return false;
    };
    if end > rope.len_chars() || rope.slice(at..end) != from {
        return false;
    }
    rope.remove(at..end);
    rope.insert(at, to);
    true
}

/// Undoes `txn` in `rope`, or says it can't: an edit that doesn't fit what's there.
fn unapply(rope: &mut Rope, txn: &Txn) -> bool {
    (txn.edits.iter().rev()).all(|e| swap(rope, e.at, &e.inserted, &e.removed))
}

/// Redoes `txn` in `rope`, or says it can't.
fn reapply(rope: &mut Rope, txn: &Txn) -> bool {
    txn.edits
        .iter()
        .all(|e| swap(rope, e.at, &e.removed, &e.inserted))
}

/// The edits that make `new` of `old`, each placed in the text the ones before it leave: by
/// line, and within a line only what differs between its ends.
fn differing(old: &str, new: &str) -> Vec<Edit> {
    let diff = similar::TextDiff::configure()
        .timeout(COMPARE)
        .diff_lines(old, new);
    let was: Vec<&str> = (0..diff.old_len())
        .filter_map(|i| diff.old_slice(i))
        .collect();
    let is: Vec<&str> = (0..diff.new_len())
        .filter_map(|i| diff.new_slice(i))
        .collect();
    let mut edits = Vec::new();
    // Where the next line starts in the text as edited so far.
    let mut at = 0;
    let mut change = |at: &mut usize, old: &str, new: &str| {
        let same = |(a, b): &(char, char)| a == b;
        let head = old.chars().zip(new.chars()).take_while(same).count();
        let most = old.chars().count().min(new.chars().count()) - head;
        let ends = old.chars().rev().zip(new.chars().rev());
        let tail = ends.take(most).take_while(same).count();
        let middle = |text: &str| -> String {
            let count = text.chars().count() - head - tail;
            text.chars().skip(head).take(count).collect()
        };
        let (removed, inserted) = (middle(old), middle(new));
        if !(removed.is_empty() && inserted.is_empty()) {
            edits.push(Edit {
                at: *at + head,
                removed,
                inserted,
            });
        }
        *at += new.chars().count();
    };
    for op in diff.ops() {
        let (old, new) = (&was[op.old_range()], &is[op.new_range()]);
        if op.tag() == similar::DiffTag::Equal {
            at += new.iter().map(|l| l.chars().count()).sum::<usize>();
        } else if old.len() == new.len() {
            // As many lines as there were: each is that line, rewritten.
            for (old, new) in old.iter().zip(new) {
                change(&mut at, old, new);
            }
        } else {
            change(&mut at, &old.concat(), &new.concat());
        }
    }
    edits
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
    /// How often a save has gone through, or a reload: unsaved edits begun after one are
    /// others than those before it, though the file has the very bytes it had.
    settled: u64,
    /// The file on disk as this buffer last read or wrote: what every save checks it would
    /// write over (#138). Only a read, a write, or the person's own answer moves it; a change
    /// seen and let be doesn't (`see_disk`), so no writer can go round the check. None before
    /// it had one.
    disk: Option<OnDisk>,
    /// A change on disk shown and not taken: the file as it was last noticed there, so the
    /// change is told once. Saves still check `disk`.
    seen: Option<OnDisk>,
    /// What the file held when it was last read or saved, as `content_hash`: the base unsaved
    /// edits began from. A change on disk seen and let be leaves it (`see_disk`), as
    /// kept edits put back later compare with it (#107).
    disk_hash: Option<u64>,
    revision: u64,
    /// The latest changes, for windows that hold part of the text (`splices_since`).
    journal: std::collections::VecDeque<Splice>,
    journal_bytes: usize,
    /// Changes after this revision are all in the journal.
    journal_floor: u64,
    /// Shown, never changed: edits do nothing, as on a copy of an agent's transcript. It can
    /// still be read again from disk.
    pub read_only: bool,
    /// Holds none of the file's contents, as the tab of a PDF doesn't: never written, whoever
    /// asks. Set as it's made, and never unset.
    stands_in: bool,
}

/// A hash of a file's bytes, to tell later whether it still holds them: FNV-1a, as unsaved
/// edits kept between runs have always named their base.
pub fn content_hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    })
}

impl Buffer {
    pub fn from_text(text: &str) -> Self {
        Self {
            rope: Rope::from_str(text),
            saved_at: Some(0),
            settled: 0,
            ..Self::default()
        }
    }

    pub fn open(path: &Path) -> io::Result<Self> {
        let (disk, bytes) = OnDisk::read(path)?;
        let text =
            String::from_utf8(bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let mut buffer = Self::from_text(&text);
        buffer.disk_hash = disk.hash();
        buffer.disk = Some(disk);
        buffer.path = Some(path.to_path_buf());
        Ok(buffer)
    }

    /// Reads the prefix first and the remainder in the background. Until both
    /// arrive no save, including autosave, can replace the original with a prefix.
    pub fn opening(path: &Path, wake: fn()) -> io::Result<Self> {
        let file = fs::File::open(path)?;
        Ok(Self {
            path: Some(path.to_owned()),
            disk: Some(OnDisk::File {
                stat: Stat::of(&file.metadata()?),
                bytes: None,
            }),
            loading: Some(crate::loading::Loading::start(file, wake)?),
            ..Self::from_text("")
        })
    }

    pub fn incomplete(&self) -> bool {
        self.loading.is_some()
    }

    /// Its tail still to come, and never coming: a file still being read, for tests outside
    /// this crate.
    #[doc(hidden)]
    pub fn hold_tail_for_test(&mut self) {
        self.loading = Some(crate::loading::Loading::Tail(Default::default()));
    }

    /// What's left of the file, read, for the next look to take.
    #[doc(hidden)]
    pub fn read_tail_for_test(&mut self, text: &str) {
        let rest = std::sync::OnceLock::from(Ok(Rope::from_str(text)));
        self.loading = Some(crate::loading::Loading::Tail(rest.into()));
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
        // Whole now, the text read is the base; with edits made while it loaded, unknown.
        // The stat taken as it opened and these bytes are of one read (`OnDisk::read`).
        if self.loading.is_none() && self.undo.is_empty() {
            let hash = content_hash(self.rope.to_string().as_bytes());
            self.disk_hash = Some(hash);
            if let Some(OnDisk::File { bytes, .. }) = &mut self.disk {
                *bytes = Some(hash);
            }
        }
        Ok(true)
    }

    /// An empty buffer for a file shown some other way than as text, so its tab works as any
    /// file's does.
    pub fn stand_in(path: &Path) -> io::Result<Self> {
        // The preview reads its own bytes off the main loop. In
        // particular a stand-in must never open a pipe or read a huge
        // file into memory just to compute a hash for a save it forbids.
        let meta = fs::metadata(path)?;
        if !meta.is_file() {
            return Err(io::Error::other("it isn't a regular file"));
        }
        Ok(Self {
            read_only: true,
            stands_in: true,
            path: Some(path.to_path_buf()),
            disk: Some(OnDisk::File {
                stat: Stat::of(&meta),
                bytes: None,
            }),
            ..Self::from_text("")
        })
    }

    /// Opens a file through something that reads it into other text, like a notebook.
    pub fn open_as(path: &Path, text: &str) -> io::Result<Self> {
        let mut buffer = Self::from_text(text);
        // The stat and the base from one read, so both are of the same contents.
        let (disk, _) = OnDisk::read(path)?;
        buffer.disk_hash = disk.hash();
        buffer.disk = Some(disk);
        buffer.path = Some(path.to_path_buf());
        Ok(buffer)
    }

    /// What the file held when last read or saved, if known (`content_hash`).
    pub fn disk_hash(&self) -> Option<u64> {
        self.disk_hash
    }

    /// How often a save or a reload has gone through: which edits the unsaved ones are.
    pub fn settled(&self) -> u64 {
        self.settled
    }

    /// Takes `hash` as the base, as unsaved edits put back over a file name the base they
    /// began from rather than what the file holds now.
    pub fn set_disk_hash(&mut self, hash: Option<u64>) {
        self.disk_hash = hash;
    }

    pub fn rope(&self) -> &Rope {
        &self.rope
    }

    /// The changes made after `revision`, in order, or none when the journal doesn't reach
    /// back that far, as after unsaved edits were put back: the text is then to be read again.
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

    /// Counts what stands here as not saved, whatever was: for what a file ought to hold and
    /// doesn't surely, as the results of a notebook's cells.
    pub fn unsave(&mut self) {
        self.saved_at = None;
    }

    pub fn save(&mut self) -> io::Result<()> {
        self.save_as(&self.rope.to_string())
    }

    /// Saves `text` as what this buffer stands for on disk, unless the file there isn't the
    /// one it last read, wrote or was told of (`ChangedOnDisk`).
    pub fn save_as(&mut self, text: &str) -> io::Result<()> {
        self.write(text, self.disk)
    }

    /// Saves `text` over the file as it was when `over` was taken, as Overwrite answers for
    /// the change it asked about; one changed since is refused as `save_as` refuses.
    pub fn save_as_over(&mut self, text: &str, over: OnDisk) -> io::Result<()> {
        self.write(text, Some(over))
    }

    /// The file on disk as this buffer last read or wrote.
    pub fn disk(&self) -> Option<OnDisk> {
        self.disk
    }

    /// The file on disk as it was last shown: a change seen and let be, else as last read or
    /// written. What a question about the change asks about, and an Overwrite answers for.
    pub fn seen_disk(&self) -> Option<OnDisk> {
        self.seen.or(self.disk)
    }

    /// Whether this buffer may be written to its file at all, or why not: one that stands in
    /// for the file holds none of it, and a read-only one is never changed from here.
    pub fn writable(&self) -> io::Result<()> {
        if self.stands_in {
            return Err(io::Error::other(
                "it isn't open as text, so it's never written",
            ));
        }
        if self.read_only {
            return Err(io::Error::other("it's read only here"));
        }
        Ok(())
    }

    /// Whether this holds none of its file's contents (`stand_in`).
    pub fn stands_in(&self) -> bool {
        self.stands_in
    }

    fn write(&mut self, text: &str, known: Option<OnDisk>) -> io::Result<()> {
        if self.incomplete() {
            return Err(io::Error::other("The file hasn't finished loading"));
        }
        // Here, where every save comes, and not left to those that ask for one.
        self.writable()?;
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
        let written = Stat::of(&fs::metadata(&tmp)?);
        // As late as it can be, with the new text already beside it: the file is still the
        // one this buffer knew. What writes it between this look and the rename is still
        // lost; that gap is as small as a rename makes it, not none (DESIGN).
        let changed = match known {
            None => None,
            Some(known) => match known.still(path) {
                Ok(Some(_)) => None,
                Ok(None) => Some(ChangedOnDisk {
                    deleted: OnDisk::stat(path).is_ok_and(|now| now == OnDisk::Absent),
                }),
                Err(e) => {
                    let _ = fs::remove_file(&tmp);
                    return Err(e);
                }
            },
        };
        if let Some(changed) = changed {
            let _ = fs::remove_file(&tmp);
            return Err(io::Error::other(changed));
        }
        fs::rename(&tmp, path)?;
        // Its stat before the rename, which may move its change time: the bytes, ours, then
        // decide the next look.
        let hash = content_hash(text.as_bytes());
        self.disk = Some(OnDisk::File {
            stat: written,
            bytes: Some(hash),
        });
        self.disk_hash = Some(hash);
        self.seen = None;
        self.saved_at = Some(self.undo.len());
        self.settled += 1;
        Ok(())
    }

    /// True when a file on disk isn't the one this buffer loaded, saved or last saw. The same
    /// bytes written again are no change, and are taken as seen. A file gone from disk isn't
    /// said here: a save says it.
    pub fn changed_on_disk(&mut self) -> bool {
        match self.disk_now() {
            Some(Some(now)) => {
                match self.seen {
                    Some(_) => self.seen = Some(now),
                    None => self.disk = Some(now),
                }
                false
            }
            Some(None) => true,
            None => false,
        }
    }

    /// As `changed_on_disk`, looking only: the same bytes under a new stat aren't taken as
    /// seen, so the next look reads them again.
    pub fn differs_on_disk(&self) -> bool {
        matches!(self.disk_now(), Some(None))
    }

    /// The file on disk as it is, where it's still the one this buffer knew (`Some(Some)`),
    /// or isn't (`Some(None)`); None where there's nothing to tell: no file known, still
    /// loading, gone, or the look failed.
    fn disk_now(&self) -> Option<Option<OnDisk>> {
        if self.incomplete() {
            return None;
        }
        let (Some(path), Some(known)) = (&self.path, self.seen_disk()) else {
            return None;
        };
        if OnDisk::stat(path).is_ok_and(|now| now == OnDisk::Absent) {
            return None;
        }
        known.still(path).ok()
    }

    /// Notes the file on disk as shown, so its change is reported once. A save over it is
    /// still refused, as its check is against the file last read or written: only the
    /// person's answer writes over it (`save_as_over`, with `seen_disk`).
    pub fn see_disk(&mut self) {
        if let Some(path) = &self.path {
            self.seen = Self::on_disk(path);
        }
    }

    /// Reads the file on disk and takes it as this buffer's own, as a reload does, giving its
    /// text: for a caller that takes that text in whole, as an agent's edits put back as
    /// suggestions do. One read, so what's taken is what's given. None where it can't be read.
    pub fn take_disk(&mut self) -> Option<String> {
        let (disk, bytes) = OnDisk::read(self.path.as_ref()?).ok()?;
        let text = String::from_utf8(bytes).ok()?;
        // Its hash with it, as a reload takes: kept edits are told against the file they
        // stand on (claude-dstate's review of batch 14's fix 1).
        self.disk_hash = disk.hash();
        self.disk = Some(disk);
        self.seen = None;
        Some(text)
    }

    fn on_disk(path: &Path) -> Option<OnDisk> {
        match OnDisk::read(path) {
            Ok((disk, _)) => Some(disk),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Some(OnDisk::Absent),
            Err(_) => OnDisk::stat(path).ok(),
        }
    }

    /// Replaces the contents from disk. The reload itself can be undone.
    pub fn reload(&mut self, selections: &mut Selections) -> io::Result<()> {
        let path = self
            .path
            .clone()
            .ok_or_else(|| io::Error::other("buffer has no file"))?;
        let (disk, bytes) = OnDisk::read(&path)?;
        let text =
            String::from_utf8(bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        self.reload_as(selections, text, disk)
    }

    /// Replaces the contents with what the file on disk comes to: `text`, made from the read
    /// that gave `disk`, so the file it's taken as and the base are of one content. Only the
    /// lines that differ are edited, so carets stay on their words and a window holding the
    /// text is sent no more than that (#489).
    pub fn reload_as(
        &mut self,
        selections: &mut Selections,
        text: String,
        disk: OnDisk,
    ) -> io::Result<()> {
        if self.path.is_none() {
            return Err(io::Error::other("buffer has no file"));
        }
        self.loading = None;
        let edits = differing(&self.rope.to_string(), &text);
        // The same words are the same revision: no edit would lead a window to a new one.
        if !edits.is_empty() {
            self.revision += 1;
            let before = selections.clone();
            for e in &edits {
                let byte = self.rope.char_to_byte(e.at);
                self.rope.remove(e.at..e.at + e.removed.chars().count());
                self.rope.insert(e.at, &e.inserted);
                self.note(byte, &e.removed, &e.inserted);
                // Lines put in above a caret at its line's start push it down with its words,
                // but for one at the top of the file, which stays there.
                let above = e.at > 0 && e.removed.is_empty() && e.inserted.ends_with('\n');
                let (removed, inserted) = (e.removed.chars().count(), e.inserted.chars().count());
                selections.follow(e.at, (removed, inserted), above);
            }
            selections.clamp(self.rope.len_chars());
            selections.stand_whole(&self.rope);
            self.push_edits(edits, before);
            let txn = self.undo.last_mut().expect("just pushed");
            txn.after = selections.clone();
        }
        self.saved_at = Some(self.undo.len());
        self.settled += 1;
        self.disk_hash = disk.hash();
        self.disk = Some(disk);
        self.seen = None;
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

    /// The undo and redo history as it stands, to keep beside the unsaved text.
    /// What writing the undo and redo history would cost, about, without copying it: so
    /// one too long to keep is never copied to find that out.
    pub fn history_cost(&self) -> usize {
        cost(&self.undo) + cost(&self.redo)
    }

    pub fn history(&self) -> History {
        History {
            undo: self.undo.clone(),
            redo: self.redo.clone(),
            saved_at: self.saved_at,
        }
    }

    /// Puts back unsaved `text` with the `history` kept beside it, over the file as read
    /// from disk. Every step must fit, both ways from `text`: all of Undo back to the start,
    /// and all of Redo forward, so no step can reach outside the text or take other text with
    /// it (Codex on #107, 9). Where the history says where it was saved, that must give the
    /// disk's text; one that branched off past its save says nowhere, and is taken as it is,
    /// the file then unsaved at every step (10). Says whether it did; if not, nothing changed,
    /// and `restore_unsaved` puts the text back alone.
    pub fn restore_history(
        &mut self,
        selections: &mut Selections,
        text: &str,
        history: History,
    ) -> bool {
        if self.loading.is_some() {
            return false;
        }
        let all = |txns: &[Txn]| {
            txns.iter()
                .all(|t| t.before.well_formed() && t.after.well_formed())
        };
        if !all(&history.undo) || !all(&history.redo) {
            return false;
        }
        // Every step back, and every step forward, from the text, noting the text where it
        // was saved on the way.
        let undone = history.undo.len();
        let (back_to_save, forward_to_save) = match history.saved_at {
            Some(saved) if saved <= undone => (Some(undone - saved), None),
            Some(saved) => (None, Some(saved - undone)),
            None => (None, None),
        };
        let mut at_save = None;
        let mut back = Rope::from_str(text);
        for (step, txn) in history.undo.iter().rev().enumerate() {
            if back_to_save == Some(step) {
                at_save = Some(back.clone());
            }
            if !unapply(&mut back, txn) {
                return false;
            }
        }
        if back_to_save == Some(undone) {
            at_save = Some(back);
        }
        let mut forward = Rope::from_str(text);
        for (step, txn) in history.redo.iter().rev().enumerate() {
            if forward_to_save == Some(step) {
                at_save = Some(forward.clone());
            }
            if !reapply(&mut forward, txn) {
                return false;
            }
        }
        if forward_to_save == Some(history.redo.len()) {
            at_save = Some(forward);
        }
        // Where it was saved, the disk's text.
        if history.saved_at.is_some() && at_save.as_ref() != Some(&self.rope) {
            return false;
        }
        self.rope = Rope::from_str(text);
        self.undo = history.undo;
        self.redo = history.redo;
        self.saved_at = history.saved_at;
        self.revision += 1;
        // The whole text was replaced: no splice leads to it.
        self.forget_journal();
        selections.clamp(self.rope.len_chars());
        true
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
        // Every range is of the text as it is, before any of them changes it. Where two take the
        // same, the first does.
        let mut taken = 0;
        let ranges: Vec<_> = (before.iter())
            .map(|s| {
                let (start, end) = range(s, &self.rope);
                let start = start.max(taken);
                taken = end.max(start);
                (start, taken)
            })
            .collect();
        for (i, (start, end)) in ranges.into_iter().enumerate() {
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
        selections.stand_whole(&self.rope);
        self.edit_each(
            selections,
            chars,
            |s, _| (s.start(), s.end()),
            |_| owned.clone(),
        );
    }

    /// Replaces each selection with `text`, as one undo step: just what's selected, half of a
    /// `\r\n` too, as Find and Replace ask for it. What a person selects stands whole before.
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

    /// The same, with each caret so many characters into its own text, also when it's done again
    /// after an undo.
    pub fn replace_each_placing(&mut self, selections: &mut Selections, texts: &[(String, usize)]) {
        if self.read_only {
            return;
        }
        let mut shift = 0isize;
        let mut placed = Vec::new();
        for (s, (text, caret)) in selections.iter().zip(texts) {
            let start = (s.start() as isize + shift) as usize;
            placed.push(Selection::cursor(start + caret));
            shift += text.chars().count() as isize - (s.end() - s.start()) as isize;
        }
        let texts: Vec<String> = texts.iter().map(|(text, _)| text.clone()).collect();
        self.replace_each(selections, &texts);
        selections.replace_all(placed);
        self.undo.last_mut().expect("just pushed").after = selections.clone();
    }

    pub fn delete_backward(&mut self, selections: &mut Selections) {
        selections.stand_whole(&self.rope);
        self.edit_each(
            selections,
            false,
            |s, rope| {
                if s.is_empty() {
                    (crate::line_end::before(rope, s.head), s.head)
                } else {
                    (s.start(), s.end())
                }
            },
            |_| String::new(),
        );
    }

    pub fn delete_forward(&mut self, selections: &mut Selections) {
        selections.stand_whole(&self.rope);
        self.edit_each(
            selections,
            false,
            |s, rope| {
                if s.is_empty() {
                    (s.head, crate::line_end::after(rope, s.head))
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
        self.apply_ranges(selections, edits, false);
    }

    /// The caller has verified that the preceding keystroke was this
    /// window's. Leave the editor's own selections where edit_ranges
    /// would, even if a different window has a caret at the insertion.
    pub fn continue_typing_at(&mut self, selections: &mut Selections, at: usize, text: String) {
        if self.read_only || text.is_empty() {
            return;
        }
        let append = self.redo.is_empty()
            && self.saved_at != Some(self.undo.len())
            && !text.contains([' ', '\n'])
            && self
                .undo
                .last()
                .and_then(|txn| txn.edits.last())
                .is_some_and(|last| {
                    !last.inserted.is_empty()
                        && !last.inserted.contains([' ', '\n'])
                        && last.at + last.inserted.chars().count() == at
                });
        self.apply_ranges(selections, &[(at, at, text)], append);
    }

    fn apply_ranges(
        &mut self,
        selections: &mut Selections,
        edits: &[(usize, usize, String)],
        append: bool,
    ) {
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
        if append {
            self.undo
                .last_mut()
                .expect("continuing a keystroke")
                .edits
                .extend(done);
        } else {
            self.push_edits(done, before);
        }
        self.undo.last_mut().expect("just pushed").after = selections.clone();
    }

    /// The same, with the selections `placed` once they're made, and again when they're done
    /// again after an undo.
    pub fn edit_ranges_placing(
        &mut self,
        selections: &mut Selections,
        edits: &[(usize, usize, String)],
        placed: Vec<Selection>,
    ) {
        if self.read_only || edits.is_empty() || placed.is_empty() {
            return;
        }
        self.edit_ranges(selections, edits);
        selections.replace_all(placed);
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

    /// Steps typed apart, each its own undo.
    fn typed(buffer: &mut Buffer, s: &mut Selections, steps: &[&str]) {
        for step in steps {
            buffer.type_text(s, step);
            if let Some(last) = buffer.undo.last_mut() {
                last.typing = false;
            }
        }
    }

    #[test]
    fn history_kept_as_json_undoes_past_where_a_restored_buffer_starts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("story.txt");
        fs::write(&path, "once\n").unwrap();
        let mut buffer = Buffer::open(&path).unwrap();
        let mut s = Selections::default();
        typed(&mut buffer, &mut s, &["a", "b"]);
        buffer.save().unwrap();
        typed(&mut buffer, &mut s, &["c", "d", "e"]);
        assert!(buffer.undo(&mut s));
        let (text, kept) = (
            buffer.text(),
            serde_json::to_string(&buffer.history()).unwrap(),
        );
        assert_eq!(text, "abcdonce\n");

        let mut back = Buffer::open(&path).unwrap();
        let mut at = Selections::default();
        let history: History = serde_json::from_str(&kept).unwrap();
        let read = back.revision();
        assert!(back.restore_history(&mut at, &text, history));
        assert_eq!(back.text(), "abcdonce\n");
        assert!(
            back.splices_since(read).is_none(),
            "the text was put back whole: no splice from the disk's text leads to it"
        );
        assert!(back.is_dirty());
        assert!(back.redo(&mut at));
        assert_eq!(back.text(), "abcdeonce\n");
        for _ in 0..3 {
            assert!(back.undo(&mut at));
        }
        assert_eq!(back.text(), "abonce\n");
        assert!(!back.is_dirty(), "where it was saved is clean again");
        assert!(back.undo(&mut at) && back.undo(&mut at));
        assert_eq!(back.text(), "once\n");
        assert!(!back.undo(&mut at));

        // Saved, then undone: what's on disk is ahead, in the redo stack.
        let mut ahead = Buffer::open(&path).unwrap();
        let mut s = Selections::default();
        assert!(ahead.restore_history(&mut s, &text, serde_json::from_str(&kept).unwrap()));
        assert!(ahead.undo(&mut s) && ahead.undo(&mut s) && ahead.undo(&mut s));
        let behind = (ahead.text(), ahead.history());
        assert_eq!(behind.0, "aonce\n");
        let mut again = Buffer::open(&path).unwrap();
        assert!(again.restore_history(&mut s, &behind.0, behind.1));
        assert!(again.is_dirty());
        assert!(again.redo(&mut s));
        assert!(!again.is_dirty());
        assert_eq!(again.text(), "abonce\n");

        // The file changed on disk since: the history no longer leads to it.
        fs::write(&path, "other\n").unwrap();
        let mut changed = Buffer::open(&path).unwrap();
        let history: History = serde_json::from_str(&kept).unwrap();
        assert!(!changed.restore_history(&mut s, &text, history));
        assert_eq!(changed.text(), "other\n");
        assert!(!changed.is_dirty());
    }

    /// Saved, then one step undone: the saved text is ahead, in Redo. A step left in Undo
    /// that doesn't fit, by far or by a little, is refused before it's put back, so Undo can
    /// neither reach outside the text nor take other text with it (Codex on #107, 9).
    #[test]
    fn a_kept_history_with_a_step_out_of_place_is_refused_whichever_way_it_goes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("story.txt");
        fs::write(&path, "once\n").unwrap();
        let mut buffer = Buffer::open(&path).unwrap();
        let mut s = Selections::default();
        typed(&mut buffer, &mut s, &["a", "b"]);
        buffer.save().unwrap();
        assert!(buffer.undo(&mut s));
        let text = buffer.text();
        assert_eq!(text, "aonce\n");
        for at in [usize::MAX, 400, 3] {
            let mut history = buffer.history();
            history.undo[0].edits[0].at = at;
            let mut back = Buffer::open(&path).unwrap();
            let mut s = Selections::default();
            assert!(!back.restore_history(&mut s, &text, history), "at {at}");
            assert_eq!(back.text(), "abonce\n", "nothing changed");
        }
        // Redo too, from the far end.
        let mut history = buffer.history();
        history.redo[0].edits[0].at = usize::MAX - 1;
        let mut back = Buffer::open(&path).unwrap();
        assert!(!back.restore_history(&mut s, &text, history));
    }

    /// Saved, undone past the save and edited another way: the history no longer says where
    /// it was saved, and still comes back whole, each step checked (Codex on #107, 10).
    #[test]
    fn a_history_that_branched_past_its_save_comes_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("story.txt");
        fs::write(&path, "once\n").unwrap();
        let mut buffer = Buffer::open(&path).unwrap();
        let mut s = Selections::default();
        typed(&mut buffer, &mut s, &["a", "b"]);
        buffer.save().unwrap();
        assert!(buffer.undo(&mut s));
        typed(&mut buffer, &mut s, &["x"]);
        let (text, history) = (buffer.text(), buffer.history());
        assert_eq!(text, "axonce\n");
        assert_eq!(history.saved_at, None);

        let mut back = Buffer::open(&path).unwrap();
        let mut s = Selections::default();
        assert!(back.restore_history(&mut s, &text, history));
        assert!(back.is_dirty());
        assert!(back.undo(&mut s));
        assert_eq!(back.text(), "aonce\n");
        assert!(
            back.is_dirty(),
            "the saved text is on no step of this branch"
        );
        assert!(back.undo(&mut s));
        assert_eq!(back.text(), "once\n");
    }

    /// What keeping the history costs counts its selections, not only its text: many small
    /// edits with many carets cost what they'd take to write (Codex on #107, 10).
    #[test]
    fn a_historys_cost_counts_its_carets() {
        let mut buffer = Buffer::from_text(&"line\n".repeat(2000));
        let mut s = Selections::default();
        s.replace_all(
            (0..2000)
                .map(|line| crate::Selection::cursor(line * 5))
                .collect(),
        );
        buffer.type_text(&mut s, "x");
        let written = serde_json::to_vec(&buffer.history()).unwrap().len();
        assert!(
            buffer.history_cost() * 2 >= written,
            "{} for {written}",
            buffer.history_cost()
        );
    }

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
    /// bytes, through typing, several cursors, tidying, undo, redo and a reload.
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
        let (before, t_reload) = (buffer.revision(), buffer.text());
        buffer.reload(&mut sel).unwrap();
        let was = replayed(&buffer, t_reload, before);
        assert_eq!(was.as_deref(), Some("disk\n"), "a reload is edits too");
        assert_eq!(buffer.splices_since(buffer.revision()).unwrap().count(), 0);
    }

    /// An agent's write to an open file changes only the lines it changed: a caret stays on
    /// its word, a window is sent those lines, and one undo brings the text back (#489).
    #[test]
    fn a_reload_edits_only_what_differs_and_carets_keep_their_words() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        let lines: Vec<String> = (0..400).map(|n| format!("row {n} é end\n")).collect();
        let was = lines.concat();
        fs::write(&path, &was).unwrap();
        let mut buffer = Buffer::open(&path).unwrap();
        let place = |buffer: &Buffer, word: &str| {
            let text = buffer.text();
            text[..text.find(word).unwrap()].chars().count()
        };
        let mut s = Selections::single(Selection::cursor(place(&buffer, "row 300 ")));
        let held = buffer.revision();
        // Two lines above it, one rewritten beside it, one gone below.
        let now = was
            .replacen("row 3 é", "new\nnew\nrow 3 é", 1)
            .replacen("row 300 é end", "row 300 é finish", 1)
            .replacen("row 350 é end\n", "", 1);
        fs::write(&path, &now).unwrap();
        buffer.reload(&mut s).unwrap();
        assert_eq!(buffer.text(), now);
        assert!(!buffer.is_dirty());
        assert_eq!(s.primary().head, place(&buffer, "row 300 "));
        let sent: usize = (buffer.splices_since(held).unwrap())
            .map(|s| s.insert.len() + s.remove)
            .sum();
        assert!(sent < 60, "{sent} bytes");
        assert_eq!(replayed(&buffer, was.clone(), held).as_deref(), Some(&*now));
        assert!(buffer.undo(&mut s));
        assert_eq!(buffer.text(), was);
        assert!(buffer.is_dirty());
        assert_eq!(s.primary().head, place(&buffer, "row 300 "));
        assert!(buffer.redo(&mut s));
        assert_eq!(buffer.text(), now);
        // The same words written again are nothing to undo.
        let steps = (buffer.undo.len(), buffer.revision());
        fs::write(&path, &now).unwrap();
        buffer.reload(&mut s).unwrap();
        assert_eq!((buffer.undo.len(), buffer.revision()), steps);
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

    /// Delete and Backspace at several carets take what each stands by in the text as it was: at
    /// its very end too, where Delete, reckoned on the text the carets before it had shortened,
    /// ended Cellix.
    #[test]
    fn deleting_at_several_carets_takes_what_each_stood_by() {
        let carets = |places: &[usize]| {
            let mut all = Selections::single(Selection::cursor(places[0]));
            for at in &places[1..] {
                all.add(Selection::cursor(*at));
            }
            all
        };
        for (text, places, forward, left, after) in [
            ("ab", &[0, 2][..], true, "b", &[0, 1][..]),
            ("ab", &[0, 1], true, "", &[0]),
            ("a\nb", &[1, 3], true, "ab", &[1, 2]),
            ("abcd", &[0, 2, 4], true, "bd", &[0, 1, 2]),
            ("ab", &[1, 2], false, "", &[0]),
            ("abcd", &[0, 2, 4], false, "ac", &[0, 1, 2]),
        ] {
            let mut b = Buffer::from_text(text);
            let mut s = carets(places);
            if forward {
                b.delete_forward(&mut s);
            } else {
                b.delete_backward(&mut s);
            }
            let what = format!("{text:?} at {places:?}, forward: {forward}");
            assert_eq!(b.text(), left, "{what}");
            assert_eq!(s, carets(after), "{what}");
            assert!(b.undo(&mut s));
            assert_eq!(
                (b.text(), &s),
                (text.to_string(), &carets(places)),
                "{what}"
            );
            assert!(b.redo(&mut s));
            assert_eq!((b.text(), &s), (left.to_string(), &carets(after)), "{what}");
        }
        // A selection and a caret at its end both have the character before it.
        let mut b = Buffer::from_text("abc");
        let mut s = Selections::single(Selection {
            anchor: 0,
            head: 2,
            goal: None,
        });
        s.add(Selection::cursor(2));
        assert_eq!(s.len(), 2);
        b.delete_backward(&mut s);
        assert_eq!((b.text(), &s), ("c".to_string(), &carets(&[0])));
        // Selections that touch each get their own text.
        let mut b = Buffer::from_text("abcd");
        let mut s = Selections::single(Selection {
            anchor: 0,
            head: 2,
            goal: None,
        });
        s.add(Selection {
            anchor: 4,
            head: 2,
            goal: None,
        });
        b.replace_each(&mut s, &["x".into(), "yz".into()]);
        assert_eq!((b.text(), &s), ("xyz".to_string(), &carets(&[1, 3])));
    }

    /// A `\r\n` goes whole: at several carets, from between its halves and with one of them
    /// selected, and it's back whole after Undo.
    #[test]
    fn a_line_end_of_two_characters_goes_whole_at_every_caret() {
        let of = |places: &[(usize, usize)]| {
            let each = |&(anchor, head): &(usize, usize)| Selection {
                anchor,
                head,
                goal: None,
            };
            let mut all = Selections::single(each(&places[0]));
            for place in &places[1..] {
                all.add(each(place));
            }
            all
        };
        for (text, places, forward, left, after) in [
            ("a\r\nb", &[(3, 3), (4, 4)][..], false, "a", &[1][..]),
            ("a\r\nb", &[(1, 1), (4, 4)], true, "ab", &[1, 2]),
            ("a\r\nb\r\nc", &[(3, 3), (6, 6)], false, "abc", &[1, 2]),
            ("a\r\nb\r\nc", &[(1, 1), (4, 4)], true, "abc", &[1, 2]),
            ("a\r\nb", &[(2, 2)], false, "\r\nb", &[0]),
            ("a\r\nb", &[(2, 2)], true, "ab", &[1]),
            ("a\r\nb", &[(1, 2)], false, "ab", &[1]),
            ("a\r\nb", &[(3, 2)], true, "ab", &[1]),
        ] {
            let mut b = Buffer::from_text(text);
            let mut s = of(places);
            if forward {
                b.delete_forward(&mut s);
            } else {
                b.delete_backward(&mut s);
            }
            let after = of(&after.iter().map(|at| (*at, *at)).collect::<Vec<_>>());
            let what = format!("{text:?} at {places:?}, forward: {forward}");
            assert_eq!((b.text(), &s), (left.to_string(), &after), "{what}");
            assert!(b.undo(&mut s));
            assert_eq!(b.text(), text, "{what}");
            assert!(b.redo(&mut s));
            assert_eq!((b.text(), &s), (left.to_string(), &after), "{what}");
        }
    }

    /// Find and Replace take a `\n` out of a `\r\n` where that's what was asked for.
    #[test]
    fn a_replacement_is_of_just_what_was_found() {
        let mut b = Buffer::from_text("a\r\nb");
        let mut s = Selections::single(Selection {
            anchor: 2,
            head: 3,
            goal: None,
        });
        b.replace(&mut s, "");
        assert_eq!(b.text(), "a\rb");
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

    /// A change on disk seen is told once, and every save is still refused over it: only one
    /// that answers for the file as it was seen writes, and then the next look is quiet
    /// (claude-1 on #138 with #107, 1).
    #[test]
    fn a_change_seen_is_told_once_and_written_over_only_by_an_answer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        fs::write(&path, "one\n").unwrap();
        let mut buffer = Buffer::open(&path).unwrap();
        let mut selections = Selections::single(Selection::cursor(0));
        buffer.type_text(&mut selections, "mine ");
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&path, "theirs\n").unwrap();
        assert!(buffer.changed_on_disk());
        buffer.see_disk();
        assert!(!buffer.changed_on_disk(), "told once");
        let refused = buffer.save().unwrap_err();
        assert!(ChangedOnDisk::of(&refused).is_some(), "{refused}");
        assert_eq!(fs::read_to_string(&path).unwrap(), "theirs\n");
        // Changed again after it was seen: told again, and an answer for the old look refused.
        let seen = buffer.seen_disk().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&path, "theirs again\n").unwrap();
        assert!(buffer.changed_on_disk(), "told again");
        assert!(buffer.save_as_over("mine one\n", seen).is_err());
        buffer.see_disk();
        let seen = buffer.seen_disk().unwrap();
        buffer.save_as_over("mine one\n", seen).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "mine one\n");
        assert!(!buffer.changed_on_disk(), "its own write");
        assert_eq!(buffer.seen_disk(), buffer.disk());
    }

    /// A save that went through is counted, though it wrote the bytes that were there, and so is
    /// a reload. One that was refused isn't.
    #[test]
    fn saves_that_went_through_and_reloads_are_counted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        fs::write(&path, "one\n").unwrap();
        let mut buffer = Buffer::open(&path).unwrap();
        let mut s = Selections::default();
        assert_eq!(buffer.settled(), 0);
        let was = buffer.disk_hash();
        buffer.save().unwrap();
        assert_eq!((buffer.settled(), buffer.disk_hash()), (1, was));
        fs::write(&path, "theirs\n").unwrap();
        typed(&mut buffer, &mut s, &["mine"]);
        assert!(buffer.save().is_err(), "written over another's change");
        assert_eq!(buffer.settled(), 1);
        buffer.reload(&mut s).unwrap();
        assert_eq!(buffer.settled(), 2);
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
