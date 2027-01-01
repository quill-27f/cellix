//! The Comments pane on the state route (1.64): what a state window is sent of the project's
//! comments, to list them as this window's pane does. What the pane shows of them, which file's
//! and in which order, is the window's: it has the file in front, and the server sends every
//! thread. The revision each thread is at is the link's (`server::state_comments`).

use super::*;
use crate::threads::Pending;
use cellix_wire::comments::{Agent, Bulk, Card, Check, Checks, Goes, Order, Shown};

/// When the file of a PDF's marks was written and how long it is; none where there is no file.
pub(crate) type MarksStamp = Option<(std::time::SystemTime, u64)>;

impl App {
    /// Commit the exact selection the window had when it opened the draft.
    /// No server-side cursor is used, even if another window shows this file.
    pub(crate) fn state_add_comment(
        &mut self,
        id: cellix_wire::state::ObjectId,
        new: cellix_wire::comments::NewComment,
    ) -> Result<(), String> {
        let changed = "The file changed. Copy your draft and select the words again";
        let index = self.state_index(id).ok_or(changed)?;
        self.state_in_view(index)?;
        let editor = &self.editors[index];
        let path = editor.buffer.path().ok_or(changed)?;
        if self.relative(path) != new.file || editor.large() {
            return Err("Choose text in a saved, editable file".into());
        }
        if new.text.trim().is_empty()
            || new.text.len() > 1024 * 1024
            || new.quote.len() > 1024 * 1024
        {
            return Err(
                "Use a nonempty comment and keep the quote and comment under 1 MiB each".into(),
            );
        }
        if !new.kind.is_empty() && !threads::KINDS.contains(&new.kind.as_str()) {
            return Err("Choose a comment category".into());
        }
        let from = usize::try_from(new.from).map_err(|_| changed)?;
        let to = usize::try_from(new.to).map_err(|_| changed)?;
        let text = editor.buffer.text();
        let raw = text.get(from..to).ok_or(changed)?;
        let rope = editor.buffer.rope();
        let line = rope.byte_to_line(from);
        if raw.trim() != new.quote
            || (new.quote.is_empty() && !editor.line_text(line).trim().is_empty())
        {
            return Err(changed.into());
        }
        let at = rope.byte_to_char(from + raw.len() - raw.trim_start().len());
        let copy = crate::remote::copy_at(&text, &new.quote, at);
        let basis = self.remote_meta_of(path).map(|meta| {
            let (before, after) = crate::remote::around(&text, &new.quote, at);
            cellix_review::threads::Basis {
                version: meta.version.clone(),
                before,
                after,
            }
        });
        let mut draft = Draft::on_file(new.file, line + 1, new.quote);
        draft.copy = copy;
        draft.basis = basis;
        draft.code = !editor.rendered;
        draft.kind = new.kind;
        draft.text.set(new.text);
        self.write_draft(draft, None, None);
        Ok(())
    }

    /// The places of the comments on the PDF `id` and how their file stands, unless it stands
    /// as `told`.
    pub(crate) fn state_marks(
        &self,
        id: cellix_wire::state::ObjectId,
        told: Option<&MarksStamp>,
    ) -> Option<(MarksStamp, Vec<cellix_wire::preview::Mark>)> {
        let path = self.state_preview_path(id)?;
        if path.extension().is_none_or(|e| e != "pdf") {
            return None;
        }
        let root = self.workspace.root();
        let stamp = std::fs::metadata(crate::pdf_anchors::file(root, path))
            .and_then(|m| Ok((m.modified()?, m.len())))
            .ok();
        if told == Some(&stamp) {
            return None;
        }
        let anchors = crate::pdf_anchors::load(root, path).unwrap_or_default();
        let marks = (anchors.into_iter())
            .filter(|a| cellix_wire::preview::within_page(a.bounds))
            .take(cellix_wire::preview::MOST_MARKS)
            .map(|a| cellix_wire::preview::Mark {
                id: a.id,
                page: u32::try_from(a.page).unwrap_or(u32::MAX),
                bounds: a.bounds,
                quote: a.quote,
                comment: a.comment,
                thread: a.thread,
            })
            .collect();
        Some((stamp, marks))
    }

