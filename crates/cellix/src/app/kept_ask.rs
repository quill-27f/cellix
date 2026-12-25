//! Kept edits Cellix can't prove are this folder's (#107, owner). A copy that says it's this
//! folder's, and is, opens as before; one that's another's is set aside, as before. Between the
//! two are copies whose folder can't be proven the same: kept by 0.39 or older, which didn't say
//! which folder they were for, or kept before a restart that gave the disk another number, or on
//! a disk that can't be identified now. Such a copy opens without a word when its edited files are
//! on disk what the edits were made on; otherwise it's moved aside first, then asked about, and
//! nothing is written over it until the person chooses (the boards KeptAsk107 and
//! KeptAskWords107).

use super::*;

/// What lasts of a folder across a restart, as kept beside its device and inode.
#[cfg(unix)]
pub(super) type FolderLasting = crate::harness_revisions::folders::Lasting;
#[cfg(not(unix))]
pub(super) type FolderLasting = serde_json::Value;

/// Whose a kept copy is, by what it says of its folder against the folder as it is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Owned {
    Yes,
    /// Another folder's: another name, or another folder on disk.
    Theirs,
    /// Can't be told: its edited files decide, or the person.
    Unproven(Unproof),
}

/// Why a copy can't be proven its folder's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unproof {
    /// The disk's number changed, as a Mac's restart can change it, and nothing lasting was
    /// kept to tell the folder by.
    Restart,
    /// Kept by Cellix 0.39 or older, which didn't say which folder it was for.
    Old,
    /// Kept with what lasts of the folder, on a disk that can't be identified now.
    Unidentified,
}

impl Unproof {
    fn words(self) -> &'static str {
        match self {
            Self::Restart => "a restart has changed this disk's number, as a Mac can.",
            Self::Old => {
                "Cellix 0.39 or older kept them without saying which folder they were for."
            }
            Self::Unidentified => {
                "this folder's disk can't be identified now, as it could be when they were kept."
            }
        }
    }
}

impl KeptOwner {
    /// Whose these are against `root` as it is now: the same folder by name, as it's written,
    /// and on disk, by what lasts of it where that was kept (#163's `same_folder`).
    pub(super) fn judge(&self, root: &Path) -> Owned {
        if (self.root.as_deref()).is_some_and(|kept| kept != root.to_string_lossy()) {
            return Owned::Theirs;
        }
        let Some(pair) = self.root_id else {
            if self.root.is_none() {
                return Owned::Unproven(Unproof::Old);
            }
            // Named, but its disk couldn't be read when it was kept: where nothing can be read,
            // as off Unix, the name is all there is.
            return if cfg!(unix) {
                Owned::Unproven(Unproof::Unidentified)
            } else {
                Owned::Yes
            };
        };
        #[cfg(unix)]
        {
            use crate::harness_revisions::folders;
            // Read once, through no link at its last part; a root that is a link is read as
            // the folder it leads to, with what lasts of that, so another folder behind the
            // same link is told for one (codex-106 on 7a7f1727, owner checks).
            let seen = identified(root).ok().or_else(|| {
                folder_identity(root).map(|(device, inode)| folders::Seen {
                    device,
                    inode,
                    lasting: None,
                })
            });
            let Some(seen) = seen else {
                return Owned::Unproven(Unproof::Unidentified);
            };
            match folders::same_folder(pair, self.root_lasting.as_ref(), &seen) {
                Ok(()) => Owned::Yes,
                Err(folders::Mismatch::Replaced) => Owned::Theirs,
                Err(folders::Mismatch::DiskIdentity) => Owned::Unproven(Unproof::Restart),
                Err(folders::Mismatch::Unidentified) => Owned::Unproven(Unproof::Unidentified),
            }
        }
        #[cfg(not(unix))]
        {
            if folder_identity(root) == Some(pair) {
                Owned::Yes
            } else {
                Owned::Theirs
            }
        }
    }

    /// `root` as it is now, with what lasts of it where that can be read.
    pub(super) fn of(root: &Path) -> Self {
        #[cfg(unix)]
        if let Ok(seen) = identified(root) {
            return Self {
                root: Some(root.to_string_lossy().into_owned()),
                root_id: Some((seen.device, seen.inode)),
                root_lasting: seen.lasting,
            };
        }
        Self {
            root: Some(root.to_string_lossy().into_owned()),
            root_id: folder_identity(root),
            root_lasting: None,
        }
    }

