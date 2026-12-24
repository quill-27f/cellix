//! Review on the state route (#134): the diff page of the file this view's Review shows, as a
//! window is sent it: what its head says of the file and its hunks, and its rows. The files'
//! texts and git's index stay here.

use super::*;
use cellix_components::review::Fixed;
use cellix_wire::review::{Basis, DiffHead, HunkHead, Row, RowKind};

/// Lines a row draws as cards: a header one, a paired row one a side, an unchanged line one.
pub(crate) fn drawn(row: &Row) -> u32 {
    match row {
        Row::Header(_) => 1,
        Row::Line {
            kind: RowKind::Same,
            ..
        } => 1,
        Row::Line { left, right, .. } => u32::from(left.is_some()) + u32::from(right.is_some()),
    }
}

impl App {
    /// Whether Review is open in this state window.
    pub(super) fn state_review_open(&self) -> bool {
        self.view.state_review.is_some()
    }

    /// Opens Review in this state window, over the workspace's changes. It only opens: with
    /// Review open here already it stays as it is, and a change an agent proposed goes on
    /// waiting for its answer.
    pub(crate) fn state_open_review(&mut self) {
        if self.view.state_review.is_none() {
            let review = self.new_review(self.workspace.root().to_path_buf());
            self.view.state_review = Some(review);
        }
    }

    /// Closes Review in this state window alone. Nothing it showed is answered or changed.
    pub(crate) fn state_close_review(&mut self) {
        self.view.state_review = None;
    }

    /// Takes in what the state windows' Reviews read in the background; says whether anything
    /// came.
    pub(super) fn poll_state_reviews(&mut self) -> bool {
        self.state_reviews()
            .fold(false, |came, review| came | review.poll())
    }

    /// Has each state window's Review read again, as the workspace's does.
    pub(super) fn refresh_state_reviews(&mut self) {
        for review in self.state_reviews().filter(|r| !r.is_reading()) {
            review.refresh_later();
        }
    }

    fn state_reviews(&mut self) -> impl Iterator<Item = &mut Review> {
        std::iter::once(&mut self.view)
            .chain(self.views.parked_views_mut())
            .filter_map(|view| view.state_review.as_mut())
    }

    /// The file this state window's Review shows, as its diff page's head and rows: a change
    /// an agent proposes while one waits, else the workspace's. None where Review isn't open
    /// in this window or shows no file.
    pub(crate) fn state_review(&self) -> Option<(DiffHead, Vec<Row>)> {
        let own = self.view.state_review.as_ref()?;
        let review = (self.review.as_ref())
            .filter(|r| r.is_proposal())
            .unwrap_or(own);
        let path = review.current_path()?.to_string_lossy().into_owned();
        let basis = if review.is_proposal() {
            Basis::Proposal
        } else {
            match &review.fixed {
                Some(Fixed::Commit(commit)) => Basis::Commit(commit.hash.clone()),
                Some(Fixed::Stash(hash, _)) => Basis::Stash(hash.clone()),
                Some(Fixed::File { .. }) => Basis::File,
                Some(Fixed::Branch(work)) => Basis::Branch {
                    agent: work.record.agent.clone(),
                },
                None => match review.base_commit() {
                    Some(commit) => Basis::Turn {
                        commit,
                        until: review.until.clone(),
                    },
                    None => Basis::Tree,
                },
            }
        };
        let hunks = (review.diff.hunks.iter().enumerate())
            .map(|(h, hunk)| HunkHead {
                hunk: *hunk,
                label: review.hunk_label(h),
                kept: review.is_accepted(h),
            })
            .collect();
        let rows = review.diff.rows.clone();
        Some((
            DiffHead {
                path,
                basis,
                title: review
                    .fixed
                    .as_ref()
                    .map(Fixed::describe)
                    .unwrap_or_default(),
                hunks,
                new_lines: review.new.lines().count() as u32,
                drawn: rows.iter().map(drawn).sum(),
            },
            rows,
        ))
    }
}

#[cfg(test)]
impl App {
    /// A change Claude Code proposes to `file`, as its openDiff call brings one, and where its
    /// answer goes.
    pub(crate) fn propose_to(
        &mut self,
        file: &Path,
        new: &str,
    ) -> std::sync::mpsc::Receiver<Vec<String>> {
        let (reply, answer) = std::sync::mpsc::channel();
        let path = self.workspace.root().join(file);
        self.ide_call(cellix_agent::ide::IdeCall {
            tool: "openDiff".into(),
            args: serde_json::json!({
                "old_file_path": path,
                "new_file_path": path,
                "new_file_contents": new,
                "tab_name": "proposed",
            }),
            reply,
        });
        answer
    }

    /// Whether the workspace's own Review shows, as a frame window draws it.
    pub(crate) fn frame_review_open(&self) -> bool {
        self.review.is_some()
    }
}
