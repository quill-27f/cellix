//! The tree's folders and the workspace's questions on the state route (#115 step 4, wire
//! 1.16). A window that opens a folder watches it: the server lists it, sends it whole, and
//! from then on sends the names that changed. A window that closes it lets go, and the server
//! keeps nothing of it for that window. The question the workspace asks (Save or Don't Save
//! from another window, a file changed on disk, …) goes to every window until one answers,
//! and then goes from all of them.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use cellix_wire::state::{Change, Entry, Folder, Object, ObjectId, Question, TREE, Watch};

use crate::App;
use crate::app::state_surfaces::Asked;

/// How often a watched folder is listed again: as often as the tree looks at the disk.
const LOOK: Duration = Duration::from_secs(2);
/// Listings' changes kept per folder, for a window a few batches behind.
const JOURNAL: usize = 16;

/// One change of a folder's names, from one revision to the next.
#[derive(Debug)]
struct Step {
    from: u64,
    to: u64,
    set: Vec<Entry>,
    removed: Vec<String>,
}

#[derive(Debug)]
struct Listed {
    folder: Folder,
    at: Instant,
    journal: VecDeque<Step>,
}

/// The folders of the workspace by identity, for the server's lifetime, and the listing of
/// each one some window watches.
#[derive(Debug)]
pub(super) struct Folders {
    /// From the workspace folder, and whether it is ignored or inside one that is.
    paths: HashMap<ObjectId, (PathBuf, bool)>,
    ids: HashMap<PathBuf, ObjectId>,
    listed: HashMap<ObjectId, Listed>,
    revision: u64,
    /// Which of git's letters the listings have (`App::state_letters`).
    marked: u64,
    /// A look at the watched folders under way on a thread.
    looking: Option<std::sync::mpsc::Receiver<Vec<Found>>>,
    /// Passes over `paths` to retire folders, for the test that they're not quadratic.
    #[cfg(test)]
    scans: usize,
}

/// What a look found of one folder: its identity, its path and its names, if still a folder.
type Found = (ObjectId, PathBuf, Option<Vec<(String, bool, bool)>>);

impl Default for Folders {
    fn default() -> Self {
        Self {
            paths: HashMap::from([(TREE, (PathBuf::new(), false))]),
            ids: HashMap::from([(PathBuf::new(), TREE)]),
            listed: HashMap::new(),
            revision: 0,
            marked: 0,
            looking: None,
            #[cfg(test)]
            scans: 0,
        }
    }
}

/// The tree's order, as the replica checks it: folders first, then by name.
fn order(a: &Entry, b: &Entry) -> std::cmp::Ordering {
    b.dir.cmp(&a.dir).then_with(|| a.name.cmp(&b.name))
}

impl Folders {
    fn id_of(&mut self, path: &Path, ignored: bool) -> ObjectId {
        if let Some(id) = self.ids.get(path) {
            self.paths.insert(*id, (path.to_path_buf(), ignored));
            return *id;
        }
        let id = crate::editor::next_object();
        self.ids.insert(path.to_path_buf(), id);
        self.paths.insert(id, (path.to_path_buf(), ignored));
        id
    }

    /// Ends a folder's identity, and those of the folders in it: a folder gone from the disk
    /// or from its parent's names is never that folder again. One made at its path later is
    /// a new folder with a new id, so a Gone a window reads late is only ever about the
    /// folder that went, never one it opened since.
    fn retire(&mut self, id: ObjectId) {
        self.retire_all(&[id]);
    }

    /// Retires each of `gone` and every folder in them, with one pass over the folders known
    /// however many go: a folder is retired if it or a folder above it is one of `gone`.
    fn retire_all(&mut self, gone: &[ObjectId]) {
        let roots: HashSet<PathBuf> = (gone.iter())
            .filter(|id| **id != TREE)
            .filter_map(|id| self.paths.get(id).map(|(path, _)| path.clone()))
            .collect();
        if roots.is_empty() {
            return;
        }
        #[cfg(test)]
        {
            self.scans += 1;
        }
        let retired: Vec<(ObjectId, PathBuf)> = (self.paths.iter())
            .filter(|(id, (path, _))| **id != TREE && path.ancestors().any(|a| roots.contains(a)))
            .map(|(id, (path, _))| (*id, path.clone()))
            .collect();
        for (id, path) in retired {
            self.paths.remove(&id);
            self.listed.remove(&id);
            if self.ids.get(&path) == Some(&id) {
                self.ids.remove(&path);
            }
        }
    }

