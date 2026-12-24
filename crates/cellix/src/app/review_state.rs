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
    /// Whether Review is open for the state windows' page to show.
    pub(super) fn state_review_open(&self) -> bool {
        self.review.is_some()
    }

    /// The file this view's Review shows, as its diff page's head and rows; none where Review
    /// isn't open or shows no file.
    pub(crate) fn state_review(&self) -> Option<(DiffHead, Vec<Row>)> {
        let review = self.review.as_ref()?;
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
