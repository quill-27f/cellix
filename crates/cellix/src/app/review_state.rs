//! Review on the state route (#134): the diff page of the file this view's Review shows, as a
//! window is sent it: what its head says of the file and its hunks, and its rows. The files'
//! texts and git's index stay here.

use super::*;
use cellix_components::review::{Fixed, LineTokens};
use cellix_lang::Token;
use cellix_wire::review::{Basis, DiffHead, HunkHead, Row, RowKind, Side};

/// The file as git's index held it at one state of the index.
pub(crate) struct Staged {
    path: PathBuf,
    /// The index's tree as the Review last read it, and, where git can't say, as in a merge,
    /// which reading that was.
    tree: Result<String, u64>,
    text: String,
}

/// The longest line sent whole: past it a line is cut and says how long it is. Cards don't
/// wrap or scroll sideways, so nobody reads this far, and a batch holds several.
const LINE_MOST: usize = 64 * 1024;

/// The most runs of colour a side is sent: a card shows no more of a line than its width, and a
/// minified one has tens of thousands.
const RUNS_MOST: usize = 2048;

/// What Keep says on a hunk with a line sent cut: nobody was shown all of it.
const LINE_CUT: &str = "That change has a line too long to show whole: nothing done";

/// The words before a cut line, which say its true length.
fn cut_words(long: usize) -> String {
    format!("(a line of {long} bytes, its start) ")
}

/// A side's kinds of code by byte within the text the window is sent of it (`sent`).
fn side_runs(side: &Side, tokens: Option<&LineTokens<Token>>) -> Vec<(u32, u32, Token)> {
    let Some(tokens) = tokens.filter(|t| !t.is_empty()) else {
        return Vec::new();
    };
    let long = side.text.len();
    let (by, text) = match long <= LINE_MOST {
        true => (0, side.text.as_str()),
        false => (
            cut_words(long).len(),
            &side.text[..side.text.floor_char_boundary(LINE_MOST)],
        ),
    };
    let bytes: Vec<usize> = (text.char_indices().map(|(at, _)| at))
        .chain([text.len()])
        .collect();
    let last = bytes.len() - 1;
    (tokens.iter())
        .take(RUNS_MOST)
        .filter(|(from, to, _)| *from < last && from < to)
        .map(|(from, to, token)| {
            let (start, end) = (bytes[*from] + by, bytes[(*to).min(last)] + by);
            (start as u32, end as u32, *token)
        })
        .collect()
}

