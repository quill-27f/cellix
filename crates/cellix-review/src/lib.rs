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
mod log;
mod look;
mod stash;
pub mod tasks;
pub mod threads;
pub mod todos;
pub mod unkept;

pub use diff::{
    FileDiff, Hunk, LineChange, LineUndo, Row, RowKind, Side, diff_stat, file_diff, hunk_patch,
    line_changes, rank_changes, reject_hunk, reject_line,
};
#[doc(hidden)]
pub use git::AFTER_REAP;
pub use git::end_helpers;
#[cfg(unix)]
pub use git::registered_checkouts;
pub use git::{
    Branch, Change, Entry, UNNAMEABLE, Worktree, add_worktree, ahead_behind, blame_line, branches,
    changed_files, commit, contents, create_branch, current_branch, has_remote, head, head_text,
    index_text, main_checkout, numstat, publish, pull, push, remove_worktree, stage, stage_patch,
    staged_contents, staged_count, staged_tree, staged_tree_or_why, status_entries, switch_branch,
    unstage, valid_branch, worktrees,
};
pub use history::{
    Left, Turn, TurnUndone, changed_between, changed_since, checkpoint, differing, keep,
    numstat_between, pin, restore, text_at, turns, undo_turn, why_no_turns,
};
pub use log::{
    Commit, GraphRow, age, commit_files, commit_sides, file_history, file_history_within, graph,
    log,
};
pub use look::{Discard, NotDiscarded, ask_discard, discard};
pub use stash::{
    Keep, Stash, any_stashed, apply_stash, drop_stash, pop_stash, stash, stash_files, stash_sides,
    stashes,
};
pub use threads::{About, Reply, Thread, YOU};

pub use cellix_wire::review::{Comment, quoted};

/// Appends comments to a document, so an agent that only reads the file back, as with
/// `$VISUAL`, still receives them.
pub fn append_comments(document: &str, comments: &[Comment]) -> String {
    if comments.is_empty() {
        return document.to_string();
    }
    let mut out = document.trim_end().to_string();
    out.push_str("\n\n## Review comments\n\n");
    for comment in comments {
        out.push_str(&format!("- Line {}: {}\n", comment.line, comment.text));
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
        assert_eq!(
            append_comments("# Plan\nstep\n", &[comment]),
            "# Plan\nstep\n\n## Review comments\n\n- Line 2: Use a queue\n"
        );
        assert_eq!(append_comments("same", &[]), "same");
    }
}
