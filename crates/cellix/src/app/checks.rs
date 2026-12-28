//! Validate and Polish, on one of the reviewer's comments, on a page of the project and on a
//! remote doc alike. The Default agent (Settings › Integrations) runs once in the background,
//! as Ask's side questions do, with nothing but what it's told: Validate the whole document,
//! the words the comment is on and the comment, to say whether it holds up; Polish the
//! comment and the paragraph round its words, to make it short, clear and kind. Neither changes
//! the comment: what Validate says stands under it till it's dismissed, and Polish's words go
//! in only by Use This. Both are kept with the comment till its words change.

use super::remote::drain;
use super::*;
use crate::ask::{self, Cli};
use crate::remote as doc;
use crate::threads::Pending;
use cellix_review::threads::{Polished, Validation};

/// Which of the two a run is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Job {
    Validate,
    Polish,
}

impl Job {
    /// As the card and the status bar say it's under way.
    fn doing(self) -> &'static str {
        match self {
            Job::Validate => "Validating",
            Job::Polish => "Polishing",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Job::Validate => "Validate",
            Job::Polish => "Polish",
        }
    }
}

/// A run under way on a comment: which agent, the comment's words as it was given them, and
/// how many words they were.
pub(super) struct Checking {
    pub thread: u32,
    /// The reply it's on, by its place among the replies; none for the comment itself.
    pub reply: Option<usize>,
    pub job: Job,
    pub cli: Cli,
    /// Who it is on the card: the agent's name, or a runner's own.
    pub by: String,
    pub on: String,
    pub running: ask::Running,
    pub said: String,
}

#[derive(Default)]
pub(super) struct Checks {
    pub running: Vec<Checking>,
    /// Each comment's Validate and Polish while it runs, or once it failed, as its card says.
    pub validate: crate::threads::Pendings,
    pub polish: crate::threads::Pendings,
    /// Validate All, Polish All or Post All Drafts, under way.
    pub bulk: Option<Bulk>,
}

impl Checks {
    fn pending(&mut self, job: Job) -> &mut crate::threads::Pendings {
        match job {
            Job::Validate => &mut self.validate,
            Job::Polish => &mut self.polish,
        }
    }

    pub(super) fn busy(&self, id: u32, job: Job) -> bool {
        self.busy_on(id, None, job)
    }

    pub(super) fn busy_on(&self, id: u32, reply: Option<usize>, job: Job) -> bool {
        self.running
            .iter()
            .any(|r| r.thread == id && r.reply == reply && r.job == job)
    }
}

impl App {
    /// Says whether the reviewer's comment holds up: a press on its card's Validate. The
    /// Default agent reads the whole document, the words the comment is on and the comment,
    /// and answers one line; the comment stays as it is.
    pub(super) fn validate_comment(&mut self, id: u32, reply: Option<usize>) {
        self.start_check(id, reply, Job::Validate);
    }

    /// Has the Default agent make the reviewer's comment short, clear and kind; its words
    /// stand under the comment, to use or not.
    pub(super) fn polish_comment(&mut self, id: u32, reply: Option<usize>) {
        self.start_check(id, reply, Job::Polish);
    }

    /// Whether a comment is one Validate and Polish are for: the reviewer's own, open. Polish
    /// leaves a remote comment that's posted, or posting, as the doc has it.
    pub(super) fn checkable(&self, id: u32, reply: Option<usize>, job: Job) -> bool {
        let Some(thread) = self.threads.iter().find(|t| t.id == id) else {
            return false;
        };
        // A reply of the reviewer's, on a thread that's open, whoever began it. A posted one
        // is the doc's, which has no way to take new words for it: only Validate is for it.
        if let Some(n) = reply {
            let Some(reply) = thread.replies.get(n).filter(|r| r.author == YOU) else {
                return false;
            };
            let posted = reply.remote.as_ref().is_some_and(|r| r.fixed());
            return !thread.resolved && !(job == Job::Polish && posted);
        }
        let yours = thread.author.is_empty() && thread.suggested_by.is_empty();
        let posted = thread.remote.as_ref().is_some_and(|r| r.fixed());
        yours && !thread.resolved && !(job == Job::Polish && posted)
    }

