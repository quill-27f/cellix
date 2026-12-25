//! Reviewing a remote doc, on screen: the palette's Review Remote Doc… and `cellix review
//! <link>` have Claude Code read the doc through the MCP server picked for it (`crate::remote`),
//! in the background as Ask runs it; the doc opens as a page, its tab named by its title with a
//! cloud, and a strip under the tabs says where it's from, with Sync and Open in Browser.
//! Someone else's comments come in as threads under their names. The reviewer's own are drafts
//! until a press on that one card's Post to Doc: nothing else ever posts, not Sync, not Enter.

use std::collections::HashMap;

use super::*;
use crate::ask::{self, Cli, News};
use crate::remote::{self as doc, Meta};
use cellix_review::threads::{Remote, ReplyId, Sent};

/// Said of what can't be changed or deleted while it's on its way to the doc.
const BEING_POSTED: &str = "It's being posted: wait a moment";
/// Said of words the doc has, which a change here would only hide.
const POSTED_AS_IT_WAS: &str = "The doc has it as it was, so it can't be changed here. Send what \
                                you'd add as a new reply";

/// Why words can't be changed here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fixed {
    Posting,
    Posted,
}

/// Who reads and posts: Claude Code, whose `--allowedTools` limits a run to one MCP server.
/// Codex and Gemini CLI would each need their own way to allow one server's tools only.
const READER: Cli = Cli::Claude;
/// The strip's buttons, from its right end: the menu with End Review, then these.
pub(super) const SYNC: &str = "Sync";
pub(super) const OPEN_IN_BROWSER: &str = "Open in Browser";
const STRIP_MENU: &str = "\u{22ef}";

/// A read of a doc under way: its link and folder, the server it's read through, and whether
/// it's a Sync of one already here.
pub(super) struct Reading {
    pub link: String,
    pub slug: String,
    pub server: String,
    pub sync: bool,
    pub running: ask::Running,
    /// What it said last, should its result come without the answer.
    pub said: String,
}

/// A post under way: of a comment, or of one reply on it.
pub(super) struct Posting {
    pub thread: u32,
    /// The set of comments it's one of (`App::threads_set`).
    pub set: u64,
    /// The reply on it that's posted, by its own number; none for the comment itself.
    pub reply: Option<ReplyId>,
    pub running: ask::Running,
    pub said: String,
}

#[derive(Default)]
pub(super) struct Remotes {
    /// The docs this project has read, by their folder's name.
    pub docs: HashMap<String, Meta>,
    pub reading: Option<Reading>,
    pub posts: Vec<Posting>,
    /// A link waiting for the MCP server to be picked.
    pub waiting: Option<String>,
    /// Claude Code's config as a test names it (`HOME`, `CLAUDE_CONFIG_DIR`). A test without
    /// one reads none, so none reads the person's own.
    pub env: Option<HashMap<String, String>>,
    /// How long a run may take; a test makes it short.
    pub limit: Option<std::time::Duration>,
}

impl std::fmt::Debug for Remotes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Remotes({})", self.docs.len())
    }
}

impl crate::threads::Docs for Remotes {
    fn has_link(&self, file: &str) -> bool {
        let its = doc::slug_of(file).and_then(|slug| self.docs.get(slug));
        its.is_some_and(|its| !its.link.is_empty())
    }
}

impl App {
    /// Takes in the docs this project has read. A post under way when Cellix last closed, or in
    /// another one now, may or may not have reached its doc.
    pub(super) fn load_remote_docs(&mut self) {
        let root = self.workspace.root().to_path_buf();
        self.remote.docs = doc::load_all(&root).into_iter().collect();
        self.doubt_posts();
    }

    /// What's posting in the comments with no post of this Cellix's behind it: another may be
    /// at it still, or have closed, so it's neither failed nor left as posting for good.
    fn doubt_posts(&mut self) {
        let set = self.threads_set;
        let (posts, threads) = (&self.remote.posts, &mut self.threads);
        for thread in threads {
            let id = thread.id;
            let ours = |reply: Option<ReplyId>| {
                (posts.iter()).any(|p| p.set == set && p.thread == id && p.reply == reply)
            };
            let replies = (thread.replies.iter_mut()).map(|r| (Some(r.id), &mut r.remote));
            for (reply, remote) in replies.chain([(None, &mut thread.remote)]) {
                if let Some(remote) = remote.as_mut().filter(|r| r.state == Sent::Posting) {
                    remote.doubted = !ours(reply);
                }
            }
        }
    }

