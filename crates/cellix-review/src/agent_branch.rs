//! An agent's own branch, checked out in a worktree beside the project: started from the
//! Agents tab when the project says each agent gets one, read in Review as that agent's work,
//! merged back into the branch the project is on once reviewed, or thrown away. The project's
//! own checkout isn't touched until the merge.
//!
//! Which agents have one, and whether a new agent gets one, is kept per project in
//! `.cellix/worktrees.json`, which git ignores.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::git::{Change, command, current_branch, git, literal, remove_worktree, status};
use crate::look::to_stage;
pub use cellix_wire::review::Record;

/// Where the project keeps its agents' worktrees, under its own folder.
const FILE: &str = ".cellix/worktrees.json";
/// What every agent's branch starts with, so they read as agents' and sort together.
pub const PREFIX: &str = "agent/";

/// The project's word on worktrees for agents.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Store {
    /// Whether an agent started from the Agents tab gets a worktree of its own. Off until the
    /// person turns it on, and then on for this project only.
    #[serde(default)]
    pub own_worktree: bool,
    /// The agents started in a worktree here, oldest first.
    #[serde(default)]
    pub agents: Vec<Record>,
}

pub fn load(root: &Path) -> Store {
    fs::read(root.join(FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn save(root: &Path, store: &Store) -> io::Result<()> {
    let path = root.join(FILE);
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
        crate::tasks::ignore_own_files(folder)?;
    }
    let text = serde_json::to_string_pretty(store)?;
    // Written whole beside it, then put in its place, so a reader never sees half of it.
    let fresh = path.with_extension("json.tmp");
    fs::write(&fresh, text)?;
    fs::rename(fresh, path)
}

/// The record of the worktree at `path`, if an agent was started in it here.
pub fn record_at(root: &Path, path: &Path) -> Option<Record> {
    load(root).agents.into_iter().find(|r| same(&r.path, path))
}

fn same(a: &Path, b: &Path) -> bool {
    let canon = |p: &Path| fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    a == b || canon(a) == canon(b)
}

/// A branch for an agent called `agent`, and its folder, that neither git nor the disk has
/// yet: `agent/codex`, then `agent/codex-2` and on. `folder` says where a branch's worktree
/// goes.
pub fn free_branch(
    root: &Path,
    agent: &str,
    folder: impl Fn(&str) -> PathBuf,
) -> (String, PathBuf) {
    let slug: String = agent
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let slug = slug.trim_matches('-');
    let slug = if slug.is_empty() { "agent" } else { slug };
    let mut number = 1;
    loop {
        let branch = if number == 1 {
            format!("{PREFIX}{slug}")
        } else {
            format!("{PREFIX}{slug}-{number}")
        };
        let reference = format!("refs/heads/{branch}");
        let taken = git(root, &["rev-parse", "--verify", "-q", &reference]).is_some();
        let place = folder(&branch);
        if !taken && !place.exists() {
            return (branch, place);
        }
        number += 1;
    }
}

/// Where the agent's branch left the project's: what its work is read against. The branch it
/// left keeps moving, so this is where the two last met.
pub fn fork_point(root: &Path, record: &Record) -> Option<String> {
    let found = git(root, &["merge-base", "HEAD", &record.branch])?;
    Some(found.trim().to_string()).filter(|s| !s.is_empty())
}

/// What the agent changed on its branch since it left the project's, committed or not, new
/// files too, and where that's read from: the files and the commit they're read against.
pub fn work(root: &Path, record: &Record) -> Option<(String, Vec<Change>)> {
    if !record.path.is_dir() {
        return None;
    }
    let base = fork_point(root, record)?;
    let changes = crate::history::changed_since(&record.path, &base);
    Some((base, changes))
}

/// The tree in the worktree as it stands, by git's name for it: the same name while nothing
/// in it changes, so what was reviewed can be told from what's there now.
pub fn snapshot(path: &Path) -> Option<String> {
    crate::history::snapshot_tree(path)
}

/// How a merge went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Merged {
    /// The agent's work is in the project's branch, which is named.
    Done(String),
    /// Merging would conflict in these files: nothing was merged, nothing changed.
    Conflicts(Vec<String>),
    /// Merged as far as git could: these files have conflicts marked in them, for the person
    /// to resolve and commit. The worktree and its branch stay as they were.
    Stopped(Vec<String>),
    /// Nothing was done, for the reason given.
    Refused(String),
}

/// Merges the agent's branch into the branch the project is on. What it hasn't committed in
/// its worktree is committed there first, under `message`, so all that was reviewed goes; but
/// not the files `leave` names, new files too large for Review that the person chose to leave
/// out, which stay in the worktree uncommitted (#203).
/// Where the two branches conflict, nothing is merged unless `through` says to go on, which
/// leaves the conflicts marked in the project's files to resolve. The worktree and its branch
/// are never touched beyond that commit.
pub fn merge(
    root: &Path,
    record: &Record,
    message: &str,
    through: bool,
    leave: &[PathBuf],
) -> Merged {
    let Some(into) = current_branch(root) else {
        return Merged::Refused("The project isn't on a branch to merge into".into());
    };
    let there = record.path.is_dir();
    let Some(uncommitted) = (if there {
        status(&record.path, false)
    } else {
        Some(Vec::new())
    }) else {
        let why = "Merged nothing: git can't say what's in its worktree";
        return Merged::Refused(why.into());
    };
    if !uncommitted.is_empty() {
        if let Err(why) = to_stage(&record.path, leave, "look at its work again, then Merge") {
            return Merged::Refused(why);
        }
        let mut added = run(&record.path, &["add", "-A"]);
        if added.is_ok() && !leave.is_empty() {
            let names: Vec<OsString> = leave.iter().map(|path| literal(path)).collect();
            added = run_on(&record.path, &["reset", "-q", "--"], &names);
        }
        // Nothing staged once they're left out: what's committed already is what goes.
        let staged = run(&record.path, &["diff", "--cached", "--quiet"]).is_err();
        let committed = added.and_then(|()| {
            if staged {
                run(&record.path, &["commit", "-q", "-m", message])
            } else {
                Ok(())
            }
        });
        if let Err(why) = committed {
            return Merged::Refused(format!("Couldn't commit its work in its worktree: {why}"));
        }
    }
    if !through {
        let conflicts = conflicts(root, &record.branch);
        if !conflicts.is_empty() {
            return Merged::Conflicts(conflicts);
        }
    }
    let title = format!("Merge {}: {}'s work", record.branch, record.agent);
    match run(
        root,
        &[
            "merge",
            "--no-ff",
            "--no-edit",
            "-m",
            &title,
            &record.branch,
        ],
    ) {
        Ok(()) => Merged::Done(into),
        Err(said) => {
            let marked = unmerged(root);
            if marked.is_empty() {
                Merged::Refused(plainly(&said))
            } else {
                Merged::Stopped(marked)
            }
        }
    }
}

/// The files merging `branch` into HEAD would conflict in, found without touching the
/// checkout (`git merge-tree`). Empty where it merges cleanly.
pub fn conflicts(root: &Path, branch: &str) -> Vec<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["merge-tree", "--write-tree", "--name-only", "--no-messages"])
        .args(["HEAD", branch])
        .env("GIT_OPTIONAL_LOCKS", "0")
        .output();
    let Ok(output) = output else {
        return Vec::new();
    };
    // 0 merges cleanly, 1 conflicts; anything else is git unable to say.
    if output.status.code() != Some(1) {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut names: Vec<String> = text
        .lines()
        .skip(1)
        .take_while(|line| !line.is_empty())
        .map(str::to_string)
        .collect();
    names.dedup();
    names
}