    /// The names in a folder as the disk has them: each name, whether it's a folder and
    /// whether it's ignored. None if it isn't a folder any more. Runs on any thread.
    fn read(root: &Path, path: &Path, ignored: bool) -> Option<Vec<(String, bool, bool)>> {
        let dir = root.join(path);
        if !dir.is_dir() {
            return None;
        }
        let names = cellix_core::Workspace::new(root.to_path_buf()).children(&dir, ignored);
        Some(
            (names.into_iter())
                .map(|e| (e.name, e.is_dir, e.ignored))
                .collect(),
        )
    }

    /// A folder's entries from what the disk had, with git's letters as the workspace last
    /// saw them.
    fn entries(&mut self, app: &App, path: &Path, read: Vec<(String, bool, bool)>) -> Vec<Entry> {
        let root = app.workspace.root().join(path);
        let mut entries: Vec<Entry> = (read.into_iter())
            .map(|(name, dir, ignored)| Entry {
                id: if dir {
                    self.id_of(&path.join(&name), ignored)
                } else {
                    0
                },
                status: app.state_letter(&root.join(&name)),
                name,
                dir,
                ignored,
            })
            .collect();
        // Two names that read the same once made text are one to a window.
        entries.sort_by(order);
        entries.dedup_by(|a, b| a.name == b.name);
        entries
    }

    /// The folder as it was last listed, listing it now if no window watched it before: as
    /// opening a folder in a window's own tree lists it at once.
    fn current(&mut self, app: &App, id: ObjectId, now: Instant) -> Option<&Listed> {
        if !self.listed.contains_key(&id) {
            let (path, ignored) = self.paths.get(&id)?.clone();
            let Some(read) = Self::read(app.workspace.root(), &path, ignored) else {
                self.retire(id);
                return None;
            };
            let entries = self.entries(app, &path, read);
            self.revision += 1;
            let folder = Folder {
                id,
                path: path.to_string_lossy().into_owned(),
                revision: self.revision,
                entries,
            };
            self.listed.insert(
                id,
                Listed {
                    folder,
                    at: now,
                    journal: VecDeque::new(),
                },
            );
        }
        self.listed.get(&id)
    }