    /// This Cellix's posts under way go on with their comments in the set taken in, where that
    /// has the very same: by its number, time, place and words, and a reply by its own under the
    /// same comment of the doc's. Alike ones, in either set, can't be told apart. One it hasn't
    /// is only said as it ends (`end_post`). The rest that's posting there isn't ours.
    pub(super) fn follow_posts(&mut self, ours: &[cellix_review::Thread]) {
        let on = |t: &cellix_review::Thread| {
            let words = (t.quote.clone(), t.text.clone(), t.author.clone());
            (t.at, t.file.clone(), words)
        };
        let alike = |set: &[cellix_review::Thread], its: &cellix_review::Thread| {
            set.iter().filter(|t| on(t) == on(its)).count()
        };
        let set = self.threads_set;
        for post in self.remote.posts.iter_mut().filter(|p| p.set + 1 == set) {
            let Some(was) = ours.iter().find(|t| t.id == post.thread) else {
                continue;
            };
            let theirs = alike(&self.threads, was);
            let Some(now) = self.threads.iter_mut().find(|t| t.id == post.thread) else {
                continue;
            };
            if on(was) != on(now) || alike(ours, was) != 1 || theirs != 1 {
                continue;
            }
            let (reply, remote) = match post.reply {
                None => (None, now.remote.as_mut()),
                Some(id) => {
                    let Some(sent) = was.replies.iter().find(|r| r.id == id) else {
                        continue;
                    };
                    // It was sent under the doc's comment of this id.
                    let under = |t: &cellix_review::Thread| t.remote.as_ref().map(|r| r.id.clone());
                    let same = |r: &cellix_review::threads::Reply| {
                        (&r.author, &r.text, r.at) == (&sent.author, &sent.text, sent.at)
                    };
                    let one = was.replies.iter().filter(|r| same(r)).count() == 1
                        && now.replies.iter().filter(|r| same(r)).count() == 1;
                    if !one || under(was) != under(now) {
                        continue;
                    }
                    let Some(reply) = now.replies.iter_mut().find(|r| same(r)) else {
                        continue;
                    };
                    (Some(reply.id), reply.remote.as_mut())
                }
            };
            let Some(remote) = remote.filter(|r| !matches!(r.state, Sent::Posted { .. })) else {
                continue;
            };
            remote.state = Sent::Posting;
            (post.set, post.reply) = (set, reply);
        }
        self.doubt_posts();
    }

    /// What a remote doc is, where `path` is one.
    pub(super) fn remote_meta_of(&self, path: &Path) -> Option<&Meta> {
        let relative = self.relative(path);
        let slug = doc::slug_of(&relative)?;
        self.remote.docs.get(slug)
    }

    /// The remote doc in view, by its folder's name, and what it is.
    pub(super) fn remote_in_view(&self) -> Option<(String, &Meta)> {
        if self.task_shown() || self.review.is_some() || self.settings_page.is_some() {
            return None;
        }
        let path = self.editors.get(self.active())?.buffer.path()?;
        let relative = self.relative(path);
        let slug = doc::slug_of(&relative)?;
        let meta = self.remote.docs.get(slug)?;
        Some((slug.to_string(), meta))
    }

    /// Whether a tab of the strip is a remote doc's, which has a cloud for its icon.
    pub(super) fn tab_is_remote(&self, index: usize) -> bool {
        self.editors
            .get(index)
            .and_then(|e| e.buffer.path())
            .is_some_and(|path| self.remote_meta_of(path).is_some())
    }

    /// What reads the config Claude Code keeps its MCP servers in.
    fn remote_var(&self) -> impl Fn(&str) -> Option<String> + use<> {
        let env = self.remote.env.clone();
        move |name: &str| match &env {
            Some(env) => env.get(name).cloned(),
            None if cfg!(test) => None,
            None => std::env::var(name).ok(),
        }
    }

    fn remote_servers(&self) -> Vec<String> {
        doc::servers(&self.remote_var(), self.workspace.root())
    }

    fn remote_limit(&self) -> std::time::Duration {
        self.remote.limit.unwrap_or(doc::TIME_LIMIT)
    }

    /// Asks for a link to review, as the palette's Review Remote Doc… does.
    pub(super) fn ask_remote_link(&mut self) {
        self.ask("Link to the doc", PromptAction::ReviewRemote);
    }

    /// Reviews the doc at `link`: through the MCP server the setting names, or once one is
    /// picked; Claude Code reads it in the background, and it opens when it's read.
    pub(super) fn review_remote(&mut self, link: &str) {
        let link = link.trim().to_string();
        if link.is_empty() {
            self.say("Paste the doc's link to review it");
            return;
        }
        if self.remote.reading.is_some() {
            self.say("A doc is being read already. Wait for it, then try again");
            return;
        }
        // A doc already read is synced, not read afresh, so its drafts stay with it.
        let slug = doc::slug(&link);
        if self.remote.docs.contains_key(&slug) {
            self.open_remote(&slug);
            self.sync_remote_doc();
            return;
        }
        let servers = self.remote_servers();
        let named = self.settings.remote_docs_mcp.clone();
        match named.filter(|name| servers.contains(name)) {
            Some(server) => self.start_reading(&link, &server, false),
            None if servers.is_empty() => self.say(
                "Claude Code has no MCP servers set up here. Add your doc tool's (claude mcp \
                 add), then review again",
            ),
            None => {
                self.remote.waiting = Some(link);
                self.pick_remote_server((self.main_area().x + 2, 2));
            }
        }
    }

