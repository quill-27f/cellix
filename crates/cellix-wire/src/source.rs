//! Values shared by Git readers and Source Control windows.
use crate::review::Commit;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// A file git knows something about: what's staged, and what isn't.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub path: PathBuf,
    /// X and Y of `git status`, with `?` for a file git doesn't track.
    pub index: char,
    pub worktree: char,
    /// What a rename or a copy was called, on the side that says `R` or `C`.
    pub old: Option<PathBuf>,
    /// Whether these are the files git named. False for a name this system can't have, on
    /// either: it's only shown then, and nothing may be done to it.
    pub carried: bool,
}

impl Entry {
    pub fn is_untracked(&self) -> bool {
        self.index == '?'
    }

    /// Both sides changed it and git couldn't merge them: `UU`, `AA`, `DD` and the rest.
    pub fn is_conflicted(&self) -> bool {
        matches!(
            (self.index, self.worktree),
            ('U', _) | (_, 'U') | ('A', 'A') | ('D', 'D')
        )
    }

    pub fn is_staged(&self) -> bool {
        !self.is_conflicted() && !matches!(self.index, ' ' | '?')
    }

    pub fn is_unstaged(&self) -> bool {
        !self.is_conflicted() && (self.is_untracked() || self.worktree != ' ')
    }

    /// The name it was renamed from, in one list or the other: gone there as this one is new.
    pub fn renamed_from(&self, staged: bool) -> Option<&Path> {
        let code = if staged { self.index } else { self.worktree };
        self.old.as_deref().filter(|_| code == 'R')
    }

    /// The files its change is of, in one list or the other, to stage or to take back: both
    /// names of a rename, or half of it would be left; none that can't be handed to git.
    pub fn files(&self, staged: bool) -> Vec<PathBuf> {
        if !self.carried {
            return Vec::new();
        }
        let old = self.renamed_from(staged).map(Path::to_path_buf);
        std::iter::once(self.path.clone()).chain(old).collect()
    }

    /// The letter it shows in one list or the other, as VS Code writes them.
    pub fn letter(&self, staged: bool) -> char {
        if self.is_conflicted() {
            return 'C';
        }
        match (self.is_untracked(), staged) {
            (true, _) => 'U',
            (false, true) => self.index,
            (false, false) => self.worktree,
        }
    }
}

/// One stash, newest first in the list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stash {
    pub hash: String,
    /// What git says it is: "WIP on main: 51ad7e0 Bound the queue", or the message given.
    pub message: String,
    pub time: i64,
}

impl Stash {
    /// The message without git's "On main: " or "WIP on main: " in front.
    pub fn title(&self) -> &str {
        let message = self.message.as_str();
        for lead in ["WIP on ", "On "] {
            if let Some((_, rest)) = message
                .strip_prefix(lead)
                .and_then(|rest| rest.split_once(": "))
            {
                return rest;
            }
        }
        message
    }
}

/// What kind of operation stopped with conflicts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Operation {
    Merge,
    Rebase,
    CherryPick,
    Revert,
}

impl Operation {
    pub fn verb(self) -> &'static str {
        match self {
            Operation::Merge => "Merging",
            Operation::Rebase => "Rebasing",
            Operation::CherryPick => "Cherry-picking",
            Operation::Revert => "Reverting",
        }
    }

    pub fn command(self) -> &'static str {
        match self {
            Operation::Merge => "merge",
            Operation::Rebase => "rebase",
            Operation::CherryPick => "cherry-pick",
            Operation::Revert => "revert",
        }
    }
}

/// A merge, rebase, cherry-pick or revert under way.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Underway {
    pub operation: Operation,
    /// The branch or commit coming in, as plainly as git can name it.
    pub incoming: String,
}

/// How long ago, in a few letters: "now", "4 min", "3 hr", "yesterday", "5 days", "2 mo".
pub fn age(time: i64, now: i64) -> String {
    let seconds = (now - time).max(0);
    let minutes = seconds / 60;
    let hours = minutes / 60;
    let days = hours / 24;
    match () {
        _ if minutes < 1 => "now".to_string(),
        _ if hours < 1 => format!("{minutes} min"),
        _ if days < 1 => format!("{hours} hr"),
        _ if days < 2 => "yesterday".to_string(),
        _ if days < 14 => format!("{days} days"),
        _ if days < 60 => format!("{} wk", days / 7),
        _ if days < 365 => format!("{} mo", days / 30),
        _ => format!("{} yr", days / 365),
    }
}

/// How one commit's row of the graph is drawn. Lanes are columns; each is a straight line,
/// and lines meet a commit's dot along its row, so cells and the paint layer can both draw it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphRow {
    /// The lane the commit's dot sits in.
    pub lane: usize,
    /// Lanes with a line in the top half of the row, coming down from newer commits.
    pub above: Vec<bool>,
    /// Lanes with a line in the bottom half, going on to older ones.
    pub below: Vec<bool>,
    /// Other lanes that end at this commit: branches whose next commit is this one.
    pub joins: Vec<usize>,
    /// Lanes leaving this commit for its other parents.
    pub forks: Vec<usize>,
}