    /// Lets go of the listings no window watches, and starts listing again those due, on a
    /// thread: a folder of thousands takes tens of milliseconds, which the loop can't give
    /// every two seconds.
    pub fn look(&mut self, app: &App, watched: &HashSet<ObjectId>, now: Instant) {
        self.listed.retain(|id, _| watched.contains(id));
        if self.looking.is_some() {
            return;
        }
        // Git's letters come after the names at first, and change with a commit: they show with
        // the count on the Git icon, not at the next look.
        let marked = std::mem::replace(&mut self.marked, app.state_letters()) != self.marked;
        let mut due = Vec::new();
        for (id, listed) in &mut self.listed {
            if marked || now.saturating_duration_since(listed.at) >= LOOK {
                listed.at = now;
                let (path, ignored) = self.paths[id].clone();
                due.push((*id, path, ignored));
            }
        }
        if due.is_empty() {
            return;
        }
        let root = app.workspace.root().to_path_buf();
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let found = (due.into_iter())
                .map(|(id, path, ignored)| {
                    let read = Self::read(&root, &path, ignored);
                    (id, path, read)
                })
                .collect();
            let _ = send.send(found);
        });
        self.looking = Some(receive);
    }

    /// Takes in what a look found, with git's letters as they are now. Says whether a
    /// listing changed.
    pub fn poll(&mut self, app: &App) -> bool {
        let Some(receive) = &self.looking else {
            return false;
        };
        let found: Vec<Found> = match receive.try_recv() {
            Ok(found) => found,
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Vec::new(),
        };
        self.looking = None;
        let mut changed = false;
        for (id, path, read) in found {
            if !self.listed.contains_key(&id) {
                // Let go of while it was read.
                continue;
            }
            let Some(read) = read else {
                // Gone from the disk: each window watching it is told so.
                self.retire(id);
                changed = true;
                continue;
            };
            let entries = self.entries(app, &path, read);
            // A folder in it that went, or is a file now, is gone for good.
            let now: HashSet<ObjectId> = (entries.iter()).filter(|e| e.dir).map(|e| e.id).collect();
            let went: Vec<ObjectId> = (self.listed[&id].folder.entries.iter())
                .filter(|old| old.dir && !now.contains(&old.id))
                .map(|old| old.id)
                .collect();
            self.retire_all(&went);
            let listed = self.listed.get_mut(&id).expect("held above");
            let (set, removed) = differ(&listed.folder.entries, &entries);
            if set.is_empty() && removed.is_empty() {
                continue;
            }
            self.revision += 1;
            listed.journal.push_back(Step {
                from: listed.folder.revision,
                to: self.revision,
                set,
                removed,
            });
            while listed.journal.len() > JOURNAL {
                listed.journal.pop_front();
            }
            listed.folder.entries = entries;
            listed.folder.revision = self.revision;
            changed = true;
        }
        changed
    }

    /// Whether a look is under way, for tests.
    #[cfg(test)]
    pub fn looking(&self) -> bool {
        self.looking.is_some()
    }

    /// Folders with a listing held, for tests.
    #[cfg(test)]
    pub fn held(&self) -> usize {
        self.listed.len()
    }
}

/// The names of `new` that are new or changed, and those of `old` that went.
fn differ(old: &[Entry], new: &[Entry]) -> (Vec<Entry>, Vec<String>) {
    let before: HashMap<&str, &Entry> = old.iter().map(|e| (e.name.as_str(), e)).collect();
    let after: HashSet<&str> = new.iter().map(|e| e.name.as_str()).collect();
    let set = (new.iter())
        .filter(|e| before.get(e.name.as_str()) != Some(e))
        .cloned()
        .collect();
    let removed = (old.iter())
        .filter(|e| !after.contains(e.name.as_str()))
        .map(|e| e.name.clone())
        .collect();
    (set, removed)
}

/// The question the workspace is asking, under the id the workspace gave it when it was
/// asked: a question asked again in the same words is a new one.
#[derive(Debug, Default)]
pub(super) struct Asking {
    current: Option<Question>,
}

impl Asking {
    /// The question now, from the workspace's.
    pub fn now(&mut self, app: &App) -> Option<&Question> {
        self.current = app.state_question().map(|a: Asked| Question {
            id: a.id,
            title: a.title,
            detail: a.detail,
            buttons: a.buttons,
            // As the frame window's dialog starts and as its Esc answers (Codex's batch 8
            // review, 4).
            default: Some(a.default),
            cancel: a.cancel,
        });
        self.current.as_ref()
    }

    /// Whether the question changed since it was last looked at.
    pub fn moved(&mut self, app: &App) -> bool {
        let before = self.current.as_ref().map(|q| q.id);
        before != self.now(app).map(|q| q.id)
    }
}

/// What one state client was told of the tree and the questions.
#[derive(Debug, Default)]
pub(super) struct TreeLink {
    /// The client reads 1.16's kinds.
    on: bool,
    /// Folders it was told of: what it may watch.
    known: HashSet<ObjectId>,
    /// Folders it watched that were gone when a snapshot was made, which a snapshot can't
    /// say: the next delta does.
    gone: Vec<ObjectId>,
    /// Folders it watches, with the revision it holds, none until sent.
    watched: HashMap<ObjectId, Option<u64>>,
    question: Option<ObjectId>,
    /// When that question reached it, by the workspace's clock: a window before 1.35 says
    /// nothing of how long it showed it, so its answer is timed from here (#149). None while
    /// what first named it waits to be written (#411).
    question_sent: Option<Instant>,
    naming: Naming,
}