    /// Lists the MCP servers Claude Code knows, to pick the doc tool's.
    pub(super) fn pick_remote_server(&mut self, at: (u16, u16)) {
        let servers = self.remote_servers();
        if servers.is_empty() {
            self.say("Claude Code has no MCP servers set up here");
            return;
        }
        let picked = self.settings.remote_docs_mcp.clone();
        let mut items = vec![MenuItem::heading("Read remote docs through")];
        // The keys are on the one in use, else the first, so Enter has a row to take, as
        // a menu asked for from the keyboard has.
        let mut lit = 1;
        for server in servers {
            let mut item = MenuItem::new(server.clone(), MenuAction::RemoteServer(server.clone()));
            if picked.as_deref() == Some(server.as_str()) {
                item.detail = Some("in use".into());
                lit = items.len();
            }
            items.push(item);
        }
        self.show_menu(at, items);
        if let Overlay::Menu(menu) = &mut self.view.overlay {
            menu.selected = Some(lit);
        }
    }

    /// Keeps the server picked for every review on this machine, and reads the doc waiting.
    pub(super) fn picked_remote_server(&mut self, server: String) {
        if let Err(e) = crate::settings::Settings::store(
            "remote_docs_mcp",
            serde_json::Value::String(server.clone()),
        ) {
            self.say(format!("Couldn't keep the pick in settings: {e}"));
        }
        self.settings.remote_docs_mcp = Some(server.clone());
        if let Some(link) = self.remote.waiting.take() {
            self.start_reading(&link, &server, false);
        } else {
            self.say(format!("Remote docs are read through {server}"));
        }
    }

    /// The command line that reads and posts, found on the PATH Ask uses: Claude Code's,
    /// or a runner's own where the Default agent is one of the person's that works like
    /// Claude Code.
    fn remote_program(&self) -> Option<PathBuf> {
        let path = self.side_path();
        if let Some(set) = self.settings.ask_agent.as_deref()
            && let Some(agent) = self.settings.agents.iter().find(|a| a.name == set)
            && agent.like == "claude"
        {
            return ask::find(&agent.command, &path);
        }
        ask::find(READER.program(), &path)
    }

    fn start_remote_run(&self, args: Vec<String>, prompt: &str) -> Option<ask::Running> {
        let program = self.remote_program()?;
        let run = ask::Run {
            cli: READER,
            args,
            root: self.workspace.root(),
            prompt,
        };
        Some(ask::start_run(
            &program,
            run,
            &self.side_path(),
            self.remote_limit(),
        ))
    }

    fn start_reading(&mut self, link: &str, server: &str, sync: bool) {
        if self.remote_program().is_none() {
            self.say("Reviewing a remote doc needs Claude Code installed here");
            return;
        }
        let servers = self.remote_servers();
        let args = doc::tool_args(server, &servers);
        let prompt = doc::read_prompt(server, link);
        let Some(running) = self.start_remote_run(args, &prompt) else {
            return;
        };
        self.remote.reading = Some(Reading {
            link: link.to_string(),
            slug: doc::slug(link),
            server: server.to_string(),
            sync,
            running,
            said: String::new(),
        });
    }

    /// Reads the doc in view again: new comments and replies come in, changed ones are
    /// brought up to date and the doc's text replaced. Nothing is posted.
    pub(super) fn sync_remote_doc(&mut self) {
        if self.remote.reading.is_some() {
            return;
        }
        let Some((_, meta)) = self.remote_in_view() else {
            return;
        };
        let (link, server) = (meta.link.clone(), meta.server.clone());
        let servers = self.remote_servers();
        // The server it was read through, while Claude Code still has it.
        let server = if servers.contains(&server) {
            server
        } else {
            match self.settings.remote_docs_mcp.clone() {
                Some(named) if servers.contains(&named) => named,
                _ => {
                    self.say(format!("Claude Code no longer has the MCP server {server}"));
                    return;
                }
            }
        };
        self.start_reading(&link, &server, true);
    }

    /// Opens a remote doc that's been read, with its comments beside it.
    pub(super) fn open_remote(&mut self, slug: &str) {
        let path = self.workspace.root().join(doc::doc_file(slug));
        if let Err(e) = self.open(&path) {
            self.say(format!("Could not open the doc: {e}"));
            return;
        }
        self.dock.open = true;
        self.dock.show_comments();
        self.dock.focused = false;
    }

    /// What the status bar says Cellix is waiting on for remote docs, with its spinner.
    pub(super) fn remote_waiting(&self) -> Option<String> {
        if let Some(reading) = &self.remote.reading {
            let what = if reading.sync { "Syncing" } else { "Reading" };
            return Some(format!("{what} the doc with {}", READER.name()));
        }
        (!self.remote.posts.is_empty()).then(|| "Posting to the doc".to_string())
    }