/// A row as a window is sent it: each side's text cut where it's too long to send whole,
/// after words that say its true length.
fn sent(row: &Row) -> Row {
    let cut = |side: &Side| {
        let long = side.text.len();
        if long <= LINE_MOST {
            return side.clone();
        }
        let start = &side.text[..side.text.floor_char_boundary(LINE_MOST)];
        let said = cut_words(long);
        let (by, end) = (said.chars().count(), start.chars().count());
        Side {
            number: side.number,
            text: said + start,
            changed: (side.changed.iter())
                .filter(|(from, _)| *from < end)
                .map(|(from, to)| (from + by, (*to).min(end) + by))
                .collect(),
            moved: side.moved,
        }
    };
    match row {
        Row::Header(hunk) => Row::Header(*hunk),
        Row::Line { left, right, kind } => Row::Line {
            left: left.as_ref().map(cut),
            right: right.as_ref().map(cut),
            kind: *kind,
        },
    }
}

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
    /// Opens Review in this state window, over the workspace's changes. It only opens: with
    /// Review open here already it stays as it is, and a change an agent proposed goes on
    /// waiting for its answer.
    /// Says whether it wasn't open.
    pub(crate) fn state_open_review(&mut self) -> bool {
        let closed = self.view.state_review.is_none();
        if closed {
            let review = self.new_review(self.workspace.root().to_path_buf());
            self.view.state_review = Some(review);
        }
        closed
    }

    /// The number of the change an agent waits for an answer to.
    pub(crate) fn state_change_waiting(&self) -> Option<u64> {
        self.review.version().map(|version| version.number)
    }

    /// Closes Review in this state window alone. Nothing it showed is answered or changed.
    pub(crate) fn state_close_review(&mut self) {
        self.view.state_review = None;
        *self.view.state_index.borrow_mut() = None;
    }

    pub(crate) fn check_state_hunk(
        &self,
        hunk: usize,
        stood: std::time::Duration,
        proposal: bool,
    ) -> Result<(), String> {
        if stood < self.dialog_arm {
            return Err(HUNK_JUST_MOVED.into());
        }
        let review = self.state_review_shown().ok_or(HUNK_CHANGED)?;
        if proposal && !review.is_proposal() {
            return Err(HUNK_CHANGED.into());
        }
        if review.is_proposal() != proposal || review.fixed.is_some() || review.until.is_some() {
            return Err("There's nothing to keep in what's shown here".into());
        }
        let rows = &review.diff.rows;
        let from = (rows.iter()).position(|row| matches!(row, Row::Header(h) if *h == hunk));
        let from = from.ok_or(HUNK_CHANGED)?;
        let lines = (rows[from + 1..].iter()).take_while(|row| !matches!(row, Row::Header(_)));
        let cut = |side: &Option<Side>| side.as_ref().is_some_and(|s| s.text.len() > LINE_MOST);
        if (lines.into_iter())
            .any(|row| matches!(row, Row::Line { left, right, .. } if cut(left) || cut(right)))
        {
            return Err(LINE_CUT.into());
        }
        Ok(())
    }

    /// The caller matched the proposal number and revision and the entire hunk.
    /// Deciding the last one answers the waiting program, as on frames.
    pub(crate) fn state_decide_hunk(&mut self, hunk: usize, accept: bool) -> Result<(), String> {
        let version = self
            .review
            .version()
            .filter(|_| self.asked_here())
            .ok_or(HUNK_CHANGED)?;
        let review = self.review.as_ref().ok_or(HUNK_CHANGED)?;
        if !review.is_proposal() || review.is_accepted(hunk) || hunk >= review.diff.hunks.len() {
            return Err(HUNK_CHANGED.into());
        }
        if !accept && review.diff.hunks.len() == 1 && self.kept_words().is_some() {
            return Err(
                "Your rejection draft is still open. Finish it before rejecting this change".into(),
            );
        }
        let review = self.review.as_mut().ok_or(HUNK_CHANGED)?;
        let decided = if accept {
            review.keep_proposed(hunk)
        } else {
            review.drop_proposed(hunk)
        };
        if decided {
            self.accept_change(version.number);
        }
        Ok(())
    }

    /// Answers all of the proposal, as the window showed it for `stood`: accepted less the
    /// hunks rejected so far, each of which it must be able to show whole.
    pub(crate) fn state_decide_all(
        &mut self,
        hunks: usize,
        stood: std::time::Duration,
        accept: bool,
    ) -> Result<(), String> {
        for hunk in 0..if accept { hunks } else { 0 } {
            self.check_state_hunk(hunk, stood, true)?;
        }
        if stood < self.dialog_arm {
            return Err(HUNK_JUST_MOVED.into());
        }
        let version = (self.review.version())
            .filter(|_| self.asked_here())
            .ok_or(HUNK_CHANGED)?;
        if !accept && self.kept_words().is_some() {
            return Err(
                "Your rejection draft is still open. Finish it before rejecting this change".into(),
            );
        }
        if accept {
            self.accept_change(version.number);
        } else {
            self.reject_change(version.number);
        }
        Ok(())
    }

    /// Rejects the whole proposal the window showed for `stood`, its agent told why.
    pub(crate) fn state_reject_proposal(
        &mut self,
        stood: std::time::Duration,
        reason: &str,
    ) -> Result<(), String> {
        if stood < self.dialog_arm {
            return Err(HUNK_JUST_MOVED.into());
        }
        let version = (self.review.version())
            .filter(|_| self.asked_here())
            .ok_or(HUNK_CHANGED)?;
        let note = (self.review.as_ref()).and_then(|r| self.rejection_note(r, 0, reason));
        if let Some(note) = note {
            self.queue_comment(note);
        }
        self.reject_change(version.number);
        Ok(())
    }

    pub(crate) fn asks_discard_reason(&self) -> bool {
        !self.for_another
    }

    pub(crate) fn state_discard_hunk(&mut self, hunk: usize, reason: &str) -> Result<(), String> {
        let review = self.state_review_shown().ok_or(HUNK_CHANGED)?;
        if review.is_accepted(hunk) {
            return Err(HUNK_CHANGED.into());
        }
        let note = self.rejection_note(review, hunk, reason);
        let done = self.discard_change(review, hunk, note);
        if let Ok(discarded) = &done
            && let Some(note) = &discarded.note
        {
            self.queue_comment(note.clone());
        }
        let review = self.view.state_review.as_mut().ok_or(HUNK_CHANGED)?;
        review.refresh();
        *self.view.state_index.borrow_mut() = None;
        review.discarded = Some(done?);
        Ok(())
    }

    pub(crate) fn state_discarded(&self) -> Option<&crate::review::Discarded> {
        let review = self.state_review_shown()?;
        if review.is_proposal() || review.fixed.is_some() || review.until.is_some() {
            return None;
        }
        review.discarded.as_ref()
    }

    pub(crate) fn state_restore_discard(&mut self) -> Result<(), String> {
        let discarded = self.state_discarded().ok_or(HUNK_CHANGED)?;
        self.restore_discard(self.workspace.root(), discarded)?;
        let review = self.view.state_review.as_mut().ok_or(HUNK_CHANGED)?;
        let discarded = review.discarded.take().ok_or(HUNK_CHANGED)?;
        review.refresh();
        review.show_path(discarded.path);
        *self.view.state_index.borrow_mut() = None;
        if let Some(note) = discarded.note {
            self.unqueue_comment(&note);
        }
        Ok(())
    }

    pub(crate) fn state_keep(&mut self, hunk: usize) -> Result<(), String> {
        let review = self.view.state_review.as_mut().ok_or(HUNK_CHANGED)?;
        let done = review.accept(hunk);
        if matches!(&done, Err(e) if e == cellix_review::FILE_CHANGED) {
            review.refresh_later();
        }
        *self.view.state_index.borrow_mut() = None;
        done
    }

    /// The diff rows omit line endings. A press must also name the version
    /// of the complete file and index entry those rows came from.
    /// Proposals have their own number and revision. Even an identical
    /// replacement on the same path must be shown before it can be answered.
    pub(crate) fn state_review_generation(&self) -> (u64, u64) {
        if let Some(version) = self.review.version() {
            return (version.number, version.revision);
        }
        (
            0,
            self.state_review_shown()
                .map_or(0, |review| review.keep_generation),
        )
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

    /// Gives the state windows' Reviews the test runs there are now.
    pub(super) fn tell_state_reviews_tests(&mut self) {
        let runs = crate::review::test_runs(&self.tests);
        for review in self.state_reviews() {
            review.tests.clone_from(&runs);
        }
    }

    fn state_reviews(&mut self) -> impl Iterator<Item = &mut Review> {
        std::iter::once(&mut self.view)
            .chain(self.views.parked_views_mut())
            .filter_map(|view| view.state_review.as_mut())
    }

    /// The file `review` shows as staged, read again only once the index has changed: it's a
    /// git process, and a page of a hundred hunks asked for one each, for every row request.
    fn state_staged(&self, review: &Review) -> Option<std::cell::Ref<'_, Option<Staged>>> {
        let path = review.current_path()?;
        let tree = review.staged_tree.clone().ok_or(review.reads());
        let held = &self.view.state_index;
        let same = (held.borrow().as_ref()).is_some_and(|s| s.path == path && s.tree == tree);
        if !same {
            let text = (review.index)(&review.root, path);
            let path = path.to_path_buf();
            *held.borrow_mut() = Some(Staged { path, tree, text });
        }
        Some(held.borrow())
    }

    pub(crate) fn state_review_range(&self) -> Option<String> {
        self.state_review_shown()
            .filter(|r| !r.is_proposal() && r.fixed.is_none())
            .map(|r| r.agent_range())
    }

    /// The Review this state window shows: a change an agent proposes while one waits, else its
    /// own, where it's open.
    fn state_review_shown(&self) -> Option<&Review> {
        let own = self.view.state_review.as_ref()?;
        Some(
            (self.review.as_ref())
                .filter(|r| r.is_proposal())
                .unwrap_or(own),
        )
    }

    pub(crate) fn state_review_reading(&self) -> Option<std::rc::Rc<()>> {
        Some(self.state_review_shown()?.reading_id.clone())
    }

    /// The kinds of code of row `index` of the page `state_review` gives, its old side's then
    /// its new side's, by byte within the text sent.
    pub(crate) fn state_review_runs(&self, index: usize) -> [Vec<(u32, u32, Token)>; 2] {
        let Some(review) = self.state_review_shown() else {
            return Default::default();
        };
        let Some(Row::Line { left, right, .. }) = review.diff.rows.get(index) else {
            return Default::default();
        };
        let runs = |side: &Option<Side>, tokens: &[LineTokens<Token>]| {
            (side.as_ref()).map_or_else(Vec::new, |side| {
                side_runs(side, side.number.checked_sub(1).and_then(|n| tokens.get(n)))
            })
        };
        [runs(left, &review.tokens.0), runs(right, &review.tokens.1)]
    }

    /// File names come from this window's Review, in its own order. A proposal
    /// stays on the file it asks about until the person has answered.
    pub(crate) fn state_review_files(&self) -> Option<(usize, &[cellix_wire::review::Change])> {
        let review = self.state_review_shown()?;
        (!review.is_proposal() && !review.changes.is_empty())
            .then_some((review.selected, &review.changes))
    }

    /// What this window's Review lists beside its files, as frames list it. None while a
    /// proposal shows, and for what has files alone: a commit, a stash or a comparison.
    pub(crate) fn state_review_around(&self) -> Option<cellix_wire::review::Around> {
        use cellix_components::review::{SHOWN_TESTS, SHOWN_TURNS};
        use cellix_wire::review::{AROUND_MOST, Around, Ran, Work, Worktree, name_from};
        let review = self.state_review_shown().filter(|r| !r.is_proposal())?;
        let work = match &review.fixed {
            Some(Fixed::Branch(work)) => Some(Work {
                agent: work.record.agent.clone(),
                into: work.into.clone(),
                unread: (review.changes.iter().enumerate())
                    .filter(|(_, c)| !review.seen.contains(&c.path))
                    .map(|(i, _)| i as u32)
                    .collect(),
            }),
            Some(_) => return None,
            None => None,
        };
        let newest = |len: usize, most: usize| len.saturating_sub(most)..len;
        let agents = review.agent_order.clone();
        let mut named = agents.clone();
        let mut authors = Vec::new();
        for (index, change) in review.changes.iter().enumerate() {
            let Some(by) = review.authors.get(&change.path) else {
                continue;
            };
            let places = by.iter().map(|agent| {
                let at = named.iter().position(|a| a == agent);
                at.unwrap_or_else(|| {
                    named.push(agent.clone());
                    named.len() - 1
                }) as u32
            });
            authors.push((index as u32, places.collect()));
        }
        Some(Around {
            revision: 0,
            turns: review.turns[newest(review.turns.len(), SHOWN_TURNS)].to_vec(),
            base: review.base_commit(),
            until: review.until.clone(),
            waiting: (review.waiting.iter().take(AROUND_MOST))
                .map(|turn| cellix_wire::review::Waiting {
                    text: name_from(&turn.text),
                    ..turn.clone()
                })
                .collect(),
            tests: review.tests[newest(review.tests.len(), SHOWN_TESTS)]
                .iter()
                .map(|run| Ran {
                    command: run.command.chars().take(256).collect(),
                    passed: run.passed,
                })
                .collect(),
            evidence: (review.evidence.iter().take(AROUND_MOST))
                .map(|proof| cellix_wire::review::Evidence {
                    file: proof.file.to_string_lossy().into_owned().into(),
                    note: proof.note.chars().take(256).collect(),
                    ..proof.clone()
                })
                .collect(),
            agents: named,
            authors,
            stats: (review.changes.iter().enumerate())
                .filter_map(|(index, change)| {
                    let (added, gone) = review.stats.get(&change.path)?;
                    Some((index as u32, *added as u32, *gone as u32))
                })
                .collect(),
            staged: review.staged as u32,
            worktrees: (review.branches.iter())
                .map(|found| Worktree {
                    agent: found.record.agent.clone(),
                    branch: found.record.branch.clone(),
                    changes: (found.changes.iter().take(AROUND_MOST))
                        .map(|change| cellix_wire::review::Change {
                            path: change.path.to_string_lossy().into_owned().into(),
                            status: change.status,
                            carried: change.carried && change.path.to_str().is_some(),
                        })
                        .collect(),
                })
                .collect(),
            work,
        })
    }

    /// A press on a row of that list, which the caller found as the window drew it. What opens
    /// a file takes the window's Review away, as on frames.
    pub(crate) fn state_review_list(
        &mut self,
        press: cellix_wire::review::ListPress,
    ) -> Result<(), String> {
        use cellix_components::review::{SHOWN_TESTS, SHOWN_TURNS};
        use cellix_wire::review::ListPress;
        let review = self.view.state_review.as_mut().ok_or(HUNK_CHANGED)?;
        *self.view.state_index.borrow_mut() = None;
        let older = |len: usize, most: usize| len.saturating_sub(most);
        match press {
            ListPress::Base(None) => review.set_base(None),
            ListPress::Base(Some(index)) => {
                let first = older(review.turns.len(), SHOWN_TURNS);
                review.set_base(Some(first + index as usize));
            }
            ListPress::Waiting(index) => {
                self.as_let_through(|app| app.open_waiting(index as usize));
            }
            ListPress::Test(index) => {
                let first = older(review.tests.len(), SHOWN_TESTS);
                self.as_let_through(|app| app.show_test_output(first + index as usize));
                self.bring_what_opened();
            }
            ListPress::Evidence(index) => {
                let proof = review.evidence.get(index as usize).ok_or(HUNK_CHANGED)?;
                let path = self.workspace.root().join(&proof.file);
                self.as_let_through(|app| app.open_evidence(index as usize));
                if path.is_file() {
                    self.bring_what_opened();
                }
            }
            ListPress::Worktree(index, file) => {
                self.as_let_through(|app| app.open_branch_work(index as usize, file as usize));
            }
            ListPress::Merge => {
                self.as_let_through(|app| {
                    app.merge_branch_work(false, super::agent_branch::Large::Unasked)
                });
            }
            ListPress::Discard => self.as_let_through(Self::ask_discard_branch_work),
            ListPress::Unknown(_) => return Err("Not something this server does".into()),
        }
        Ok(())
    }

    /// Shows the file that just opened in place of this window's Review.
    fn bring_what_opened(&mut self) {
        let id = match self.editors.get(self.active()) {
            Some(editor) => editor.object,
            None => return,
        };
        self.view.state_review = None;
        if self.view.brought.1 != id || self.view.behalf.is_some() {
            self.view.brought = (self.view.brought.0 + 1, id, None);
        }
    }

    /// What's been said of the file this window's Review shows.
    pub(crate) fn state_review_said(&self) -> Option<Box<cellix_wire::review::Said>> {
        use cellix_wire::review::{SaidLine, Suggested};
        let file = self.state_review_shown()?.current_path()?.to_string_lossy();
        let mine = (self.queued_comments().into_iter())
            .filter(|c| c.file == file)
            .map(|c| SaidLine {
                line: c.line as u32,
                removed: c.removed,
                text: first_words(&c.text),
            })
            .collect();
        let suggested = (self.suggestions().into_iter())
            .filter(|s| s.file == file)
            .map(|s| Suggested {
                id: s.id,
                line: s.line as u32,
                by: s.by,
                kind: s.kind,
                text: first_words(&s.text),
            })
            .collect();
        let said = cellix_wire::review::Said { mine, suggested };
        (said != cellix_wire::review::Said::default()).then(|| Box::new(said))
    }

    /// What the person did on a line of the page, which the caller found this window shows.
    pub(crate) fn state_line_note(
        &mut self,
        note: cellix_wire::review::LineNote,
    ) -> Result<(), String> {
        use cellix_wire::review::LineNote;
        let review = self.state_review_shown().ok_or(HUNK_CHANGED)?;
        let path = review.current_path().ok_or(HUNK_CHANGED)?;
        match note {
            LineNote::Write {
                line,
                removed,
                quote,
                text,
            } => {
                let file = path.to_string_lossy().into_owned();
                let stands = review.diff.rows.iter().any(|row| match row {
                    Row::Line { left, right, .. } => {
                        let side = if removed { left } else { right };
                        (side.as_ref()).is_some_and(|s| {
                            s.number == line as usize && s.text.trim() == quote.trim()
                        })
                    }
                    Row::Header(_) => false,
                });
                if !stands {
                    return Err("That line changed. Pick it again".into());
                }
                if text.trim().is_empty() || text.len() > 1 << 20 {
                    return Err("Use a nonempty comment under 1 MiB".into());
                }
                if self.takes_no_comment(&file)
                    || self.for_another && file.contains(char::REPLACEMENT_CHARACTER)
                {
                    return Err(self.only_these_take_comments());
                }
                // One on a line that's gone stands on no text of the file, so it's no thread
                // there: it goes with the review alone, as one for the program that waits does.
                if removed || self.for_another || self.waited_at(&file).is_some() {
                    self.comment_quote = Some((quote, removed));
                    self.add_comment(file, line as usize, text);
                } else {
                    let quote = quote.trim().to_owned();
                    let mut draft = Draft::on_file(file, line as usize, quote);
                    draft.code = true;
                    draft.text.set(text);
                    self.write_draft(draft, None, None);
                }
            }
            LineNote::Keep { id, ref text } | LineNote::Dismiss { id, ref text } => {
                let stands = (self.suggestions().iter())
                    .any(|s| s.id == id && first_words(&s.text) == *text);
                if !stands {
                    return Err("That suggestion changed. Read it again".into());
                }
                if matches!(note, LineNote::Keep { .. }) {
                    self.keep_suggestion(id);
                } else {
                    self.dismiss_suggestion(id);
                }
            }
            LineNote::Open { line } => {
                let path = self.workspace.root().join(path);
                let named = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                if !path.is_file() {
                    return Err(format!("{named} is gone"));
                }
                self.as_let_through(|app| app.open(&path))
                    .map_err(|e| format!("Could not open {named}: {e}"))?;
                self.bring_what_opened();
                self.view.brought.2 = Some(line);
            }
            LineNote::Unknown(_) => return Err("Not something this server does".into()),
        }
        Ok(())
    }

    pub(crate) fn state_review_select(&mut self, index: usize) {
        if let Some(review) = &mut self.view.state_review {
            review.select(index);
            *self.view.state_index.borrow_mut() = None;
        }
    }

    /// The file this state window's Review shows, as its diff page's head and rows: a change
    /// an agent proposes while one waits, else the workspace's. One with nothing to show has a
    /// head that names no file, so the window has a page that says so and can be closed. None
    /// where Review isn't open in this window.
    pub(crate) fn state_review(&self) -> Option<(DiffHead, Vec<Row>)> {
        let review = self.state_review_shown()?;
        #[cfg(test)]
        PAGE_BUILDS.set(PAGE_BUILDS.get() + 1);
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
        let title = match &basis {
            Basis::Tree | Basis::Proposal => String::new(),
            _ => review.compared(),
        };
        let Some(path) = review.current_path() else {
            let nothing = DiffHead {
                files: None,
                around: None,
                said: None,
                asking: None,
                undo: None,
                carried: false,
                path: String::new(),
                basis,
                title,
                hunks: Vec::new(),
                new_lines: 0,
                drawn: 0,
            };
            return Some((nothing, Vec::new()));
        };
        let carried = !review.is_unnameable() && path.to_str().is_some();
        let path = path.to_string_lossy().into_owned();
        // A proposal's kept hunks are its own, and what's fixed is never staged.
        let live = carried && !review.is_proposal() && review.fixed.is_none();
        let staged = live.then(|| self.state_staged(review)).flatten();
        let staged = staged
            .as_ref()
            .and_then(|s| s.as_ref())
            .map(|s| review.staged_hunks(&s.text));
        let lines: Vec<_> = review.new.lines().collect();
        let hunks = review
            .diff
            .hunks
            .iter()
            .zip(review.hunk_labels(&lines))
            .enumerate()
            .map(|(h, (hunk, label))| HunkHead {
                hunk: *hunk,
                label,
                kept: match &staged {
                    Some(staged) => staged[h],
                    None => review.is_accepted(h),
                },
            })
            .collect();
        let rows: Vec<Row> = review.diff.rows.iter().map(sent).collect();
        Some((
            DiffHead {
                files: None,
                around: None,
                said: None,
                asking: None,
                undo: None,
                carried,
                path,
                title,
                basis,
                hunks,
                new_lines: lines.len() as u32,
                drawn: rows.iter().map(drawn).sum(),
            },
            rows,
        ))
    }
}

