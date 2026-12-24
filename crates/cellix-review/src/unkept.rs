//! What taking a worktree away would lose for good: the commits only its branch has, the
//! changes not committed, and what git doesn't keep at all, ignored files and new files too big
//! for Review's list (`LARGEST_UNTRACKED`), which Review never shows. Read once for the question
//! that asks, and again on its answer, so nothing that came in between goes unseen (#194).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::git::{fields, git, git_bytes, path_of, status};
use crate::history::LARGEST_UNTRACKED;

/// How long the files git doesn't keep are read for, in all: past it, what's left is named
/// without its size, and the listing says it isn't whole.
pub const READ_FOR: Duration = Duration::from_secs(2);

/// Something git doesn't keep: an ignored file or folder, or a new file too big for Review.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outside {
    /// As git names it from the worktree, a folder ending in `/`, to show.
    pub name: String,
    /// The same, to the byte.
    pub path: PathBuf,
    /// Its size and how many files it holds, or None where it couldn't be read in time.
    pub bytes: Option<u64>,
    pub files: Option<usize>,
    /// When the newest file in it last changed, to tell a folder written to since.
    pub newest: Option<SystemTime>,
    /// A new file too large for Review, which a commit of everything takes in; else what git
    /// ignores (#203).
    pub too_large: bool,
}

/// What a worktree holds that would go with it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unkept {
    /// Commits on its branch that `base` doesn't have; 0 where the branch stays.
    pub commits: usize,
    /// Files with changes not committed, and new files Review lists.
    pub changed: usize,
    /// What git doesn't keep, largest first.
    pub outside: Vec<Outside>,
    /// Some of `outside` couldn't be read in time.
    pub partial: bool,
    /// Its branch's commit and its files' tree as they were read, to tell what moved.
    head: Option<String>,
    tree: String,
}

/// Reads what `worktree` holds that would go with it, counting the commits `base` doesn't
/// have where its branch goes too. None where git can't say: then nothing should go.
pub fn read(worktree: &Path, base: Option<&str>) -> Option<Unkept> {
    read_with(worktree, base, true)
}

/// The new files in `worktree` too large for Review alone, which a commit of all its changes
/// would take in, as a Merge names them; what git ignores isn't read, as no commit takes it
/// (#203). None where git can't say.
pub fn too_large(worktree: &Path) -> Option<Unkept> {
    read_with(worktree, None, false).map(|read| read.only_too_large())
}

fn read_with(worktree: &Path, base: Option<&str>, ignored: bool) -> Option<Unkept> {
    let tree = crate::history::snapshot_tree(worktree)?;
    let head =
        git(worktree, &["rev-parse", "--verify", "-q", "HEAD"]).map(|h| h.trim().to_string());
    let commits = match base {
        Some(base) => git(worktree, &["rev-list", "--count", &format!("{base}..HEAD")])?
            .trim()
            .parse()
            .ok()?,
        None => 0,
    };
    // Changes and new files, one by one: a new file over the limit is one Review leaves out.
    let mut changed = 0;
    let mut outside = Vec::new();
    for file in status(worktree, false)? {
        // One that can't be looked at could be over the limit: then nothing is said of any.
        let path = path_of(&file.name)?;
        let too_big = file.index == '?'
            && fs::symlink_metadata(worktree.join(&path)).ok()?.len() > LARGEST_UNTRACKED;
        if too_big {
            outside.push((path, true));
        } else {
            changed += 1;
        }
    }
    // Ignored files, an ignored folder as one.
    let ignored = if !ignored {
        Vec::new()
    } else {
        git_bytes(
            worktree,
            &[
                "ls-files",
                "-z",
                "--others",
                "--ignored",
                "--exclude-standard",
                "--directory",
            ],
        )?
    };
    for name in fields(&ignored) {
        outside.push((path_of(name)?, false));
    }
    let until = Instant::now() + READ_FOR;
    let mut partial = false;
    let mut outside: Vec<Outside> = (outside.into_iter())
        .map(|(path, too_large)| {
            let read = measure(&worktree.join(&path), until);
            partial |= read.is_none();
            let (bytes, files, newest) = match read {
                Some((bytes, files, newest)) => (Some(bytes), Some(files), newest),
                None => (None, None, None),
            };
            Outside {
                name: path.display().to_string(),
                path,
                bytes,
                files,
                newest,
                too_large,
            }
        })
        .collect();
    largest_first(&mut outside);
    Some(Unkept {
        commits,
        changed,
        outside,
        partial,
        head,
        tree,
    })
}