/// How far the message that first named the question has come.
#[derive(Debug, Default)]
enum Naming {
    /// No question, or it has been written.
    #[default]
    Settled,
    /// Made, and not handed to the connection yet.
    Made,
    Sent(cellix_wire::Receipt),
}

impl TreeLink {
    /// When question `id` reached this client, if it has.
    pub fn sent(&self, id: ObjectId) -> Option<Instant> {
        self.question_sent.filter(|_| self.question == Some(id))
    }

    /// What's being made names question `id`, for the first time unless it was named before.
    fn told(&mut self, id: ObjectId) {
        if self.question != Some(id) {
            self.forget_question();
            self.question = Some(id);
            self.naming = Naming::Made;
        }
    }

    fn forget_question(&mut self) {
        (self.question, self.question_sent) = (None, None);
        self.naming = Naming::Settled;
    }

    /// What was made is the connection's now, and `receipt` says what becomes of it.
    pub fn named(&mut self, receipt: &cellix_wire::Receipt, clock: impl FnOnce() -> Instant) {
        if matches!(self.naming, Naming::Made) {
            receipt.watch();
            self.naming = Naming::Sent(receipt.clone());
            self.reached(clock);
        }
    }

    /// The question's time begins now, if what first named it has been written. `clock` is read
    /// only once that's seen: read before, the loop's own wait in between would count as time
    /// the question stood there (codex-review on ed248348f).
    pub fn reached(&mut self, clock: impl FnOnce() -> Instant) {
        if let Naming::Sent(receipt) = &self.naming
            && receipt.went() == cellix_wire::Went::Written
        {
            self.question_sent = Some(clock());
            self.naming = Naming::Settled;
        }
    }

    pub fn new(on: bool) -> Self {
        Self {
            on,
            known: HashSet::from([TREE]),
            ..Self::default()
        }
    }

    pub fn on(&self) -> bool {
        self.on
    }

    /// Takes a watch of a folder; false if it isn't one, for the documents to take.
    pub fn watch(&mut self, watch: &Watch) -> bool {
        if !self.on || !self.known.contains(&watch.id) {
            return false;
        }
        if watch.ranges.is_empty() {
            self.watched.remove(&watch.id);
        } else {
            self.watched.insert(watch.id, None);
        }
        true
    }