    /// Keeps a draft whose post can't go out as it stands, saying why on its card.
    fn fail_post(&mut self, id: u32, reply: Option<usize>, why: String) {
        if let Some(thread) = self.threads.iter_mut().find(|thread| thread.id == id) {
            let target = match reply {
                None => thread.remote.as_mut(),
                Some(n) => thread
                    .replies
                    .get_mut(n)
                    .and_then(|reply| reply.remote.as_mut()),
            };
            if let Some(remote) = target {
                remote.state = Sent::Failed { why: why.clone() };
            }
        }
        self.threads_seen = None;
        self.save_threads();
        self.say(why);
    }

    /// Takes in what the reads and posts said since. True when anything changed.
    pub(super) fn poll_remote(&mut self) -> bool {
        let mut changed = false;
        if let Some(reading) = self.remote.reading.as_mut() {
            match drain(&reading.running, &mut reading.said, READER) {
                Some(Ok(answer)) => {
                    let reading = self.remote.reading.take();
                    if let Some(reading) = reading {
                        self.finish_reading(reading, &answer);
                    }
                    changed = true;
                }
                Some(Err(why)) => {
                    self.remote.reading = None;
                    self.say(format!("Couldn't read the doc: {why}"));
                    changed = true;
                }
                None => {}
            }
        }
        let mut ended = Vec::new();
        for (index, post) in self.remote.posts.iter_mut().enumerate() {
            if let Some(result) = drain(&post.running, &mut post.said, READER) {
                ended.push((index, post.thread, post.set, post.reply, result));
            }
        }
        for (index, thread, set, reply, result) in ended.into_iter().rev() {
            self.remote.posts.remove(index);
            self.end_post((thread, set), reply, result);
            changed = true;
        }
        changed
    }

    /// A read's answer, written as the doc and its comments, and the doc shown.
    fn finish_reading(&mut self, reading: Reading, answer: &str) {
        let read = match doc::answer_json(answer).and_then(|v| doc::fetched(&v, &reading.link)) {
            Ok(read) => read,
            Err(why) => {
                self.say(format!("Couldn't read the doc: {why}"));
                return;
            }
        };
        let root = self.workspace.root().to_path_buf();
        let file = doc::doc_file(&reading.slug);
        let next = self.next_thread_id();
        let added = doc::merge(&mut self.threads, &file, &read, next);
        // Whether the doc's own comments are resolved is as it says.
        let doc_said: Vec<u32> = self
            .threads
            .iter()
            .filter(|t| t.file == file)
            .filter(|t| {
                let id = t.remote.as_ref().map(|r| &r.id);
                id.is_some_and(|id| read.comments.iter().any(|c| c.id == *id))
            })
            .map(|t| t.id)
            .collect();
        self.comment_undo.settled(&doc_said);
        let others = self
            .threads
            .iter()
            .filter(|t| t.file == file && !t.author.is_empty())
            .count();
        let meta = Meta {
            title: read.title.clone(),
            link: read.link.clone(),
            version: read.version.clone(),
            server: reading.server.clone(),
            synced: cellix_review::threads::now(),
            others,
        };
        if let Err(e) = doc::write(&root, &reading.slug, &read, &meta) {
            self.say(format!("Couldn't keep the doc: {e}"));
            return;
        }
        self.remote.docs.insert(reading.slug.clone(), meta);
        self.threads_seen = None;
        self.save_threads();
        // A Sync puts the doc's new text in its tab; a first read opens it.
        let path = root.join(&file);
        if let Some(editor) = self
            .editors
            .iter_mut()
            .find(|e| e.buffer.path() == Some(path.as_path()))
        {
            let _ = editor.reload();
            editor.label = Some(read.title.clone());
        }
        if reading.sync {
            let news = match added {
                0 => "Synced: no new comments".to_string(),
                1 => "Synced: 1 new comment".to_string(),
                n => format!("Synced: {n} new comments"),
            };
            self.say_done(news);
        } else {
            self.open_remote(&reading.slug);
            self.say(format!("Read {} with {}", read.title, READER.name()));
        }
    }