    fn start_check(&mut self, id: u32, reply: Option<usize>, job: Job) -> bool {
        if !self.checkable(id, reply, job) || self.checks.busy_on(id, reply, job) {
            return false;
        }
        let Some(thread) = self.threads.iter().find(|t| t.id == id) else {
            return false;
        };
        let text = self.document_of(thread);
        // A reply is checked, or made clear, with the thread before it: what it answers.
        let (words, before) = match reply {
            Some(n) => (
                thread.replies[n].text.as_str(),
                doc::thread_before(thread, n),
            ),
            None => (thread.text.as_str(), String::new()),
        };
        let prompt = match job {
            Job::Validate => doc::validate_prompt(
                &crate::threads::place_of(thread),
                &text,
                &thread.quote,
                words,
                &before,
            ),
            Job::Polish => {
                let paragraph = doc::paragraph_around(&text, thread.anchor());
                doc::polish_prompt(words, &thread.quote, &paragraph, &before)
            }
        };
        let on = words.to_string();
        let Some((cli, by, running)) = self.start_toolless_run(job.name(), &prompt) else {
            return false;
        };
        self.checks
            .pending(job)
            .insert((id, reply), Pending::Running(by.clone()));
        self.checks.running.push(Checking {
            thread: id,
            reply,
            job,
            cli,
            by,
            on,
            running,
            said: String::new(),
        });
        true
    }

    /// The whole of what a comment is on, as it reads now: the file's text in its tab where
    /// it's open, else on disk; a terminal's output, the output it quotes.
    fn document_of(&self, thread: &Thread) -> String {
        if let Some(cellix_review::About::Output { .. }) = &thread.about {
            return thread.selection.clone();
        }
        let open = self.editors.iter().find(|e| {
            e.buffer
                .path()
                .is_some_and(|p| self.relative(p) == thread.file)
        });
        match open {
            Some(editor) => editor.buffer.text(),
            None => std::fs::read_to_string(self.workspace.root().join(&thread.file))
                .unwrap_or_default(),
        }
    }

    /// Starts the Default agent on `prompt` with no tools, as Validate and Polish run it; or
    /// says what's missing, `what` naming the action.
    pub(super) fn start_toolless_run(
        &mut self,
        what: &str,
        prompt: &str,
    ) -> Option<(Cli, String, ask::Running)> {
        let (cli, command) = match self.side_runner() {
            Ok(chosen) => chosen,
            Err(Some(named)) => {
                self.say(format!(
                    "{what} runs {}, the Default agent in Settings › Integrations, which isn't \
                     installed here",
                    named.name()
                ));
                return None;
            }
            Err(None) => {
                self.say(format!(
                    "{what} needs Claude Code, Codex or Gemini CLI installed here"
                ));
                return None;
            }
        };
        let path = self.side_path();
        // A runner's own command is found on the PATH as agents' programs are.
        let program = ask::find(&command, &path)?;
        let root = self.workspace.root();
        let run = ask::Run {
            cli,
            args: ask::toolless_args(cli, root),
            root,
            prompt,
        };
        let limit = self.remote.limit.unwrap_or(ask::TIME_LIMIT);
        let by = self
            .settings
            .agents
            .iter()
            .find(|a| a.command == command)
            .map_or_else(|| cli.name().to_string(), |a| a.name.clone());
        Some((cli, by, ask::start_run(&program, run, &path, limit)))
    }

    /// What the status bar says is under way, with its spinner.
    pub(super) fn checks_waiting(&self) -> Option<String> {
        let first = self.checks.running.first()?;
        Some(first.job.doing().to_string())
    }