/// Largest first, and before them what couldn't be read in time: that's likely the largest of
/// all, and past the lines a question has room for it would be only one of "and 3 more".
fn largest_first(outside: &mut [Outside]) {
    outside.sort_by(|a, b| {
        (a.bytes.is_some().cmp(&b.bytes.is_some()))
            .then_with(|| b.bytes.cmp(&a.bytes))
            .then_with(|| a.name.cmp(&b.name))
    });
}

/// A file's or folder's size, how many files it holds and its newest change, or None if it
/// couldn't all be read by `until`. Links aren't followed.
fn measure(path: &Path, until: Instant) -> Option<(u64, usize, Option<SystemTime>)> {
    let mut bytes = 0;
    let mut files = 0;
    let mut newest: Option<SystemTime> = None;
    let mut waiting = vec![path.to_path_buf()];
    while let Some(next) = waiting.pop() {
        if Instant::now() >= until {
            return None;
        }
        let Ok(metadata) = fs::symlink_metadata(&next) else {
            continue;
        };
        if let Ok(changed) = metadata.modified() {
            newest = newest.max(Some(changed));
        }
        if metadata.is_dir() {
            waiting.extend(fs::read_dir(&next).ok()?.flatten().map(|e| e.path()));
        } else {
            bytes += metadata.len();
            files += 1;
        }
    }
    Some((bytes, files, newest))
}

impl Unkept {
    /// The new files too large for Review alone, as a Merge names them: a commit of all the
    /// worktree's changes would take them into the project's history unseen (#203).
    pub fn only_too_large(&self) -> Unkept {
        Unkept {
            outside: (self.outside.iter())
                .filter(|o| o.too_large)
                .cloned()
                .collect(),
            partial: false,
            ..self.clone()
        }
    }

    /// Whether nothing would go but the folder and its branch.
    pub fn is_empty(&self) -> bool {
        self.commits == 0 && self.changed == 0 && self.outside.is_empty()
    }

    /// What's new in `now` since this was read, in words, or None where nothing moved:
    /// "a commit", "uncommitted changes", "files outside git", or some of them.
    pub fn moved(&self, now: &Unkept) -> Option<String> {
        let mut said = Vec::new();
        if self.head != now.head || self.commits != now.commits {
            said.push("a commit");
        }
        if self.tree != now.tree || self.changed != now.changed {
            said.push("uncommitted changes");
        }
        if self.outside != now.outside || self.partial != now.partial {
            said.push("files outside git");
        }
        match said.as_slice() {
            [] => None,
            [one] => Some(one.to_string()),
            [first @ .., last] => Some(format!("{} and {last}", first.join(", "))),
        }
    }

    /// What would go that git has a word for, counted: "3 commits and 2 uncommitted changes".
    /// What git doesn't keep is listed instead, as a folder's files can be thousands.
    pub fn counted(&self) -> String {
        let of = |n: usize, one: &str, many: &str| match n {
            1 => format!("1 {one}"),
            n => format!("{n} {many}"),
        };
        let mut parts = Vec::new();
        if self.commits > 0 {
            parts.push(of(self.commits, "commit", "commits"));
        }
        if self.changed > 0 {
            parts.push(of(
                self.changed,
                "uncommitted change",
                "uncommitted changes",
            ));
        }
        match parts.as_slice() {
            [] => String::new(),
            [one] => one.clone(),
            [first @ .., last] => format!("{} and {last}", first.join(", ")),
        }
    }