    /// Posts one comment, or one reply, of the reviewer's to the doc: only ever from a press
    /// on its own Post button. One already posting, or posted, isn't posted again.
    pub(super) fn post_remote(&mut self, id: u32, reply: Option<usize>) {
        let Some(thread) = self.threads.iter().find(|t| t.id == id).cloned() else {
            return;
        };
        let Some(slug) = doc::slug_of(&thread.file).map(str::to_string) else {
            return;
        };
        let Some(meta) = self.remote.docs.get(&slug).cloned() else {
            return;
        };
        let (fixed, prompt) = match reply {
            None => {
                let Some(remote) = thread.remote.as_ref().filter(|_| thread.author.is_empty())
                else {
                    return;
                };
                // Which copy of the words, where the document writes them more than once,
                // and the version it was read at: the agent can anchor the comment on the
                // copy meant, and say so rather than add when the doc moved under it.
                let path = self.workspace.root().join(doc::doc_file(&slug));
                let text = self
                    .editors
                    .iter()
                    .find(|editor| editor.buffer.path() == Some(path.as_path()))
                    .map(|editor| editor.buffer.text())
                    .or_else(|| std::fs::read_to_string(&path).ok())
                    .unwrap_or_default();
                // The copy made with the comment, checked against the document as it reads
                // now. Words gone, or words whose copy is unknown where the document writes
                // them more than once, keep the draft here and say why: never copy one.
                let total = doc::copies(&text, &thread.quote);
                let copy = if total == 0 {
                    self.fail_post(
                        id,
                        None,
                        "The words this comment is on are no longer in the document. Sync, then \
                         make the comment on the passage again."
                            .to_string(),
                    );
                    return;
                } else if let Some(basis) = &thread.basis
                    && basis.version != meta.version
                {
                    // The document moved since the comment was made: the passage is found
                    // again by the words around it. An ordinal alone would point at another
                    // copy when a like passage is inserted above, so it is never used here.
                    match doc::reattach(&text, &thread.quote, &basis.before, &basis.after) {
                        Some(copy) => copy,
                        None => {
                            self.fail_post(
                                id,
                                None,
                                "The document changed, and this comment's words can't be told \
                                 apart from another copy. Make the comment on the passage \
                                 again."
                                    .to_string(),
                            );
                            return;
                        }
                    }
                } else if thread.copy.0 >= 1 && thread.copy.0 <= total && thread.copy.1 == total {
                    (thread.copy.0, total)
                } else if thread.copy == (0, 0) && total == 1 {
                    (1, 1)
                } else {
                    self.fail_post(
                        id,
                        None,
                        format!(
                            "The words this comment is on appear {total} times in the \
                             document, and which copy it means isn't known. Make the comment \
                             on the passage again."
                        ),
                    );
                    return;
                };
                let prompt = doc::post_prompt(
                    &meta.server,
                    &meta.link,
                    &thread.quote,
                    &thread.text,
                    copy,
                    &meta.version,
                );
                (remote.fixed(), prompt)
            }
            Some(n) => {
                let Some((answer, remote)) = thread
                    .replies
                    .get(n)
                    .filter(|r| r.author == YOU)
                    .and_then(|r| Some((r, r.remote.as_ref()?)))
                else {
                    return;
                };
                // A reply goes under the doc's own comment, by its id there.
                let Some(on) = thread
                    .remote
                    .as_ref()
                    .map(|r| r.id.clone())
                    .filter(|id| !id.is_empty())
                else {
                    self.say("Post the comment first: a reply goes under it in the doc");
                    return;
                };
                let prompt = doc::reply_prompt(&meta.server, &meta.link, &on, &answer.text);
                (remote.fixed(), prompt)
            }
        };
        if fixed {
            return;
        }
        if self.remote_program().is_none() {
            self.say("Posting to a remote doc needs Claude Code installed here");
            return;
        }
        let servers = self.remote_servers();
        let args = doc::tool_args(&meta.server, &servers);
        let Some(running) = self.start_remote_run(args, &prompt) else {
            return;
        };
        self.set_remote_state(id, reply, Sent::Posting);
        self.remote.posts.push(Posting {
            thread: id,
            set: self.threads_set,
            reply: reply.and_then(|n| thread.replies.get(n)).map(|r| r.id),
            running,
            said: String::new(),
        });
    }

    fn set_remote_state(&mut self, id: u32, reply: Option<usize>, state: Sent) {
        let Some(thread) = self.threads.iter_mut().find(|t| t.id == id) else {
            return;
        };
        let remote = match reply {
            None => thread.remote.as_mut(),
            Some(n) => thread.replies.get_mut(n).and_then(|r| r.remote.as_mut()),
        };
        if let Some(remote) = remote {
            remote.state = state;
            remote.doubted = false;
        }
        self.threads_seen = None;
        self.save_threads();
    }

    /// Where a comment, or the reply of this number on it, stands with its doc.
    fn remote_of(&mut self, id: u32, reply: Option<ReplyId>) -> Option<&mut Remote> {
        let thread = self.threads.iter_mut().find(|t| t.id == id)?;
        match reply {
            None => thread.remote.as_mut(),
            Some(id) => (thread.replies.iter_mut().find(|r| r.id == id))?
                .remote
                .as_mut(),
        }
    }

    /// Whether deleting this comment, or this reply on it, would take away what's being posted
    /// right now, whose end then has nowhere to go: refused, saying so.
    pub(super) fn keeps_posting(&mut self, id: u32, reply: Option<usize>) -> bool {
        let posting = |remote: &Option<Remote>| remote.as_ref().is_some_and(Remote::posting);
        let kept = self
            .threads
            .iter()
            .find(|t| t.id == id)
            .is_some_and(|t| match reply {
                None => posting(&t.remote) || t.replies.iter().any(|r| posting(&r.remote)),
                Some(n) => t.replies.get(n).is_some_and(|r| posting(&r.remote)),
            });
        if kept {
            self.say(BEING_POSTED);
        }
        kept
    }

