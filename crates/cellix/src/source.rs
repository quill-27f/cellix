//! Source Control in the sidebar: what's staged, what isn't, and a message to commit it with.
//! Review is for reading what changed. This is for deciding what goes in.

use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;

use cellix_review::conflict::{Underway, has_conflicts, underway};
use cellix_review::{Commit, Entry, Stash, ahead_behind, stashes, status_entries};

pub use cellix_components::source::*;
use cellix_wire::source::Remote;

/// Commits the graph lists.
const GRAPH_COMMITS: usize = 100;
/// What a read of the repository found.
#[derive(Default)]
struct Read {
    entries: Vec<Entry>,
    listed: Listed,
    remote: Remote,
    underway: Option<Underway>,
    stashes: Vec<Stash>,
    settled: Vec<PathBuf>,
    commits: Vec<Commit>,
}

/// What the list was read from, so Commit commits that and nothing else (#196): what was
/// staged, as git's tree or why git can't write one, and each unstaged file's content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    head: Option<String>,
    branch: Option<String>,
    conflicts: Vec<Option<String>>,
    pub staged: Result<String, String>,
    pub files: Vec<(PathBuf, Option<String>)>,
}

impl Default for Listed {
    /// Nothing read yet: Commit waits for a read rather than take what's staged now.
    fn default() -> Self {
        Listed {
            head: None,
            branch: None,
            conflicts: Vec::new(),
            staged: Err("Still reading what changed: Commit again in a moment".to_string()),
            files: Vec::new(),
        }
    }
}

/// The list's entries and what they were read from. What's staged is read first, so where
/// something is staged meanwhile the two differ and Commit refuses, never the other way.
fn read_listed(root: &Path) -> (Vec<Entry>, Listed) {
    let head = cellix_review::head(root);
    let branch = cellix_review::current_branch(root);
    let staged = cellix_review::staged_tree_or_why(root);
    let entries = status_entries(root);
    let paths: Vec<PathBuf> = (entries.iter())
        .filter(|e| e.is_unstaged())
        .flat_map(|e| e.files(false))
        .collect();
    let contents = cellix_review::contents(root, &paths);
    let files = paths.into_iter().zip(contents).collect();
    let conflicts = cellix_review::contents(
        root,
        &entries
            .iter()
            .filter(|e| e.carried && e.is_conflicted())
            .map(|e| e.path.clone())
            .collect::<Vec<_>>(),
    );
    (
        entries,
        Listed {
            staged,
            files,
            head,
            branch,
            conflicts,
        },
    )
}

#[derive(Default)]
pub struct Source {
    pub version: u64,
    pub sync_status: String,
    panel: cellix_components::source::Source,
    pub listed: Option<Listed>,
    reading: Option<Receiver<Read>>,
}

impl std::ops::Deref for Source {
    type Target = cellix_components::source::Source;
    fn deref(&self) -> &Self::Target {
        &self.panel
    }
}
impl std::ops::DerefMut for Source {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.panel
    }
}

impl Source {
    pub fn same_head(&self, root: &Path) -> bool {
        self.listed.as_ref().is_some_and(|l| {
            l.head == cellix_review::head(root) && l.branch == cellix_review::current_branch(root)
        })
    }
    pub fn still_listed(&self, root: &Path) -> bool {
        let (entries, listed) = read_listed(root);
        self.entries == entries
            && self.listed.as_ref() == Some(&listed)
            && self.underway == underway(root)
    }

    /// Reads the state of the repository, away from the screen.
    pub fn refresh(&mut self, root: &Path) {
        if self.reading.is_some() {
            return;
        }
        let root = root.to_path_buf();
        let (done, reading) = crate::wake::channel();
        std::thread::spawn(move || {
            let (entries, listed) = read_listed(&root);
            let counts = ahead_behind(&root);
            let remote = Remote {
                counts,
                can_publish: counts.is_none() && cellix_review::has_remote(&root),
            };
            let settled = settled(&root, &entries);
            let commits = cellix_review::log(&root, GRAPH_COMMITS, true);
            let _ = done.send(Read {
                commits,
                underway: underway(&root),
                stashes: stashes(&root),
                entries,
                listed,
                remote,
                settled,
            });
        });
        self.reading = Some(reading);
    }

    /// Whether a read of the repository is on its way.
    #[cfg(test)]
    pub fn is_reading(&self) -> bool {
        self.reading.is_some()
    }

    /// Reads the list now, on this thread, with what it was read from.
    pub fn read_list_now(&mut self, root: &Path) {
        let (entries, listed) = read_listed(root);
        self.version += 1;
        self.entries = entries;
        self.listed = Some(listed);
    }

    /// Reads again after a change, so what was already on its way can't undo it.
    pub fn reread(&mut self, root: &Path) {
        self.reading = None;
        self.refresh(root);
    }

    /// Takes in what was read. Returns true if it changed anything.
    pub fn poll(&mut self) -> bool {
        let Some(read) = self.reading.as_ref().and_then(|r| r.try_recv().ok()) else {
            return false;
        };
        self.reading = None;
        let changed = self.listed.as_ref() != Some(&read.listed)
            || self.entries != read.entries
            || self.remote != read.remote
            || self.underway != read.underway
            || self.stashes != read.stashes
            || self.settled != read.settled
            || self.graph.commits != read.commits;
        if changed {
            self.version += 1;
        }
        if self.graph.commits != read.commits {
            let open = self.graph.open.take();
            self.graph = Graph::new(read.commits);
            // A commit stays open while it's still listed.
            let listed = |hash: &str| self.graph.commits.iter().any(|c| c.hash == hash);
            self.graph.open = open.filter(|(hash, _)| listed(hash));
        }
        self.entries = read.entries;
        self.listed = Some(read.listed);
        self.remote = read.remote;
        self.underway = read.underway;
        self.stashes = read.stashes;
        self.settled = read.settled;
        if self.graph_wanted && !self.graph.commits.is_empty() {
            self.show_graph();
        }
        changed
    }
}

/// Conflicted files whose text no longer holds a conflict.
fn settled(root: &Path, entries: &[Entry]) -> Vec<PathBuf> {
    let conflicted = entries.iter().filter(|e| e.is_conflicted());
    conflicted
        .filter(|e| {
            // A file deleted on one side has no text to settle; staging it settles it.
            !std::fs::read_to_string(root.join(&e.path)).is_ok_and(|t| has_conflicts(&t))
        })
        .map(|e| e.path.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_from_before_a_change_doesnt_undo_it() {
        let dir = tempfile::tempdir().unwrap();
        let (late, reading) = std::sync::mpsc::channel();
        let mut source = Source {
            reading: Some(reading),
            ..Source::default()
        };
        source.reread(dir.path());
        let stale = Entry {
            path: PathBuf::from("gone.txt"),
            index: 'M',
            worktree: ' ',
            old: None,
            carried: true,
        };
        // The channel it came down was dropped, so nothing can arrive by it.
        let stale = Read {
            entries: vec![stale],
            ..Read::default()
        };
        assert!(late.send(stale).is_err());
    }
}