    /// What lasts of the folder, as a copy says, where it says: None for "can't be read".
    pub(super) fn read_lasting(
        whole: &serde_json::Map<String, serde_json::Value>,
    ) -> Option<Option<FolderLasting>> {
        match whole.get("root_lasting") {
            None | Some(serde_json::Value::Null) => Some(None),
            Some(lasting) => {
                let lasting: FolderLasting = serde_json::from_value(lasting.clone()).ok()?;
                #[cfg(unix)]
                if !lasting.well_formed() {
                    return None;
                }
                Some(Some(lasting))
            }
        }
    }
}

/// What lasts of `root`, read through no link at its last part; a root that is a link is the
/// folder it leads to.
#[cfg(unix)]
fn identified(root: &Path) -> io::Result<crate::harness_revisions::folders::Seen> {
    use crate::harness_revisions::folders;
    folders::identify(root).or_else(|_| folders::identify(&std::fs::canonicalize(root)?))
}

/// A copy's owner as one it may be put back for: this folder's, or one that can't be proven
/// either way, with why. One that's another's, or can't say, never is (codex-106 on 7a7f1727,
/// 3).
fn admissible(owner: Option<&KeptOwner>, root: &Path) -> Option<Option<Unproof>> {
    match owner.map(|owner| owner.judge(root)) {
        Some(Owned::Yes) => Some(None),
        Some(Owned::Unproven(reason)) => Some(Some(reason)),
        Some(Owned::Theirs) | None => None,
    }
}

/// What a project file holds now, as a hash, read only as a plain file and never waiting on a
/// pipe: None where nothing is there, an error where something is but can't be read, which is
/// no proof either way (codex-106 on 7a7f1727, 4).
fn file_hash(path: &Path) -> io::Result<Option<u64>> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    match options.open(path) {
        Ok(mut file) => {
            if !file.metadata()?.is_file() {
                return Err(io::Error::other(format!("{} isn't a file", path.display())));
            }
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut file, &mut bytes)?;
            Ok(Some(cellix_core::content_hash(&bytes)))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// What a copy's edited files are on disk now, against what their edits were made on.
#[derive(Debug, Default)]
pub(super) struct Proof {
    /// Every file with unsaved edits, as the copy names it.
    edited: Vec<String>,
    /// Those whose file on disk is what the edits were made on.
    proven: usize,
    /// Those whose file is another now, or gone.
    differs: Vec<String>,
    /// Those that can't be told: never saved, kept without what they were made on, or whose
    /// file is there but can't be read.
    unknown: Vec<String>,
    /// Those kept already marked as changed under their edits: no proof either way.
    marked: Vec<String>,
}

impl Proof {
    pub(super) fn of<'a>(
        root: &Path,
        records: impl Iterator<Item = &'a serde_json::Value>,
    ) -> Self {
        let mut proof = Self::default();
        for (file, _) in records.filter_map(KeptFile::read) {
            if file.unsaved.is_none() {
                continue;
            }
            proof.edited.push(file.path.clone());
            if file.conflict {
                proof.marked.push(file.path);
            } else if file.base.is_none() {
                proof.unknown.push(file.path);
            } else {
                match file_hash(&file.path_in(root)) {
                    Ok(hash) if hash == file.base => proof.proven += 1,
                    Ok(_) => proof.differs.push(file.path),
                    // A pipe, a folder, or a file that won't be read: it can't be told.
                    Err(_) => proof.unknown.push(file.path),
                }
            }
        }
        proof
    }

    /// Whether the files prove the copy this folder's: none differs or can't be told, and one
    /// at least is as it was. Tabs alone open as before.
    pub(super) fn proves(&self) -> bool {
        self.differs.is_empty()
            && self.unknown.is_empty()
            && (self.edited.is_empty() || self.proven > 0)
    }

    /// The question's words: what had edits, what differs first, then why the folder can't be
    /// proven the same.
    fn words(&self, place: &str, reason: Option<Unproof>) -> String {
        let first = if self.edited.is_empty() {
            format!("Tabs were kept when {place} was last open.")
        } else {
            format!(
                "{} had unsaved edits when {place} was last open.",
                listed(&self.edited)
            )
        };
        let why = reason.map_or_else(|| ".".to_string(), |r| format!(": {}", r.words()));
        let second = if !self.differs.is_empty() {
            let (is, ones) = if self.differs.len() == 1 {
                ("isn't", "the one")
            } else {
                ("aren't", "the ones")
            };
            format!(
                "{} here {is} {ones} these edits were made on, and Cellix can't prove this is \
                 the same folder{why}",
                listed(&self.differs)
            )
        } else {
            let names: Vec<String> = (self.unknown.iter()).chain(&self.marked).cloned().collect();
            let (is, ones) = if names.len() == 1 {
                ("is", "the one")
            } else {
                ("are", "the ones")
            };
            format!(
                "Cellix can't tell whether {} here {is} {ones} these edits were made on, or \
                 prove this is the same folder{why}",
                listed(&names)
            )
        };
        format!(
            "{first}\n\n{second}\n\nUntil you choose, they're kept aside, and nothing is written \
             over them."
        )
    }
}