    /// Whether this comment's own words, or this reply's, are the doc's or on their way there:
    /// changed, they'd be marked as posted though the doc has the ones before. Refused, saying
    /// so.
    pub(super) fn words_fixed(&mut self, id: u32, reply: Option<usize>) -> Option<Fixed> {
        let thread = self.threads.iter().find(|t| t.id == id)?;
        let remote = match reply {
            None => thread.remote.as_ref(),
            Some(n) => thread.replies.get(n)?.remote.as_ref(),
        }?;
        let (fixed, why) = match remote.state {
            // Not known to be there, so it's still a draft's.
            Sent::Posting if remote.doubted => return None,
            Sent::Posting => (Fixed::Posting, BEING_POSTED),
            Sent::Posted { .. } => (Fixed::Posted, POSTED_AS_IT_WAS),
            _ => return None,
        };
        self.say(why);
        Some(fixed)
    }

    /// A draft that changes words the doc has or is getting isn't saved, and stays in its box.
    /// Where the doc has them, it's a new reply from then on, for Enter to send. Gives the draft
    /// back where it can be saved.
    pub(super) fn draft_unless_fixed(&mut self, mut draft: Draft) -> Option<Draft> {
        let (Some(id), true) = (draft.thread, draft.editing) else {
            return Some(draft);
        };
        match self.words_fixed(id, draft.reply) {
            None => return Some(draft),
            Some(Fixed::Posting) => {}
            Some(Fixed::Posted) => {
                draft.editing = false;
                draft.reply = None;
                draft.kind.clear();
            }
        }
        self.dock.draft = Some(draft);
        None
    }

    /// `finish_post`, for a comment of the set it was posted from alone: once the comments were
    /// taken in from elsewhere, its number may be another's, so it's only said.
    pub(super) fn end_post(
        &mut self,
        (id, set): (u32, u64),
        reply: Option<ReplyId>,
        result: Result<String, String>,
    ) {
        if set == self.threads_set {
            return self.finish_post(id, reply, result);
        }
        let what = if reply.is_some() { "reply" } else { "comment" };
        match result.and_then(|answer| doc::posted_id(&answer)) {
            Ok(_) => self.say(format!(
                "Posted your {what} to the doc. The comments here were changed elsewhere \
                 meanwhile: Sync shows it"
            )),
            Err(why) => self.say(format!(
                "Couldn't post your {what}: {}",
                doc::failure_words(&why)
            )),
        }
    }

    /// A post's end: the doc's id kept and the card saying Posted, or the draft kept as it
    /// was, saying why it didn't go.
    pub(super) fn finish_post(
        &mut self,
        id: u32,
        reply: Option<ReplyId>,
        result: Result<String, String>,
    ) {
        match result.and_then(|answer| doc::posted_id(&answer)) {
            Ok(posted) => {
                let now = cellix_review::threads::now();
                if let Some(remote) = self.remote_of(id, reply) {
                    *remote = Remote::posted(posted, now);
                }
                // Polish's words were for a draft, which a posted comment isn't.
                let thread = self.threads.iter().find(|t| t.id == id);
                let at = reply.map(|reply| {
                    let replies = thread.map_or(&[][..], |t| &t.replies);
                    replies.iter().position(|r| r.id == reply)
                });
                match at {
                    None => self.drop_polish(id, None),
                    Some(Some(n)) => self.drop_polish(id, Some(n)),
                    Some(None) => {}
                }
                self.threads_seen = None;
                self.save_threads();
                let what = if reply.is_some() { "reply" } else { "comment" };
                self.say_done(format!("Posted your {what} to the doc"));
            }
            Err(why) => {
                let why = doc::failure_words(&why);
                if let Some(remote) = self.remote_of(id, reply) {
                    remote.state = Sent::Failed { why };
                }
                self.threads_seen = None;
                self.save_threads();
                self.say("Couldn't post it. The card says why");
            }
        }
    }

    /// Puts a comment's words, or a reply's, on the clipboard, to paste into the doc.
    pub(super) fn copy_remote(&mut self, id: u32, reply: Option<usize>) {
        let Some(thread) = self.threads.iter().find(|t| t.id == id) else {
            return;
        };
        let text = match reply {
            None => thread.text.clone(),
            Some(n) => match thread.replies.get(n) {
                Some(reply) => reply.text.clone(),
                None => return,
            },
        };
        // From a remote doc, to paste in it; from a page here, wherever it goes.
        let said = if thread.remote.is_some() {
            "Copied. Paste it in the doc"
        } else {
            "Copied"
        };
        self.copy_text(text, said);
    }