    pub fn watching(&self) -> impl Iterator<Item = ObjectId> + '_ {
        self.watched.keys().copied()
    }

    fn know(&mut self, entries: &[Entry]) {
        self.known
            .extend(entries.iter().filter(|e| e.dir).map(|e| e.id));
    }

    /// The folders watched and the open question, whole, for a snapshot.
    pub fn objects(
        &mut self,
        app: &App,
        folders: &mut Folders,
        asking: &mut Asking,
        now: Instant,
    ) -> Vec<Object> {
        let mut out = Vec::new();
        if !self.on {
            return out;
        }
        let ids: Vec<ObjectId> = self.watched.keys().copied().collect();
        for id in ids {
            match folders.current(app, id, now) {
                Some(listed) => {
                    let folder = listed.folder.clone();
                    self.know(&folder.entries);
                    self.watched.insert(id, Some(folder.revision));
                    out.push(Object::Folder(folder));
                }
                None => {
                    self.watched.remove(&id);
                    self.gone.push(id);
                }
            }
        }
        match asking.now(app).cloned() {
            Some(question) => {
                self.told(question.id);
                out.push(Object::Question(question));
            }
            None => self.forget_question(),
        }
        out
    }

    /// What changed in the folders watched and the question since this client was last told.
    pub fn changes(
        &mut self,
        app: &App,
        folders: &mut Folders,
        asking: &mut Asking,
        now: Instant,
    ) -> Vec<Change> {
        let mut out = Vec::new();
        if !self.on {
            return out;
        }
        out.extend(self.gone.drain(..).map(Change::Gone));
        let ids: Vec<(ObjectId, Option<u64>)> =
            self.watched.iter().map(|(id, held)| (*id, *held)).collect();
        for (id, held) in ids {
            let Some(listed) = folders.current(app, id, now) else {
                self.watched.remove(&id);
                out.push(Change::Gone(id));
                continue;
            };
            let revision = listed.folder.revision;
            if held == Some(revision) {
                continue;
            }
            let steps = held.and_then(|held| {
                let at = listed.journal.iter().position(|s| s.from == held)?;
                Some(listed.journal.iter().skip(at).collect::<Vec<_>>())
            });
            let mut learned = Vec::new();
            match steps {
                Some(steps) => {
                    for step in steps {
                        learned.extend(step.set.iter().cloned());
                        out.push(Change::Entries {
                            id,
                            from: step.from,
                            to: step.to,
                            set: step.set.clone(),
                            removed: step.removed.clone(),
                        });
                    }
                }
                None => {
                    learned.extend(listed.folder.entries.iter().cloned());
                    out.push(Change::Folder(listed.folder.clone()));
                }
            }
            self.know(&learned);
            self.watched.insert(id, Some(revision));
        }
        let now_asked = asking.now(app).cloned();
        if now_asked.as_ref().map(|q| q.id) != self.question {
            if let Some(old) = self.question {
                self.forget_question();
                out.push(Change::Gone(old));
            }
            if let Some(question) = now_asked {
                self.told(question.id);
                out.push(Change::Question(question));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An older window's question is timed from when the message that first named it was
    /// written, and from no other: not a later one that names it again, nor one before it that
    /// named another; and never where that failed (codex-review on #411, 7).
    #[test]
    fn a_question_is_told_once_what_first_named_it_is_written() {
        use cellix_wire::{Receipt, Went};
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        // Read while nothing is written, a clock would count the wait that follows.
        let never = || -> Instant { panic!("the clock was read before it was written") };
        let waits = || Receipt::new(Went::Waiting);
        let mut link = TreeLink::new(true);
        let [first, again, late, other, failed] = [(); 5].map(|()| waits());
        link.told(7);
        link.named(&first, never);
        link.reached(never);
        assert_eq!(link.sent(7), None, "it waits");
        link.told(7);
        link.named(&again, never);
        first.settle(Went::Written);
        let mut read = 0;
        for ms in [30, 40] {
            link.reached(|| {
                read += 1;
                at(ms)
            });
        }
        assert_eq!((link.sent(7), read), (Some(at(30)), 1), "read once");
        again.settle(Went::Written);
        link.told(7);
        link.named(&again, never);
        link.reached(never);
        assert_eq!(link.sent(7), Some(at(30)), "not begun anew");

        link.told(8);
        link.named(&late, never);
        link.told(9);
        link.named(&other, never);
        late.settle(Went::Written);
        link.reached(never);
        assert_eq!((link.sent(8), link.sent(9)), (None, None));
        other.settle(Went::Written);
        link.reached(|| at(90));
        assert_eq!(link.sent(9), Some(at(90)));

        link.told(10);
        link.named(&failed, never);
        failed.settle(Went::Failed);
        link.reached(never);
        assert_eq!(link.sent(10), None);

        // Written before it's handed over, as over a direct connection.
        link.told(11);
        link.named(&Receipt::new(Went::Written), || at(110));
        assert_eq!(link.sent(11), Some(at(110)));
    }

    /// A folder with 2,000 folders in it, each with one more, goes: the server looks over
    /// the folders it knows once to retire all of them, not once for each, and keeps only
    /// what was outside it (Codex's batch 3 review, 8).
    #[test]
    fn retiring_a_big_folder_looks_over_the_folders_once() {
        let mut folders = Folders::default();
        let big = folders.id_of(Path::new("big"), false);
        for i in 0..2000 {
            let dir = Path::new("big").join(format!("d{i}"));
            folders.id_of(&dir, false);
            folders.id_of(&dir.join("inner"), false);
        }
        let kept = folders.id_of(Path::new("bigger"), false);
        folders.scans = 0;
        folders.retire(big);
        assert_eq!(folders.scans, 1);
        let left: HashSet<ObjectId> = folders.paths.keys().copied().collect();
        assert_eq!(
            left,
            HashSet::from([TREE, kept]),
            "only what was outside it"
        );
        assert_eq!(folders.ids.len(), 2);
    }
}