impl GraphRow {
    pub fn width(&self) -> usize {
        self.above.len().max(self.below.len()).max(self.lane + 1)
    }

    /// The lanes a line runs across, along the row, from the dot.
    pub fn across(&self) -> Option<(usize, usize)> {
        let ends = self.joins.iter().chain(&self.forks).copied();
        let low = ends.clone().chain([self.lane]).min()?;
        let high = ends.chain([self.lane]).max()?;
        (low != high).then_some((low, high))
    }
}

/// Lays commits out in lanes. Each lane waits for one commit; a commit takes the lane waiting
/// for it, or the first free one, and hands it on to its first parent. The commit checked out
/// keeps the first lane, so its line runs straight down the left however many commits of other
/// branches are listed over it: until it comes, the lane is kept for it, with nothing drawn.
pub fn graph(commits: &[Commit]) -> Vec<GraphRow> {
    let mut lanes: Vec<Option<&str>> = Vec::new();
    let mut kept = (commits.iter().skip(1))
        .find(|c| c.head)
        .map(|c| c.hash.as_str());
    if kept.is_some() {
        lanes.push(kept);
    }
    let drawn = |lanes: &[Option<&str>], kept: Option<&str>| -> Vec<bool> {
        (lanes.iter().enumerate())
            .map(|(i, lane)| lane.is_some() && !(i == 0 && kept.is_some()))
            .collect()
    };
    let free = |lanes: &mut Vec<Option<&str>>, not: Option<usize>| {
        let open = (0..lanes.len()).find(|&i| lanes[i].is_none() && Some(i) != not);
        open.unwrap_or_else(|| {
            lanes.push(None);
            lanes.len() - 1
        })
    };
    let mut rows = Vec::with_capacity(commits.len());
    for commit in commits {
        let above = drawn(&lanes, kept);
        if kept == Some(commit.hash.as_str()) {
            kept = None;
        }
        let waiting: Vec<usize> = (0..lanes.len())
            .filter(|&i| lanes[i] == Some(commit.hash.as_str()))
            .collect();
        let lane = match waiting.first() {
            Some(&lane) => lane,
            None => free(&mut lanes, None),
        };
        let joins: Vec<usize> = waiting.iter().skip(1).copied().collect();
        for &join in &joins {
            lanes[join] = None;
        }
        lanes[lane] = commit.parents.first().map(String::as_str);
        let mut forks = Vec::new();
        for parent in commit.parents.iter().skip(1) {
            let existing = lanes.iter().position(|l| *l == Some(parent.as_str()));
            let to = existing.unwrap_or_else(|| {
                let to = free(&mut lanes, Some(lane));
                lanes[to] = Some(parent.as_str());
                to
            });
            if to != lane {
                forks.push(to);
            }
        }
        // A merge of the commit checked out has its line drawn from the merge on.
        if forks.contains(&0) {
            kept = None;
        }
        while lanes.last() == Some(&None) {
            lanes.pop();
        }
        let below = drawn(&lanes, kept);
        rows.push(GraphRow {
            lane,
            above,
            below,
            joins,
            forks,
        });
    }
    rows
}

/// How things stand with the remote.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Remote {
    /// Commits to push and to pull, or None with no upstream.
    pub counts: Option<(usize, usize)>,
    pub can_publish: bool,
}

pub const SINCE: u16 = 107;
pub const MOST_ROWS: usize = 4096;
pub const MOST_BYTES: usize = 384 * 1024;
pub const MOST_MESSAGE: usize = 64 * 1024;

/// Commit All requires a complete list. When only the staged changes fit,
/// the window can still commit those, unstage them and open Review.
/// Conflicts take precedence during a merge or rebase.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    pub generation: u64,
    pub revision: u64,
    pub entries: Vec<Entry>,
    pub settled: Vec<PathBuf>,
    pub remote: Remote,
    pub busy: Option<String>,
    pub underway: Option<Underway>,
    pub stashes: Vec<Stash>,
    pub commits: Vec<Commit>,
    pub open: Option<(String, Vec<crate::review::Change>)>,
    pub files_omitted: bool,
    pub stashes_omitted: bool,
    /// In an oversized list the complete, conflict-free index can finish
    /// the operation. An empty index can be a valid merge resolution.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub can_finish: bool,
    /// Size of the checked index change set when even its rows do not fit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staged_omitted: Option<usize>,
    /// Total change count when only conflicts or staged entries are sent.
    pub too_large: Option<usize>,
}