    /// Opens the doc a comment is on in the system's browser, where the doc tool's sign-in is.
    pub(super) fn open_remote_in_browser(&mut self, slug: Option<&str>) {
        let slug = match slug {
            Some(slug) => slug.to_string(),
            None => match self.remote_in_view() {
                Some((slug, _)) => slug,
                None => return,
            },
        };
        let Some(link) = self.remote.docs.get(&slug).map(|m| m.link.clone()) else {
            return;
        };
        let opener = self.system_browser.clone();
        if opener.is_empty() {
            self.copy_text(link, "No browser here: the link is copied");
            return;
        }
        let (done, result) = crate::wake::channel();
        let page = link.clone();
        std::thread::spawn(move || {
            let _ = done.send(ran_well(&opener, &page));
        });
        self.browser_result = Some((link, result));
    }

    /// The doc a comment is on, opened in the browser from its card.
    pub(super) fn open_comment_in_doc(&mut self, id: u32) {
        let slug = self
            .threads
            .iter()
            .find(|t| t.id == id)
            .and_then(|t| doc::slug_of(&t.file).map(str::to_string));
        if let Some(slug) = slug {
            self.open_remote_in_browser(Some(&slug));
        }
    }

    /// The strip's buttons, each its words, its cells and the column it starts at, from the
    /// left: Sync, Open in Browser and the menu, the last a column short of the sheet's end.
    pub(super) fn remote_strip_buttons(&self) -> Vec<(&'static str, String, u16)> {
        let main = self.main_area();
        let mut end = main.right().saturating_sub(1);
        let mut placed = Vec::new();
        for label in [STRIP_MENU, OPEN_IN_BROWSER, SYNC] {
            let cells = measures::button_cells(label, &*self.view.measure);
            let x = end.saturating_sub(cells.chars().count() as u16);
            placed.push((label, cells, x));
            end = x.saturating_sub(BUTTON_GAP);
        }
        placed.reverse();
        placed
    }

    /// The strip under the tabs of a remote doc: where it's from and who read it, its
    /// version, when it was synced and how many comments are others', then its buttons.
    pub(super) fn draw_remote_strip(&self, grid: &mut Grid) -> bool {
        let Some((_, meta)) = self.remote_in_view().filter(|_| self.chrome_rows() == 2) else {
            return false;
        };
        let main = self.main_area();
        let theme = &self.view.theme;
        let style = theme.breadcrumb;
        let y = 1;
        grid.fill(Rect::new(main.x, y, main.w, 1), style);
        let buttons = self.remote_strip_buttons();
        let end = buttons
            .first()
            .map_or(main.right(), |(_, _, x)| x.saturating_sub(2));
        // The cloud's left edge under the tab's.
        let mut x = main.x as f32 + 1.05;
        if !self.view.measure.in_cells() {
            let size = 0.62;
            let across = size * 2.0;
            grid.paint.push(cellix_render::Paint::Icon {
                bounds: Bounds::cells(x, f32::from(y) + (1.0 - size) / 2.0, across, size),
                icon: Icon::Cloud,
                color: theme.status.fg,
            });
            x += across + 0.6;
        } else {
            x += 0.45;
        }
        let from = format!("From {}, read by {}", meta.server, READER.name());
        let strong = Style {
            fg: theme.text.fg,
            ..style
        };
        let after = grid.label_at(x, x.floor() as u16, y, &from, strong, end, 90);
        let ago = crate::threads::age(meta.synced, cellix_review::threads::now());
        let version = (!meta.version.is_empty()).then(|| format!("version {}", meta.version));
        let synced = ago.map(|ago| {
            if ago == "now" {
                "synced just now".to_string()
            } else {
                format!("synced {ago} ago")
            }
        });
        let others = Some(match meta.others {
            1 => "1 comment from others".to_string(),
            n => format!("{n} comments from others"),
        });
        let quiet = Style {
            fg: theme.status.fg,
            ..style
        };
        let font = cellix_render::Font {
            size: 90,
            ..cellix_render::Font::default()
        };
        // Two columns after the words as they're painted, which are narrower than their
        // cells: placed by the cells, the rest had no room beside Sync.
        let at = x + self.view.measure.width(&from, font) + 2.0;
        let cell = (after + 2).min(end);
        // As many of them as fit whole: the version goes first, then the count of others'
        // comments, which the Comments pane says too; when it was synced, beside Sync, stays.
        // Cut, "version 12" read "vers".
        let room = f32::from(end) - at;
        let mut parts = [version, synced, others];
        let joined = |parts: &[Option<String>; 3]| {
            parts
                .iter()
                .flatten()
                .cloned()
                .collect::<Vec<_>>()
                .join(" \u{b7} ")
        };
        for drop in [0, 2, 1] {
            if self.view.measure.width(&joined(&parts), font) <= room {
                break;
            }
            parts[drop] = None;
        }
        grid.label_at(at, cell, y, &joined(&parts), quiet, end, 90);
        // Its buttons quiet words, as a card's are, washed only under the pointer; the menu
        // its mark, as the toolbar's are.
        for (label, cells, x) in buttons {
            let width = cells.chars().count() as u16;
            let behind = grid.cell(x, y).style.bg;
            let on_it = self
                .view
                .hover
                .is_some_and(|h| h.1 == y && h.0 >= x && h.0 < x + width);
            let fill = if on_it {
                theme.secondary(behind, false)
            } else {
                behind
            };
            let words = Style {
                fg: theme.text.fg,
                bg: fill,
                ..style
            };
            let busy = label == SYNC && self.remote.reading.as_ref().is_some_and(|r| r.sync);
            let label = if busy { "Syncing" } else { label };
            if label == STRIP_MENU && !self.view.measure.in_cells() {
                grid.button(x, y, &cells, "", fill, words);
                let spot = Rect::new(x, y, width, 1);
                crate::toolbar::draw_icon(grid, (Icon::More, 0.6), spot, theme.text.fg, words);
            } else {
                grid.button(x, y, &cells, label, fill, words);
            }
        }
        // A line under it, as under the tabs, where rows have room for one.
        if !self.view.measure.in_cells() {
            let line = Bounds::cells(
                f32::from(main.x),
                f32::from(y) + 1.0,
                f32::from(main.w),
                0.0,
            );
            grid.hairline(line, theme.border);
        }
        true
    }