/// "a", "a and b", "a, b and c".
fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

pub(super) const KEPT_TITLE: &str = "Put back the edits kept for this folder?";
/// How the status line ends while edits are kept aside: a press there asks.
const PUT_BACK_PRESS: &str = " · Put Back…";
/// The words a press acts on, drawn in the accent as the update's Restart is.
pub(super) const PUT_BACK: &str = "Put Back…";
const UNPROVEN: &str = "state.unproven-";
const KEPT_ASIDE: &str = "state.keptaside-";
/// Where a copy goes that can't all be read, or is another folder's, as `restore_state` puts
/// such a `state.json`.
const UNREADABLE: &str = "state.unreadable-";
const OTHER: &str = "state.other-";

/// The copy a question asks about, as it was when asked: a press acts on that very copy, in that
/// folder, as it was then, or on nothing (codex-106 on 7a7f1727, 3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct KeptAsked {
    copy: PathBuf,
    root: PathBuf,
    hash: u64,
    /// Asked for by the person, from the line or the palette: Keep Aside goes on to the next
    /// copy waiting. Asked as the folder opened: only to the next one not yet answered.
    bidden: bool,
    /// The copies answered since the person asked, under the names they have now.
    passed: Vec<PathBuf>,
}

/// What became of a copy's records on a Put Back.
#[derive(Default)]
struct PutBackDone {
    /// Opened with their edits, or taken by a tab already open on the file, unedited.
    back: usize,
    /// Already open with these very edits, as they were kept.
    there: usize,
    /// Edits whose file isn't there or can't be opened: kept with the tabs, aside, to be
    /// taken by the file when it opens.
    kept: Vec<String>,
    /// Edits to a file open with edits of its own, or kept with another base, mark or Undo:
    /// left in the copy, which stays.
    left: Vec<String>,
    /// The records whose edits must be on disk before the copy goes.
    held: Vec<serde_json::Value>,
}