/// The first line of what was said, as a row of the cards has room for.
fn first_words(text: &str) -> String {
    (text.lines().next().unwrap_or_default().chars())
        .take(1024)
        .collect()
}

#[cfg(test)]
thread_local! {
    pub(crate) static PAGE_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static INDEX_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn index_reads() -> usize {
    INDEX_READS.get()
}

#[cfg(test)]
impl App {
    /// This state window's Review, comparing with where a turn began, `commit`.
    pub(crate) fn state_review_since(&mut self, commit: &str, label: &str) {
        let review = self.view.state_review.as_mut().unwrap();
        review.turns = vec![cellix_wire::review::Turn {
            commit: commit.into(),
            number: 1,
            label: label.into(),
        }];
        review.base = Some(0);
    }

    /// A change Claude Code proposes to `file`, as its openDiff call brings one, and where its
    /// answer goes. Keep the proposing connection alive until the test drops it.
    pub(crate) fn propose_to(
        &mut self,
        file: &Path,
        new: &str,
    ) -> (std::sync::Arc<()>, std::sync::mpsc::Receiver<Vec<String>>) {
        let caller = std::sync::Arc::new(());
        let (reply, answer) = std::sync::mpsc::channel();
        let path = self.workspace.root().join(file);
        self.ide_call(cellix_agent::ide::IdeCall {
            from: std::sync::Arc::downgrade(&caller),
            tool: "openDiff".into(),
            args: serde_json::json!({
                "old_file_path": path,
                "new_file_path": path,
                "new_file_contents": new,
                "tab_name": "proposed",
            }),
            reply,
        });
        (caller, answer)
    }

    /// Whether the shortcut `name` has a key here, so that sending it does something.
    pub(crate) fn has_shortcut(&self, name: &str) -> bool {
        self.workflow.keys.resolve(name).is_some()
    }

    /// Reads the files of this view's Review again at once, telling no window.
    pub(crate) fn reread_state_review(&mut self) {
        if let Some(review) = &mut self.view.state_review {
            review.refresh();
        }
    }

    /// Counts each reading of git's index the state windows' Review makes from here on
    /// (`index_reads`).
    pub(crate) fn count_index_reads(&mut self) {
        INDEX_READS.set(0);
        if let Some(review) = &mut self.view.state_review {
            review.index = |root, path| {
                INDEX_READS.set(INDEX_READS.get() + 1);
                cellix_review::index_text(root, path)
            };
        }
    }

    /// This window asked for its terminal's clipboard, as Paste from Clipboard does.
    pub(crate) fn ask_for_clipboard(&mut self) {
        self.view.asking_clipboard = Some(std::time::Instant::now());
    }

    /// An action on the comments that Undo would take back, the comments having the keyboard.
    pub(crate) fn do_to_comments(&mut self) {
        self.threads.push(Thread {
            id: 1,
            file: "long.txt".into(),
            line: 1,
            text: "kept".into(),
            ..Thread::default()
        });
        self.thread_hit(ThreadHit::Resolve(1));
        assert!(self.comments_have_undo());
    }

    pub(crate) fn has_discard_reason(&self, reason: &str) -> bool {
        self.queued_comments()
            .iter()
            .any(|note| note.text == format!("I discarded this change: {reason}"))
    }

    pub(crate) fn comments_wait_for_undo(&self) -> bool {
        self.comments_have_undo()
    }

    /// Whether the workspace's own Review shows, as a frame window draws it.
    pub(crate) fn frame_review_open(&self) -> bool {
        self.review.is_some()
    }
}