    /// What git doesn't keep, a line each, largest first, up to `most` and then how many more:
    /// "target/  3.1 GB, 14000 files", "runs/  4 KB, 12 files", ".env  6 B". Each with its
    /// size, so largest first can be seen.
    pub fn outside_lines(&self, most: usize) -> Vec<String> {
        let mut lines: Vec<String> = (self.outside.iter().take(most))
            .map(|o| {
                let said = match (o.bytes, o.files) {
                    (None, _) => "couldn't be read in time".to_string(),
                    (Some(bytes), Some(files)) if o.name.ends_with('/') => match files {
                        1 => format!("{}, 1 file", size(bytes)),
                        n => format!("{}, {n} files", size(bytes)),
                    },
                    (Some(bytes), _) => size(bytes),
                };
                format!("{}  {said}", o.name)
            })
            .collect();
        if self.outside.len() > most {
            lines.push(format!("and {} more", self.outside.len() - most));
        }
        if self.partial {
            lines.push("These couldn't be listed in full.".to_string());
        }
        lines
    }
}

/// A size as a person reads it: "6 B", "4 KB", "12 MB", "3.1 GB".
fn size(bytes: u64) -> String {
    const GB: f64 = (1u64 << 30) as f64;
    const MB: f64 = (1u64 << 20) as f64;
    const KB: f64 = 1024.0;
    let n = bytes as f64;
    if n >= GB {
        format!("{:.1} GB", n / GB)
    } else if n >= MB {
        format!("{:.0} MB", n / MB)
    } else if n >= KB {
        format!("{:.0} KB", n / KB)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn git_in(root: &Path, args: &[&str]) {
        let done = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .output()
            .unwrap();
        assert!(
            done.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&done.stderr)
        );
    }

    /// What couldn't be read in time stands first, never under "and more".
    #[test]
    fn what_couldnt_be_read_in_time_is_named_first() {
        let of = |name: &str, bytes: Option<u64>| Outside {
            name: name.to_string(),
            path: name.into(),
            bytes,
            files: bytes.map(|_| 1),
            newest: None,
            too_large: false,
        };
        let mut outside = vec![
            of(".env", Some(6)),
            of("runs/", Some(900)),
            of("data/", None),
        ];
        largest_first(&mut outside);
        let read = Unkept {
            outside,
            partial: true,
            ..Unkept::default()
        };
        assert_eq!(
            read.outside_lines(1),
            [
                "data/  couldn't be read in time",
                "and 2 more",
                "These couldn't be listed in full."
            ]
        );
    }

    /// A new file too large for Review is told whatever stands before it in git's answer: a
    /// rename's old name is as long as it is, and a copy's too (codex-review).
    #[test]
    fn a_large_new_file_is_told_after_a_rename_from_any_name() {
        for old in ["a", "a.c", "a longer name.txt"] {
            for copied in [false, true] {
                for staged in [true, false] {
                    let dir = tempfile::tempdir().unwrap();
                    let root = dir.path();
                    git_in(root, &["init", "-q", "-b", "main"]);
                    git_in(root, &["config", "user.name", "t"]);
                    git_in(root, &["config", "user.email", "t@example.com"]);
                    git_in(root, &["config", "status.renames", "copies"]);
                    let text = "a line to know it by\nand another\n";
                    fs::write(root.join(old), text).unwrap();
                    git_in(root, &["add", "-A"]);
                    git_in(root, &["commit", "-qm", "First"]);
                    if copied {
                        fs::write(root.join("anew"), text).unwrap();
                        fs::write(root.join(old), format!("{text}more\n")).unwrap();
                    } else {
                        fs::rename(root.join(old), root.join("anew")).unwrap();
                    }
                    // All of it with -N would stage the old name's removal: no rename then.
                    let add = if staged { ["-A", "."] } else { ["-N", "anew"] };
                    git_in(root, &["add", add[0], add[1]]);
                    let big = fs::File::create(root.join("big.bin")).unwrap();
                    big.set_len(LARGEST_UNTRACKED + 1).unwrap();
                    let said = status(root, false).unwrap();
                    let codes: String = said.iter().flat_map(|f| [f.index, f.worktree]).collect();
                    assert!(codes.contains(if copied { 'C' } else { 'R' }), "{codes}");
                    let large = super::too_large(root).expect("read");
                    let named: Vec<_> = large.outside.iter().map(|o| o.name.as_str()).collect();
                    assert_eq!(named, ["big.bin"], "{old} {codes}");
                    let read = super::read(root, None).expect("read");
                    assert_eq!(read.changed, if copied { 2 } else { 1 }, "{old} {codes}");
                }
            }
        }
    }

    /// An ignored folder is named once with how many files it holds, a new file over Review's
    /// limit by its size, both largest first; what's committed and changed is counted; and
    /// each kind of change since is told apart.
    #[test]
    fn what_a_worktree_would_lose_is_read_and_told() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        git_in(root, &["init", "-q", "-b", "main"]);
        git_in(root, &["config", "user.name", "t"]);
        git_in(root, &["config", "user.email", "t@example.com"]);
        fs::write(root.join(".gitignore"), "runs/\n.env\n").unwrap();
        fs::write(root.join("cart.rs"), "fn total() {}\n").unwrap();
        git_in(root, &["add", "-A"]);
        git_in(root, &["commit", "-qm", "First"]);
        git_in(root, &["checkout", "-q", "-b", "agent/codex"]);
        fs::write(root.join("cart.rs"), "fn total() -> u8 { 1 }\n").unwrap();
        git_in(root, &["commit", "-qam", "Theirs"]);
        fs::create_dir(root.join("runs")).unwrap();
        for n in 0..3 {
            fs::write(root.join(format!("runs/out{n}.csv")), "a,b\n").unwrap();
        }
        fs::write(root.join(".env"), "KEY=1\n").unwrap();
        fs::write(
            root.join("big.bin"),
            vec![0u8; LARGEST_UNTRACKED as usize + 1],
        )
        .unwrap();
        fs::write(root.join("notes.md"), "new\n").unwrap();
        let read = super::read(root, Some("main")).expect("it reads");
        assert_eq!(read.commits, 1);
        assert_eq!(read.changed, 1, "notes.md");
        assert_eq!(read.counted(), "1 commit and 1 uncommitted change");
        assert_eq!(
            read.outside_lines(5),
            ["big.bin  10 MB", "runs/  12 B, 3 files", ".env  6 B"],
            "largest first"
        );
        assert_eq!(read.outside_lines(1), ["big.bin  10 MB", "and 2 more"]);
        let large = super::too_large(root).expect("read");
        assert_eq!(
            large.outside,
            read.only_too_large().outside,
            "one listing, without what git ignores"
        );
        assert_eq!(
            (large.outside.iter())
                .map(|o| o.name.as_str())
                .collect::<Vec<_>>(),
            ["big.bin"],
            "new and too large for Review; what git ignores isn't"
        );
        assert_eq!(read.moved(&super::read(root, Some("main")).unwrap()), None);
        fs::write(root.join("runs/out9.csv"), "late\n").unwrap();
        assert_eq!(
            read.moved(&super::read(root, Some("main")).unwrap())
                .as_deref(),
            Some("files outside git")
        );
        git_in(root, &["commit", "-q", "--allow-empty", "-m", "Later"]);
        let later = super::read(root, Some("main")).unwrap();
        assert_eq!(
            read.moved(&later).as_deref(),
            Some("a commit and files outside git")
        );
        assert!(
            super::read(&root.join("nowhere"), None).is_none(),
            "can't be read"
        );
    }
}