/// Files a merge under way has left with conflicts.
fn unmerged(root: &Path) -> Vec<String> {
    git(root, &["diff", "--name-only", "--diff-filter=U"])
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

/// What git said, as a person would: its refusal to overwrite the person's own changes names
/// them and what to do.
fn plainly(said: &str) -> String {
    if said.contains("would be overwritten") {
        let files: Vec<&str> = said
            .lines()
            .filter(|line| line.starts_with('\t'))
            .map(str::trim)
            .collect();
        let named = if files.is_empty() {
            "files it changes".to_string()
        } else {
            files.join(", ")
        };
        return format!(
            "Your own changes to {named} would be overwritten: commit them or put them aside first"
        );
    }
    said.lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("git refused")
        .trim()
        .to_string()
}

/// Takes the worktree and its branch away, with whatever is in them.
pub fn discard(root: &Path, record: &Record) -> Result<(), String> {
    if record.path.exists() {
        remove_worktree(root, &record.path, true)?;
    }
    let _ = run(root, &["worktree", "prune"]);
    let reference = format!("refs/heads/{}", record.branch);
    if git(root, &["rev-parse", "--verify", "-q", &reference]).is_some() {
        run(root, &["branch", "-D", &record.branch])?;
    }
    Ok(())
}

/// Runs git in `root`, with what it said on failure: all of it, as a merge's refusal is over
/// several lines.
fn run(root: &Path, args: &[&str]) -> Result<(), String> {
    run_on(root, args, &[])
}

/// `run` with `names` after `args`, each made by `literal`.
fn run_on(root: &Path, args: &[&str], names: &[OsString]) -> Result<(), String> {
    let output = command(root)
        .args(args)
        .args(names)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|e| e.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    let mut said = String::from_utf8_lossy(&output.stderr).into_owned();
    if said.trim().is_empty() {
        said = String::from_utf8_lossy(&output.stdout).into_owned();
    }
    Err(said.trim_end().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git_in(root: &Path, args: &[&str]) -> String {
        let done = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .output()
            .unwrap();
        assert!(
            done.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&done.stderr)
        );
        String::from_utf8_lossy(&done.stdout).trim().to_string()
    }

    fn repository() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("shop");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("cart.rs"), "fn total() {}\n").unwrap();
        git_in(&root, &["init", "-q", "-b", "main"]);
        git_in(&root, &["config", "user.name", "t"]);
        git_in(&root, &["config", "user.email", "t@example.com"]);
        git_in(&root, &["add", "-A"]);
        git_in(&root, &["commit", "-qm", "First"]);
        (dir, fs::canonicalize(&root).unwrap())
    }

    fn started(root: &Path, agent: &str) -> Record {
        let beside = root.with_file_name("shop.worktrees");
        let (branch, path) = free_branch(root, agent, |b| beside.join(b.replace('/', "-")));
        fs::create_dir_all(&beside).unwrap();
        crate::git::add_worktree(root, &branch, &path).unwrap();
        Record {
            agent: agent.to_string(),
            program: agent.to_lowercase(),
            branch,
            path,
            into: "main".into(),
        }
    }

    /// Two agents get two branches, and what one writes in its worktree is its work alone,
    /// read against where it left the project, and the project's files stay as they were.
    #[test]
    fn each_agent_gets_a_branch_of_its_own_and_its_work_is_read_from_it() {
        let (_dir, root) = repository();
        let codex = started(&root, "Codex");
        let again = started(&root, "Codex");
        assert_eq!(codex.branch, "agent/codex");
        assert_eq!(again.branch, "agent/codex-2");
        fs::write(codex.path.join("cart.rs"), "fn total() -> u32 { 0 }\n").unwrap();
        fs::write(codex.path.join("tax.rs"), "fn tax() {}\n").unwrap();
        let (_, changes) = work(&root, &codex).unwrap();
        let mut names: Vec<String> = changes
            .iter()
            .map(|c| c.path.display().to_string())
            .collect();
        names.sort();
        assert_eq!(names, ["cart.rs", "tax.rs"]);
        assert!(work(&root, &again).unwrap().1.is_empty());
        assert_eq!(
            fs::read_to_string(root.join("cart.rs")).unwrap(),
            "fn total() {}\n"
        );
        let store = Store {
            own_worktree: true,
            agents: vec![codex.clone()],
        };
        save(&root, &store).unwrap();
        assert_eq!(load(&root), store);
        assert_eq!(record_at(&root, &codex.path), Some(codex));
        assert!(
            crate::changed_files(&root).is_empty(),
            "its record is ignored by git"
        );
    }

    /// A file chosen to stay in the worktree stays, and only it: not one its name would match as
    /// a pattern (#275).
    #[test]
    fn a_merge_leaves_out_the_file_named_alone() {
        let (_dir, root) = repository();
        let codex = started(&root, "Codex");
        for name in ["big[1].bin", "big1.bin"] {
            fs::write(codex.path.join(name), "big\n").unwrap();
        }
        assert_eq!(
            merge(&root, &codex, "Codex's work", false, &["big[1].bin".into()]),
            Merged::Done("main".into())
        );
        assert!(root.join("big1.bin").is_file());
        assert!(!root.join("big[1].bin").exists());
        assert!(codex.path.join("big[1].bin").is_file());
    }

    /// A file chosen to stay that's a folder by then: nothing is merged, rather than leave out
    /// all the folder holds unasked.
    #[test]
    fn a_merge_leaving_out_a_file_that_became_a_folder_is_refused() {
        let (_dir, root) = repository();
        let codex = started(&root, "Codex");
        fs::create_dir(codex.path.join("big.bin")).unwrap();
        fs::write(codex.path.join("big.bin/work.txt"), "work\n").unwrap();
        let merged = merge(&root, &codex, "Codex's work", false, &["big.bin".into()]);
        let Merged::Refused(why) = merged else {
            panic!("{merged:?}");
        };
        assert!(why.starts_with("big.bin is a folder now"), "{why}");
        assert!(!root.join("big.bin").exists());
    }

    /// Where git can't say what's uncommitted in the worktree, nothing is merged: merged without
    /// it, the work left there would be missing unsaid.
    #[test]
    fn a_merge_whose_worktree_git_cant_read_is_refused() {
        let (_dir, root) = repository();
        let codex = started(&root, "Codex");
        fs::write(codex.path.join("done.txt"), "committed\n").unwrap();
        git_in(&codex.path, &["add", "-A"]);
        git_in(&codex.path, &["commit", "-qm", "Done"]);
        fs::write(codex.path.join("more.txt"), "not yet\n").unwrap();
        let index = crate::git::path_said(&codex.path, &["rev-parse", "--absolute-git-dir"]);
        fs::write(index.unwrap().join("index"), "no index").unwrap();
        let merged = merge(&root, &codex, "Codex's work", false, &[]);
        assert_eq!(
            merged,
            Merged::Refused("Merged nothing: git can't say what's in its worktree".into())
        );
        assert!(!root.join("done.txt").exists());
    }

    /// A merge commits what the agent left uncommitted and merges its branch; one that would
    /// conflict merges nothing until asked to go on, then leaves the conflict marked.
    #[test]
    fn a_merge_brings_the_work_back_and_a_conflict_is_said_before_anything_changes() {
        let (_dir, root) = repository();
        let codex = started(&root, "Codex");
        fs::write(codex.path.join("tax.rs"), "fn tax() {}\n").unwrap();
        assert_eq!(
            merge(&root, &codex, "Codex's work", false, &[]),
            Merged::Done("main".into())
        );
        assert!(root.join("tax.rs").exists());
        assert!(git_in(&root, &["log", "-1", "--format=%s"]).contains("agent/codex"));

        let gemini = started(&root, "Gemini");
        fs::write(gemini.path.join("cart.rs"), "fn total() -> u8 { 1 }\n").unwrap();
        fs::write(root.join("cart.rs"), "fn total() -> u16 { 2 }\n").unwrap();
        git_in(&root, &["commit", "-qam", "Mine"]);
        let before = git_in(&root, &["rev-parse", "HEAD"]);
        assert_eq!(
            merge(&root, &gemini, "Gemini's work", false, &[]),
            Merged::Conflicts(vec!["cart.rs".into()])
        );
        assert_eq!(
            git_in(&root, &["rev-parse", "HEAD"]),
            before,
            "nothing merged"
        );
        assert_eq!(
            fs::read_to_string(root.join("cart.rs")).unwrap(),
            "fn total() -> u16 { 2 }\n"
        );
        assert_eq!(
            merge(&root, &gemini, "Gemini's work", true, &[]),
            Merged::Stopped(vec!["cart.rs".into()])
        );
        assert!(
            fs::read_to_string(root.join("cart.rs"))
                .unwrap()
                .contains("<<<<<<<")
        );
        assert!(gemini.path.join("cart.rs").exists(), "its worktree stays");
    }

    /// The person's own changes in the way are named, and nothing is merged.
    #[test]
    fn a_merge_over_the_persons_own_changes_is_refused_in_plain_words() {
        let (_dir, root) = repository();
        let codex = started(&root, "Codex");
        fs::write(codex.path.join("cart.rs"), "fn total() -> u8 { 1 }\n").unwrap();
        fs::write(root.join("cart.rs"), "fn total() { mine() }\n").unwrap();
        let Merged::Refused(why) = merge(&root, &codex, "Codex's work", false, &[]) else {
            panic!("merged over the person's changes");
        };
        assert!(
            why.contains("cart.rs") && why.contains("commit them"),
            "{why}"
        );
        assert_eq!(
            fs::read_to_string(root.join("cart.rs")).unwrap(),
            "fn total() { mine() }\n"
        );
    }

    #[test]
    fn discarding_takes_the_worktree_and_its_branch() {
        let (_dir, root) = repository();
        let codex = started(&root, "Codex");
        fs::write(codex.path.join("tax.rs"), "fn tax() {}\n").unwrap();
        discard(&root, &codex).unwrap();
        assert!(!codex.path.exists());
        assert!(git_in(&root, &["branch", "--list", "agent/codex"]).is_empty());
    }
}