    /// Takes in what the runs said since. True when anything changed.
    pub(super) fn poll_checks(&mut self) -> bool {
        let mut ended = Vec::new();
        for (index, run) in self.checks.running.iter_mut().enumerate() {
            if let Some(result) = drain(&run.running, &mut run.said, run.cli) {
                ended.push((index, result));
            }
        }
        let changed = !ended.is_empty();
        for (index, result) in ended.into_iter().rev() {
            let run = self.checks.running.remove(index);
            self.finish_check(run, result);
        }
        self.drive_bulk() || changed
    }

    /// A run's end: what it said kept with the comment, or why it said nothing on its card.
    /// What it said of words since changed is dropped, as it's said of words that are gone.
    fn finish_check(&mut self, run: Checking, result: Result<String, String>) {
        let by = run.by.clone();
        let kept = match (run.job, result) {
            (_, Err(why)) => Err(why),
            (Job::Validate, Ok(answer)) => {
                doc::validation_of(&answer).map(|(verdict, kind, why)| {
                    Kept::Validation(Validation {
                        verdict,
                        kind,
                        why,
                        by,
                        on: run.on.clone(),
                    })
                })
            }
            (Job::Polish, Ok(answer)) if answer.trim().is_empty() => {
                Err("it gave no text".to_string())
            }
            (Job::Polish, Ok(answer)) => Ok(Kept::Polished(Polished {
                text: doc::clean_polish(&answer),
                by,
                from: doc::words(&run.on),
                on: run.on.clone(),
            })),
        };
        let key = (run.thread, run.reply);
        let pending = self.checks.pending(run.job);
        match kept {
            Err(why) => {
                pending.insert(key, Pending::Failed(why));
            }
            Ok(kept) => {
                pending.remove(&key);
                let Some(thread) = self.threads.iter_mut().find(|t| t.id == run.thread) else {
                    return;
                };
                match run.reply {
                    None if thread.text != run.on => return,
                    None => match kept {
                        Kept::Validation(v) => thread.validation = Some(v),
                        Kept::Polished(p) => thread.polished = Some(p),
                    },
                    Some(n) => {
                        let Some(reply) = thread.replies.get_mut(n).filter(|r| r.text == run.on)
                        else {
                            return;
                        };
                        match kept {
                            Kept::Validation(v) => reply.validation = Some(v),
                            Kept::Polished(p) => reply.polished = Some(p),
                        }
                    }
                }
                self.threads_seen = None;
                self.save_threads();
            }
        }
    }

    /// Takes what Validate said off the comment's card. The comment is as it was.
    pub(super) fn dismiss_validation(&mut self, id: u32, reply: Option<usize>) {
        self.checks.validate.remove(&(id, reply));
        self.checks
            .running
            .retain(|r| !(r.thread == id && r.reply == reply && r.job == Job::Validate));
        if let Some(thread) = self.threads.iter_mut().find(|t| t.id == id) {
            match reply {
                None => thread.validation = None,
                Some(n) => {
                    if let Some(reply) = thread.replies.get_mut(n) {
                        reply.validation = None;
                    }
                }
            }
        }
        self.save_threads();
    }

    /// Takes Polish's words as the comment's, as Edit does: one an agent was told of already is
    /// an edited comment then, and what waits to go with the review changes with it. A remote
    /// draft is still a draft.
    pub(super) fn use_polish(&mut self, id: u32, reply: Option<usize>) {
        if self.words_fixed(id, reply).is_some() {
            return;
        }
        if let Some(n) = reply {
            return self.use_polish_reply(id, n);
        }
        let Some(polished) = self
            .threads
            .iter_mut()
            .find(|t| t.id == id)
            .and_then(|t| t.polished.take())
        else {
            return;
        };
        self.checks.polish.remove(&(id, None));
        self.set_comment_words(id, polished.text);
    }