impl List {
    pub fn cost(&self) -> Option<usize> {
        let files = self.open.as_ref().map_or(0, |(_, files)| files.len());
        let count = files + self.entries.len() + self.commits.len() + self.stashes.len();
        if self.revision == 0
            || self.generation == 0
            || count > MOST_ROWS
            || self.commits.len() > 100
            || self.settled.len() > self.entries.len()
            || self
                .commits
                .iter()
                .any(|c| c.parents.len() > 64 || c.refs.len() > 256)
            || self.files_omitted && self.open.is_some()
            || self.stashes_omitted && !self.stashes.is_empty()
            || self.staged_omitted.is_some_and(|n| {
                !self.can_finish
                    || n == 0
                    || !self.entries.is_empty()
                    || n > self.too_large.unwrap_or_default()
            })
            || self.can_finish
                && (self.too_large.is_none()
                    || self.underway.is_none()
                    || self.entries.iter().any(Entry::is_conflicted))
            || self.too_large.is_some()
                && (count != self.entries.len()
                    || self.entries.iter().any(Entry::is_unstaged)
                    || self.entries.iter().any(Entry::is_staged)
                        && (!self.settled.is_empty()
                            || self.entries.iter().any(Entry::is_conflicted)))
            || self
                .open
                .as_ref()
                .is_some_and(|(hash, _)| !self.commits.iter().any(|c| c.hash == *hash))
        {
            return None;
        }
        let bytes = crate::encode(self).ok()?.len() + 64;
        (bytes <= MOST_BYTES).then_some(bytes)
    }
}

/// Names a row in the revision this window presented. No client-supplied
/// path, branch name or commit hash ever goes to Git.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Press {
    Stage(u32),
    Unstage(u32),
    StageAll,
    UnstageAll,
    Discard(u32),
    Open(u32),
    Resolve(u32),
    Commit(String),
    Review,
    Sync,
    Abort,
    Expand(u32),
    File(u32),
    ShowStash(u32),
    Apply(u32),
    Pop(u32),
    Drop(u32),
    Stash { kind: Keep, message: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Keep {
    Tracked,
    Untracked,
    Staged,
}

/// One conflict in a file. Lines count from 0 and name the marker lines themselves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    /// The `<<<<<<<` line.
    pub start: usize,
    /// The `|||||||` line of a diff3 conflict, which opens the common ancestor's version.
    pub base: Option<usize>,
    /// The `=======` line.
    pub middle: usize,
    /// The `>>>>>>>` line.
    pub end: usize,
    /// What git wrote after the markers: `HEAD`, a branch, or a commit and its subject.
    pub current: String,
    pub incoming: String,
}

impl Conflict {
    /// Lines of the version that was checked out.
    pub fn current_lines(&self) -> std::ops::Range<usize> {
        self.start + 1..self.base.unwrap_or(self.middle)
    }

    /// Lines of the version coming in.
    pub fn incoming_lines(&self) -> std::ops::Range<usize> {
        self.middle + 1..self.end
    }
}

fn marker<'a>(line: &'a str, mark: &str) -> Option<&'a str> {
    let rest = line.strip_prefix(mark)?;
    let rest = rest.trim_end_matches(['\n', '\r']);
    // Seven marks and then the end of the line or a space: eight `<` is text, not a marker.
    match rest.chars().next() {
        None => Some(""),
        Some(' ') => Some(rest[1..].trim()),
        Some(_) => None,
    }
}

/// Every whole conflict in a text, in order. A block missing its end isn't one.
pub fn conflicts(text: &str) -> Vec<Conflict> {
    in_lines(text.split_inclusive('\n').enumerate())
}

/// The held, unwrapped source lines. A hole cannot complete a card.
pub fn in_lines<'a>(lines: impl IntoIterator<Item = (usize, &'a str)>) -> Vec<Conflict> {
    let mut previous = None;
    let mut found = Vec::new();
    let mut open: Option<Conflict> = None;
    for (index, line) in lines {
        if previous != Some(index) {
            open = None;
        }
        previous = Some(index + 1);
        if let Some(label) = marker(line, "<<<<<<<") {
            open = Some(Conflict {
                start: index,
                base: None,
                middle: usize::MAX,
                end: usize::MAX,
                current: label.to_string(),
                incoming: String::new(),
            });
            continue;
        }
        let Some(conflict) = open.as_mut() else {
            continue;
        };
        if conflict.middle == usize::MAX {
            if conflict.base.is_none() && marker(line, "|||||||").is_some() {
                conflict.base = Some(index);
            } else if marker(line, "=======").is_some_and(str::is_empty) {
                conflict.middle = index;
            }
        } else if let Some(label) = marker(line, ">>>>>>>") {
            conflict.end = index;
            conflict.incoming = label.to_string();
            found.extend(open.take());
        }
    }
    found
}

/// A choice on a conflict's header, right to left as they stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Choice {
    Incoming,
    Current,
    Both,
    Compare,
}