    /// Keeps a comment made on a page of a PDF in a state window, and its place. The words to
    /// pass on when the place couldn't be kept.
    pub(crate) fn state_comment_page(
        &mut self,
        id: cellix_wire::state::ObjectId,
        note: cellix_wire::preview::Note,
    ) -> Result<Option<String>, String> {
        let path = (self.state_preview_path(id))
            .filter(|p| p.extension().is_some_and(|e| e == "pdf"))
            .ok_or("That PDF was closed")?
            .to_path_buf();
        if self.for_another && path.to_str().is_none() {
            return Err(self.only_these_take_comments().into());
        }
        if note.text.trim().is_empty() || note.text.len() > 1 << 20 || note.quote.len() > 1 << 20 {
            return Err(
                "Use a nonempty comment and keep the quote and comment under 1 MiB each".into(),
            );
        }
        if !note.kind.is_empty() && !threads::KINDS.contains(&note.kind.as_str()) {
            return Err("Choose a comment category".into());
        }
        if note.page == 0 || !cellix_wire::preview::within_page(note.bounds) {
            return Err("Select the place on the page again".into());
        }
        let page = note.page as usize;
        let quote = if note.quote.is_empty() {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            format!("Page {page} of {name}")
        } else {
            note.quote.clone()
        };
        let mut draft = Draft::on_file(self.relative(&path), page, quote);
        draft.kind = note.kind;
        draft.text.set(note.text.clone());
        self.write_draft(draft, None, None);
        let thread = self.threads.last().ok_or("The comment wasn't kept")?.id;
        let first = note.text.trim().lines().next().unwrap_or_default();
        let mut anchor = crate::pdf_anchors::Anchor {
            id: String::new(),
            page,
            bounds: note.bounds,
            quote: note.quote,
            comment: first.chars().take(120).collect(),
            at: 0,
            thread: Some(thread),
            uncertain: false,
        };
        let kept = crate::pdf_anchors::add(self.workspace.root(), &path, &mut anchor);
        Ok(kept.err().map(|_| PLACE_NOT_KEPT.to_string()))
    }

    pub(crate) fn state_current_comment(&self, seen: &Thread) -> Result<&Thread, String> {
        use cellix_wire::comments::body;
        let stale = "That comment has changed. Check it again";
        let id = seen.id;
        let current = self.threads.iter().find(|t| t.id == id).ok_or(stale)?;
        // Moving the quoted passage leaves the same buttons on the card.
        if (current != seen && body(current) != body(seen))
            || !current
                .replies
                .iter()
                .map(|r| r.id)
                .eq(seen.replies.iter().map(|r| r.id))
        {
            return Err(stale.into());
        }
        Ok(current)
    }

    pub(crate) fn state_ask_delete(
        &mut self,
        seen: &Thread,
        reply: Option<u32>,
    ) -> Result<cellix_wire::state::Question, String> {
        use cellix_wire::state::{Button, Question};
        let current = self.state_current_comment(seen)?;
        let (title, detail) = if let Some(n) = reply {
            let item = current
                .replies
                .get(n as usize)
                .ok_or("That reply has gone")?;
            let detail = if item.remote.as_ref().is_some_and(|r| !r.unposted()) {
                "This removes the reply here. Sync can bring it back.".to_string()
            } else if item.author == YOU {
                "This removes your reply from the comment.".to_string()
            } else {
                format!(
                    "This removes the reply by {} from the comment.",
                    item.author
                )
            };
            (
                format!("Delete reply {} on #{}?", n + 1, current.id),
                detail,
            )
        } else {
            let mut detail = match current.replies.len() {
                0 => "This removes the comment.".to_string(),
                1 => "Its reply goes with it.".to_string(),
                n => format!("Its {n} replies go with it."),
            };
            if current.remote.as_ref().is_some_and(|r| !r.unposted()) {
                detail.push_str(" Sync can bring the comment back.");
            }
            (format!("Delete comment #{}?", current.id), detail)
        };
        if self.keeps_posting(seen.id, reply.map(|n| n as usize)) {
            return Err("Wait for posting to finish".into());
        }
        Ok(Question {
            id: crate::editor::next_object(),
            title,
            detail: format!("{detail} {UNDO_IT}"),
            buttons: vec![
                Button {
                    label: "Delete".into(),
                    destructive: true,
                    waits: true,
                },
                Button {
                    label: "Cancel".into(),
                    destructive: false,
                    waits: false,
                },
            ],
            default: Some(1),
            cancel: Some(1),
        })
    }

    pub(crate) fn state_delete_comment(
        &mut self,
        seen: &Thread,
        reply: Option<u32>,
    ) -> Result<(), String> {
        let current = self.state_current_comment(seen)?;
        if reply.is_some_and(|n| n as usize >= current.replies.len()) {
            return Err("That reply has gone".into());
        }
        if self.keeps_posting(seen.id, reply.map(|n| n as usize)) {
            return Err("Wait for posting to finish".into());
        }
        if let Some(n) = reply {
            self.delete_reply(seen.id, n as usize);
        } else {
            self.delete_comment(seen.id);
        }
        Ok(())
    }