    /// Takes Polish's words as a reply's, as Edit's Save does: its words change and nothing
    /// else. What was said of the old words goes; a remote draft is still a draft.
    fn use_polish_reply(&mut self, id: u32, n: usize) {
        let Some(reply) = self
            .threads
            .iter_mut()
            .find(|t| t.id == id)
            .and_then(|t| t.replies.get_mut(n))
            .filter(|r| r.author == YOU)
        else {
            return;
        };
        let Some(polished) = reply.polished.take() else {
            return;
        };
        reply.text = polished.text;
        reply.validation = None;
        self.checks.polish.remove(&(id, Some(n)));
        self.threads_seen = None;
        self.save_threads();
    }

    /// Leaves the comment as it is, and Polish's words go.
    pub(super) fn keep_mine(&mut self, id: u32, reply: Option<usize>) {
        self.drop_polish(id, reply);
        self.save_threads();
    }

    /// Lets Polish's words for a comment, or a reply, go, and a run that would bring more.
    pub(super) fn drop_polish(&mut self, id: u32, reply: Option<usize>) {
        self.checks.polish.remove(&(id, reply));
        self.checks
            .running
            .retain(|r| !(r.thread == id && r.reply == reply && r.job == Job::Polish));
        if let Some(thread) = self.threads.iter_mut().find(|t| t.id == id) {
            match reply {
                None => thread.polished = None,
                Some(n) => {
                    if let Some(reply) = thread.replies.get_mut(n) {
                        reply.polished = None;
                    }
                }
            }
        }
    }

    /// What every run on a comment going away leaves: nothing.
    pub(super) fn forget_checks(&mut self, id: u32) {
        self.checks.running.retain(|r| r.thread != id);
        self.checks.validate.retain(|(of, _), _| *of != id);
        self.checks.polish.retain(|(of, _), _| *of != id);
    }

    /// The comment's own words or what was said of them changing under a run on them, or a note
    /// on one: both go. Its replies' stay.
    pub(super) fn forget_comment_checks(&mut self, id: u32) {
        let own = (id, None);
        self.checks.running.retain(|r| (r.thread, r.reply) != own);
        self.checks.validate.remove(&own);
        self.checks.polish.remove(&own);
    }

    /// A reply going away: runs and notes on the comment's replies are by their places, which
    /// move up, so they go with it.
    pub(super) fn forget_reply_checks(&mut self, id: u32) {
        self.checks
            .running
            .retain(|r| !(r.thread == id && r.reply.is_some()));
        self.checks
            .validate
            .retain(|(of, reply), _| !(*of == id && reply.is_some()));
        self.checks
            .polish
            .retain(|(of, reply), _| !(*of == id && reply.is_some()));
    }
}

/// What a run leaves with its comment.
enum Kept {
    Validation(Validation),
    Polished(Polished),
}

/// What a press at the top of the Comments pane does to many comments at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BulkJob {
    /// Validate All or Polish All, two at a time.
    Check(Job),
    /// Post All Drafts, one at a time, once the person has said Post.
    Post,
}

/// How many runs of Validate All or Polish All go at once.
const AT_ONCE: usize = 2;

/// The drafts on screen when the reviewer confirmed Post All.
struct ApprovedPosts {
    document: cellix_wire::remote::Doc,
    drafts: std::collections::HashMap<u32, cellix_review::Thread>,
}

/// The comments in order, those waiting, and how many jobs have started.
pub(super) struct Bulk {
    pub serial: u64,
    // A check waiting its turn must never send new words written after the press.
    originals: std::collections::HashMap<u32, (String, String)>,
    /// Only the exact drafts confirmed in the state window may leave this machine.
    posts: Option<Box<ApprovedPosts>>,
    pub job: BulkJob,
    pub ids: Vec<u32>,
    pub queue: std::collections::VecDeque<u32>,
    pub started: usize,
    pub stopped: bool,
}