impl App {
    /// The copies waiting beside the kept state: those not yet answered first, oldest first.
    /// Only plain files in a folder of its own: never a pipe, a link, or a folder a link leads
    /// to (codex-106 on 7a7f1727, 4).
    pub(super) fn refresh_kept_waiting(&mut self) {
        let file = self.state_file();
        let own = (file.parent())
            .and_then(|folder| std::fs::symlink_metadata(folder).ok())
            .is_some_and(|meta| meta.is_dir() && !meta.file_type().is_symlink());
        let mut found: Vec<PathBuf> = (file.parent())
            .filter(|_| own)
            .and_then(|folder| std::fs::read_dir(folder).ok())
            .map(|entries| {
                entries
                    .flatten()
                    .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
                    .map(|entry| entry.path())
                    .filter(|path| {
                        (path.file_name().and_then(|n| n.to_str())).is_some_and(|name| {
                            (name.starts_with(UNPROVEN) || name.starts_with(KEPT_ASIDE))
                                && name.ends_with(".json")
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        // Unanswered first ("state.u…" after "state.k…" by name), then by when, as named.
        found.sort_by_key(|path| {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
            let name = name.unwrap_or_default();
            (!name.starts_with(UNPROVEN), name.len(), name)
        });
        self.kept_waiting = found;
    }

    /// What the status line says while edits wait aside, if any do.
    fn kept_line(&self) -> Option<String> {
        let edited: usize = (self.kept_waiting.iter())
            .filter_map(|copy| crate::durable::read(copy).ok().flatten())
            .map(|bytes| {
                let loaded = KeptLoaded::parse(&bytes);
                (loaded.records.iter().chain(&loaded.aside))
                    .filter_map(KeptFile::read)
                    .filter(|(file, _)| file.unsaved.is_some())
                    .count()
            })
            .sum();
        (edited > 0).then(|| {
            let files = if edited == 1 { "file" } else { "files" };
            format!("Unsaved edits to {edited} {files} are kept aside{PUT_BACK_PRESS}")
        })
    }

    /// As the folder opens, after what was kept is read: whether a copy waits to be asked
    /// about now, or the line is said. A question already up comes first, and this one waits
    /// aside, said on the line, as no one asked for it (claude-surfaces' rule).
    pub(super) fn kept_waiting_at_open(&mut self, notes: &mut Vec<String>) -> bool {
        self.refresh_kept_waiting();
        let unanswered = (self.kept_waiting.first())
            .and_then(|copy| copy.file_name())
            .is_some_and(|name| name.to_string_lossy().starts_with(UNPROVEN));
        if unanswered && self.asking.is_none() {
            return true;
        }
        notes.extend(self.kept_line());
        false
    }

    /// Whether the status line says edits wait aside, for a press on it.
    pub(super) fn kept_line_shown(&self, said: &str) -> bool {
        said.ends_with(PUT_BACK_PRESS) && said.contains("are kept aside")
    }

    /// Asks about the first copy waiting, from the line or the palette: the person asked.
    pub(crate) fn ask_put_back_kept(&mut self) {
        self.ask_kept(true, Vec::new());
    }

    /// Asks about the copy waiting as the folder opens, one not yet answered.
    pub(super) fn ask_put_back_kept_at_open(&mut self) {
        self.ask_kept(false, Vec::new());
    }

    /// Asks about the first copy waiting that isn't `passed`, and, where it wasn't `bidden`,
    /// only one not yet answered. One that can't be read at all, or is another folder's, is
    /// moved out of the way and said, and the next is asked about: it never stands in front
    /// of those after it (codex-106 on 7a7f1727, 2, 3 and 7).
    fn ask_kept(&mut self, bidden: bool, mut passed: Vec<PathBuf>) {
        let mut said = Vec::new();
        loop {
            self.refresh_kept_waiting();
            let next = (self.kept_waiting.iter())
                .filter(|copy| !passed.contains(copy))
                .find(|copy| {
                    bidden
                        || (copy.file_name())
                            .is_some_and(|name| name.to_string_lossy().starts_with(UNPROVEN))
                })
                .cloned();
            let Some(copy) = next else {
                if said.is_empty() && passed.is_empty() && bidden {
                    said.push("No edits are kept aside for this folder".to_string());
                } else {
                    said.extend(self.kept_line());
                }
                if !said.is_empty() {
                    self.say(said.join(". "));
                }
                return;
            };
            match self.kept_question(&copy, bidden, &passed) {
                Ok(question) => {
                    if !said.is_empty() {
                        self.say(said.join(". "));
                    }
                    self.put_question(question);
                    return;
                }
                Err(note) => {
                    said.extend(note);
                    passed.push(copy);
                }
            }
        }
    }

    /// The question about `copy`, or what was done instead and why it isn't asked.
    fn kept_question(
        &mut self,
        copy: &Path,
        bidden: bool,
        passed: &[PathBuf],
    ) -> Result<Confirm, Option<String>> {
        let bytes = match crate::durable::read(copy) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return Err(None),
            Err(error) => {
                return Err(Some(format!(
                    "The edits kept aside at {} can't be read ({error})",
                    copy.display()
                )));
            }
        };
        let loaded = KeptLoaded::parse(&bytes);
        let root = self.workspace.root().to_path_buf();
        let Some(reason) = admissible(loaded.owner.as_ref(), &root) else {
            return Err(Some(self.kept_moved(copy, OTHER, "were another folder's")));
        };
        let records: Vec<&serde_json::Value> = loaded.records.iter().chain(&loaded.aside).collect();
        if loaded.damaged && records.is_empty() {
            return Err(Some(self.kept_moved(copy, UNREADABLE, "couldn't be read")));
        }
        let proof = Proof::of(&root, records.into_iter());
        let mut detail = proof.words(&crate::above::tilde(&root, None), reason);
        if loaded.damaged {
            detail.push_str(&format!(
                "\n\nPart of what was kept can't be read: it stays at {}, whichever you choose.",
                copy.display()
            ));
        }
        let waiting = (self.kept_waiting.iter())
            .filter(|other| *other != copy && !passed.contains(other))
            .count();
        if waiting > 0 {
            let more = if waiting == 1 { "copy" } else { "copies" };
            detail.push_str(&format!(
                "\n\n{waiting} more {more} kept aside after this one: Keep Aside goes on to it."
            ));
        }
        let asked = KeptAsked {
            copy: copy.to_path_buf(),
            root,
            hash: cellix_core::content_hash(&bytes),
            bidden,
            passed: passed.to_vec(),
        };
        Ok(Confirm {
            title: KEPT_TITLE.to_string(),
            detail,
            buttons: vec![
                ("Keep Aside", Choice::KeepKeptAside(asked.clone())),
                ("Put Back", Choice::PutBackKept(asked)),
            ],
            selected: 1,
        })
    }

    /// Moves `copy` out of those waiting, as `prefix`, under a name nothing has, and says
    /// where; or, where it can't be moved, says it stays.
    fn kept_moved(&mut self, copy: &Path, prefix: &str, why: &str) -> String {
        match crate::durable::move_fresh(copy, prefix) {
            Ok(to) => format!(
                "The edits kept aside at {} {why}: they're kept at {}",
                copy.display(),
                to.display()
            ),
            Err(error) => format!(
                "The edits kept aside at {} {why}, and stay there ({error})",
                copy.display()
            ),
        }
    }

    /// The copy `asked` names, read again, if it's still the one asked about, in the folder
    /// asked about, and may be put back here; else says why nothing is done, and asks again
    /// where it changed (codex-106 on 7a7f1727, 3).
    fn kept_still(&mut self, asked: &KeptAsked) -> Option<(Vec<u8>, KeptLoaded)> {
        if self.workspace.root() != asked.root {
            self.say("Nothing was done: this window shows another folder now");
            return None;
        }
        let bytes = match crate::durable::read(&asked.copy) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => {
                self.refresh_kept_waiting();
                self.say(format!(
                    "Nothing was done: the edits kept aside at {} are gone",
                    asked.copy.display()
                ));
                return None;
            }
            Err(error) => {
                self.say(format!(
                    "Nothing was done: the edits kept aside at {} can't be read ({error})",
                    asked.copy.display()
                ));
                return None;
            }
        };
        if cellix_core::content_hash(&bytes) != asked.hash {
            self.say(format!(
                "Nothing was done: the edits kept aside at {} changed since you were asked",
                asked.copy.display()
            ));
            self.ask_kept(asked.bidden, asked.passed.clone());
            return None;
        }
        let loaded = KeptLoaded::parse(&bytes);
        if admissible(loaded.owner.as_ref(), &asked.root).is_none() {
            let said = self.kept_moved(&asked.copy, OTHER, "were another folder's");
            self.refresh_kept_waiting();
            self.say(format!("Nothing was put back. {said}"));
            return None;
        }
        Some((bytes, loaded))
    }

    /// Leaves the copy aside, answered: said as the folder opens, never asked unasked again;
    /// then asks about the next one waiting, where there is one (codex-106 on 7a7f1727, 7).
    pub(super) fn keep_kept_aside(&mut self, asked: &KeptAsked) {
        if self.kept_still(asked).is_none() {
            return;
        }
        let mut passed = asked.passed.clone();
        passed.push(asked.copy.clone());
        let name = asked
            .copy
            .file_name()
            .map(|n| n.to_string_lossy().into_owned());
        if name.as_deref().is_some_and(|n| n.starts_with(UNPROVEN)) {
            match crate::durable::move_fresh(&asked.copy, KEPT_ASIDE) {
                Ok(to) => passed.push(to),
                Err(error) => {
                    self.refresh_kept_waiting();
                    self.say(format!(
                        "The edits stay aside at {}, but will be asked about again: {error}",
                        asked.copy.display()
                    ));
                    return;
                }
            }
        }
        self.ask_kept(asked.bidden, passed);
    }

    /// Opens the copy's tabs and edits as a restore does, marked where the file changed under
    /// them, keeps them as this folder's, and only once they're read back from disk lets the
    /// copy go: cut short between the two, the edits are offered again, never lost, and those
    /// already open aren't opened twice. A copy that couldn't all be read is kept whole, out of
    /// the way; one holding edits left out stays waiting (codex-106 on 7a7f1727, 1, 2 and 8).
    pub(super) fn put_back_kept(&mut self, asked: &KeptAsked) {
        let Some((_, loaded)) = self.kept_still(asked) else {
            return;
        };
        let copy = asked.copy.clone();
        // Nothing is put back where nothing can be kept: the copy would be the only one.
        if !self.writes_state() {
            let why = (self.kept_unread.borrow().clone())
                .unwrap_or_else(|| "this window doesn't keep this folder's tabs".to_string());
            self.say(format!(
                "Nothing was put back: {why}. The edits stay aside at {}",
                copy.display()
            ));
            return;
        }
        let damaged = loaded.damaged;
        let done = self.put_back_records(loaded.records.into_iter().chain(loaded.aside));
        if let Err(error) = self.secure() {
            self.refresh_kept_waiting();
            self.say(format!(
                "The edits are open, but couldn't be kept ({error}): they stay aside at {}",
                copy.display()
            ));
            return;
        }
        // On disk, read back, before the copy goes: a write that wrote nothing, or not all,
        // lets nothing go.
        if let Err(error) = self.kept_holds(&done.held) {
            self.refresh_kept_waiting();
            self.say(format!(
                "The edits are open, but couldn't be read back as kept ({error}): they stay aside \
                 at {}",
                copy.display()
            ));
            return;
        }
        let mut said = vec![done.said()];
        if damaged {
            said.push(self.kept_moved(&copy, UNREADABLE, "couldn't all be read"));
        } else if !done.left.is_empty() {
            let name = copy.file_name().map(|n| n.to_string_lossy().into_owned());
            let answered = if name.as_deref().is_some_and(|n| n.starts_with(UNPROVEN)) {
                crate::durable::move_fresh(&copy, KEPT_ASIDE).unwrap_or(copy.clone())
            } else {
                copy.clone()
            };
            said.push(format!(
                "Edits to {} stay aside at {}: open with edits of their own",
                listed(&done.left),
                answered.display()
            ));
        } else if let Err(error) = self.let_kept_go(asked) {
            said.push(format!(
                "The copy at {} couldn't be let go, and will be offered again ({error})",
                copy.display()
            ));
        }
        self.refresh_kept_waiting();
        said.extend(self.kept_line());
        self.say(said.join(". "));
    }

    /// Opens each record as a restore does, and says what became of each.
    fn put_back_records(
        &mut self,
        records: impl Iterator<Item = serde_json::Value>,
    ) -> PutBackDone {
        let root = self.workspace.root().to_path_buf();
        let mut done = PutBackDone::default();
        let mut aside = Vec::new();
        self.restoring = true;
        for record in records {
            let Some((file, _)) = KeptFile::read(&record) else {
                self.kept_aside.push(record.clone());
                done.held.push(record);
                continue;
            };
            let path = file.path_in(&root);
            if let Some(text) = &file.unsaved
                && let Some(open) = (self.editors.iter())
                    .find(|e| e.buffer.path() == Some(path.as_path()) && e.buffer.is_dirty())
            {
                // The same edits, from the same file, with the same mark and Undo, are there
                // already; any other are left in the copy, never mixed (codex-106, 8).
                let history = |h: &Option<cellix_core::History>| {
                    h.as_ref().and_then(|h| serde_json::to_value(h).ok())
                };
                // Marked as Put Back would mark it: changed under the edits, or not known.
                let marked = file.conflict
                    || file.base.is_none()
                    || file_hash(&path).ok().flatten() != file.base;
                let same = open.buffer.text() == *text
                    && open.buffer.disk_hash() == file.base
                    && open.conflict == marked
                    && (file.history.is_none()
                        || history(&Some(open.buffer.history())) == history(&file.history));
                if same {
                    done.there += 1;
                    done.held.push(record);
                } else {
                    done.left.push(file.path);
                }
                continue;
            }
            match self.put_back(&file) {
                PutBack::Opened { edits, .. } => {
                    done.back += usize::from(edits);
                    if edits {
                        done.held.push(record);
                    }
                }
                PutBack::Gone => {}
                PutBack::Aside => {
                    aside.push((path, file.path));
                    self.kept_aside.push(record.clone());
                    done.held.push(record);
                }
            }
        }
        self.restoring = false;
        // A file open already, unedited, takes its edits as one opened now would.
        for (path, name) in aside {
            let index = (self.editors.iter()).position(|e| e.buffer.path() == Some(&path));
            if index.is_some_and(|index| self.recover_aside(index)) {
                // Not a notebook's results that were kept apart: that's been said.
                let editor = index.and_then(|index| self.editors.get(index));
                done.back += usize::from(editor.is_some_and(|e| e.buffer.is_dirty()));
            } else {
                done.kept.push(name);
            }
        }
        done
    }

    /// Whether what's kept for this folder, read back from disk, holds each of `records`: a
    /// file's edits by its path and its whole text, and a record that couldn't be read as it
    /// was, in what this window last wrote, or beside another's.
    fn kept_holds(&self, records: &[serde_json::Value]) -> io::Result<()> {
        let mut written = Vec::new();
        let places = std::iter::once(self.state_file()).chain(self.kept_beside.borrow().clone());
        for place in places {
            if let Some(bytes) = crate::durable::read(&place)? {
                let loaded = KeptLoaded::parse(&bytes);
                written.extend(loaded.records.into_iter().chain(loaded.aside));
            }
        }
        let held = |record: &serde_json::Value| match KeptFile::read(record) {
            Some((file, _)) => {
                let Some(text) = &file.unsaved else {
                    return true;
                };
                written.iter().filter_map(KeptFile::read).any(|(kept, _)| {
                    kept.path == file.path
                        && kept.path_bytes == file.path_bytes
                        && kept.unsaved.as_ref() == Some(text)
                })
            }
            None => written.contains(record),
        };
        match records.iter().find(|record| !held(record)) {
            None => Ok(()),
            Some(record) => {
                let name = KeptFile::read(record).map_or_else(
                    || "a record that couldn't be read".to_string(),
                    |(file, _)| file.path,
                );
                Err(io::Error::other(format!(
                    "{name} isn't in what was written"
                )))
            }
        }
    }

    /// Lets the copy go, under the folder's lock, once it's still the one asked about.
    fn let_kept_go(&self, asked: &KeptAsked) -> io::Result<()> {
        let _lock = crate::durable::lock(&self.state_file().with_extension("lock"))?;
        match crate::durable::read(&asked.copy)? {
            Some(bytes) if cellix_core::content_hash(&bytes) == asked.hash => {
                std::fs::remove_file(&asked.copy)?;
                crate::durable::sync_folder_of(&asked.copy)
            }
            Some(_) => Err(io::Error::other("it changed since you were asked")),
            None => Ok(()),
        }
    }
}

impl PutBackDone {
    fn said(&self) -> String {
        let back = self.back + self.there;
        let files = if back == 1 { "file" } else { "files" };
        let mut said = if back == 0 {
            "Nothing was put back".to_string()
        } else {
            format!("Unsaved edits to {back} {files} are back")
        };
        if !self.kept.is_empty() {
            let (is, it) = if self.kept.len() == 1 {
                ("isn't", "it opens")
            } else {
                ("aren't", "they open")
            };
            said.push_str(&format!(
                ". Edits to {} are kept, aside, as the file {is} there to open: back when {it}",
                listed(&self.kept)
            ));
        }
        said
    }
}