    pub(crate) fn state_comment_press(
        &mut self,
        seen: &Thread,
        press: cellix_wire::comments::Press,
    ) -> Result<(), String> {
        use cellix_wire::comments::Press;
        let stale = "That comment has changed. Check it again";
        let id = seen.id;
        let current = self.state_current_comment(seen)?;
        match press {
            Press::ChooseComments
            | Press::BeginDraft(_)
            | Press::CancelDraft(_)
            | Press::SaveDetached { .. } => return Err(stale.into()),
            Press::Post { document, reply } => {
                return self.state_post_comment(id, &document, reply.map(|n| n as usize));
            }
            Press::Check { reply, step } => {
                return self.check_state_comment(seen, reply.map(|n| n as usize), step);
            }
            Press::AskReview { .. }
            | Press::Pictures(_)
            | Press::Inspect(_)
            | Press::BrowsePictures(_)
            | Press::ResolveAddressed(_)
            | Press::CheckAll { .. }
            | Press::StopChecks(_)
            | Press::AskDelete(_)
            | Press::Undo(_)
            | Press::Deliver { .. } => {
                return Err(stale.into());
            }
            Press::Write { mode, text, kind } => {
                if text.trim().is_empty() || text.len() > 1024 * 1024 {
                    return Err("Use a nonempty comment up to 1 MiB".into());
                }
                let mut draft = Draft::on_card(current, mode).ok_or(stale)?;
                if let Some(kind) = kind {
                    if mode != cellix_wire::comments::Write::Edit
                        || !(kind.is_empty() || threads::KINDS.contains(&kind.as_str()))
                    {
                        return Err("Choose a category on the original comment".into());
                    }
                    draft.kind = kind;
                }
                draft.text.set(text);
                if draft.editing {
                    if self.words_fixed(id, draft.reply).is_some() {
                        return Err("Posted words can't be edited. Your draft is still here".into());
                    }
                    let label = if draft.reply.is_some() {
                        "Reply edited"
                    } else {
                        "Comment edited"
                    };
                    self.undoable(label, &[id], |app| app.write_draft(draft, None, None));
                } else {
                    let answering = self.reply_waiting(id).map(|(answer, _)| (id, answer));
                    self.write_draft(draft, None, answering);
                }
                // A reply already kept in the separate file belongs on
                // the card once. Keep the local text too if no copy exists.
                if self.threads_unsaved.borrow().is_some() && !self.threads_kept() {
                    return Err(
                        "Comments could not be saved to disk. Your words are still here".into(),
                    );
                }
            }
            Press::Web { index, address } => {
                let Some(link) = threads::links(current, threads::View::default())
                    .into_iter()
                    .nth(index as usize)
                else {
                    return Err(stale.into());
                };
                if link != address || !(link.starts_with("https://") || link.starts_with("http://"))
                {
                    return Err("That web link is unavailable".into());
                }
                self.open_page(link);
            }
            Press::MakeTodo {
                title,
                description,
                priority,
                owner,
            } => {
                if current != seen {
                    return Err(stale.into());
                }
                let link = cellix_review::todos::CommentLink {
                    file: current.file.clone(),
                    comment: id,
                };
                return self
                    .state_todo_from_comment(link, &title, &description, priority, owner)
                    .map(|_| ());
            }
            Press::DeclineRewrite => {
                if current.resolved
                    || !current
                        .replies
                        .last()
                        .is_some_and(|r| threads::rewrite(&r.text).is_some())
                {
                    return Err(stale.into());
                }
                self.thread_hit(ThreadHit::Decline(id));
                if self.threads_unsaved.borrow().is_some() {
                    return Err(
                        "Comments could not be saved to disk. Your changes are still here".into(),
                    );
                }
            }
            Press::Suggestion { keep } => {
                if current.suggested_by.is_empty() || current.resolved {
                    return Err(stale.into());
                }
                if keep {
                    self.keep_suggestion(id);
                } else {
                    self.dismiss_suggestion(id);
                }
                if self.threads_unsaved.borrow().is_some() {
                    return Err(
                        "Comments could not be saved to disk. Your changes are still here".into(),
                    );
                }
            }
            Press::Resolve(resolve) => {
                if current.resolved == resolve {
                    return Err(stale.into());
                }
                self.thread_hit(if resolve {
                    ThreadHit::Resolve(id)
                } else {
                    ThreadHit::Reopen(id)
                });
            }
        }
        Ok(())
    }