impl App {
    /// The comments listed in the pane that a bulk press takes: those of the reviewer's with
    /// nothing from Validate, or Polish, yet; or the drafts of the remote doc in view. A kind
    /// picked on a page lists only it, and the press takes what the pane shows.
    fn bulk_ids(&self, job: BulkJob) -> Vec<u32> {
        let (listed, _) = self.shown_threads();
        listed
            .iter()
            .filter(|t| !t.resolved)
            .filter(|t| self.comment_kind.is_none_or(|kind| t.kind == kind))
            .filter(|t| match job {
                BulkJob::Check(Job::Validate) => {
                    crate::threads::wants_validation(t) && !self.checks.busy(t.id, Job::Validate)
                }
                BulkJob::Check(Job::Polish) => {
                    crate::threads::wants_polish(t) && !self.checks.busy(t.id, Job::Polish)
                }
                BulkJob::Post => t.unposted(),
            })
            .map(|t| t.id)
            .collect()
    }

    /// Validate All, Polish All, or Post All Drafts once the person has said Post: every
    /// comment it takes, queued, and the first started.
    pub(super) fn start_bulk(&mut self, job: BulkJob) {
        if self.checks.bulk.is_some() {
            return;
        }
        self.start_listed_bulk(job, self.bulk_ids(job));
    }

    pub(super) fn start_listed_bulk(&mut self, job: BulkJob, ids: Vec<u32>) {
        self.start_batch(job, ids, None);
    }

    pub(super) fn post_listed_drafts(&mut self, document: cellix_wire::remote::Doc, ids: Vec<u32>) {
        let wanted: std::collections::HashSet<_> = ids.iter().copied().collect();
        let drafts = self
            .threads
            .iter()
            .filter(|t| wanted.contains(&t.id))
            .map(|t| (t.id, t.clone()))
            .collect();
        self.start_batch(
            BulkJob::Post,
            ids,
            Some(Box::new(ApprovedPosts { document, drafts })),
        );
    }

    fn start_batch(&mut self, job: BulkJob, ids: Vec<u32>, posts: Option<Box<ApprovedPosts>>) {
        if ids.is_empty() || self.checks.bulk.is_some() {
            return;
        }
        let mut originals = std::collections::HashMap::new();
        if matches!(job, BulkJob::Check(_)) {
            let listed: std::collections::HashSet<_> = ids.iter().copied().collect();
            for t in self.threads.iter().filter(|t| listed.contains(&t.id)) {
                originals.insert(t.id, (t.file.clone(), t.text.clone()));
            }
        }
        self.checks.bulk = Some(Bulk {
            posts,
            serial: crate::editor::next_object(),
            originals,
            job,
            queue: ids.iter().copied().collect(),
            ids,
            started: 0,
            stopped: false,
        });
        self.drive_bulk();
    }

    /// Asks before Post All Drafts posts anything: how many, Post or Cancel.
    pub(super) fn post_all_words(count: usize) -> (String, String) {
        if count == 1 {
            ("Post 1 comment to the doc?".into(),
                "The draft will be visible to others in the document. If posting fails, the draft stays here.".into())
        } else {
            (format!("Post {count} comments to the doc?"),
                "Cellix posts each comment in turn. If one fails, its card shows the reason and the remaining comments still go through.".into())
        }
    }

    pub(super) fn ask_post_all(&mut self) {
        let count = self.bulk_ids(BulkJob::Post).len();
        if count == 0 {
            return;
        }
        let (title, detail) = Self::post_all_words(count);
        self.put_question(Confirm {
            title,
            detail,
            buttons: vec![("Post", Choice::PostAll), ("Cancel", Choice::Cancel)],
            selected: 1,
        });
    }

    /// Stop: what's under way finishes, and nothing more starts.
    pub(super) fn stop_bulk(&mut self) {
        if let Some(bulk) = self.checks.bulk.as_mut() {
            bulk.queue.clear();
            bulk.stopped = true;
        }
        self.say("Stopped: what's under way finishes, and nothing more starts");
        self.drive_bulk();
    }

