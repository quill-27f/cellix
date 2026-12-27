//! Reviewing agent work: what changed, how it lines up, and what the reviewer said.

pub mod agent_branch;
pub mod brief_actions;
pub mod brief_synthesis;
pub mod compass;
pub mod compass_ask;
pub mod conflict;
mod diff;
mod git;
pub mod harness;
mod history;
mod keep;
pub use keep::ForKeep;
mod log;
mod look;
mod stash;
pub mod tasks;
/// The staged file or the text on disk moved after Review read it.
pub const FILE_CHANGED: &str = "The file changed; look again";
pub mod threads;
pub mod todos;
pub mod unkept;

pub use diff::{
    FileDiff, Hunk, LineChange, LineUndo, Row, RowKind, Side, diff_stat, file_diff, hunk_patch,
    line_changes, rank_changes, reject_hunk, reject_line,
};
#[doc(hidden)]
pub use git::AFTER_REAP;
pub use git::Stop;
pub use git::end_helpers;
#[cfg(unix)]
pub use git::registered_checkouts;
pub use git::{
    Branch, Change, Entry, UNNAMEABLE, Worktree, add_worktree, ahead_behind, blame_line, branches,
    changed_files, commit, contents, create_branch, current_branch, has_remote, head, head_text,
    ignored, index_text, main_checkout, numstat, publish, pull, push, remove_worktree, stage,
    stage_patch, staged_contents, staged_count, staged_tree, staged_tree_or_why, status_entries,
    switch_branch, top_within, unstage, valid_branch, worktrees,
};
pub use history::{
    Left, Saved, Turn, TurnUndone, changed_between, changed_from, changed_since, checkpoint,
    checkpoint_told, differing, fill_cache, keep, numstat_between, pin, restore, text_at, turns,
    undo_turn, why_no_turns,
};
pub use log::{
    Commit, GraphRow, age, commit_files, commit_sides, file_history, file_history_within, graph,
    log,
};
pub use look::{Discard, NotDiscarded, ask_discard, discard, write_reviewed};
pub use stash::{
    Keep, Stash, any_stashed, apply_stash, drop_stash, pop_stash, stash, stash_files, stash_sides,
    stashes,
};
pub use threads::{About, Reply, Thread, YOU};

pub use cellix_wire::review::{Comment, quoted};

/// What to add to the end of `document` for an agent that only reads the file back, as with
/// `$VISUAL`, to receive `comments`: a section of its own, after a blank line, with the line
/// ends the document has. The document itself stands as it is, its last spaces and blank lines
/// too, which may mean something in it (#309).
pub fn comments_section(document: &str, comments: &[Comment]) -> String {
    if comments.is_empty() {
        return String::new();
    }
    let lines = document.rfind('\n').map(|at| &document[..at]);
    let end = match lines {
        Some(before) if before.ends_with('\r') => "\r\n",
        _ => "\n",
    };
    let last = document.strip_suffix(end);
    let apart = match last {
        _ if document.is_empty() => 0,
        None => 2,
        Some(rest) if rest.is_empty() || rest.ends_with('\n') => 0,
        Some(_) => 1,
    };
    let mut out = end.repeat(apart);
    out.push_str(&format!("## Review comments{end}{end}"));
    for comment in comments {
        out.push_str(&format!("- Line {}: {}{end}", comment.line, comment.text));
    }
    out
}

// Every test build stands in a home of its own (#166).
#[cfg(test)]
#[path = "../../test_env.rs"]
mod test_env;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_become_a_section() {
        let comment = Comment {
            file: "plan.md".into(),
            line: 2,
            text: "Use a queue".into(),
            ..Comment::default()
        };
        let section = "## Review comments\n\n- Line 2: Use a queue\n";
        let comments = [comment];
        for (document, apart) in [
            ("# Plan\nstep\n", "\n"),
            ("step", "\n\n"),
            ("step  ", "\n\n"),
            ("step  \n", "\n"),
            ("step  \n\n\n", ""),
            ("step\u{a0}", "\n\n"),
            ("", ""),
            ("\n", ""),
        ] {
            let added = comments_section(document, &comments);
            assert_eq!(added, format!("{apart}{section}"), "{document:?}");
        }
        let section = section.replace('\n', "\r\n");
        for (document, apart) in [
            ("a  \r\n", "\r\n"),
            ("a\r\n\r\n", ""),
            ("a\r\nb", "\r\n\r\n"),
        ] {
            let added = comments_section(document, &comments);
            assert_eq!(added, format!("{apart}{section}"), "{document:?}");
        }
        assert_eq!(comments_section("same", &[]), "");
    }
}