    /// A press on the strip: Sync, Open in Browser, or its menu.
    pub(super) fn click_remote_strip(&mut self, x: u16) -> bool {
        let Some((slug, _)) = self.remote_in_view() else {
            return false;
        };
        let pressed = self
            .remote_strip_buttons()
            .into_iter()
            .find(|(_, cells, at)| x >= *at && x < at + cells.chars().count() as u16);
        match pressed.map(|(label, _, at)| (label, at)) {
            Some((SYNC, _)) => self.sync_remote_doc(),
            Some((OPEN_IN_BROWSER, _)) => self.open_remote_in_browser(Some(&slug)),
            Some((_, at)) => {
                let items = vec![
                    MenuItem::new("Read Through Another Server…", MenuAction::PickRemoteServer),
                    MenuItem::new("End Review", MenuAction::EndReview(slug)),
                ];
                self.show_menu((at, 2), items);
            }
            None => return false,
        }
        true
    }

    /// Asks before End Review takes the doc and its comments off this machine.
    pub(super) fn ask_end_review(&mut self, slug: String) {
        let title = self
            .remote
            .docs
            .get(&slug)
            .map_or_else(|| "this doc".to_string(), |m| m.title.clone());
        let file = doc::doc_file(&slug);
        let drafts = self
            .threads
            .iter()
            .filter(|t| t.file == file && t.unposted())
            .count();
        let drafts = match drafts {
            0 => String::new(),
            1 => " Your 1 draft that isn't posted goes too.".to_string(),
            n => format!(" Your {n} drafts that aren't posted go too."),
        };
        self.put_question(Confirm {
            title: "End this review?".to_string(),
            detail: format!(
                "{title} and its comments are removed from this machine. The doc itself \
                 stays as it is.{drafts}"
            ),
            buttons: vec![
                ("End Review", Choice::EndReview(slug)),
                ("Cancel", Choice::Cancel),
            ],
            selected: 1,
        });
    }

    /// Takes a remote doc off this machine: its folder, its tab and its comments.
    pub(super) fn end_review(&mut self, slug: &str) {
        let root = self.workspace.root().to_path_buf();
        let file = doc::doc_file(slug);
        let path = root.join(&file);
        if let Some(index) = self
            .editors
            .iter()
            .position(|e| e.buffer.path() == Some(path.as_path()))
        {
            self.set_active(index);
            self.close_tab();
        }
        let ids: Vec<u32> = self
            .threads
            .iter()
            .filter(|t| t.file == file)
            .map(|t| t.id)
            .collect();
        self.threads.retain(|t| t.file != file);
        self.comment_undo.forget(&file);
        for id in ids {
            self.remote.posts.retain(|p| p.thread != id);
            self.forget_checks(id);
        }
        self.threads_seen = None;
        self.save_threads();
        self.remote.docs.remove(slug);
        let _ = std::fs::remove_dir_all(doc::folder(&root, slug));
        self.say("Review ended: the doc and its comments are gone from this machine");
    }
}

/// What a run said since, up to its end: its answer, or why there's none. None while it's
/// still going.
pub(super) fn drain(
    running: &ask::Running,
    said: &mut String,
    cli: Cli,
) -> Option<Result<String, String>> {
    for news in running.news.try_iter() {
        match news {
            News::Fresh => said.clear(),
            News::Text(words) => said.push_str(&words),
            News::Said(words) => *said = words,
            News::Done(words) => {
                let answer = if words.trim().is_empty() {
                    said.clone()
                } else {
                    words
                };
                return Some(Ok(answer));
            }
            News::Failed(failure) => return Some(Err(failure.words(cli))),
            News::Session(_) | News::Doing(_) => {}
        }
    }
    None
}