    /// Starts what the bulk press has room for: two of Validate or Polish at a time, one post
    /// at a time. When nothing's left to start and nothing it started is running, it's done.
    pub(super) fn drive_bulk(&mut self) -> bool {
        let Some(bulk) = self.checks.bulk.as_ref() else {
            return false;
        };
        let (job, ids) = (bulk.job, bulk.ids.clone());
        let running = |app: &App| match job {
            BulkJob::Check(job) => app
                .checks
                .running
                .iter()
                .filter(|r| r.job == job && r.reply.is_none() && ids.contains(&r.thread))
                .count(),
            BulkJob::Post => app
                .remote
                .posts
                .iter()
                .filter(|p| p.reply.is_none() && ids.contains(&p.thread))
                .count(),
        };
        let room = match job {
            BulkJob::Check(_) => AT_ONCE,
            BulkJob::Post => 1,
        };
        let mut changed = false;
        while running(self) < room {
            let Some(id) = self.checks.bulk.as_mut().and_then(|b| b.queue.pop_front()) else {
                break;
            };
            let started = match job {
                BulkJob::Check(job) => {
                    let original = self
                        .checks
                        .bulk
                        .as_mut()
                        .and_then(|b| b.originals.remove(&id));
                    let current = self.threads.iter().find(|t| t.id == id);
                    if !original.zip(current).is_some_and(|((file, text), t)| {
                        t.file == file
                            && t.text == text
                            && match job {
                                Job::Validate => crate::threads::wants_validation(t),
                                Job::Polish => crate::threads::wants_polish(t),
                            }
                    }) {
                        changed = true;
                        continue;
                    }
                    self.start_check(id, None, job)
                }
                BulkJob::Post => {
                    if let Some(approved) = self.checks.bulk.as_mut().and_then(|b| b.posts.as_mut())
                    {
                        let same = approved.drafts.remove(&id).is_some_and(|seen| {
                            self.threads.iter().find(|t| t.id == id) == Some(&seen)
                        });
                        let doc = approved.document.clone();
                        if !same || self.state_post_comment(id, &doc, None).is_err() {
                            changed = true;
                            continue;
                        }
                    } else {
                        self.post_remote(id, None);
                    }
                    self.remote.posts.iter().any(|p| p.thread == id)
                }
            };
            if let Some(bulk) = self.checks.bulk.as_mut() {
                if started {
                    bulk.started += 1;
                } else if self.checks.running.is_empty() && self.remote.posts.is_empty() {
                    // No agent to run: the rest would fail the same way, as the bar says.
                    bulk.queue.clear();
                }
            }
            changed = true;
        }
        let done = self
            .checks
            .bulk
            .as_ref()
            .is_some_and(|b| b.queue.is_empty())
            && running(self) == 0;
        if done && let Some(bulk) = self.checks.bulk.take() {
            let what = match job {
                BulkJob::Check(Job::Validate) => "Validated",
                BulkJob::Check(Job::Polish) => "Polished",
                BulkJob::Post => "Posted",
            };
            // What it says of: for posts, those that made it, since a refused one says why
            // on its card and counts nowhere.
            let n = match job {
                BulkJob::Post => self
                    .threads
                    .iter()
                    .filter(|t| {
                        ids.contains(&t.id)
                            && t.remote.as_ref().is_some_and(|r| {
                                matches!(r.state, cellix_review::threads::Sent::Posted { .. })
                            })
                    })
                    .count(),
                BulkJob::Check(_) => bulk.started,
            };
            if n > 0 {
                self.say(format!(
                    "{what} {n} {}",
                    if n == 1 { "comment" } else { "comments" }
                ));
            }
            changed = true;
        }
        changed
    }