    /// Validate the complete set before changing a single card. Removing
    /// the waiting notes and resolving their cards is one undoable action.
    pub(crate) fn resolve_addressed_comments(&mut self, ids: Vec<u32>) -> Result<(), String> {
        let selected: std::collections::HashSet<_> = ids.iter().copied().collect();
        if ids.is_empty()
            || selected.len() != ids.len()
            || self
                .threads
                .iter()
                .filter(|t| selected.contains(&t.id) && t.addressed_by().is_some())
                .count()
                != ids.len()
        {
            return Err("The addressed comments changed. Check them again".into());
        }
        self.undoable("Addressed comments resolved", &ids, |app| {
            for thread in app.threads.iter_mut().filter(|t| selected.contains(&t.id)) {
                thread.resolved = true;
            }
            for &id in &ids {
                app.take_note_out(id);
            }
            app.save_threads();
        });
        if self.threads_unsaved.borrow().is_some() {
            return Err("Comments could not be saved to disk. Your changes are still here".into());
        }
        self.say_done(format!(
            "Resolved {} addressed · {}",
            comments_counted(ids.len()),
            self.undo_hint()
        ));
        Ok(())
    }

    pub(crate) fn state_rewrite(
        &mut self,
        act: &cellix_wire::state::Act,
        seen: &Thread,
        accept: bool,
    ) -> Result<(usize, String), String> {
        let index = self.state_index(act.target).ok_or("That file was closed")?;
        self.state_in_view(index)?;
        let current = self.state_current_comment(seen)?;
        let buffer = &self.editors[index].buffer;
        let path = self.workspace.root().join(&current.file);
        if current != seen
            || current.resolved
            || current.gone
            || current.anchor().is_empty()
            || buffer.revision() != act.revision
            || buffer.incomplete()
            || buffer.path() != Some(path.as_path())
        {
            return Err("The file or comment changed. Check the rewrite again".into());
        }
        self.put_rewrite(index, seen, accept)
    }

    /// Tracking records new changes. Existing suggestions still need a
    /// decision after tracking stops, including ones from an agent rewrite.
    pub(crate) fn state_suggestion_counts(&self) -> Vec<(cellix_wire::state::ObjectId, u32)> {
        self.editors
            .iter()
            .filter(|e| {
                e.notebook.is_none()
                    && e.pdf.is_none()
                    && !e.buffer.incomplete()
                    && e.dialect().is_writing()
            })
            .filter_map(|e| {
                let count = e.suggestions().len();
                (count > 0).then_some((e.object, count as u32))
            })
            .collect()
    }

    /// Delay automatic file replacement as the frame pane does. The server
    /// holds no unpublished text, and a disconnected client cannot block refresh.
    pub(crate) fn hold_state_draft(&mut self) -> std::sync::Arc<()> {
        self.state_drafts.retain(|d| d.strong_count() != 0);
        let hold = std::sync::Arc::new(());
        self.state_drafts.push(std::sync::Arc::downgrade(&hold));
        hold
    }

    pub(crate) fn state_card_missing(&self, id: u32) -> bool {
        !self.threads.iter().any(|t| t.id == id)
    }

    pub(crate) fn state_detached_comment(
        &mut self,
        original: &Thread,
        text: String,
        kind: String,
    ) -> Result<(), String> {
        // A plan's notes apply to a particular request, never its successor.
        if original.for_plan || self.request_on(&original.file).is_some() {
            return Err("The plan changed. Copy your words before leaving".into());
        }
        if text.trim().is_empty()
            || text.len() > 1024 * 1024
            || !(kind.is_empty()
                || kind == original.kind
                || threads::KINDS.contains(&kind.as_str()))
        {
            return Err("Check the comment text and category".into());
        }
        let mut draft = Draft::on_file(String::new(), 0, String::new());
        draft.use_anchor(original);
        // One about a problem asks the agent, as it does on frames.
        draft.ask = matches!(
            original.about,
            Some(cellix_review::threads::About::Problem { .. })
        );
        draft.code = draft.ask || Dialect::of(Path::new(&original.file)).is_none();
        draft.kind = kind;
        draft.text.set(text);
        self.write_draft(draft, None, None);
        Ok(())
    }

    pub(crate) fn state_threads_set(&self) -> u64 {
        self.threads_set
    }