    /// What the pane's head says of the bulk press under way.
    pub(super) fn bulk_shown(&self) -> Option<(&'static str, usize, usize, bool)> {
        let bulk = self.checks.bulk.as_ref()?;
        let doing = match bulk.job {
            BulkJob::Check(job) => job.doing(),
            BulkJob::Post => "Posting",
        };
        let total = if bulk.stopped {
            bulk.started
        } else {
            bulk.ids.len()
        };
        Some((doing, bulk.started, total, !bulk.stopped))
    }
}

impl From<cellix_wire::comments::CheckKind> for Job {
    fn from(kind: cellix_wire::comments::CheckKind) -> Self {
        match kind {
            cellix_wire::comments::CheckKind::Validate => Self::Validate,
            cellix_wire::comments::CheckKind::Polish => Self::Polish,
        }
    }
}

impl App {
    #[cfg(test)]
    pub(crate) fn check_programs_for_test(&mut self, path: &std::path::Path) {
        self.side_path = Some(path.as_os_str().to_owned());
    }

    /// The caller has compared the complete card, including its reply identities.
    pub(super) fn check_state_comment(
        &mut self,
        seen: &Thread,
        reply: Option<usize>,
        step: cellix_wire::comments::CheckStep,
    ) -> Result<(), String> {
        use cellix_wire::comments::CheckStep;
        let stale = "That check no longer applies to these words";
        let id = seen.id;
        let (words, validation, polished) = if let Some(n) = reply {
            let r = seen.replies.get(n).ok_or(stale)?;
            (&r.text, &r.validation, &r.polished)
        } else {
            (&seen.text, &seen.validation, &seen.polished)
        };
        let job = match step {
            CheckStep::Run(kind) => kind.into(),
            CheckStep::DismissValidation => Job::Validate,
            _ => Job::Polish,
        };
        if !self.checkable(id, reply, job) || self.checks.busy_on(id, reply, job) {
            return Err(stale.into());
        }
        let hit = match step {
            // An explicit check can be repeated after a document edit. Only
            // the bulk buttons skip words that already have a result.
            CheckStep::Run(_) => {
                self.start_check(id, reply, job);
                return Ok(());
            }
            CheckStep::DismissValidation if validation.as_ref().is_some_and(|v| v.on == *words) => {
                ThreadHit::DismissValidation(id, reply)
            }
            CheckStep::UsePolish if polished.as_ref().is_some_and(|p| p.on == *words) => {
                ThreadHit::UsePolish(id, reply)
            }
            CheckStep::KeepMine if polished.as_ref().is_some_and(|p| p.on == *words) => {
                ThreadHit::KeepMine(id, reply)
            }
            _ => return Err(stale.into()),
        };
        self.thread_hit(hit);
        Ok(())
    }

    /// Use the state window's list and ordering, independent of the frame pane's filters.
    pub(crate) fn state_check_all(
        &mut self,
        kind: cellix_wire::comments::CheckKind,
        ids: Vec<u32>,
    ) -> Result<(), String> {
        let job = Job::from(kind);
        let stale = "The listed comments changed. Check them again";
        if self.checks.bulk.is_some() || ids.is_empty() || ids.len() > self.threads.len() {
            return Err(stale.into());
        }
        let mut eligible: std::collections::HashSet<_> = self
            .threads
            .iter()
            .filter(|t| match job {
                Job::Validate => crate::threads::wants_validation(t),
                Job::Polish => crate::threads::wants_polish(t),
            })
            .map(|t| t.id)
            .collect();
        if ids
            .iter()
            .any(|id| !eligible.remove(id) || self.checks.busy(*id, job))
        {
            return Err(stale.into());
        }
        self.start_listed_bulk(BulkJob::Check(job), ids);
        Ok(())
    }

    pub(crate) fn state_stop_checks(&mut self, serial: u64) -> Result<(), String> {
        if !self
            .checks
            .bulk
            .as_ref()
            .is_some_and(|b| b.serial == serial && !b.stopped && matches!(b.job, BulkJob::Check(_)))
        {
            return Err("That check has finished".into());
        }
        self.stop_bulk();
        Ok(())
    }
}