    /// A mark of every thread as it is now: the same mark, the same threads, so a link looks
    /// no further, or copies them, where they didn't change.
    pub(crate) fn state_threads_mark(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.threads.hash(&mut hasher);
        self.threads_set.hash(&mut hasher);
        for thread in &self.threads {
            // A missing link changes an uncertain post's available actions.
            if thread
                .remote
                .iter()
                .chain(thread.replies.iter().filter_map(|r| r.remote.as_ref()))
                .any(|r| r.doubted)
            {
                self.state_remote_linked(&thread.file).hash(&mut hasher);
            }
            for reply in &thread.replies {
                reply.id.hash(&mut hasher);
            }
        }
        hasher.finish()
    }

    pub(crate) fn state_comment_warning(&self) -> Option<cellix_wire::comments::Warning> {
        let unsaved = self.threads_unsaved.borrow();
        let unsaved = unsaved.as_ref()?;
        Some(cellix_wire::comments::Warning {
            reason: unsaved_shown(unsaved.refused),
            kept: unsaved.kept(),
            detail: self.comments_unsaved()?,
        })
    }

    pub(crate) fn state_choose_comments(&mut self) -> Result<(), String> {
        if self.ask_whose_comments() {
            Ok(())
        } else {
            Err("The comments file changed. Check it again".into())
        }
    }

    /// The project's comments as a state window draws them, every thread at revision 0: the
    /// link that sends them counts their revisions. Without `with_threads` they're left out, for a
    /// link that knows them unchanged.
    pub(crate) fn state_comments(&self, with_threads: bool) -> Shown {
        let (name, goes) = self.comment_agent();
        let goes = match goes {
            threads::Goes::Nobody => Goes::Nobody,
            threads::Goes::Prompt => Goes::Prompt,
            threads::Goes::Later => Goes::Later,
            threads::Goes::Ask => Goes::Ask,
        };
        let review = self.comments.lock().map_or(0, |c| c.len());
        let agent = Agent {
            name,
            goes,
            review_version: 0,
            review: u32::try_from(review).unwrap_or(u32::MAX),
            unsent: self.unsent_threads(),
            asking: self.pending_ask,
        };
        let checks = Checks {
            detached: None,
            warning: self.state_comment_warning(),
            suggestions: Vec::new(),
            validate: checks_of(&self.checks.validate),
            polish: checks_of(&self.checks.polish),
            bulk: (self.bulk_shown()).map(|(what, started, of, stop)| Bulk {
                serial: self.checks.bulk.as_ref().map_or(0, |b| b.serial),
                what: what.to_string(),
                started: u32::try_from(started).unwrap_or(u32::MAX),
                of: u32::try_from(of).unwrap_or(u32::MAX),
                stop,
            }),
            deleting: None,
            undo_token: None,
            undo: self.undo_notice().map(|(notice, _)| notice.to_owned()),
        };
        let order = match self.comment_sort {
            threads::Sort::Document => Order::Document,
            threads::Sort::Newest => Order::Newest,
            threads::Sort::Oldest => Order::Oldest,
        };
        let closed = (self.threads.iter())
            .filter(|t| self.review_closed(t))
            .map(|t| t.id)
            .collect();
        Shown {
            revision: 0,
            threads: (self.threads.iter())
                .filter(|_| with_threads)
                .map(|thread| Card {
                    revision: 0,
                    uncertain: None,
                    post_from: None,
                    thread: thread.clone(),
                })
                .collect(),
            agent,
            checks,
            order,
            closed,
            // Marks on other surfaces come with their stamps in step 2 of the plan.
            placed: Vec::new(),
            pictures: Vec::new(),
            inspection: Default::default(),
        }
    }
}

/// Each Validate's or Polish's pending, in a steady order, so the same ones compare the same.
fn checks_of(pendings: &threads::Pendings) -> Vec<Check> {
    let mut checks: Vec<Check> = (pendings.iter())
        .map(|((id, reply), pending)| {
            let (running, words) = match pending {
                Pending::Running(by) => (true, by.clone()),
                Pending::Failed(why) => (false, why.clone()),
            };
            Check {
                id: *id,
                reply: reply.map(|r| u32::try_from(r).unwrap_or(u32::MAX)),
                running,
                words,
            }
        })
        .collect();
    checks.sort_by_key(|c| (c.id, c.reply));
    checks
}

#[cfg(test)]
impl App {
    /// The project's comments, for a test to put some in or change one as an agent would.
    pub(crate) fn threads_for_test(&mut self) -> &mut Vec<Thread> {
        &mut self.threads
    }
}
