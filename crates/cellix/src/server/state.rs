//! The server's end of the state route (#115, wire 1.13): for a client that draws its own
//! grid, what it watches, what it was sent and which batches it has applied. The server
//! sends it the workspace's data in batches and takes its actions, and never draws a grid
//! for it.

use std::collections::{BTreeMap, HashMap, VecDeque};

use std::rc::Rc;
use std::time::Instant;

use cellix_core::Buffer;
use cellix_core::pattern::{Options, char_ranges};
use cellix_wire::state::{
    Act, Action, COMPASS, Change, Chunk, Delta, Edited, EditedLines, Head, Lines, Match, Object,
    ObjectId, Outcome, ProblemMark, Refused, Reply, Run, SETTINGS, SETUP, SHELL, Shell, Snapshot,
    Start, Suggestion, SuggestionKind, Token, VERSION, Watch, Words, break_ends,
};

use super::state_comments::CommentsLink;
use super::state_compass::CompassLink;
use super::state_notebook;
use super::state_paper;
use super::state_program::ProgramLink;
use super::state_review::ReviewLink;
use super::state_settings::SettingsLink;
use super::state_tree::{Asking, Folders, TreeLink};
use crate::App;
use crate::app::Over;
use crate::app::state_surfaces::Stood;

/// The first minor whose clients read folders and questions.
pub(super) const TREE_MINOR: u16 = 16;
/// The first minor whose clients read programs.
pub(super) const PROGRAM_MINOR: u16 = 30;
/// The first minor whose clients read the colours of code.
pub(super) const COLOUR_MINOR: u16 = 31;
/// The first minor whose clients read Compass.
pub(super) const COMPASS_MINOR: u16 = 32;
/// The first minor whose clients open what a program's output names, and are told which
/// document it was.
pub(super) const OPEN_FROM_MINOR: u16 = 33;
/// The first minor whose clients find in a document on the server.
pub(super) const SEARCH_MINOR: u16 = 33;
/// The first minor whose window asks what completes a word.
pub(super) const SUGGEST_MINOR: u16 = 33;
/// The first minor whose clients draw the Settings page.
pub(super) const SETTINGS_MINOR: u16 = 37;
/// The first minor whose window opens a project's file from Compass, and is told which.
pub(super) const COMPASS_OPEN_MINOR: u16 = cellix_wire::compass::OPEN_SINCE;
/// The first minor whose window replaces what Find found.
pub(super) const REPLACE_MINOR: u16 = 39;

/// What the server keeps for every state client together: who made which edits, the tree's
/// folders and the workspace's question.
#[derive(Debug, Default)]
pub(super) struct Shared {
    pub machine: super::state_machine::Monitor,
    pub origins: Origins,
    pub folders: Folders,
    pub asking: Asking,
}

/// Batches a state client may have unapplied, as frames.
pub(super) const IN_FLIGHT: u64 = 3;
/// The most text one chunk carries; a longer range is sent in parts as asked.
const CHUNK_MOST: usize = 256 * 1024;
/// The most text of lines one batch carries, well within a frame (`cellix_wire::MAX_FRAME`):
/// what a watch asks for past it goes in the batches after, as the client applies them.
pub(super) const BATCH_TEXT_MOST: usize = if cfg!(test) { 512 * 1024 } else { 8 << 20 };
/// Who made the latest edits, to tell a client's own from others'.
const ORIGINS_KEPT: usize = 4096;
/// What a press on Review says in a window that last showed another page, or none.
const REVIEW_BEHIND: &str = "Review isn't in front in this window: nothing done";

/// Whether a client's `Hello` opts into state and this server allows it: `CELLIX_STATE=off`
/// keeps every client on frames, the switch back.
pub(super) fn offered(hello: &cellix_wire::Hello) -> bool {
    hello.minor >= 13
        && hello.caps.state >= VERSION
        && std::env::var("CELLIX_STATE").as_deref() != Ok("off")
}

/// What one client watches of a document.
#[derive(Debug)]
struct Watched {
    /// After an overlapping Vim edit, further typing may have been composed on
    /// its prediction. Resume only once the window has seen the conflicting text.
    vim_conflict: u64,
    generation: u32,
    interest: Vec<Lines>,
    need: Vec<Lines>,
    /// The revision the client holds, or none until its head is sent.
    revision: Option<u64>,
    /// Lines in the document at that revision.
    lines: u32,
    /// The colours it holds (1.31): the revision they're of, and a hash of each line's runs,
    /// moved with the lines across a splice as its replica moves them.
    coloured: Option<(u64, BTreeMap<u32, u64>)>,
    diagnostics: Option<(u64, Vec<ProblemMark>)>,
    /// What it holds of their words, and the revision they're of (1.107).
    problem_words: Option<(u64, Vec<(u32, String)>)>,
    /// The changed lines it holds, and the revision they're of (1.107).
    edited: Option<(u64, Vec<EditedLines>)>,
    /// Where it holds that its code folds, and whether an edit has since moved those lines
    /// there, which it only guesses at (1.107).
    folds: (Rc<[cellix_wire::state::Fold]>, bool),
    hints: language::Hinted,
    /// What the client looks for in it (1.33).
    search: Option<Searching>,
    /// What it holds of a notebook's cells (1.107).
    cells: Option<state_notebook::Told>,
    /// What it holds of a paper's project (1.107).
    paper: Option<state_paper::Told>,
    /// What it holds of the spell check (1.107): the revision, and how many it was told.
    spelling: Option<(u64, usize)>,
}

impl Watched {
    fn marks(&self, found: &[cellix_lang::lsp::Diagnostic]) -> Vec<ProblemMark> {
        let mut marks: Vec<_> = found
            .iter()
            .filter_map(|item| {
                let line = u32::try_from(item.line).ok()?;
                if line >= self.lines || !self.interest.iter().any(|r| r.contains(line)) {
                    return None;
                }
                Some(ProblemMark {
                    line,
                    column: u32::try_from(item.column).unwrap_or(u32::MAX),
                    severity: u8::try_from(item.severity).unwrap_or(u8::MAX),
                })
            })
            .collect();
        marks.sort_unstable();
        // Keep only the highest severity at each location.
        marks.dedup_by_key(|m| (m.line, m.column));
        marks
    }

    /// What the first problem reported on each watched line says, as the status row shows it.
    fn problem_words(&self, found: &[cellix_lang::lsp::Diagnostic]) -> Vec<(u32, String)> {
        let mut words = BTreeMap::new();
        for item in found {
            let Ok(line) = u32::try_from(item.line) else {
                continue;
            };
            if line < self.lines && self.interest.iter().any(|r| r.contains(line)) {
                (words.entry(line)).or_insert_with(|| item.message.chars().take(1024).collect());
            }
        }
        words.into_iter().collect()
    }
}

/// A client's Find in a document: the words, its switches, and the revision it was last told
/// the matches of, none until they're sent.
#[derive(Debug)]
struct Searching {
    query: String,
    options: Options,
    told: Option<u64>,
}

#[path = "state_carets.rs"]
mod carets;
#[path = "state_language.rs"]
mod language;
#[path = "state_maps.rs"]
mod maps;
#[path = "state_project.rs"]
mod project;
#[path = "state_timeline.rs"]
mod timeline;

/// The state route of one client.
#[derive(Debug)]
pub(super) struct Link {
    pub epoch: u64,
    /// This connection, for the origins of its edits.
    pub key: u64,
    seq: u64,
    bitmap_minor: u16,
    acked: u64,
    /// The last `Act` taken in, and the last told.
    through: u64,
    told_through: u64,
    shell: Option<Shell>,
    shell_revision: u64,
    watched: HashMap<ObjectId, Watched>,
    replies: Vec<Reply>,
    /// How many of `replies` and of `programs.pending` were counted, and their bytes.
    counted: (usize, usize, usize),
    /// A snapshot was asked for.
    resync: bool,
    /// The tree's folders and the questions this client was told of (1.16).
    pub tree: TreeLink,
    /// The programs it watches (1.30).
    pub programs: ProgramLink,
    /// What it was sent of Compass (1.32).
    pub compass: CompassLink,
    /// A window that reads page sizes, text layers and picture references.
    preview: Option<Box<super::state_preview::Link>>,
    /// The Settings page open in this window (1.37).
    pub settings: SettingsLink,
    pub comments: CommentsLink,
    pub ask: Box<crate::app::StateAsk>,
    setup: super::state_setup::SetupLink,
    /// What the Task page last sent was made of.
    task: Option<crate::app::state_task::Made>,
    /// The diff page of the file its view's Review shows (#134).
    pub review: ReviewLink,
    /// The pages the window shows over its files.
    shows: Shows,
    /// Its client reads its view's key bindings in the shell (1.38).
    pub bindings: bool,
    vim: bool,
    /// Its client reads the workspace's problems in the shell (1.42).
    pub problems: bool,
    diagnostics: bool,
    /// Its client marks changed lines and colours brackets (1.107).
    margin: bool,
    /// Its client lays out a notebook's page with what the cells printed, and a paper's with
    /// what its project says (1.107).
    notebooks: bool,
    step_problem: bool,
    multiple: Option<carets::Multiple>,
    project: Option<project::Search>,
    pub machine: Option<Box<super::state_machine::Subscription>>,
    source: Option<Box<crate::app::source_state::Subscription>>,
    outline: Option<Box<crate::app::outline::Subscription>>,
    quick: Option<crate::app::quick::Picker>,
    folders: crate::folders::Finder,
    definitions: bool,
    add_comments: bool,
    agent_form: bool,
    typing: bool,
    last_typed: Option<Keystroke>,
    facts: bool,
    wrap: bool,
    /// The word count subscription belongs to this connection alone.
    words: Option<(ObjectId, Words)>,
    words_due: bool,
    recent: Option<crate::recent::Picker>,
    todos: Option<Box<crate::todos::Subscription>>,
    todo_badge: Option<crate::todos::Badge>,
    todo_forms: bool,
    todo_links: bool,
    todo_give: bool,
    worktrees: bool,
    worktree: Option<(u64, crate::app::WorktreeOffer)>,
    // Send it with this link's answer. The active window can change before relay.
    opened_workspace: Option<cellix_wire::WorkspaceAsk>,
    /// Every turn of a chat, being read or searched for this window.
    pub turns: crate::app::turns::Turns,
    /// The maps beside the code it shows.
    pub maps: maps::Maps,
    /// The file whose history stands under its Explorer.
    pub follows: timeline::Follows,
    /// The offers to install something, as last sent.
    pub offers: Vec<cellix_wire::offer::Offer>,
    /// Agent Context while the window shows it, and whether what it holds was sent.
    context: Option<(crate::context::ContextPanel, bool)>,
    /// What the window was last told its Explorer's menu offers.
    explorer_facts: cellix_wire::explorer::Facts,
    /// What the window was told of the others with the workspace open.
    elsewhere: Vec<String>,
    /// And of the browser.
    browsing: Option<cellix_wire::state::Browsing>,
    review_with: bool,
    reviewers: Option<ReviewOffer>,
    /// The last change an agent proposed that this window opened Review for.
    change_shown: Option<u64>,
    /// The window has had what was said before it came.
    greeted: bool,
    /// Review was opened for that change, not by the person.
    for_change: bool,
    tasks: Option<Box<crate::app::tasks::Picker>>,
    start_menu: bool,
    /// It lists, saves and opens the person's layouts (1.107).
    layouts: bool,
    starters: Option<crate::app::start::Offer>,
    remote_docs: bool,
    reading: Option<crate::app::RemoteRead>,
    definition_owed: Option<DefinitionOwed>,
    language: language::Language,
    /// What the rows of the last Git list it asked for do, by the act that asked.
    git_offer: Option<(u64, crate::app::gitops::GitOffer)>,
    plans: bool,
    remote_plan: Option<RemotePlan>,
    ports: bool,
    /// It shows the Agents tab (1.107), and the menu it was last sent for it.
    agents: bool,
    offered: Option<(u64, Vec<crate::menu::Item>)>,
    /// Its client sends, with a Settings press on a row named by place, the revision of the
    /// list it painted (1.43): one from before can't, and its such presses are refused.
    pub rows_checked: bool,
    /// Its client reads which document and lines a refusal is about (1.30).
    pub refusals_named: bool,
    /// Its client reads the colours of code (1.31).
    pub colours: bool,
    /// Its client opens what a program's output names, and reads which document (1.33).
    pub opens_from: bool,
    /// The window shows what an agent opens (1.107), and how many it was told of.
    brings: bool,
    brought: u64,
    /// The last build it was told of (`App::state_built`).
    built: u64,
    /// Its client finds in a document here (1.33).
    pub searches: bool,
    /// Its client asks what completes a word (1.33).
    pub suggests: bool,
    /// Its client opens a project's file from Compass, and reads which document (1.38).
    pub compass_opens: bool,
    /// Its client replaces what Find found (1.39).
    pub replaces: bool,
    /// Its last such ask that the language server hasn't answered yet.
    symbols_owed: Option<SymbolsOwed>,
}

/// Both the menu and the tab opened by an answer belong to one connection.
/// Dropping the connection drops the right to select a row or take focus.
#[derive(Debug, Default)]
struct RemotePlan {
    offered: Option<PlanOffer>,
    opened: Option<std::sync::mpsc::Receiver<ObjectId>>,
}

#[derive(Debug)]
struct PlanOffer {
    serial: u64,
    seen: Box<cellix_wire::state::Plan>,
    machines: Vec<crate::handoff::Machine>,
}

/// What a batch says of the pages: each open or gone, or nothing of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Pages {
    settings: Option<bool>,
    setup: Option<bool>,
    /// Review's page, by its identity: a window that closed one stays closed to it.
    review: Option<Option<ObjectId>>,
}

/// The pages a state window shows over its files. Each changes only as the window applies
/// the batch that carried it, or as the window says it opened or closed the page itself.
/// How many batches may be on their way (`Link::acked`) is another matter, and never read here.
#[derive(Debug, Default)]
struct Shows {
    settings: bool,
    setup: bool,
    compass: bool,
    review: bool,
    /// What each batch not applied yet carries. One lost is taken in with the snapshot sent
    /// in its place, so nothing here goes but by being applied.
    on_the_way: VecDeque<(u64, Pages)>,
    /// Compass, as Desktop's window was last told in a summary: it opens or closes the page
    /// by one that says something new.
    told: Option<bool>,
    /// The window closed the page itself since a summary last said: asked for again, a summary
    /// that says it's open is no news, till one says it went.
    closed: bool,
    /// Those summaries, in order, each with the batch sent after it once there is one: the
    /// window has heard of it by the time it applies that. One that opens the page counts as
    /// shown from its sending, whatever was asked or said since.
    news: VecDeque<(Option<u64>, bool)>,
}

impl Shows {
    /// The page in front, as the window stands them over one another.
    fn over(&self) -> Option<Over> {
        let compass = self.compass || self.news.iter().any(|(_, open)| *open);
        [
            (self.settings, Over::Settings),
            (self.setup, Over::Setup),
            (compass, Over::Compass),
            (self.review, Over::Review),
        ]
        .into_iter()
        .find_map(|(open, page)| open.then_some(page))
    }

    fn sent(&mut self, seq: u64, pages: Pages) {
        for (after, _) in self.news.iter_mut().filter(|(after, _)| after.is_none()) {
            *after = Some(seq);
        }
        if pages != Pages::default() {
            self.on_the_way.push_back((seq, pages));
        }
    }

    /// The window has applied batch `seq`, and all it had to before it.
    fn applied(&mut self, seq: u64) {
        while let Some((_, pages)) = self.on_the_way.front().filter(|(at, _)| *at <= seq) {
            self.settings = pages.settings.unwrap_or(self.settings);
            self.setup = pages.setup.unwrap_or(self.setup);
            self.review = pages.review.map_or(self.review, |id| id.is_some());
            self.on_the_way.pop_front();
        }
        while let Some((Some(after), open)) = self.news.front().copied()
            && after <= seq
        {
            self.compass = open;
            self.news.pop_front();
        }
    }

    /// The window closed Review's page `id` itself: what's on its way of that page doesn't
    /// bring it back there, and what's on its way of another does.
    fn closed_review(&mut self, id: ObjectId) {
        self.review = false;
        for (_, pages) in &mut self.on_the_way {
            if pages.review == Some(Some(id)) {
                pages.review = None;
            }
        }
    }

    /// The window closed Compass's page itself. Where it's not known to have applied a batch
    /// since it opened, the first summary that opened it is the one it closed; any later one
    /// still counts.
    fn closed_compass(&mut self) {
        self.closed = true;
        if !std::mem::take(&mut self.compass)
            && let Some(at) = self.news.iter().position(|(_, open)| *open)
        {
            self.news.remove(at);
        }
    }

    /// Desktop's window was sent a summary that says whether Compass is open. Says whether a
    /// batch is to follow for it.
    fn told_compass(&mut self, open: bool) -> bool {
        self.closed = false;
        let new = self.told.replace(open) != Some(open);
        let coming = self.news.back().map_or(self.compass, |(_, last)| *last);
        if new && (open || coming) {
            self.news.push_back((None, open));
        }
        self.awaits_batch()
    }

    /// Whether a summary's news of Compass still has no batch after it.
    fn awaits_batch(&self) -> bool {
        self.news.iter().any(|(after, _)| after.is_none())
    }
}

/// Only the link that asked can follow this language-server answer.
#[derive(Debug)]
struct DefinitionOwed {
    id: ObjectId,
    revision: u64,
    tag: u64,
    serial: u64,
}

/// A window's ask for what completes a word that the language server answers later: its words
/// join the server's own, sent again, once it has, while the document is as it was asked.
#[derive(Debug)]
struct SymbolsOwed {
    tag: u64,
    id: ObjectId,
    at: u64,
    forced: bool,
    revision: u64,
    /// The server's own words were none: an answer with none from the language server too
    /// is sent, so the window stops asking as the word grows (1.39).
    none: bool,
}

/// The edits made through state clients' actions: revision of a document → (client key,
/// serial), so each client is told which splices were its own.
#[derive(Debug, Default)]
pub(super) struct Origins {
    by: HashMap<(ObjectId, u64), (u64, u64)>,
    order: VecDeque<(ObjectId, u64)>,
    /// What a client's other acts came to, as Undo's change is: its own doing as well, but the
    /// client is told of it as of anyone's, since its window hasn't shown it yet.
    came: VecDeque<((ObjectId, u64), (u64, u64))>,
}

impl Origins {
    /// Takes what changed in document `id` after `revision`, and isn't an edit noted already,
    /// as the doing of the client's act.
    fn note_came(&mut self, app: &App, id: ObjectId, revision: u64, by: (u64, u64)) {
        let since = app.state_buffer(id).and_then(|b| b.splices_since(revision));
        let mut came: Vec<u64> = (since.into_iter().flatten()).map(|s| s.revision).collect();
        came.dedup();
        for revision in came {
            if self.of(id, revision).is_none() {
                self.came.push_back(((id, revision), by));
            }
        }
        while self.came.len() > ORIGINS_KEPT {
            self.came.pop_front();
        }
    }

    fn note(&mut self, id: ObjectId, revision: u64, key: u64, serial: u64) {
        self.by.insert((id, revision), (key, serial));
        self.order.push_back((id, revision));
        while self.order.len() > ORIGINS_KEPT {
            if let Some(old) = self.order.pop_front() {
                self.by.remove(&old);
            }
        }
    }

    /// Whether all that changed document `id` since `revision` is the client's own, from before
    /// this act of its.
    fn only(&self, app: &App, id: ObjectId, revision: u64, (key, serial): (u64, u64)) -> bool {
        let since = app.state_buffer(id).and_then(|b| b.splices_since(revision));
        since.is_some_and(|mut since| {
            since.all(|s| {
                let came = || {
                    let came = self.came.iter().rev().find(|c| c.0 == (id, s.revision));
                    came.map(|c| c.1)
                };
                (self.of(id, s.revision).or_else(came)).is_some_and(|(k, n)| k == key && n < serial)
            })
        })
    }

    fn of(&self, id: ObjectId, revision: u64) -> Option<(u64, u64)> {
        self.by.get(&(id, revision)).copied()
    }
}

/// Lines `range` of a buffer as chunks, each at most `CHUNK_MOST` unless a single line is
/// longer, while `budget` lasts: what it spends of it, and the lines left for a later batch.
/// A line longer than any batch carries isn't sent: it goes in `refused`, with its length.
fn chunks(
    buffer: &Buffer,
    range: Lines,
    budget: &mut usize,
    refused: &mut Vec<(u32, usize)>,
) -> (Vec<Chunk>, Option<Lines>) {
    let rope = buffer.rope();
    let total = rope.len_lines() as u32;
    let mut out = Vec::new();
    let mut first = range.start.min(total);
    let end = range.end.min(total);
    while first < end && *budget > 0 {
        let start = rope.line_to_byte(first as usize);
        let long = rope.line_to_byte(first as usize + 1) - start;
        if long > BATCH_TEXT_MOST {
            refused.push((first, long));
            first += 1;
            continue;
        }
        let most = CHUNK_MOST.min(*budget);
        let mut last = end;
        while last > first + 1 && rope.line_to_byte(last as usize) - start > most {
            last = first + (last - first) / 2;
        }
        let stop = rope.line_to_byte(last as usize);
        if stop > start {
            out.push(Chunk {
                first,
                start: start as u64,
                text: rope.byte_slice(start..stop).to_string(),
            });
        }
        *budget = budget.saturating_sub(stop - start);
        first = last;
    }
    let left = (first < end).then(|| Lines::new(first, end));
    (out, left)
}

/// Says each line refused as too long to send, as a reply not of an action (serial 0): the
/// window shows it and stops waiting for that line. A client from 1.30 is told which
/// document, watch and line, so what waits elsewhere goes on.
fn refuse(
    replies: &mut Vec<Reply>,
    shell: Option<&Shell>,
    (id, generation, named): (ObjectId, u32, bool),
    buffer: &Buffer,
    refused: Vec<(u32, usize)>,
) {
    let label = (shell.into_iter().flat_map(|s| s.tabs.iter()))
        .find(|t| t.id == id)
        .map_or("the file", |t| t.label.as_str());
    for (line, long) in refused {
        let mib = long.div_ceil(1 << 20);
        replies.push(Reply {
            serial: 0,
            outcome: Outcome::Rejected,
            revision: buffer.revision(),
            correction: Some(format!(
                "Line {} of {label} is too long to show here ({mib} MiB)",
                line + 1
            )),
            refused: named.then(|| Refused {
                id,
                generation,
                lines: Lines::new(line, line + 1),
            }),
        });
    }
}

/// The colours of the lines a client watches that it wasn't sent at revision `now`: each
/// line's runs of the highlighter's spans, by byte within the line, for the lines whose
/// spans are known. A line with none is sent too, so a window lets go of colours its text no
/// longer has. With `brackets`, each bracket is a run of its own among them.
fn colours(
    app: &App,
    id: ObjectId,
    buffer: &Buffer,
    watched: &mut Watched,
    (now, brackets): (u64, bool),
) -> Vec<(u32, Vec<Run>)> {
    let rope = buffer.rope();
    let total = rope.len_lines() as u32;
    let held = match &mut watched.coloured {
        Some((revision, held)) if *revision == now => held,
        coloured => &mut coloured.insert((now, BTreeMap::new())).1,
    };
    let owed = |line: u32| (watched.need.iter()).any(|n| n.start <= line && line < n.end);
    let mut out = Vec::new();
    let mut spans = Vec::new();
    let mut pairs = Vec::new();
    let plain = brackets && app.state_plain(id);
    for range in &watched.interest {
        for line in range.start.min(total)..range.end.min(total) {
            spans.clear();
            // A window keeps colours only of lines it holds.
            if owed(line) || !(app.state_line_spans(id, line as usize, &mut spans) || plain) {
                continue;
            }
            let from = rope.line_to_byte(line as usize);
            let mut runs: Vec<Run> = (spans.iter())
                .map(|s| Run {
                    start: (s.start - from) as u32,
                    end: (s.end - from) as u32,
                    token: token(s.token),
                })
                .collect();
            if brackets {
                pairs.clear();
                app.state_line_brackets(id, line as usize, &mut pairs);
                runs = with_brackets(&runs, &pairs, from);
            }
            if plain && runs.is_empty() && !held.contains_key(&line) {
                continue;
            }
            let hash = hash_of(&runs);
            if held.insert(line, hash) != Some(hash) {
                out.push((line, runs));
            }
        }
    }
    out
}

/// A line's `runs` with each bracket of `pairs`, by its byte in the document, a run of its
/// own, over whatever it stands in; the line starts at byte `from`.
fn with_brackets(runs: &[Run], pairs: &[(usize, Option<usize>)], from: usize) -> Vec<Run> {
    let mut brackets = (pairs.iter())
        .map(|(at, depth)| {
            let start = (at - from) as u32;
            Run {
                start,
                end: start + 1,
                token: depth.map_or(Token::Stray, |d| {
                    Token::Bracket(d.min(usize::from(u16::MAX)) as u16)
                }),
            }
        })
        .peekable();
    let mut out = Vec::with_capacity(runs.len() + pairs.len());
    for run in runs {
        let mut rest = *run;
        while let Some(bracket) = brackets.next_if(|b| b.start < run.end) {
            if rest.start < bracket.start {
                out.push(Run {
                    end: bracket.start,
                    ..rest
                });
            }
            rest.start = rest.start.max(bracket.end);
            out.push(bracket);
        }
        if rest.start < rest.end {
            out.push(rest);
        }
    }
    out.extend(brackets);
    out
}

/// The lines a client watches that differ from the last commit, those next to each other
/// that differ in one way as one.
fn edited_lines(app: &App, id: ObjectId, watched: &Watched) -> Vec<EditedLines> {
    let lines: std::collections::BTreeSet<u32> = (watched.interest.iter())
        .flat_map(|r| r.start.min(watched.lines)..r.end.min(watched.lines))
        .collect();
    let mut out: Vec<EditedLines> = Vec::new();
    for line in lines {
        let Some(change) = app.state_line_change(id, line as usize) else {
            continue;
        };
        let how = edited_as(change);
        match out.last_mut() {
            Some(last) if last.how == how && last.first + last.lines == line => last.lines += 1,
            _ => out.push(EditedLines {
                first: line,
                lines: 1,
                how,
            }),
        }
    }
    out
}

fn edited_as(change: cellix_review::LineChange) -> Edited {
    match change {
        cellix_review::LineChange::Added => Edited::Added,
        cellix_review::LineChange::Modified => Edited::Modified,
        cellix_review::LineChange::DeletedAbove => Edited::DeletedAbove,
    }
}

/// Where `query` is in the document, as Find's switches say, from a line and column in chars
/// to another; or, when it's a regular expression that doesn't parse, why.
fn matches_in(buffer: &Buffer, query: &str, options: Options) -> (Vec<Match>, Option<String>) {
    let matcher = match options.matcher(query) {
        Ok(matcher) => matcher,
        Err(why) => return (Vec::new(), Some(why)),
    };
    let rope = buffer.rope();
    let found = char_ranges(
        &matcher,
        &buffer.text(),
        cellix_components::find::MAX_MATCHES,
    );
    let place = |at: usize| {
        let line = rope.char_to_line(at);
        (line as u32, (at - rope.line_to_char(line)) as u32)
    };
    let matches = (found.into_iter())
        .map(|(from, to)| Match {
            from: place(from),
            to: place(to),
        })
        .collect();
    (matches, None)
}

pub(super) fn hash_of(runs: &impl std::hash::Hash) -> u64 {
    use std::hash::Hasher;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    runs.hash(&mut hasher);
    hasher.finish()
}

/// Stands for the hash of colours a window has that may not be the line's: it's told again,
/// even that there are none.
const UNSURE: u64 = 0;

/// Moves the colours a window holds across a splice at byte `at`, at line `first`, that
/// takes a document of `before` lines to `after`, inserting `insert`, as its replica moves
/// them: those of the lines it touched go, those after it move. Of an edit within one line the
/// window keeps what it had there till it's told, so it's told even if that's nothing.
fn move_colours(held: &mut BTreeMap<u32, u64>, first: u32, before: u32, after: u32, insert: &str) {
    let added = break_ends(insert).count() as i64;
    let moved = i64::from(after.max(1)) - i64::from(before.max(1));
    let removed = (added - moved).max(0) as u32;
    let mut kept = std::mem::take(held);
    let own = added == 0 && removed == 0 && kept.contains_key(&first);
    let rest = kept.split_off(&(first + removed + 1));
    kept.retain(|line, _| *line < first);
    for (line, hash) in rest {
        kept.insert((i64::from(line) + moved) as u32, hash);
    }
    if own {
        kept.insert(first, UNSURE);
    }
    *held = kept;
}

/// The wire's name for a kind of code.
pub(super) fn token(token: cellix_lang::Token) -> Token {
    use cellix_lang::Token as T;
    match token {
        T::Keyword => Token::Keyword,
        T::String => Token::String,
        T::Comment => Token::Comment,
        T::Function => Token::Function,
        T::Type => Token::Type,
        T::Number => Token::Number,
        T::Constant => Token::Constant,
        T::Attribute => Token::Attribute,
        T::Heading => Token::Heading,
    }
}

fn head(buffer: &Buffer) -> Head {
    Head {
        revision: buffer.revision(),
        lines: buffer.rope().len_lines() as u32,
        bytes: buffer.rope().len_bytes() as u64,
    }
}

/// Whether `action` can start a program for the window that sent it, which holds what's typed
/// until it hears which (`Change::Launched`).
pub(super) fn launches(action: &Action) -> bool {
    use cellix_wire::comments;
    use cellix_wire::state::{ReviewWith, StartPress};
    matches!(
        action,
        Action::Command(_)
            | Action::CommandAt { .. }
            | Action::Revive(_)
            | Action::StartProgram(StartPress::Pick { .. })
            | Action::ReviewWith(ReviewWith::Pick { .. })
            | Action::Comment {
                press: comments::Press::Deliver {
                    to: comments::Destination::Start(_),
                    ..
                },
                ..
            }
    )
}

/// Whether a window does `action` by itself, as it opens or is drawn, and not the person.
pub(super) fn by_itself(action: &Action) -> bool {
    matches!(
        action,
        Action::Map(_)
            | Action::Timeline(
                cellix_wire::timeline::Press::Show | cellix_wire::timeline::Press::Hide
            )
            | Action::CountWords(_)
            | Action::WatchOutline
            | Action::WatchPorts(_)
            | Action::WatchAgents(_)
            | Action::WatchSource { .. }
            | Action::Resize { .. }
            | Action::Layouts(cellix_wire::layouts::Press::Stand(_))
            | Action::Citations
    )
}

impl Link {
    /// A link to a window of `minor`, with what each minor up to it added, over a `display`
    /// link: as the server attaches a state client at its hello, and as the App suite's state
    /// route attaches its window, as one of this version (#134).
    pub fn for_minor(epoch: u64, key: u64, minor: u16, display: cellix_wire::Link) -> Self {
        let mut new = Self::new(epoch, key);
        new.bitmap_minor = minor;
        new.tree = TreeLink::new(minor >= TREE_MINOR);
        new.refusals_named = minor >= PROGRAM_MINOR;
        new.colours = minor >= COLOUR_MINOR;
        new.opens_from = minor >= OPEN_FROM_MINOR;
        new.brings = minor >= cellix_wire::state::BROUGHT_SINCE;
        new.searches = minor >= SEARCH_MINOR;
        new.suggests = minor >= SUGGEST_MINOR;
        new.bindings = minor >= cellix_wire::state::BINDINGS_MINOR;
        new.vim = minor >= cellix_wire::state::VIM_SINCE;
        new.problems = minor >= cellix_wire::state::PROBLEMS_MINOR;
        new.diagnostics = minor >= cellix_wire::state::DIAGNOSTICS_MINOR;
        new.margin = minor >= cellix_wire::state::MARGIN_SINCE;
        new.notebooks = minor >= cellix_wire::notebook::SINCE;
        new.multiple = (minor >= cellix_wire::state::CARETS_SINCE).then(carets::Multiple::default);
        if let Some(m) = &mut new.multiple {
            m.tracking = minor >= cellix_wire::state::TRACKING_SINCE;
        }
        new.machine = (minor >= cellix_wire::state::MACHINE_SINCE).then(Box::default);
        new.source = (minor >= cellix_wire::source::SINCE).then(Box::default);
        new.outline = (minor >= cellix_wire::state::OUTLINE_SINCE).then(Box::default);
        new.quick = (minor >= cellix_wire::state::QUICK_SINCE).then(Default::default);
        new.project =
            (minor >= cellix_wire::state::PROJECT_SEARCH_SINCE).then(project::Search::default);
        new.remote_docs = minor >= cellix_wire::remote::SINCE;
        new.typing = minor >= cellix_wire::state::TYPING_SINCE;
        new.todo_give = minor >= cellix_wire::state::TODO_GIVE_SINCE;
        new.todo_links = minor >= cellix_wire::state::TODO_LINKS_SINCE;
        new.todo_forms = minor >= cellix_wire::state::TODO_DIALOG_SINCE;
        new.todo_badge = (minor >= cellix_wire::state::TODO_BADGE_SINCE).then(Default::default);
        new.todos = (minor >= cellix_wire::state::TODOS_SINCE).then(Box::default);
        new.recent = (minor >= cellix_wire::state::RECENT_SINCE).then(Default::default);
        new.worktrees = minor >= cellix_wire::state::WORKTREE_SINCE;
        if minor >= cellix_wire::state::PROJECT_TASKS_SINCE {
            new.tasks = Some(Box::default());
        }
        new.start_menu = minor >= cellix_wire::state::STARTERS_SINCE;
        new.layouts = minor >= cellix_wire::layouts::SINCE;
        new.review_with = minor >= cellix_wire::state::REVIEW_WITH_SINCE;
        new.agent_form = minor >= cellix_wire::settings::AGENT_FORM_SINCE;
        new.add_comments = minor >= cellix_wire::comments::ADD_SINCE;
        new.definitions = minor >= cellix_wire::state::DEFINITION_SINCE;
        new.language.on = minor >= cellix_wire::state::LANGUAGE_SINCE;
        new.step_problem = minor >= cellix_wire::state::STEP_PROBLEM_SINCE;
        new.plans = minor >= cellix_wire::state::PLAN_SINCE;
        if minor >= cellix_wire::state::PLAN_MACHINE_SINCE {
            new.remote_plan = Some(RemotePlan::default());
        }
        new.ports = minor >= cellix_wire::state::PORTS_SINCE;
        new.agents = minor >= cellix_wire::agents_list::SINCE;
        new.compass_opens = minor >= COMPASS_OPEN_MINOR;
        new.replaces = minor >= REPLACE_MINOR;
        new.programs = ProgramLink::new(minor >= PROGRAM_MINOR, minor, display);
        new.compass = CompassLink::new(
            minor >= COMPASS_MINOR,
            minor >= cellix_wire::compass::PICTURES_SINCE,
            display,
        );
        new.settings = SettingsLink::new(minor >= SETTINGS_MINOR);
        new.compass.sidebar = minor >= cellix_wire::compass::SIDEBAR_SINCE;
        new.preview = (minor >= cellix_wire::preview::SINCE)
            .then(|| Box::new(super::state_preview::Link::new(display)));
        new.comments = CommentsLink::new(minor, display);
        new.facts = minor >= cellix_wire::state::FACTS_MINOR;
        new.wrap = minor >= cellix_wire::state::WRAP_SINCE;
        new.setup.on = minor >= cellix_wire::state::SETUP_SINCE;
        new.review = ReviewLink::new(minor >= cellix_wire::state::REVIEW_SINCE);
        new.review.lists = minor >= cellix_wire::state::REVIEW_FILES_SINCE;
        new.review.around = minor >= cellix_wire::review::AROUND_SINCE;
        new.review.presses = minor >= cellix_wire::state::REVIEW_PRESS_SINCE;
        new.review.discards = minor >= cellix_wire::state::REVIEW_DISCARD_SINCE;
        new.review.decisions = minor >= cellix_wire::state::REVIEW_DECIDE_SINCE;
        new.rows_checked = minor >= cellix_wire::settings::ROWS_CHECKED_MINOR;
        new
    }

    pub fn new(epoch: u64, key: u64) -> Self {
        Self {
            epoch,
            key,
            seq: 0,
            bitmap_minor: 0,
            ask: Default::default(),
            acked: 0,
            through: 0,
            told_through: 0,
            shell: None,
            shell_revision: 0,
            watched: HashMap::new(),
            replies: Vec::new(),
            counted: (0, 0, 0),
            resync: false,
            tree: TreeLink::default(),
            programs: ProgramLink::default(),
            compass: CompassLink::default(),
            preview: None,
            shows: Shows::default(),
            settings: SettingsLink::default(),
            comments: CommentsLink::default(),
            task: None,
            setup: Default::default(),
            review: ReviewLink::default(),
            bindings: false,
            vim: false,
            problems: false,
            diagnostics: false,
            margin: false,
            notebooks: false,
            step_problem: false,
            multiple: None,
            project: None,
            machine: None,
            source: None,
            outline: None,
            quick: None,
            folders: Default::default(),
            definitions: false,
            add_comments: false,
            agent_form: false,
            typing: false,
            last_typed: None,
            facts: false,
            wrap: false,
            words: None,
            words_due: false,
            recent: None,
            todos: None,
            todo_badge: None,
            todo_forms: false,
            todo_links: false,
            todo_give: false,
            worktrees: false,
            worktree: None,
            opened_workspace: None,
            turns: Default::default(),
            maps: Default::default(),
            follows: Default::default(),
            offers: Vec::new(),
            context: None,
            explorer_facts: Default::default(),
            elsewhere: Vec::new(),
            browsing: None,
            review_with: false,
            reviewers: None,
            change_shown: None,
            for_change: false,
            greeted: false,
            tasks: None,
            start_menu: false,
            layouts: false,
            starters: None,
            remote_docs: false,
            reading: None,
            definition_owed: None,
            language: Default::default(),
            git_offer: None,
            plans: false,
            remote_plan: None,
            ports: false,
            agents: false,
            offered: None,
            rows_checked: false,
            refusals_named: false,
            colours: false,
            opens_from: false,
            brings: false,
            brought: 0,
            built: 0,
            searches: false,
            suggests: false,
            compass_opens: false,
            replaces: false,
            symbols_owed: None,
        }
    }

    pub fn start(&self) -> Start {
        let mut kinds = vec!["Shell".into(), "Document".into()];
        if self.tree.on() {
            kinds.extend(["Folder".into(), "Question".into()]);
        }
        if self.programs.on() {
            kinds.push("Program".into());
        }
        if self.todo_badge.is_some() {
            kinds.push("TodosDoing".into());
        }
        if self.compass.on() {
            kinds.push("Compass".into());
        }
        if self.settings.on() {
            kinds.push("Settings".into());
        }
        if self.preview.is_some() {
            kinds.push("Preview".into());
        }
        if self.review.on() {
            kinds.push("Diff".into());
        }
        if self.setup.on {
            kinds.push("Setup".into());
        }
        if self.comments.on() {
            kinds.push("Comments".into());
        }
        Start {
            version: VERSION,
            epoch: self.epoch,
            kinds,
            minor: cellix_wire::MINOR,
        }
    }

    /// The first snapshot: the shell, and the document in front with a screen and more of
    /// its lines, so the window shows it without asking first.
    pub fn first(&mut self, app: &App, shared: &mut Shared, rows: u16) -> Snapshot {
        let shell = self.shell_of(app, app.state_shell());
        self.brought = app.state_brought().0;
        self.built = app.state_built().0;
        if let Some(id) = shell.active
            && !shell.tabs.iter().any(|t| t.id == id && t.preview.is_some())
            && let Some(buffer) = app.state_buffer(id)
        {
            let lines = Lines::new(0, u32::from(rows) * 2);
            self.watched.insert(
                id,
                Watched {
                    vim_conflict: 0,
                    generation: 0,
                    interest: vec![lines],
                    need: Vec::new(),
                    revision: Some(buffer.revision()),
                    lines: buffer.rope().len_lines() as u32,
                    coloured: None,
                    diagnostics: None,
                    problem_words: None,
                    edited: None,
                    folds: Default::default(),
                    hints: language::Hinted::default(),
                    search: None,
                    cells: None,
                    paper: None,
                    spelling: None,
                },
            );
        }
        self.snapshot(app, shared, shell)
    }

    /// The shell as this client reads it: no programs before 1.30.
    fn shell_of(&self, app: &App, mut shell: Shell) -> Shell {
        shell.vim &= self.vim;
        if self.preview.is_none() {
            for tab in &mut shell.tabs {
                tab.preview = None;
            }
            shell.preview = None;
        }
        if self.machine.is_none() {
            shell.memory_tip = None;
        }
        if self.source.is_none() {
            shell.changed_files = 0;
        }
        if !self.wrap {
            shell.waits = None;
        }
        if !self.layouts {
            shell.layouts = Default::default();
            for program in &mut shell.programs {
                (program.helper, program.session, program.was) = (false, None, None);
            }
        }
        if self.start_menu {
            shell.disabled_starters = app.disabled_starters();
        }
        if !self.facts {
            for tab in &mut shell.tabs {
                tab.facts = None;
            }
        } else if !self.wrap {
            for facts in shell.tabs.iter_mut().filter_map(|tab| tab.facts.as_mut()) {
                facts.wrap = false;
            }
        }
        if self.remote_docs {
            shell.remote = app
                .state_remote_docs(&shell.tabs, self.reading.as_ref())
                .map(Box::new);
        }
        if !self.multiple.as_ref().is_some_and(|m| m.tracking) {
            shell.tracked.clear();
        }
        if !self.programs.on() {
            shell.programs.clear();
        }
        if !self.bindings {
            shell.keybindings.clear();
        }
        if !self.ports {
            shell.ports = None;
        }
        if !self.agents {
            shell.agents = None;
            shell.consent = None;
            shell.problem_list = None;
            shell.start = None;
        }
        if !self.plans {
            shell.plan = None;
        }
        if !self.problems {
            shell.problems = (0, 0);
        }
        shell
    }

    fn snapshot(&mut self, app: &App, shared: &mut Shared, mut shell: Shell) -> Snapshot {
        self.shell_revision += 1;
        shell.revision = self.shell_revision;
        let mut objects = vec![Object::Shell(Box::new(shell.clone()))];
        shell.active = None;
        self.shell = Some(shell);
        let mut gone = Vec::new();
        let mut budget = BATCH_TEXT_MOST;
        for (id, watched) in &mut self.watched {
            let Some(buffer) = app.state_buffer(*id) else {
                gone.push(*id);
                continue;
            };
            watched.revision = Some(buffer.revision());
            watched.lines = buffer.rope().len_lines() as u32;
            watched.coloured = None;
            watched.diagnostics = None;
            watched.problem_words = None;
            watched.spelling = None;
            watched.edited = None;
            watched.folds = Default::default();
            watched.need.clear();
            // A snapshot carries no matches: they go in the batch after it.
            if let Some(search) = &mut watched.search {
                search.told = None;
            }
            // What doesn't fit goes in the batches after, as asked for.
            let mut sent = Vec::new();
            let mut refused = Vec::new();
            for range in &watched.interest {
                let (some, left) = chunks(buffer, *range, &mut budget, &mut refused);
                sent.extend(some);
                watched.need.extend(left);
            }
            let about = (*id, watched.generation, self.refusals_named);
            refuse(
                &mut self.replies,
                self.shell.as_ref(),
                about,
                buffer,
                refused,
            );
            objects.push(Object::Document {
                id: *id,
                head: head(buffer),
                generation: watched.generation,
                chunks: sent,
            });
            watched.cells = None;
            if let Some(book) = app.state_notebook(*id).filter(|_| self.notebooks) {
                let cells = state_notebook::whole(*id, &book, &mut watched.cells);
                objects.push(Object::Notebook(cells));
            }
            watched.paper = None;
            if let Some(read) = app.state_paper(*id).filter(|_| self.notebooks)
                && let Some(paper) = state_paper::changed(*id, &read, &mut watched.paper)
            {
                objects.push(Object::Paper(Box::new(paper)));
            }
        }
        for id in gone {
            self.watched.remove(&id);
        }
        objects.extend((self.tree).objects(
            app,
            &mut shared.folders,
            &mut shared.asking,
            Instant::now(),
        ));
        objects.extend(self.programs.objects(app, &mut budget));
        if let Some(badge) = &mut self.todo_badge {
            objects.push(Object::TodosDoing(badge.read(&app.todos)));
        }
        objects.extend(
            self.compass
                .object(app, Instant::now(), self.seq + 1, &mut budget),
        );
        if let Some(view) = &mut self.preview {
            objects.extend(view.snapshot(self.seq + 1, &mut budget));
        }
        objects.extend(self.settings.object(app));
        objects.extend(self.setup.object(app));
        objects.extend(self.comments.object(app));
        objects.extend(self.review.object(app, self.seq + 1, &mut budget));
        self.seq += 1;
        // Whole: a page it doesn't have isn't there.
        let pages = Pages {
            settings: Some(self.settings.shown()),
            setup: Some(self.setup.shown()),
            review: Some(self.review.shown()),
        };
        self.shows.sent(self.seq, pages);
        // A snapshot starts the count again: nothing sent before it is waited for.
        self.acked = self.seq - 1;
        self.told_through = self.through;
        self.resync = false;
        Snapshot {
            epoch: self.epoch,
            seq: self.seq,
            objects,
            through: self.through,
        }
    }

    /// The documents its windows have open.
    pub(super) fn watching(&self) -> impl Iterator<Item = ObjectId> {
        self.watched.keys().copied()
    }

    pub fn watch_figures(&mut self, watch: cellix_wire::figures::Watch) {
        if let Some(view) = &mut self.preview {
            view.figures.watch(watch);
        }
    }

    pub fn watch(&mut self, watch: Watch) {
        if let (Some(preview), Some(shell)) = (&mut self.preview, &self.shell)
            && preview.watch(shell, &watch)
        {
            return;
        }
        if self.tree.watch(&watch) {
            return;
        }
        let programs: Vec<ObjectId> = (self.shell.iter())
            .flat_map(|s| s.programs.iter().map(|p| p.id))
            .collect();
        if self.programs.watch(&programs, &watch) {
            return;
        }
        if self.review.watch(&watch) {
            return;
        }
        if watch.ranges.is_empty() {
            if self.words.is_some_and(|(id, _)| id == watch.id) {
                self.words = None;
            }
            self.watched.remove(&watch.id);
            return;
        }
        let entry = self.watched.entry(watch.id).or_insert(Watched {
            vim_conflict: 0,
            generation: 0,
            interest: Vec::new(),
            need: Vec::new(),
            revision: None,
            lines: 0,
            coloured: None,
            diagnostics: None,
            problem_words: None,
            edited: None,
            folds: Default::default(),
            hints: language::Hinted::default(),
            search: None,
            cells: None,
            paper: None,
            spelling: None,
        });
        if watch.generation < entry.generation {
            return;
        }
        entry.generation = watch.generation;
        // Lines still owed from an earlier watch go only where this one still looks.
        let owed = std::mem::take(&mut entry.need);
        entry.need = (owed.iter())
            .flat_map(|n| {
                (watch.ranges.iter()).filter_map(|r| {
                    let (start, end) = (n.start.max(r.start), n.end.min(r.end));
                    (start < end).then(|| Lines::new(start, end))
                })
            })
            .collect();
        entry.interest = watch.ranges;
        entry.need.extend(watch.need);
        // Lines asked for twice go once.
        entry.need.sort_by_key(|n| n.start);
        let mut owed: Vec<Lines> = Vec::with_capacity(entry.need.len());
        for n in entry.need.drain(..) {
            match owed.last_mut() {
                Some(last) if n.start <= last.end => last.end = last.end.max(n.end),
                _ => owed.push(n),
            }
        }
        entry.need = owed;
        // A window lets go of the colours of lines it lets go of, and has none of lines it
        // asks for again.
        if let Some((_, colours)) = &mut entry.coloured {
            let (interest, need) = (&entry.interest, &entry.need);
            let within = |ranges: &[Lines], line: u32| {
                (ranges.iter()).any(|r| r.start <= line && line < r.end)
            };
            colours.retain(|line, _| within(interest, *line) && !within(need, *line));
        }
    }

    /// What the App goes by as it acts for this window: what the window last showed, as far
    /// as it has said. A page the server opened or took away counts once the window has
    /// applied the batch that says so; one the window opened or closed itself, at once.
    pub fn behalf(&self) -> crate::app::Behalf {
        crate::app::Behalf {
            program: None,
            over: self.shows.over(),
            reviews: self.review.on(),
            previews: self.preview.is_some(),
            setup: self.setup.on,
            running: false,
        }
    }

    #[cfg(test)]
    pub(crate) fn quick_walk(&self) -> Option<(bool, usize)> {
        let q = self.quick.as_ref()?;
        Some((q.walking(), q.file_count()?))
    }

    /// What a window follows of the App by itself, each time it's to be told what changed.
    pub fn follow(&mut self, app: &mut App) {
        self.request_outline(app);
        self.request_hints(app);
        self.take_turns(app);
        self.take_maps(app);
        self.take_timeline(app);
        self.take_offers(app);
        self.take_change(app);
        self.take_first_words(app);
    }

    pub fn request_outline(&mut self, app: &mut App) {
        if let Some(s) = &mut self.source {
            s.request(app);
        }
        if let Some(outline) = &mut self.outline {
            outline.request(app);
        }
    }

    /// Each worker may have a result in the same turn. Take all three before
    /// building a delta, including picture lists opened outside Comments.
    pub fn poll_pictures(&mut self) -> bool {
        self.compass.poll()
            | self.comments.pictures.poll()
            | self.comments.choices.poll()
            | self.preview.as_mut().is_some_and(|p| p.poll())
    }

    pub fn poll_comment_delivery(&mut self, app: &mut App) -> bool {
        let Some((serial, result)) = self.comments.poll_delivery(app, &self.programs.sizes) else {
            return false;
        };
        if let Err(why) = result {
            self.replies.push(Reply {
                serial,
                revision: 0,
                outcome: Outcome::Conflict,
                correction: Some(why),
                refused: None,
            });
        }
        true
    }

    pub fn applied(&mut self, seq: u64) {
        let seq = seq.min(self.seq);
        self.acked = self.acked.max(seq);
        self.shows.applied(seq);
    }

    /// A terminal's window opened or closed Compass's page itself. Desktop's only asks, and
    /// goes by its summary (`told_compass`).
    pub fn show_compass(&mut self, open: bool) {
        self.shows.compass = open;
        if !open {
            self.compass.forget_question();
            let _ = self.compass.chart(None);
        }
    }

    /// Desktop's window was sent a summary, ahead of the next batch, by which it opens or
    /// closes Compass's page. Says whether a batch is to follow for it.
    pub fn told_compass(&mut self, open: bool) -> bool {
        self.shows.told_compass(open)
    }

    /// Whether the window closed Compass's page itself since it was last told of it.
    pub fn closed_compass(&self) -> bool {
        self.shows.closed
    }

    /// Tells the window something its own action's reply doesn't: what the App said as it
    /// took what else the window sent.
    pub fn tell(&mut self, words: String) {
        self.replies.push(Reply {
            serial: 0,
            outcome: Outcome::Rejected,
            revision: 0,
            correction: Some(words),
            // Of no file's lines, so nothing that waits for lines is dropped.
            refused: Some(Refused {
                id: SHELL,
                generation: 0,
                lines: Lines::new(0, 0),
            }),
        });
    }

    pub fn resync(&mut self) {
        *self.ask = Default::default();
        if let Some(machine) = &mut self.machine {
            machine.reset();
        }
        if let Some(s) = &mut self.source {
            s.reset();
        }
        if let Some(outline) = &mut self.outline {
            outline.watch(SHELL);
        }
        self.last_typed = None;
        self.words = None;
        self.worktree = None;
        if let Some(todos) = &mut self.todos {
            **todos = Default::default();
        }
        if let Some(recent) = &mut self.recent {
            *recent = Default::default();
        }
        self.folders = Default::default();
        self.reviewers = None;
        self.starters = None;
        self.offered = None;
        if let Some(tasks) = &mut self.tasks {
            **tasks = Default::default();
        }
        self.resync = true;
    }

    /// The snapshot or batch just made went to the connection, which says by `receipt` when it's
    /// written: a question it's the first to name is told only then, by `clock` read then.
    pub fn named(&mut self, receipt: &cellix_wire::Receipt, clock: impl FnOnce() -> Instant) {
        self.tree.named(receipt, clock);
    }

    /// Looks whether a question sent has been written since.
    pub fn reached(&mut self, clock: impl FnOnce() -> Instant) {
        self.tree.reached(clock);
    }

    /// The last answer that waits here for a batch.
    #[cfg(all(test, unix))]
    pub fn last_answer(&self) -> Option<u64> {
        self.replies.last().map(|reply| reply.serial)
    }

    /// Bytes of what's said to it once and waits here for a batch to go with: answers to what it
    /// asked, which it may go on asking while it reads nothing. Each is counted as it's first
    /// seen.
    pub fn waits_once(&mut self) -> usize {
        fn size(it: &impl serde::Serialize) -> usize {
            cellix_wire::encode(it).map_or(0, |bytes| bytes.len())
        }
        let (replies, pending) = (&self.replies, &self.programs.pending);
        let (r, p, _) = self.counted;
        if replies.len() < r || pending.len() < p {
            self.counted = (0, 0, 0);
        }
        let (r, p, bytes) = self.counted;
        let more = replies[r..].iter().map(size).sum::<usize>()
            + pending[p..].iter().map(size).sum::<usize>();
        self.counted = (replies.len(), pending.len(), bytes + more);
        self.counted.2 + self.opened_workspace.as_ref().map_or(0, size)
    }

    /// Opens or lists what came of reading or searching a chat's turns for this window.
    pub fn take_turns(&mut self, app: &mut App) {
        if let Some(came) = app.state_turns_came(&mut self.turns) {
            let list = came.list.clone();
            let told = cellix_wire::turns::Told {
                running: false,
                list,
            };
            self.programs.pending.push(Change::Turns(told));
            self.turns_came(came);
        }
    }

    fn turns_came(&mut self, came: crate::app::turns::Came) {
        if let Some((id, line)) = came.opened {
            self.programs.pending.push(Change::Opened { id, line });
        }
        if !came.said.is_empty() {
            self.tell(came.said);
        }
    }

    /// Asks for the inlay hints in what's watched.
    pub fn request_hints(&mut self, app: &mut App) {
        if !self.language.on {
            return;
        }
        for (id, watched) in &mut self.watched {
            watched.hints.ask(app, *id, &watched.interest);
        }
    }

    fn context_press(
        &mut self,
        app: &mut App,
        press: cellix_wire::context::Press,
    ) -> Result<(), String> {
        use cellix_wire::context::Press;
        match press {
            Press::Show => self.context = Some((app.state_context(), false)),
            Press::Hide => self.context = None,
            Press::Next => {
                let (panel, sent) = self.context.as_mut().ok_or("Agent Context isn't open")?;
                panel.next_agent(app.state_root());
                *sent = false;
            }
            Press::Open { serial, row } => {
                let (panel, _) = self.context.as_ref().ok_or("Agent Context isn't open")?;
                if panel.view.page.serial != serial {
                    return Err("Agent Context changed. Choose the row again".into());
                }
                let (id, line) = app.state_context_open(panel, row)?;
                self.programs.pending.push(Change::Opened { id, line });
            }
            Press::Unknown => return Err("Update the server to do that here".into()),
        }
        Ok(())
    }

    /// What's due for this client: a snapshot it asked for, or a delta of what changed since
    /// the last batch. Replies go after the batch they follow. With too many batches
    /// unapplied nothing goes, and it says it's still owed.
    pub fn due(&mut self, app: &App, shared: &mut Shared) -> (Vec<cellix_wire::ServerMsg>, bool) {
        use cellix_wire::ServerMsg;
        if let Some(tasks) = &self.tasks {
            let (opened, note) = tasks.take();
            if let Some(id) = opened {
                self.programs
                    .pending
                    .push(Change::Opened { id, line: None });
            }
            if let Some(note) = note {
                self.tell(note);
            }
        }
        if let Some(remote) = &mut self.remote_plan
            && let Some(opened) = remote.opened.take()
        {
            match opened.try_recv() {
                Ok(id) => self
                    .programs
                    .pending
                    .push(Change::Opened { id, line: None }),
                Err(std::sync::mpsc::TryRecvError::Empty) => remote.opened = Some(opened),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
            }
        }
        let (count, id, line) = app.state_brought();
        if count > self.brought {
            self.brought = count;
            if self.brings {
                self.programs.pending.push(Change::Brought { id, line });
            }
        }
        let (count, words) = app.state_built();
        if count > self.built {
            self.built = count;
            self.tell(words.to_string());
        }
        let mut out = Vec::new();
        if self.resync {
            // What was lost with a batch is told again.
            if let Some((_, sent)) = &mut self.context {
                *sent = false;
            }
            self.explorer_facts = Default::default();
            self.elsewhere.clear();
            self.browsing = None;
            let shell = self.shell_of(app, app.state_shell());
            out.push(ServerMsg::Snapshot(self.snapshot(app, shared, shell)));
        } else if self.seq - self.acked >= IN_FLIGHT {
            return (out, true);
        } else if let Some(delta) = self.delta(app, shared) {
            out.push(ServerMsg::Delta(delta));
        }
        // The pictures the batch names go before it, and those let go of with them.
        let mut pictures = self.programs.take_bitmaps();
        let visible = self.preview.iter().flat_map(|p| p.visible());
        pictures.extend(self.compass.take_bitmaps(visible));
        pictures.extend(self.comments.pictures.take_bitmaps());
        for message in &mut pictures {
            if let ServerMsg::Bitmap(head) = message {
                head.for_minor(self.bitmap_minor);
            }
        }
        out.splice(0..0, pictures);
        out.extend(self.replies.drain(..).map(ServerMsg::Reply));
        out.extend(self.opened_workspace.take().map(ServerMsg::Workspace));
        self.counted = (0, 0, 0);
        // Lines past a batch's budget are still owed.
        let owed = self.watched.values().any(|w| !w.need.is_empty())
            || self.programs.owed()
            || self.ask.owed()
            || self.compass.owed
            || self.preview.as_ref().is_some_and(|p| p.owed)
            || self.review.owed()
            || self.machine.as_ref().is_some_and(|m| m.owed())
            || self.source.as_ref().is_some_and(|s| s.owed())
            || self.quick.as_ref().is_some_and(|q| q.walking())
            || self.project.as_ref().is_some_and(project::Search::waiting);
        (out, owed)
    }

    fn delta(&mut self, app: &App, shared: &mut Shared) -> Option<Delta> {
        let origins = &shared.origins;
        let mut changes = Vec::new();
        if let Some(change) = self.outline.as_mut().and_then(|o| o.change(app)) {
            changes.push(change);
        }
        // Changes to another open chapter can change a paper's total even when
        // this file hasn't changed. The editor caches by both revisions.
        if let Some((id, words)) = &mut self.words {
            if let Some((revision, total, paper)) = app.state_document_words(*id) {
                let next = Words {
                    serial: words.serial,
                    revision,
                    total,
                    paper,
                    selected: if revision == words.revision {
                        words.selected
                    } else {
                        None
                    },
                };
                if self.words_due || *words != next {
                    changes.push(Change::Words(next));
                    *words = next;
                    self.words_due = false;
                }
            } else {
                self.words = None;
            }
        }
        if let Some((id, text)) = self.multiple.as_mut().and_then(|m| m.copied.take()) {
            changes.push(Change::Copy { id, text });
        }
        if let Some(reply) = self.multiple.as_mut().and_then(|m| m.reply.take()) {
            changes.push(Change::Carets(reply));
        }
        if let Some(files) = self.quick.as_mut().and_then(|q| q.poll(app)) {
            changes.push(Change::QuickList(files));
        }
        if let Some(results) = self.project.as_mut().and_then(project::Search::poll) {
            changes.push(Change::ProjectResults(results));
        }
        if let Some(files) = self.comments.choices.take() {
            changes.push(Change::PictureFiles(files));
        }
        let problems = app.all_problems();
        let mut shell = self.shell_of(app, app.state_shell_for(&problems));
        shell.active = None;
        // Anything the shell carries, the branch as much as the tabs.
        let changed = (self.shell.as_ref()).is_none_or(|s| {
            let was = Shell {
                revision: shell.revision,
                ..s.clone()
            };
            was != shell
        });
        if changed {
            self.shell_revision += 1;
            shell.revision = self.shell_revision;
            self.shell = Some(shell.clone());
            changes.push(Change::Shell(shell));
        }
        let mut gone = Vec::new();
        let mut budget = BATCH_TEXT_MOST;
        for (id, watched) in &mut self.watched {
            let Some(buffer) = app.state_buffer(*id) else {
                gone.push(*id);
                changes.push(Change::Gone(*id));
                continue;
            };
            let now = buffer.revision();
            let mut resend = false;
            match watched.revision {
                None => resend = true,
                Some(held) if held != now => match buffer.splices_since(held) {
                    Some(splices) => {
                        let splices: Vec<_> = splices.collect();
                        // A window's colours move with its lines as its replica moves them:
                        // where one edit made the revision, by its line; otherwise they're
                        // all sent again.
                        let rope = buffer.rope();
                        watched.coloured = match (watched.coloured.take(), &splices[..]) {
                            (Some((revision, mut colours)), [s]) if revision == held => {
                                let first = rope.byte_to_line(s.at.min(rope.len_bytes())) as u32;
                                let before = watched.lines;
                                move_colours(
                                    &mut colours,
                                    first,
                                    before,
                                    s.lines as u32,
                                    &s.insert,
                                );
                                Some((now, colours))
                            }
                            (Some(_), _) => {
                                let lines = watched.interest.iter().flat_map(|r| r.start..r.end);
                                let last = rope.len_lines() as u32;
                                let lines = lines.filter(|line| *line < last);
                                Some((now, lines.map(|line| (line, UNSURE)).collect()))
                            }
                            (None, _) => None,
                        };
                        let mut from = held;
                        let mut lines = watched.lines;
                        for s in splices {
                            watched.folds.1 |= lines != s.lines as u32;
                            lines = s.lines as u32;
                            let by = match origins.of(*id, s.revision) {
                                Some((key, serial)) if key == self.key => serial,
                                _ => 0,
                            };
                            changes.push(Change::Splice {
                                id: *id,
                                from,
                                to: s.revision,
                                at: s.at as u64,
                                remove: s.remove as u64,
                                lines: s.lines as u32,
                                insert: s.insert.clone(),
                                by,
                            });
                            from = s.revision;
                        }
                    }
                    None => resend = true,
                },
                Some(_) => {}
            }
            if resend {
                changes.push(Change::Invalidate {
                    id: *id,
                    head: head(buffer),
                });
                watched.need = watched.interest.clone();
                watched.coloured = None;
                watched.folds = Default::default();
                watched.cells = None;
                watched.paper = None;
            }
            // With the edit that numbered them, so none lands under another cell.
            if let Some(book) = app.state_notebook(*id).filter(|_| self.notebooks)
                && let Some(cells) = state_notebook::changed(*id, &book, &mut watched.cells)
            {
                changes.push(Change::Notebook(cells));
            }
            if let Some(read) = app.state_paper(*id).filter(|_| self.notebooks)
                && let Some(paper) = state_paper::changed(*id, &read, &mut watched.paper)
            {
                changes.push(Change::Paper(Box::new(paper)));
            }
            // Words learnt since leave fewer at the same revision.
            if self.notebooks
                && let Some(found) = app.state_spelling(*id)
            {
                let told = (found.revision, found.flags.len());
                if watched.spelling.map_or(told.1 > 0, |held| held != told) {
                    watched.spelling = Some(told);
                    changes.push(Change::Spelling(found));
                }
            }
            watched.revision = Some(now);
            watched.lines = buffer.rope().len_lines() as u32;
            // Lines asked for, within the batch's budget; the rest wait for the next.
            let mut left = Vec::new();
            let mut refused = Vec::new();
            for range in watched.need.drain(..) {
                let (sent, rest) = chunks(buffer, range, &mut budget, &mut refused);
                for chunk in sent {
                    changes.push(Change::Chunk {
                        id: *id,
                        generation: watched.generation,
                        revision: now,
                        chunk,
                    });
                }
                left.extend(rest);
            }
            watched.need = left;
            let about = (*id, watched.generation, self.refusals_named);
            refuse(
                &mut self.replies,
                self.shell.as_ref(),
                about,
                buffer,
                refused,
            );
            // After the text, so they're of the revision the window holds by then.
            if self.colours {
                let lines = colours(app, *id, buffer, watched, (now, self.margin));
                if !lines.is_empty() {
                    changes.push(Change::Colours {
                        id: *id,
                        revision: now,
                        lines,
                    });
                }
            }
            // Reports can arrive or disappear without an edit, even while the total
            // stays fixed. Send no messages or paths, only this watch's positions.
            if self.diagnostics {
                let found = buffer.path().and_then(|path| problems.get(path));
                let marks = watched.marks(found.map_or(&[], Vec::as_slice));
                let changed = match &watched.diagnostics {
                    Some((revision, sent)) => *revision != now || *sent != marks,
                    None => !marks.is_empty(),
                };
                if changed {
                    watched.diagnostics = (!marks.is_empty()).then(|| (now, marks.clone()));
                    changes.push(Change::Diagnostics {
                        id: *id,
                        revision: now,
                        marks,
                    });
                }
            }
            if self.margin {
                let found = buffer.path().and_then(|path| problems.get(path));
                let words = watched.problem_words(found.map_or(&[], Vec::as_slice));
                let changed = match &watched.problem_words {
                    Some((revision, sent)) => *revision != now || *sent != words,
                    None => !words.is_empty(),
                };
                if changed {
                    watched.problem_words = (!words.is_empty()).then(|| (now, words.clone()));
                    changes.push(Change::ProblemWords {
                        id: *id,
                        revision: now,
                        words,
                    });
                }
            }
            if self.margin {
                let folds = app.state_folds(*id);
                let (sent, moved) = &watched.folds;
                if *moved || (!Rc::ptr_eq(sent, &folds) && *sent != folds) {
                    changes.push(Change::Folds {
                        id: *id,
                        revision: now,
                        folds: folds.to_vec(),
                    });
                }
                watched.folds = (folds, false);
            }
            // A commit changes them with no edit, so they're compared each time.
            if self.margin {
                let lines = edited_lines(app, *id, watched);
                let changed = match &watched.edited {
                    Some((revision, sent)) => *revision != now || *sent != lines,
                    None => !lines.is_empty(),
                };
                if changed {
                    watched.edited = (!lines.is_empty()).then(|| (now, lines.clone()));
                    changes.push(Change::Edited {
                        id: *id,
                        revision: now,
                        lines,
                    });
                }
            }
            // Found again in each revision, as the frame route finds again after an edit.
            if let Some(search) = watched.search.as_mut().filter(|s| s.told != Some(now)) {
                search.told = Some(now);
                let (matches, invalid) = matches_in(buffer, &search.query, search.options);
                changes.push(Change::Matches {
                    id: *id,
                    revision: now,
                    matches,
                    invalid,
                });
            }
        }
        for id in gone {
            self.watched.remove(&id);
        }
        changes.extend((self.tree).changes(
            app,
            &mut shared.folders,
            &mut shared.asking,
            Instant::now(),
        ));
        if let Some((panel, sent)) = &mut self.context {
            let read = panel.poll();
            if read || !*sent {
                *sent = true;
                changes.push(Change::Context(Box::new(panel.page_for_window())));
            }
        }
        let facts = app.state_explorer_facts();
        if self.agents && self.explorer_facts != facts {
            self.explorer_facts = facts;
            changes.push(Change::Explorer(facts));
        }
        let elsewhere = app.elsewhere_said_shorter();
        if self.agents && self.elsewhere != elsewhere {
            self.elsewhere.clone_from(&elsewhere);
            changes.push(Change::Elsewhere(elsewhere));
        }
        let browsing = app.state_browsing();
        if self.agents && self.browsing != browsing {
            self.browsing.clone_from(&browsing);
            changes.push(Change::Browsing(browsing));
        }
        if let Some(s) = &mut self.source {
            changes.extend(s.change(app, &mut budget));
            if let Some(done) = s.sync_result(app) {
                self.tell(done);
            }
        }
        if let Some(machine) = &mut self.machine {
            machine.changes(&shared.machine, &mut changes, &mut budget);
        }
        changes.extend(self.programs.changes(app, &mut budget));
        changes.extend(self.symbols_came(app));
        changes.extend(self.language.changes(app));
        for (id, watched) in &mut self.watched {
            changes.extend(watched.hints.change(app, *id, watched.revision));
        }
        if let Some(owed) = &self.definition_owed
            && let Some(reply) = app.state_definitions.iter().find(|r| r.tag == owed.tag)
        {
            if self.shows.over().is_none()
                && app
                    .state_buffer(owed.id)
                    .is_some_and(|b| b.revision() == owed.revision)
            {
                changes.push(Change::Definition {
                    serial: owed.serial,
                    result: reply.result.clone(),
                });
            }
            self.definition_owed = None;
        }
        if let Some(count) = self.todo_badge.as_mut().and_then(|b| b.changed(&app.todos)) {
            changes.push(Change::TodosDoing(count));
        }
        let room = self.compass.preview_room();
        if let (Some(preview), Some(shell)) = (&mut self.preview, &self.shell) {
            // The same quarter of the ledger as Compass and file previews.
            // Under contention give page figures half of the preview room.
            // Wait for old offers to shrink before borrowing their space.
            let watching = preview.figures.watching();
            let share = if !watching {
                0
            } else if preview.watching_pixels() {
                room / 2
            } else {
                room
            };
            let reserved = share.max(preview.figures.used());
            preview.changes(
                app,
                shell,
                room.saturating_sub(reserved),
                self.seq == self.acked,
                &mut budget,
                &mut changes,
            );
            let held = preview.file_bytes();
            preview.figures.changes(
                app,
                share.min(room.saturating_sub(held)),
                |id| self.watched.contains_key(&id),
                &mut budget,
                &mut changes,
            );
            preview.owed |= preview.figures.owed
                || (preview.watching_pixels() && reserved != share.max(preview.figures.used()));
            self.compass.reserve(
                preview.visible().map(|b| b.pixels.len()).sum(),
                preview.watching_pixels() || watching,
            );
        }
        changes.extend(
            self.compass
                .change(app, Instant::now(), self.seq + 1, &mut budget),
        );
        // An offer may have released some of the previous chart's room.
        if let Some(view) = &mut self.preview
            && (view.watching_pixels() || view.figures.watching())
            && room != self.compass.preview_room()
        {
            view.owed = true;
        }
        changes.extend(self.comments.change(app));
        if let Some(patch) = self
            .todos
            .as_mut()
            .and_then(|todos| todos.change(&app.todos))
        {
            if self.todo_links {
                let first = patch.first as usize;
                let links: Vec<_> = app.todos.items[first..first + patch.rows.len()]
                    .iter()
                    .enumerate()
                    .filter_map(|(i, item)| Some((i as u32, item.comment.clone()?)))
                    .collect();
                if !links.is_empty() {
                    changes.push(Change::TodoLinks(links));
                }
            }
            changes.push(Change::Todos(patch));
        }
        let mut pages = Pages::default();
        if let Some(change) = self.setup.change(app) {
            pages.setup = Some(matches!(change, Change::Setup(_)));
            changes.push(change);
        }
        if self.agents
            && let Some((made, page)) = app.state_task(self.task.as_ref())
        {
            self.task = Some(made);
            changes.push(Change::Task(Box::new(page)));
        }
        if let Some(change) = self.settings.change(app) {
            pages.settings = Some(matches!(change, Change::Settings(_)));
            changes.push(change);
        }
        for change in self.review.changes(app, &mut budget) {
            match &change {
                Change::DiffHead(head) => pages.review = Some(Some(head.id)),
                Change::Gone(_) => pages.review = Some(None),
                _ => {}
            }
            changes.push(change);
        }
        if let Some(answer) = self.ask.change() {
            changes.push(answer);
        }
        let compass = self.shows.awaits_batch();
        if changes.is_empty() && self.through == self.told_through && !compass {
            return None;
        }
        self.told_through = self.through;
        let base = self.seq;
        self.seq += 1;
        self.shows.sent(self.seq, pages);
        Some(Delta {
            epoch: self.epoch,
            base,
            seq: self.seq,
            through: self.through,
            changes,
        })
    }

    /// The words of this window's last ask for what completes a word, the language server's
    /// with the server's own, once the language server has answered it: as the list it was
    /// sent at once, ranked again, no more to come. Where it had nothing to add, nothing, but
    /// to a list that had none, which it now ends (1.39). Nothing where the document moved
    /// on since, whose next ask is answered instead.
    fn symbols_came(&mut self, app: &App) -> Option<Change> {
        let words = app.state_symbols_for(self.symbols_owed.as_ref()?.tag)?;
        let owed = self.symbols_owed.take()?;
        let now = app.state_buffer(owed.id).map(Buffer::revision);
        if (words.is_empty() && !owed.none) || now != Some(owed.revision) {
            return None;
        }
        let (items, typed) = (app.state_suggest(owed.id, owed.at, owed.forced, words)).ok()?;
        Some(suggestions(owed.id, items, typed, false))
    }

    fn give_task(
        &mut self,
        app: &mut App,
        give: cellix_wire::review::todos::Give,
    ) -> Result<String, String> {
        use cellix_wire::review::todos::GiveFrom;
        if !self.compass.offered_giver(&give) || !give.offered_by(&app.state_givers()) {
            return Err("Choose who to give it to again. The available agents changed".into());
        }
        let to = App::state_give_target(give.recipient.to)?;
        let card = match &give.from {
            GiveFrom::Comment { id, revision, .. } => self.comments.todo_card(*id, *revision),
            _ => None,
        };
        let reviewed = match &give.from {
            GiveFrom::Row { .. } => None,
            GiveFrom::Dialog { fields, .. } | GiveFrom::Comment { fields, .. } => {
                Some((fields.title.clone(), fields.description.clone()))
            }
        };
        let saved = reviewed.is_some();
        let id = self
            .todos
            .as_mut()
            .ok_or("To-dos unavailable")?
            .for_give(app, give.from, card)?;
        // A successful save has consumed the dialog, even if the agent
        // cannot start. Retrying that save would create a duplicate task.
        match app.give_checked_task(id, to, reviewed) {
            Ok(Some(note)) => Ok(note),
            Ok(None) => Ok("Check the assignment in Manage harness".into()),
            Err(why) if saved => Ok(format!("To-do saved. {why}")),
            Err(why) => Err(why),
        }
    }

    /// Takes an action under this client's view. Edits are moved past others' edits made
    /// since the revision it was composed against. One on a file is refused while a page this
    /// window last showed hides it (`App::file_hidden`).
    pub fn act(&mut self, app: &mut App, shared: &mut Shared, act: Act) {
        let origins = &mut shared.origins;
        if act.epoch != self.epoch || act.serial <= self.through {
            return;
        }
        self.through = act.serial;
        let edited = matches!(
            act.action,
            Action::Edit { .. } | Action::Typed { .. } | Action::Marked { .. }
        );
        let id = act.target;
        // The person's own act in this window: a question it puts stands in front of one up.
        let bidden = app.bid(true);
        let (act, stood) = stand_at(app, origins, self.key, act);
        let (stood, misplaced) = match stood {
            Ok(stood) => (stood, None),
            Err(why) => (None, Some(why)),
        };
        let was = app.state_buffer(id).map(|b| b.revision());
        let result = match act.action.clone() {
            _ if misplaced.is_some() => Err((Outcome::Conflict, misplaced.unwrap_or_default())),
            Action::CountWords(spans) if self.facts => {
                if self.watched.contains_key(&id) {
                    let selected = app.state_selected_words(id, act.revision, spans.as_deref());
                    self.words = Some((
                        id,
                        Words {
                            serial: act.serial,
                            revision: act.revision,
                            selected,
                            total: 0,
                            paper: false,
                        },
                    ));
                    self.words_due = true;
                }
                Ok(())
            }
            Action::Typed { .. } if !self.typing => Err((
                Outcome::Rejected,
                "This workspace does not support grouped typing".into(),
            )),
            Action::Edit { .. } | Action::Typed { .. } if app.state_tracks(id) => Err((
                Outcome::Conflict,
                "Track Changes is on. Check the document and try again".into(),
            )),
            Action::Edit { .. } | Action::Typed { .. } | Action::Marked { .. }
                if self
                    .watched
                    .get(&id)
                    .is_some_and(|w| act.revision < w.vim_conflict) =>
            {
                Err((
                    Outcome::Conflict,
                    "The file changed before that Vim edit. Check the text and try again".into(),
                ))
            }
            Action::Edit { at, remove, insert }
            | Action::Marked { at, remove, insert }
            | Action::Typed {
                at, remove, insert, ..
            } => {
                let previous = self.last_typed.take();
                rebase(app, origins, self.key, &act, at, remove)
                    .map_err(|why| (Outcome::Conflict, why))
                    .and_then(|at| {
                        let typed = matches!(act.action, Action::Typed { .. })
                            && insert.chars().count() == 1
                            && !insert.contains([' ', '\n', '\r']);
                        // A letter can have been sent before the previous one was
                        // acknowledged. Check the actual revision after rebasing.
                        let append = typed
                            && remove == 0
                            && previous.is_some_and(|last| last.continues(app, &act, at));
                        app.state_edit_group(id, at, remove, &insert, append)
                            .map_err(|why| (Outcome::Rejected, why))?;
                        if let Some(buffer) = app.state_buffer(id) {
                            origins.note(id, buffer.revision(), self.key, act.serial);
                            if typed {
                                self.last_typed = Some(Keystroke {
                                    id,
                                    revision: buffer.revision(),
                                    serial: act.serial,
                                    end: at + insert.len() as u64,
                                });
                            }
                        }
                        Ok(())
                    })
            }
            Action::Save => {
                let before = app.take_said();
                let done = app.state_save(id).map_err(|why| (Outcome::Rejected, why));
                let said = app.take_said();
                app.say(before);
                if !said.is_empty() {
                    self.tell(said);
                }
                done
            }
            Action::ReviewFile { list, index }
                if self.review.lists && matches!(self.shows.over(), Some(Over::Review)) =>
            {
                self.review
                    .select(app, id, act.revision, list, index)
                    .map_err(|why| (Outcome::Conflict, why))
            }
            Action::ReviewList { list, press }
                if self.review.around && matches!(self.shows.over(), Some(Over::Review)) =>
            {
                let before = app.take_said();
                let done = (self.review.listed(app, id, list))
                    .and_then(|()| app.state_review_list(press))
                    .map_err(|why| (Outcome::Conflict, why));
                let said = app.take_said();
                app.say(before);
                if !said.is_empty() {
                    self.tell(said);
                }
                done
            }
            Action::Comment {
                thread,
                press: cellix_wire::comments::Press::Deliver { to, what },
            } if id == cellix_wire::state::COMMENTS && self.shows.over().is_none() => self
                .comments
                .deliver(
                    app,
                    self.shell.as_ref(),
                    &self.programs.sizes,
                    (act.serial, act.revision),
                    thread,
                    (to, what),
                )
                .map_err(|why| (Outcome::Conflict, why)),
            // Discuss writes beside the Brief. Only the draft operations
            // may pass through that page, with the usual per-link checks.
            Action::Comment { thread, press }
                if id == cellix_wire::state::COMMENTS
                    && (self.shows.over().is_none()
                        || self.compass.sidebar
                            && self.shows.over() == Some(Over::Compass)
                            && matches!(
                                press,
                                cellix_wire::comments::Press::BeginDraft(_)
                                    | cellix_wire::comments::Press::CancelDraft(_)
                                    | cellix_wire::comments::Press::SaveDetached { .. }
                                    | cellix_wire::comments::Press::Write { .. }
                            )) =>
            {
                let write = matches!(
                    press,
                    cellix_wire::comments::Press::Write { .. }
                        | cellix_wire::comments::Press::SaveDetached { .. }
                        | cellix_wire::comments::Press::MakeTodo { .. }
                );
                let result = self.comments.press(app, thread, act.revision, press);
                // A delta through a serial includes rejected actions too.
                // Keep the text until an explicit success follows the batch.
                if write && result.is_ok() {
                    self.replies.push(Reply {
                        serial: act.serial,
                        revision: act.revision,
                        outcome: Outcome::Done,
                        correction: None,
                        refused: None,
                    });
                }
                result.map_err(|why| (Outcome::Rejected, why))
            }
            Action::WatchPorts(open) if self.ports && id == cellix_wire::state::SHELL => {
                app.watch_state_ports(open);
                Ok(())
            }
            Action::WatchAgents(open) if self.agents && id == SHELL => {
                self.offered = None;
                app.watch_state_agents(open);
                Ok(())
            }
            Action::Agents { press, menu }
                if self.agents && id == SHELL && app.state_question().is_none() =>
            {
                self.offered = None;
                let sent = self
                    .shell
                    .as_ref()
                    .and_then(|shell| shell.agents.as_deref());
                match sent.filter(|_| app.view.state_agents) {
                    None => Err((Outcome::Conflict, "Open the list of agents again".into())),
                    Some(sent) => (app.state_agents_press(sent, press, menu))
                        .map(|items| {
                            if let Some(items) = items {
                                let rows = crate::app::state_agents::said(&items);
                                let serial = act.serial;
                                let menu = cellix_wire::agents_list::Menu { serial, rows };
                                self.programs.pending.push(Change::Menu(menu));
                                self.offered = Some((serial, items));
                            }
                        })
                        .map_err(|why| (Outcome::Conflict, why)),
                }
            }
            Action::PickMenu { serial, path }
                if self.agents && id == SHELL && app.state_question().is_none() =>
            {
                let before = app.take_said();
                let done = (self.offered.take_if(|(of, _)| *of == serial))
                    .ok_or_else(|| "Open the menu again".to_string())
                    .and_then(|(_, items)| app.pick_state_menu(&items, &path));
                let said = app.take_said();
                app.say(before);
                if !said.is_empty() {
                    self.tell(said);
                }
                done.map_err(|why| (Outcome::Rejected, why))
            }
            Action::Folders(press)
                if self.agents
                    && id == SHELL
                    && self.opened_workspace.is_none()
                    && app.state_question().is_none() =>
            {
                let done = (self.folders).press(act.serial, press, || app.folder_palette());
                done.map(|done| match done {
                    Ok(list) => self.programs.pending.push(Change::Folders(list)),
                    Err(chosen) => {
                        let (request, note) = chosen.request();
                        self.opened_workspace = Some(crate::app::App::workspace_ask(request));
                        if let Some(note) = note {
                            self.tell(note);
                        }
                    }
                })
                .map_err(|why| (Outcome::Rejected, why))
            }
            Action::Task(press) if self.agents && id == SHELL => {
                use cellix_wire::task::Press;
                if matches!(*press, Press::Open(_) | Press::Close) {
                    self.task = None;
                }
                let before = app.take_said();
                let done = app.state_task_press(*press);
                // Why a turn can't be undone or reviewed is said, not refused.
                let said = app.take_said();
                app.say(before);
                if !said.is_empty() {
                    self.tell(said);
                }
                done.map(|opened| {
                    if let Some((id, line)) = opened {
                        self.programs.pending.push(Change::Opened { id, line });
                    }
                })
                .map_err(|why| (Outcome::Rejected, why))
            }
            Action::Problems(press) if self.agents && id == SHELL => {
                use crate::app::problems::Pressed;
                let done = app.state_problem_press(press);
                done.and_then(|done| match done {
                    Pressed::Nothing => Ok(()),
                    Pressed::Opened(id, line) => {
                        let line = Some(line.saturating_add(1));
                        self.programs.pending.push(Change::Opened { id, line });
                        Ok(())
                    }
                    Pressed::Asked(draft, about) => self.comments.hold(app, draft, about),
                })
                .map_err(|why| (Outcome::Rejected, why))
            }
            Action::Branches(press)
                if self.agents && id == SHELL && app.state_question().is_none() =>
            {
                use cellix_wire::branches::{List, Press};
                let before = app.take_said();
                let done = match press {
                    Press::List => {
                        let list = List {
                            serial: act.serial,
                            rows: app.branch_rows(),
                        };
                        self.programs.pending.push(Change::Branches(list));
                        Ok(())
                    }
                    Press::Switch(name) => app.state_branch(&name, false),
                    Press::New(name) => app.state_branch(name.trim(), true),
                    Press::Unknown => Err("Update the server to do that with branches".into()),
                };
                let said = app.take_said();
                app.say(before);
                if !said.is_empty() {
                    self.tell(said);
                }
                done.map_err(|why| (Outcome::Rejected, why))
            }
            Action::Explorer(press)
                if self.agents
                    && id == cellix_wire::state::TREE
                    && app.state_question().is_none() =>
            {
                let before = app.take_said();
                let done = app.state_explorer_press(press).map(|made| {
                    if let Some(id) = made {
                        let opened = Change::Opened { id, line: None };
                        self.programs.pending.push(opened);
                    }
                });
                let said = app.take_said();
                app.say(before);
                if !said.is_empty() {
                    self.tell(said);
                }
                done.map_err(|why| (Outcome::Rejected, why))
            }
            Action::Offer(answer) if self.agents => {
                let before = app.take_said();
                let done = app.state_offer_answer(id, &answer);
                let said = app.take_said();
                app.say(before);
                if !said.is_empty() {
                    self.tell(said);
                }
                done.map_err(|why| (Outcome::Rejected, why))
            }
            Action::CommentOutput { output, text, kind } => app
                .state_comment_output(id, &output, text, kind)
                .map(|()| {
                    self.replies.push(Reply {
                        serial: act.serial,
                        revision: act.revision,
                        outcome: Outcome::Done,
                        correction: None,
                        refused: None,
                    });
                })
                .map_err(|why| (Outcome::Rejected, why)),
            Action::MoveTab(before) => app
                .state_move_tab(id, before)
                .map_err(|why| (Outcome::Rejected, why)),
            Action::Timeline(press) if self.agents => self
                .timeline_press(app, id, press)
                .map_err(|why| (Outcome::Rejected, why)),
            Action::Map(rows) if self.agents && (rows == 0 || app.state_mapped(id).is_some()) => {
                self.maps.ask(id, rows);
                Ok(())
            }
            Action::Synctex(press) if self.agents => app
                .state_synctex(id, press)
                .map(|went| {
                    use crate::app::state_synctex::Went;
                    self.programs.pending.push(match went {
                        Went::Pdf(shown) => Change::Synctex(shown),
                        Went::Source(id, line) => Change::Opened {
                            id,
                            line: Some(line),
                        },
                    });
                })
                .map_err(|why| (Outcome::Rejected, why)),
            Action::Turns(press) if self.agents && app.state_question().is_none() => {
                let running = self.turns.running();
                let done = app.state_turns(&mut self.turns, (id, act.serial), press);
                if running != self.turns.running() {
                    self.programs
                        .pending
                        .push(Change::Turns(cellix_wire::turns::Told {
                            running: self.turns.running(),
                            list: None,
                        }));
                }
                done.map(|came| self.turns_came(came))
                    .map_err(|why| (Outcome::Rejected, why))
            }
            Action::Context(press) if self.agents && id == SHELL => self
                .context_press(app, press)
                .map_err(|why| (Outcome::Rejected, why)),
            Action::Name(press) if self.agents && app.state_question().is_none() => {
                use crate::app::report::Named;
                let before = app.take_said();
                let done = app.state_name(id, press).map(|named| match named {
                    Named::Nothing => {}
                    Named::Offer(name) => {
                        let serial = act.serial;
                        self.programs
                            .pending
                            .push(Change::ReviewName { serial, name });
                    }
                    Named::Menu(items) => {
                        let (serial, rows) = (act.serial, crate::app::state_agents::said(&items));
                        let menu = cellix_wire::agents_list::Menu { serial, rows };
                        self.programs.pending.push(Change::Menu(menu));
                        self.offered = Some((serial, items));
                    }
                });
                let said = app.take_said();
                app.say(before);
                if !said.is_empty() {
                    self.tell(said);
                }
                done.map_err(|why| (Outcome::Rejected, why))
            }
            Action::Git(press)
                if self.agents
                    && app.state_question().is_none()
                    && matches!(self.shows.over(), None | Some(Over::Review)) =>
            {
                use cellix_wire::git::{List, Press};
                let before = app.take_said();
                let done = match press {
                    Press::Pick { list, index } => match self.git_offer.take() {
                        Some((of, offer)) if of == list => {
                            app.state_git_pick(offer, index as usize)
                        }
                        _ => Err("That list is gone. Open it again".into()),
                    },
                    Press::Stashes(_) | Press::History | Press::Compare { .. } => {
                        app.state_git_list(id, &press).map(|(hint, rows, offer)| {
                            self.git_offer = Some((act.serial, offer));
                            let serial = act.serial;
                            let list = List { serial, hint, rows };
                            self.programs.pending.push(Change::Git(list));
                        })
                    }
                    press => app.state_git(id, act.revision, press).map(|line| {
                        if line.is_some() {
                            self.programs.pending.push(Change::Opened { id, line });
                        }
                    }),
                };
                let said = app.take_said();
                app.say(before);
                if !said.is_empty() {
                    self.tell(said);
                }
                done.map_err(|why| (Outcome::Rejected, why))
            }
            Action::StartPage(press)
                if self.agents
                    && id == SHELL
                    && self.opened_workspace.is_none()
                    && app.state_question().is_none() =>
            {
                use crate::app::start_page::Opened;
                let sent = self.shell.as_ref().and_then(|s| s.start.as_deref());
                app.state_start_press(sent, press)
                    .and_then(|opened| {
                        match opened {
                            Opened::Nothing => {}
                            Opened::Workspace(request) => {
                                self.opened_workspace =
                                    Some(crate::app::App::workspace_ask(request));
                            }
                            Opened::Path(path) => {
                                let id = app
                                    .state_id_of(&path)
                                    .ok_or("That file could not be opened as text")?;
                                let opened = Change::Opened { id, line: None };
                                self.programs.pending.push(opened);
                            }
                        }
                        Ok(())
                    })
                    .map_err(|why| (Outcome::Rejected, why))
            }
            Action::Consent { card, choice, ms } if self.agents && id == SHELL => {
                let stood = std::time::Duration::from_millis(u64::from(ms));
                app.state_consent(&card, choice, stood)
                    .map_err(|why| (Outcome::Conflict, why))
            }
            Action::Port { row, action } if self.ports && id == cellix_wire::state::SHELL => {
                let sent = self.shell.as_ref().and_then(|shell| shell.ports.as_ref());
                if !app.view.state_ports
                    || !sent.is_some_and(|rows| rows.contains(&row))
                    || !row.actions().contains(&action)
                    || !row.can(action)
                    || !app.port_rows().contains(&row)
                {
                    Err((
                        Outcome::Conflict,
                        "The port changed. Check its address again".into(),
                    ))
                } else {
                    app.port_act(row.id, action);
                    Ok(())
                }
            }
            Action::Plan { seen, decision, ms } if self.plans => {
                let sent = self.shell.as_ref().and_then(|shell| shell.plan.as_deref());
                if self.shows.over().is_some()
                    || u128::from(ms) < cellix_components::state::window::QUESTION_WAIT.as_millis()
                    || seen.document != id
                    || seen.revision != act.revision
                    || sent != Some(&*seen)
                    || self.watched.get(&id).and_then(|watch| watch.revision) != Some(act.revision)
                {
                    Err((
                        Outcome::Conflict,
                        "Review the current plan before answering".into(),
                    ))
                } else {
                    self.plan_action(app, act.serial, seen, decision)
                        .map_err(|why| (Outcome::Conflict, why))
                }
            }
            Action::Setup(press) if self.setup.on && id == SETUP => {
                self.setup.act(app, act.revision, Some(*press))
            }
            Action::Close
                if self.preview.is_some()
                    && self
                        .shell
                        .as_ref()
                        .and_then(|s| s.preview.as_ref())
                        .is_some_and(|shown| shown.id == id) =>
            {
                if app.state_image_id() == Some(id) {
                    app.view.state_image = None;
                    Ok(())
                } else {
                    Err((
                        Outcome::Conflict,
                        "The preview changed. Check it before closing.".into(),
                    ))
                }
            }
            Action::Close if self.setup.on && id == SETUP => {
                self.setup.act(app, act.revision, None)
            }
            // 1.37's Settings page, put away in the window that shows it.
            Action::Close if self.settings.on() && id == SETTINGS => {
                app.state_settings_close();
                self.settings.close();
                self.shows.settings = false;
                Ok(())
            }
            // 1.49's Review, closed in the window that shows it.
            Action::Close if self.review.shows(id) => {
                app.state_close_review();
                self.reviewers = None;
                self.review.close();
                self.shows.closed_review(id);
                Ok(())
            }
            // Compass's page, closed in the window that shows it (1.49).
            Action::Close if self.compass.on() && id == COMPASS => {
                app.set_compass_visible(false);
                self.shows.closed_compass();
                Ok(())
            }
            Action::Close => app
                .state_close(
                    id,
                    self.tree.on()
                        && self.shell.as_ref().is_some_and(|shell| {
                            shell.tabs.iter().any(|tab| tab.id == id && tab.dirty)
                        }),
                )
                .map(|message| {
                    if let Some(words) = message {
                        self.tell(words);
                    }
                })
                .map_err(|why| (Outcome::Rejected, why)),
            Action::Open(name) => app
                .state_open(&name)
                .map(|id| {
                    if self.preview.is_some() && app.state_image_id() == Some(id) {
                        self.programs
                            .pending
                            .push(Change::Opened { id, line: None });
                    }
                })
                .map_err(|why| (Outcome::Rejected, why)),
            // 1.16's actions, from a window that reads 1.16's kinds alone.
            Action::Command(_)
            | Action::Discard
            | Action::Answer(_)
            | Action::AnswerSeen { .. }
                if !self.tree.on() =>
            {
                Err((Outcome::Rejected, "Not something this server does".into()))
            }
            Action::Command(command) if command == "toggle_word_wrap" && !self.wrap => {
                Err((Outcome::Rejected, "This window cannot wrap lines".into()))
            }
            // It would change what every window shows, and this one couldn't show it.
            Action::Command(command) if command == "markdown_preview" && !self.wrap => Err((
                Outcome::Rejected,
                "This window shows only the source".into(),
            )),
            // 1.49's Review, for a window that reads its page.
            Action::Command(command)
                if !self.review.on()
                    && cellix_components::commands::by_id(&command)
                        .is_some_and(cellix_components::commands::on_review) =>
            {
                Err((Outcome::Rejected, "Not something this server does".into()))
            }
            Action::Command(command)
                if command == "compass_catch_up"
                    && self.compass.sidebar
                    && id == SHELL
                    && app.can_run(cellix_input::Command::CompassCatchUp) =>
            {
                app.state_catch_up();
                self.compass.pressed();
                Ok(())
            }
            Action::Command(command) if command == "compass_all_projects" => {
                if self.compass.sidebar
                    && id == SHELL
                    && app.can_run(cellix_input::Command::CompassAllProjects)
                    && self.opened_workspace.is_none()
                {
                    self.opened_workspace = Some(cellix_wire::WorkspaceAsk::Above(
                        cellix_wire::AboveTab::Projects,
                    ));
                    Ok(())
                } else {
                    Err((
                        Outcome::Rejected,
                        "All projects isn't available in this window".into(),
                    ))
                }
            }
            Action::Command(command)
                if matches!(
                    command.as_str(),
                    "show_machine"
                        | "show_inbox"
                        | "show_workspaces"
                        | "next_workspace"
                        | "previous_workspace"
                ) =>
            {
                use cellix_input::Command;
                use cellix_wire::AboveTab;
                use cellix_wire::WorkspaceAsk::{Above, Next, Previous};
                let (does, ask, why) = match command.as_str() {
                    "show_machine" => (
                        Command::ShowMachine,
                        Above(AboveTab::Machine),
                        "Machine isn't available in this window",
                    ),
                    "show_inbox" => (
                        Command::ShowInbox,
                        Above(AboveTab::Notifications),
                        "Notifications isn't available in this window",
                    ),
                    "show_workspaces" => (
                        Command::ShowWorkspaces,
                        Above(AboveTab::Workspaces),
                        "Workspaces isn't available in this window",
                    ),
                    "next_workspace" => (
                        Command::NextWorkspace,
                        Next,
                        "This is the only workspace open",
                    ),
                    _ => (
                        Command::PreviousWorkspace,
                        Previous,
                        "This is the only workspace open",
                    ),
                };
                if (does != Command::ShowMachine || self.machine.is_some())
                    && id == SHELL
                    && app.can_run(does)
                    && self.opened_workspace.is_none()
                {
                    self.opened_workspace = Some(ask);
                    Ok(())
                } else {
                    Err((Outcome::Rejected, why.into()))
                }
            }
            Action::Ask(ask) if self.bitmap_minor >= cellix_wire::ask::SINCE => {
                let previewed = self.preview.as_ref().and_then(|p| p.showing(id));
                if matches!(ask, cellix_wire::ask::Ask::Page { .. })
                    && previewed != Some(act.revision)
                {
                    let why = "The PDF changed. Select the words again";
                    Err((Outcome::Conflict, why.into()))
                } else if !self.watched.contains_key(&id)
                    && previewed.is_none()
                    && app.state_session(id).is_none()
                    && !matches!(ask, cellix_wire::ask::Ask::Follow { .. })
                {
                    Err((Outcome::Rejected, "That file isn't in view".into()))
                } else {
                    self.ask
                        .act(app, &act, ask)
                        .map(|change| self.programs.pending.push(change))
                        .map_err(|why| (Outcome::Rejected, why))
                }
            }
            Action::CancelAsk { turn } if self.bitmap_minor >= cellix_wire::ask::SINCE => self
                .ask
                .cancel(id, turn)
                .map_err(|why| (Outcome::Rejected, why)),
            Action::Browsing { clear } if self.wrap => {
                let before = app.take_said();
                app.state_press_browsing(clear);
                let said = app.take_said();
                app.say(before);
                if !said.is_empty() {
                    self.tell(said);
                }
                Ok(())
            }
            Action::Standing { from, to } if self.wrap => {
                app.state_standing(id, act.revision, (from, to));
                Ok(())
            }
            Action::Mention { from, to } if self.wrap => app
                .state_mention(id, act.revision, from, to)
                .map_err(|why| (Outcome::Rejected, why)),
            Action::PageLink { at, copy } if self.wrap => app
                .state_page_link(id, act.revision, at, copy)
                .map(|change| self.programs.pending.extend(change))
                .map_err(|why| (Outcome::Rejected, why)),
            Action::Cells(press) if self.notebooks => app
                .state_cells(id, press)
                .map_err(|why| (Outcome::Rejected, why)),
            // The whole chat of the agent whose tab asked, in the window that did.
            Action::Command(command)
                if command == "open_transcript" && app.state_session(id).is_some() =>
            {
                let before = app.take_said();
                if let Some(id) = app.state_open_transcript(id) {
                    (self.programs.pending).push(Change::Opened { id, line: None });
                }
                let said = app.take_said();
                app.say(before);
                if !said.is_empty() {
                    self.tell(said);
                }
                Ok(())
            }
            // Nothing else in the window shows what these came to, so what App says is passed on.
            Action::Command(command)
                if cellix_components::commands::by_id(&command).is_some_and(|command| {
                    cellix_components::commands::on_machine(command)
                        || cellix_components::commands::says(command)
                }) =>
            {
                let before = app.take_said();
                let done = app.state_command(id, &command, act.revision);
                let said = app.take_said();
                app.say(before);
                if !said.is_empty() {
                    self.tell(said);
                }
                // Try a Document Review opens its exercise, in this window alone.
                if let Some(request) = app.take_workspace_request() {
                    self.opened_workspace = Some(App::workspace_ask(request));
                }
                done.map_err(|why| (Outcome::Rejected, why))
            }
            Action::Command(command) => app
                .state_command(id, &command, act.revision)
                .map_err(|why| (Outcome::Rejected, why)),
            // Only ever the answer to a question this window was told of.
            Action::Discard => (app.state_discard_request(id, act.revision))
                .and_then(|asked| match asked {
                    None => Ok(()),
                    Some((question, button)) => {
                        let told = self.tree.sent(question);
                        let told = told.ok_or("You haven't been asked about that file yet")?;
                        app.state_answer(question, button, Stood::SentAt(Some(told)))
                    }
                })
                .map_err(|why| (Outcome::Rejected, why)),
            // Timed by the server's clock from when this window was told of the question.
            Action::Answer(index) => app
                .state_answer(id, index, Stood::SentAt(self.tree.sent(id)))
                .map_err(|why| (Outcome::Rejected, why)),
            // Timed by the window's own clock, as it read the key or press (1.35).
            Action::AnswerSeen { index, ms }
                if self.source.as_ref().is_some_and(|s| s.asked(id)) =>
            {
                self.source
                    .as_mut()
                    .unwrap()
                    .answer(app, index, ms, &mut self.programs.pending)
                    .map_err(|why| (Outcome::Rejected, why))
            }
            Action::AnswerSeen { index, ms }
                if self.tasks.as_ref().is_some_and(|t| t.asked(id)) =>
            {
                self.tasks
                    .as_mut()
                    .unwrap()
                    .answer(app, index, ms, &mut self.programs.pending)
                    .map_err(|why| (Outcome::Rejected, why))
            }
            Action::AnswerSeen { index, ms }
                if self.comments.asked(id) && self.shows.over().is_none() =>
            {
                self.comments
                    .answer(app, index, ms)
                    .map_err(|why| (Outcome::Rejected, why))
            }
            Action::AnswerSeen { index, ms } if self.compass.asked_stop(id) => self
                .compass
                .answer_stop(app, index, ms, &mut self.programs.pending)
                .map_err(|why| (Outcome::Rejected, why)),
            Action::AnswerSeen { index, ms } => app
                .state_answer(
                    id,
                    index,
                    Stood::Window(std::time::Duration::from_millis(u64::from(ms))),
                )
                .map_err(|why| (Outcome::Rejected, why)),
            Action::Acp { generation, press } => self
                .programs
                .conversation(id, &press)
                .filter(|(chat, _)| {
                    chat.controls
                        .as_ref()
                        .is_some_and(|shown| shown.generation == generation)
                })
                .ok_or_else(|| (Outcome::Rejected, "This conversation has changed".into()))
                .and_then(|(chat, since)| {
                    app.state_acp(id, chat, since, press)
                        .map_err(|why| (Outcome::Rejected, why))
                }),
            Action::Revive(button) => (self.programs.stopped(id))
                .ok_or_else(|| "That was already brought back or closed".into())
                .and_then(|card| app.state_revive(id, card, &button))
                .map_err(|why| (Outcome::Rejected, why)),
            // 1.30's input to a program, from a window that reads programs.
            Action::Key { .. }
            | Action::Paste(_)
            | Action::DropFile(_)
            | Action::Mouse { .. }
            | Action::Resize { .. }
            | Action::Focus(_)
                if self.programs.on() =>
            {
                if let Action::Resize { columns, rows } = act.action {
                    self.programs.sizes.insert(id, (columns, rows));
                }
                let result = app.state_program_act(id, &act.action, &self.programs.sizes);
                if matches!(act.action, Action::DropFile(_)) && result.is_ok() {
                    self.replies.push(Reply {
                        serial: act.serial,
                        revision: 0,
                        outcome: Outcome::Done,
                        correction: None,
                        refused: None,
                    });
                }
                result.map_err(|why| (Outcome::Rejected, why))
            }
            Action::Worktree(press) if self.worktrees && id == SHELL => self
                .worktree_press(app, act.serial, press)
                .map_err(|why| (Outcome::Rejected, why)),
            Action::GiveTodo(give)
                if id == SHELL && self.todo_give && app.state_question().is_none() =>
            {
                self.give_task(app, *give)
                    .map(|note| {
                        self.programs
                            .pending
                            .push(Change::TodoGiven(act.serial, note))
                    })
                    .map_err(|why| (Outcome::Rejected, why))
            }
            Action::EditTodo(edit)
                if id == SHELL && self.todo_forms && app.state_question().is_none() =>
            {
                self.todos
                    .as_mut()
                    .unwrap()
                    .edit(app, act.serial, edit)
                    .map(|result| {
                        if let Some(dialog) = result {
                            self.programs.pending.push(dialog);
                        } else {
                            self.replies.push(Reply {
                                serial: act.serial,
                                revision: 0,
                                correction: None,
                                refused: None,
                                outcome: Outcome::Done,
                            });
                        }
                    })
                    .map_err(|why| (Outcome::Rejected, why))
            }
            Action::Todo(press)
                if id == SHELL
                    && self.todos.is_some()
                    && (matches!(press, cellix_wire::review::todos::Press::Watch(_))
                        || app.state_question().is_none()) =>
            {
                self.todos
                    .as_mut()
                    .unwrap()
                    .press(app, press)
                    .map_err(|why| (Outcome::Rejected, why))
            }
            Action::OpenRecent(press)
                if id == SHELL
                    && self.recent.is_some()
                    && self.opened_workspace.is_none()
                    && app.state_question().is_none() =>
            {
                self.recent
                    .as_mut()
                    .unwrap()
                    .press(app, act.serial, press, &mut self.programs.pending)
                    .map(|request| self.opened_workspace = request)
                    .map_err(|why| (Outcome::Rejected, why))
            }
            Action::ProjectTask(press, size)
                if id == SHELL && self.tasks.is_some() && app.state_question().is_none() =>
            {
                self.tasks
                    .as_mut()
                    .unwrap()
                    .press(app, act.serial, press, size, &mut self.programs.pending)
                    .map_err(|why| (Outcome::Rejected, why))
            }
            Action::OpenInBrowser(at) if id != SHELL && app.state_question().is_none() => app
                .state_open_in_browser(id, act.revision, at)
                .map_err(|why| (Outcome::Rejected, why)),
            Action::StartProgram(press)
                if self.start_menu && id == SHELL && app.state_question().is_none() =>
            {
                use cellix_wire::state::StartPress;
                match press {
                    StartPress::List => {
                        let offer = app.starters(act.serial);
                        self.programs.pending.push(Change::Starters(offer.shown()));
                        self.starters = Some(offer);
                        Ok(())
                    }
                    StartPress::Pick { serial, index } => self
                        .starters
                        .take_if(|shown| shown.serial == serial)
                        .ok_or_else(|| "Open the + menu again".to_string())
                        .and_then(|shown| app.pick_starter(shown, index))
                        .map_err(|why| (Outcome::Rejected, why)),
                }
            }
            Action::Layouts(press) if self.layouts && id == SHELL => app
                .state_layouts_press(press)
                .map_err(|why| (Outcome::Rejected, why)),
            Action::ReviewWith(press) if self.review_with && id == SHELL => self
                .review_with_agent(app, act.serial, press)
                .map_err(|why| (Outcome::Rejected, why)),
            // 1.52's presses on Review's page, while that's what the window shows.
            Action::Review(press) if self.review.presses => match self.shows.over() {
                Some(Over::Review) => self.review.press(app, (id, act.revision), press),
                _ => Err((Outcome::Rejected, REVIEW_BEHIND.into())),
            },
            // 1.37's presses on the Settings page, from a window that draws it.
            Action::Settings(press) if self.settings.on() && id == SETTINGS => {
                use cellix_wire::settings::Press;
                let save = matches!(press, Press::SaveAgent { .. });
                if (save || matches!(press, Press::SetAgent { .. })) && !self.agent_form {
                    Err((
                        Outcome::Rejected,
                        "This window cannot change agent settings".into(),
                    ))
                } else {
                    let result =
                        app.state_settings_press(&press, self.rows_checked.then_some(act.revision));
                    if save && result.is_ok() {
                        self.replies.push(Reply {
                            serial: act.serial,
                            revision: act.revision,
                            outcome: Outcome::Done,
                            correction: None,
                            refused: None,
                        });
                    }
                    result.map_err(|why| (Outcome::Rejected, why))
                }
            }
            Action::Compass(ref press)
                if id == COMPASS
                    && self.compass.sidebar
                    && !self.compass.current(app, act.revision, press) =>
            {
                self.compass.pressed();
                Err((
                    Outcome::Conflict,
                    "Compass changed. Look again before acting".into(),
                ))
            }
            Action::Compass(cellix_wire::compass::Press::Chart(watch))
                if id == COMPASS
                    && self.compass.sidebar
                    && (self.shows.compass || watch.is_none()) =>
            {
                self.compass
                    .chart(watch)
                    .map_err(|why| (Outcome::Rejected, why))
            }
            Action::Compass(cellix_wire::compass::Press::CatchUpStop)
                if id == COMPASS && self.compass.sidebar =>
            {
                self.compass
                    .stop(app, &mut self.programs.pending)
                    .map_err(|why| (Outcome::Rejected, why))
            }
            Action::Compass(cellix_wire::compass::Press::AskAll { root, yes })
                if id == COMPASS && self.compass.sidebar && self.shows.compass =>
            {
                self.compass
                    .ask_all(root, yes, act.serial)
                    .map_err(|why| (Outcome::Rejected, why))
            }
            Action::Compass(cellix_wire::compass::Press::AnswerAll { asked, confirm })
                if id == COMPASS && self.compass.sidebar && self.shows.compass =>
            {
                self.compass
                    .answer_all(app, asked, confirm)
                    .map_err(|why| (Outcome::Rejected, why))
            }
            Action::Compass(cellix_wire::compass::Press::Discuss {
                root,
                id: rec,
                number,
            }) if id == COMPASS && self.compass.sidebar && self.shows.compass => self
                .comments
                .discuss(app, &root, &rec, number)
                .map_err(|why| (Outcome::Rejected, why)),
            Action::Compass(cellix_wire::compass::Press::Brief {
                root,
                preview,
                press: cellix_wire::compass::BriefPress::Evidence(link),
            }) if id == COMPASS && self.compass.sidebar => {
                self.compass.pressed();
                app.state_brief_evidence(&root, preview, &link)
                    .map(|(id, line)| self.programs.pending.push(Change::Opened { id, line }))
                    .map_err(|why| (Outcome::Rejected, why))
            }
            Action::Compass(cellix_wire::compass::Press::Ask(question))
                if id == COMPASS && self.compass.sidebar =>
            {
                self.compass.pressed();
                app.try_ask_compass(&question)
                    .map(|()| {
                        self.replies.push(Reply {
                            serial: act.serial,
                            revision: act.revision,
                            outcome: Outcome::Done,
                            correction: None,
                            refused: None,
                        })
                    })
                    .map_err(|why| (Outcome::Rejected, why))
            }
            // 1.32's presses in Compass, from a window that reads it.
            // 1.38's Open from Compass: what it opened goes to this window.
            Action::Compass(cellix_wire::compass::Press::Open {
                root,
                file,
                line,
                evidence,
            }) if self.compass.on() && id == COMPASS => {
                if !self.compass_opens {
                    Err((Outcome::Rejected, "Not something this server does".into()))
                } else {
                    self.compass.pressed();
                    app.state_compass_open(&root, &file, evidence)
                        .map(|(opened, at)| {
                            let line = line.or(at);
                            (self.programs.pending).push(Change::Opened { id: opened, line });
                        })
                        .map_err(|why| (Outcome::Rejected, why))
                }
            }
            // 1.43's figures, decoded for this window's cell and sent to it alone.
            Action::Compass(cellix_wire::compass::Press::Pictures(root))
                if self.compass.on() && id == COMPASS =>
            {
                (self.compass)
                    .want_pictures(app, &root)
                    .map_err(|why| (Outcome::Rejected, why))
            }
            Action::Compass(
                cellix_wire::compass::Press::ProjectTodo(..)
                | cellix_wire::compass::Press::ProjectRun(..),
            ) if !self.compass.sidebar => Err((
                Outcome::Rejected,
                "Update this window to plan work in Compass".into(),
            )),
            Action::Compass(press) if self.compass.on() && id == COMPASS => {
                self.compass.pressed();
                app.state_compass_press(press)
                    .map_err(|why| (Outcome::Rejected, why))
            }
            // 1.33's Ctrl+press on a program's output: what it opened goes to this window.
            Action::OpenFrom { name, line } if self.programs.on() && self.opens_from => app
                .state_open_from(id, &name)
                .map(|opened| {
                    if let Some(opened) = opened {
                        (self.programs.pending).push(Change::Opened { id: opened, line });
                    }
                })
                .map_err(|why| (Outcome::Rejected, why)),
            Action::Remote(press) if self.remote_docs && id == SHELL => {
                if self.shows.over().is_some() || app.state_question().is_some() {
                    Err((
                        Outcome::Rejected,
                        "Finish the open question or page first".into(),
                    ))
                } else {
                    let sent = self
                        .shell
                        .as_ref()
                        .and_then(|shell| shell.remote.as_deref());
                    app.state_remote_press(act.serial, press, sent, &mut self.reading)
                        .map_err(|why| (Outcome::Rejected, why))
                }
            }
            Action::Citations => app
                .state_citations(id)
                .map(|rows| {
                    let (serial, hint) = (act.serial, "Cite".into());
                    let list = cellix_wire::git::List { serial, hint, rows };
                    self.programs.pending.push(Change::Git(list));
                })
                .map_err(|why| (Outcome::Rejected, why)),
            Action::Learn(word) => app
                .state_learn(&word)
                .map_err(|why| (Outcome::Rejected, why)),
            Action::CommentLine(note)
                if self.review.around && matches!(self.shows.over(), Some(Over::Review)) =>
            {
                let before = app.take_said();
                let done = if self.review.shown() == Some(id) && app.state_question().is_none() {
                    app.state_line_note(note)
                } else {
                    Err(crate::app::HUNK_CHANGED.to_string())
                };
                let said = app.take_said();
                app.say(before);
                if !said.is_empty() {
                    self.tell(said);
                }
                done.map(|()| {
                    self.replies.push(Reply {
                        serial: act.serial,
                        revision: act.revision,
                        outcome: Outcome::Done,
                        correction: None,
                        refused: None,
                    });
                })
                .map_err(|why| (Outcome::Conflict, why))
            }
            Action::CommentPage(note) if self.add_comments => {
                if self.shows.over().is_some()
                    || app.state_question().is_some()
                    || self.preview.as_ref().and_then(|p| p.showing(id)) != Some(act.revision)
                {
                    Err((
                        Outcome::Conflict,
                        "The PDF changed. Copy your draft and select the words again".into(),
                    ))
                } else {
                    match app.state_comment_page(id, note) {
                        Ok(said) => {
                            self.replies.push(Reply {
                                serial: act.serial,
                                revision: act.revision,
                                outcome: Outcome::Done,
                                correction: None,
                                refused: None,
                            });
                            if let Some(words) = said {
                                self.tell(words);
                            }
                            Ok(())
                        }
                        Err(why) => Err((Outcome::Rejected, why)),
                    }
                }
            }
            Action::AddComment(new) if self.add_comments => {
                if self.shows.over().is_some()
                    || app.state_question().is_some()
                    || self.watched.get(&id).and_then(|w| w.revision) != Some(act.revision)
                    || app
                        .state_buffer(id)
                        .is_none_or(|b| b.revision() != act.revision)
                {
                    Err((
                        Outcome::Conflict,
                        "The file changed. Copy your draft and select the words again".into(),
                    ))
                } else {
                    app.state_add_comment(id, new)
                        .map(|()| {
                            self.replies.push(Reply {
                                serial: act.serial,
                                revision: act.revision,
                                outcome: Outcome::Done,
                                correction: None,
                                refused: None,
                            });
                        })
                        .map_err(|why| (Outcome::Rejected, why))
                }
            }
            Action::Rewrite {
                thread,
                card,
                accept,
            } if self.multiple.is_some() && self.shows.over().is_none() => self
                .comments
                .rewrite(app, &act, thread, card, accept)
                .and_then(|(after, message)| {
                    self.multiple
                        .as_mut()
                        .unwrap()
                        .after_rewrite(app, &act, after)?;
                    self.tell(message);
                    Ok(())
                })
                .map_err(|why| (Outcome::Conflict, why)),
            Action::Carets { from, step }
                if self.multiple.is_some() && self.shows.over().is_none() =>
            {
                let multiple = self.multiple.as_mut().unwrap();
                let result = multiple.apply(app, &act, from, step);
                if let Some(message) = multiple.message.take() {
                    self.tell(message);
                }
                result.map_err(|why| (Outcome::Conflict, why))
            }
            Action::Quick(step)
                if id == SHELL
                    && (matches!(step, cellix_wire::state::Quick::Close)
                        || app.state_question().is_none())
                    && self.quick.is_some() =>
            {
                self.quick
                    .as_mut()
                    .unwrap()
                    .act(app, act.serial, step)
                    .map(|opened| self.programs.pending.extend(opened))
                    .map_err(|why| (Outcome::Rejected, why))
            }
            Action::Conflict { start, choice }
                if self.source.is_some()
                    && self.watched.contains_key(&id)
                    && self.shows.over().is_none()
                    && app.state_question().is_none() =>
            {
                app.state_conflict(id, act.revision, start, choice)
                    .map_err(|why| (Outcome::Conflict, why))
            }
            Action::Machine(press)
                if id == SHELL
                    && self.machine.is_some()
                    && app.can_run(cellix_input::Command::ShowMachine) =>
            {
                let machine = self.machine.as_mut().unwrap();
                machine.press(&mut shared.machine, press).map_err(|why| {
                    machine.reset();
                    (Outcome::Rejected, why.into())
                })
            }
            Action::WatchSource { rows } if self.source.is_some() && id == SHELL => self
                .source
                .as_mut()
                .unwrap()
                .watch(app, act.serial, rows)
                .map_err(|why| (Outcome::Rejected, why)),
            Action::AskCommit | Action::ReviewCommit { .. }
                if self.source.is_some()
                    && id == SHELL
                    && self.shows.over() == Some(Over::Review) =>
            {
                let answer = match act.action {
                    Action::ReviewCommit { offer, message } => Some((offer, message)),
                    _ => None,
                };
                self.source
                    .as_mut()
                    .unwrap()
                    .review_commit(app, act.serial, answer)
                    .map(|change| self.programs.pending.push(change))
                    .map_err(|why| (Outcome::Rejected, why))
            }
            Action::Source(press)
                if self.source.is_some()
                    && id == SHELL
                    && matches!(self.shows.over(), None | Some(Over::Review)) =>
            {
                let before = app.take_said();
                let result =
                    self.source
                        .as_mut()
                        .unwrap()
                        .press(app, act.revision, press, act.serial);
                let said = app.take_said();
                app.say(before);
                if !said.is_empty() {
                    self.tell(said);
                }
                result
                    .map(|change| self.programs.pending.extend(change))
                    .map_err(|why| (Outcome::Rejected, why))
            }
            Action::WatchOutline if self.outline.is_some() => {
                self.outline.as_mut().unwrap().watch(id);
                Ok(())
            }
            Action::PickHeading { serial, index }
                if self.outline.is_some()
                    && app.state_question().is_none()
                    && self.shows.over().is_none() =>
            {
                self.outline
                    .as_mut()
                    .unwrap()
                    .pick(app, id, serial, index)
                    .map(|opened| self.programs.pending.push(opened))
                    .map_err(|why| (Outcome::Rejected, why))
            }
            Action::SearchProject { query, replace } if self.project.is_some() && id == SHELL => {
                if replace.is_some() && (query.text.is_empty() || self.shows.over().is_some()) {
                    Err((
                        Outcome::Rejected,
                        "Return to project search to replace matches".into(),
                    ))
                } else {
                    if let Some(words) = self
                        .project
                        .as_mut()
                        .unwrap()
                        .start(app, act.serial, query, replace)
                    {
                        self.tell(words);
                    }
                    Ok(())
                }
            }
            Action::Definition { at } if self.definitions => {
                if self.shows.over().is_some()
                    || self.watched.get(&id).and_then(|w| w.revision) != Some(act.revision)
                    || app
                        .state_buffer(id)
                        .is_none_or(|b| b.revision() != act.revision)
                {
                    Err((
                        Outcome::Conflict,
                        "The file changed. Ask for the definition again".into(),
                    ))
                } else {
                    app.state_ask_definition(id, at)
                        .map(|(tag, revision)| {
                            self.definition_owed = Some(DefinitionOwed {
                                id,
                                revision,
                                tag,
                                serial: act.serial,
                            });
                        })
                        .map_err(|why| (Outcome::Rejected, why))
                }
            }
            Action::Language { at, ask } if self.language.on => {
                let now = app.state_buffer(id).map(Buffer::revision);
                let seen = self.watched.get(&id).and_then(|w| w.revision);
                if ask == cellix_wire::state::LanguageAsk::Signature {
                    // Asked with each letter, just behind its edit, and never by the person.
                    let _ = (self.language).ask(app, (id, act.revision, act.serial), at, &ask);
                    Ok(())
                } else if self.shows.over().is_some()
                    || seen != Some(act.revision)
                    || now != Some(act.revision)
                {
                    Err((Outcome::Conflict, "The file changed. Ask again".into()))
                } else {
                    (self
                        .language
                        .ask(app, (id, act.revision, act.serial), at, &ask))
                    .map_err(|why| (Outcome::Rejected, why))
                }
            }
            Action::ApplyFix { serial, index } if self.language.on => self
                .language
                .apply(app, id, serial, index)
                .map(|done| self.tell(done))
                .map_err(|why| (Outcome::Rejected, why)),
            Action::StepProblem {
                line,
                forward,
                extra,
            } if self.step_problem => {
                let buffer = app
                    .state_buffer(id)
                    .filter(|b| b.revision() == act.revision);
                if let Some(buffer) = buffer
                    && self.shows.over().is_none()
                    && self.watched.get(&id).and_then(|w| w.revision) == Some(act.revision)
                {
                    let found = buffer
                        .path()
                        .and_then(|path| app.problem_from(path, line as usize, forward, extra))
                        .map(|(line, why)| {
                            (
                                u32::try_from(line).unwrap_or(u32::MAX),
                                why.chars().take(1024).collect(),
                            )
                        });
                    self.programs.pending.push(Change::Problem {
                        serial: act.serial,
                        found,
                    });
                    Ok(())
                } else {
                    Err((
                        Outcome::Conflict,
                        "The file changed. Check its problems again".into(),
                    ))
                }
            }
            // 1.107's Find in a program this window shows.
            Action::Search {
                query,
                case,
                whole,
                regex,
            } if self.programs.searches()
                && app.state_session(id).is_some_and(|s| s.acp.is_none()) =>
            {
                let options = Options { case, whole, regex };
                if self.programs.search(id, query, options) {
                    Ok(())
                } else {
                    Err((Outcome::Rejected, "That program isn't shown here".into()))
                }
            }
            // 1.33's Find in a document this window watches.
            Action::Search {
                query,
                case,
                whole,
                regex,
            } if self.searches => match self.watched.get_mut(&id) {
                Some(watched) => {
                    let searching = Searching {
                        options: Options { case, whole, regex },
                        told: None,
                        query,
                    };
                    watched.search = (!searching.query.is_empty()).then_some(searching);
                    Ok(())
                }
                None => Err((Outcome::Rejected, "That file isn't open here".into())),
            },
            // 1.33's suggestions, ranked as on frames, to this window alone. A word typed
            // into an edit the server moved past others' is placed as that edit was. The
            // language server is asked too, and its words follow when it answers.
            Action::Suggest { at, forced } if self.suggests => {
                let at = rebase(app, origins, self.key, &act, at, 0);
                let found = (at.clone()).and_then(|at| app.state_suggest(id, at, forced, &[]));
                // Asked as the frame route asks it: with Complete, or once a word is long
                // enough for a list, which a word too short for one shows as nothing typed.
                self.symbols_owed = match (&found, at) {
                    (Ok((items, typed)), Ok(at)) if forced || *typed > 0 => {
                        (app.state_ask_symbols(id, at)).map(|(tag, revision)| SymbolsOwed {
                            tag,
                            id,
                            at,
                            forced,
                            revision,
                            none: items.is_empty(),
                        })
                    }
                    _ => None,
                };
                let (items, typed, result) = match found {
                    Ok((items, typed)) => (items, typed, Ok(())),
                    Err(why) => (Vec::new(), 0, Err((Outcome::Rejected, why))),
                };
                let more = self.symbols_owed.is_some();
                (self.programs.pending).push(suggestions(id, items, typed, more));
                result
            }
            // 1.39's Replace: the match the bar is on, moved past others' edits as an edit is
            // and replaced only where it still matches, or every match.
            Action::Replace {
                query,
                case,
                whole,
                regex,
                with,
                only,
            } if self.replaces => {
                let options = cellix_core::pattern::Options { case, whole, regex };
                let only = match only {
                    Some((from, to)) => {
                        let length = to.saturating_sub(from);
                        (rebase(app, origins, self.key, &act, from, length))
                            .map(|at| Some((at, at + length)))
                            .map_err(|why| (Outcome::Conflict, why))
                    }
                    None => Ok(None),
                };
                only.and_then(|only| {
                    (app.state_replace(id, (&query, options), &with, only))
                        .map(|_| ())
                        .map_err(|why| (Outcome::Rejected, why))
                })
            }
            Action::Find(query) if self.programs.on() => app
                .state_program_find(id, &query, Options::default())
                .map(|(epoch, found)| {
                    (self.programs.pending).push(Change::Found { id, epoch, found });
                })
                .map_err(|why| (Outcome::Rejected, why)),
            Action::Key { .. }
            | Action::Paste(_)
            | Action::DropFile(_)
            | Action::Mouse { .. }
            | Action::Resize { .. }
            | Action::Focus(_)
            | Action::Find(_)
            | Action::Compass(_)
            | Action::OpenFrom { .. }
            | Action::Remote(_)
            | Action::AddComment(_)
            | Action::CommentPage(_)
            | Action::CommentLine(_)
            | Action::CommandAt { .. }
            | Action::Rewrite { .. }
            | Action::Carets { .. }
            | Action::Conflict { .. }
            | Action::AskCommit
            | Action::ReviewCommit { .. }
            | Action::Machine(_)
            | Action::Source(_)
            | Action::WatchSource { .. }
            | Action::WatchOutline
            | Action::PickHeading { .. }
            | Action::Quick(_)
            | Action::SearchProject { .. }
            | Action::Definition { .. }
            | Action::Language { .. }
            | Action::ApplyFix { .. }
            | Action::StepProblem { .. }
            | Action::Search { .. }
            | Action::Suggest { .. }
            | Action::ReviewFile { .. }
            | Action::ReviewList { .. }
            | Action::Comment { .. }
            | Action::WatchPorts(_)
            | Action::WatchAgents(_)
            | Action::Agents { .. }
            | Action::PickMenu { .. }
            | Action::Consent { .. }
            | Action::StartPage(_)
            | Action::Folders(_)
            | Action::Branches(_)
            | Action::Git(_)
            | Action::Name(_)
            | Action::Explorer(_)
            | Action::Turns(_)
            | Action::Synctex(_)
            | Action::Map(_)
            | Action::Offer(_)
            | Action::Timeline(_)
            | Action::Context(_)
            | Action::Problems(_)
            | Action::Task(_)
            | Action::Port { .. }
            | Action::Plan { .. }
            | Action::Setup(_)
            | Action::Settings(_)
            | Action::Worktree(_)
            | Action::CountWords(_)
            | Action::GiveTodo(_)
            | Action::EditTodo(_)
            | Action::Todo(_)
            | Action::OpenRecent(_)
            | Action::ProjectTask(..)
            | Action::OpenInBrowser(_)
            | Action::StartProgram(_)
            | Action::Layouts(_)
            | Action::ReviewWith(_)
            | Action::Review(_)
            | Action::Replace { .. }
            | Action::Cells(_)
            | Action::PageLink { .. }
            | Action::Mention { .. }
            | Action::Standing { .. }
            | Action::Browsing { .. }
            | Action::Ask(_)
            | Action::CancelAsk { .. }
            | Action::Unknown(_) => {
                Err((Outcome::Rejected, "Not something this server does".into()))
            }
        };
        app.bid(bidden);
        if let Some(stood) = stood {
            app.stand_back(stood);
        }
        if let Some(was) = was {
            origins.note_came(app, id, was, (self.key, act.serial));
        }
        if let Err((outcome, why)) = result {
            let revision = app.state_buffer(id).map_or(0, Buffer::revision);
            if outcome == Outcome::Conflict
                && edited
                && self.shell.as_ref().is_some_and(|s| s.vim)
                && let Some(watched) = self.watched.get_mut(&id)
            {
                watched.vim_conflict = revision;
            }
            self.replies.push(Reply {
                serial: act.serial,
                outcome,
                revision,
                correction: Some(why),
                refused: None,
            });
        }
    }

    fn plan_action(
        &mut self,
        app: &mut App,
        serial: u64,
        seen: Box<cellix_wire::state::Plan>,
        decision: cellix_wire::state::PlanDecision,
    ) -> Result<(), String> {
        use cellix_wire::state::PlanDecision;
        match (&mut self.remote_plan, decision) {
            (Some(remote), PlanDecision::Machines) => {
                app.state_checked_plan(&seen)?;
                let machines = app.machines();
                self.programs.pending.push(Change::PlanMachines {
                    serial,
                    machines: machines
                        .iter()
                        .map(|m| (m.name.clone(), m.destination.clone()))
                        .collect(),
                });
                remote.offered = Some(PlanOffer {
                    serial,
                    seen,
                    machines,
                });
                Ok(())
            }
            (
                Some(remote),
                PlanDecision::On {
                    serial: offer,
                    index,
                },
            ) => {
                let machine = remote
                    .offered
                    .take()
                    .filter(|o| o.serial == offer && o.seen == seen)
                    .and_then(|o| o.machines.into_iter().nth(index as usize))
                    .ok_or("Choose a machine again for this plan")?;
                let (send, recv) = std::sync::mpsc::channel();
                app.state_run_plan_on(&seen, machine, send)?;
                remote.opened = Some(recv);
                Ok(())
            }
            (_, local) => app.state_decide_plan(&seen, local),
        }
    }
}

/// Where an edit composed against `act.revision`, after the client's own earlier edits,
/// lands in the document as it is now: moved past every edit since by anyone else, each
/// first moved past the client's own edits after it. Overlapping one is a conflict.
/// Where a suggested word came from, as the wire says it.
/// Words that complete the one before the caret in document `id`, as a window's list takes
/// them, how many characters before the caret a picked one takes the place of, and whether a
/// language server may still add some.
fn suggestions(
    id: ObjectId,
    items: Vec<cellix_lang::complete::Candidate>,
    typed: usize,
    more: bool,
) -> Change {
    let items = (items.into_iter())
        .map(|c| Suggestion {
            kind: kind_of(c.source),
            label: c.label,
        })
        .collect();
    let typed = u32::try_from(typed).unwrap_or(u32::MAX);
    Change::Suggestions {
        id,
        typed,
        items,
        more,
    }
}

fn kind_of(source: cellix_lang::complete::Source) -> SuggestionKind {
    use cellix_lang::complete::Source;
    match source {
        Source::Server => SuggestionKind::Symbol,
        Source::Keyword => SuggestionKind::Keyword,
        Source::Key => SuggestionKind::Key,
        Source::Word => SuggestionKind::Word,
    }
}

/// An act as the host takes it: a command that says where the window's selection is becomes the
/// command, with that selection in the file until what's given back is put back. The window's
/// own edits on their way before it are counted in; anyone else's since leave the command at
/// the revision it was made on, which refuses it as it always has.
#[allow(clippy::type_complexity)]
fn stand_at(
    app: &mut App,
    origins: &Origins,
    key: u64,
    mut act: Act,
) -> (Act, Result<Option<crate::app::Stand>, String>) {
    let Action::CommandAt {
        command,
        anchor,
        head,
    } = &act.action
    else {
        return (act, Ok(None));
    };
    // Undo goes by what was done, wherever the caret is: pressed again before the first has
    // come back, its place may be in what that one took out.
    let anywhere = matches!(command.as_str(), "undo" | "redo");
    let (anchor, head) = (*anchor, *head);
    let from = anchor.min(head);
    let command = Action::Command(command.clone());
    let placed = rebase(app, origins, key, &act, from, anchor.max(head) - from);
    act.action = command;
    let place = |p: u64, at: u64| at + (p - from);
    let stood =
        placed.and_then(|at| app.state_stand_at(act.target, place(anchor, at), place(head, at)));
    let now = app.state_buffer(act.target).map(|b| b.revision());
    if let Some(now) = now
        && origins.only(app, act.target, act.revision, (key, act.serial))
    {
        act.revision = now;
    }
    match stood {
        Err(_) if anywhere => (act, Ok(None)),
        stood => (act, stood.map(Some)),
    }
}

fn rebase(
    app: &App,
    origins: &Origins,
    key: u64,
    act: &Act,
    at: u64,
    remove: u64,
) -> Result<u64, String> {
    let buffer = app
        .state_buffer(act.target)
        .ok_or_else(|| "That file was closed".to_string())?;
    if act.revision == buffer.revision() {
        return Ok(at);
    }
    let since: Vec<_> = buffer
        .splices_since(act.revision)
        .ok_or_else(|| "The file changed too much to place that edit".to_string())?
        .collect();
    let own = |revision| {
        origins
            .of(act.target, revision)
            .is_some_and(|(k, serial)| k == key && serial < act.serial)
    };
    let mut at = at as i64;
    for (i, theirs) in since.iter().enumerate() {
        if own(theirs.revision) {
            continue;
        }
        // Theirs as it stands after the client's own edits that came after it.
        let (mut t_at, t_remove, t_insert) = (
            theirs.at as i64,
            theirs.remove as i64,
            theirs.insert.len() as i64,
        );
        for mine in since[i + 1..].iter().filter(|s| own(s.revision)) {
            let (m_at, m_end) = (mine.at as i64, (mine.at + mine.remove) as i64);
            if m_end <= t_at {
                t_at += mine.insert.len() as i64 - mine.remove as i64;
            } else if m_at < t_at + t_insert {
                return Err("Someone else changed that text".into());
            }
        }
        if t_at + t_remove <= at {
            at += t_insert - t_remove;
        } else if t_at < at + remove as i64 {
            return Err("Someone else changed that text".into());
        }
    }
    Ok(at.max(0) as u64)
}

/// One menu per connection. A client can name only a row of the list it
/// was sent. The command itself is never accepted from the connection.
#[derive(Debug)]
struct ReviewOffer {
    serial: u64,
    agents: Vec<crate::agents::Offered>,
    range: String,
}

impl Link {
    /// What the workspace had said before this window came, such as that unsaved edits are
    /// back: a window drawn here finds it in its bar.
    pub fn take_first_words(&mut self, app: &App) {
        if std::mem::replace(&mut self.greeted, true) {
            return;
        }
        let (_, words) = app.said_count();
        if !words.is_empty() {
            self.tell(words);
        }
    }

    /// Opens Review over the file where an agent proposes a change, as a window drawn here
    /// does: the agent waits for its answer. Behind another page it waits for that one to
    /// close, one the person put aside stays there, and the page goes with the change.
    pub fn take_change(&mut self, app: &mut App) {
        if !self.review.decisions {
            return;
        }
        match app.state_change_waiting() {
            Some(number) if self.change_shown != Some(number) => {
                if !matches!(self.shows.over(), None | Some(Over::Review)) {
                    return;
                }
                self.change_shown = Some(number);
                self.for_change |= app.state_open_review();
            }
            None if std::mem::take(&mut self.for_change) => app.state_close_review(),
            _ => {}
        }
    }

    fn review_with_agent(
        &mut self,
        app: &mut App,
        serial: u64,
        press: cellix_wire::state::ReviewWith,
    ) -> Result<(), String> {
        use cellix_wire::state::{ReviewWith, Reviewers};
        let moved = "Review changed. Open Review with again.";
        if press == ReviewWith::List {
            self.reviewers = None;
            if !matches!(self.shows.over(), None | Some(Over::Review)) {
                return Err(REVIEW_BEHIND.into());
            }
            app.state_open_review();
            let range = app
                .state_review_range()
                .ok_or("Review with is for changes in the working tree")?;
            let agents = app.available_agents();
            self.programs.pending.push(Change::Reviewers(Reviewers {
                serial,
                agents: agents
                    .iter()
                    .map(|o| (o.name.clone(), o.like.clone()))
                    .collect(),
            }));
            self.reviewers = Some(ReviewOffer {
                serial,
                agents,
                range,
            });
            return Ok(());
        }
        let (asked, index) = match press {
            ReviewWith::List => unreachable!(),
            ReviewWith::Pick { serial, index } => (serial, Some(index)),
            ReviewWith::Settings { serial } => (serial, None),
        };
        let shown = self
            .reviewers
            .take_if(|shown| shown.serial == asked)
            .ok_or(moved)?;
        if self.shows.over() != Some(Over::Review)
            || app.state_review_range().as_ref() != Some(&shown.range)
        {
            return Err(moved.into());
        }
        if let Some(index) = index {
            let agent = shown.agents.get(index as usize).ok_or(moved)?;
            if !app.available_agents().contains(agent) {
                return Err("That agent changed or is no longer available. Choose again.".into());
            }
            app.review_range_with(&agent.program, Some(&shown.range));
        } else {
            app.state_set_up_agents();
        }
        Ok(())
    }
}

impl Link {
    fn worktree_press(
        &mut self,
        app: &mut App,
        serial: u64,
        press: cellix_wire::state::WorktreePress,
    ) -> Result<(), String> {
        use cellix_wire::state::WorktreePress;
        if self.opened_workspace.is_some() {
            return Err("A worktree is already opening".into());
        }
        match press {
            WorktreePress::New => {
                self.worktree = None;
                let offer = app.worktree_offer()?;
                self.programs
                    .pending
                    .push(Change::Worktree(offer.info(serial)));
                self.worktree = Some((serial, offer));
            }
            WorktreePress::Create {
                serial: asked,
                branch,
                agent,
            } => {
                let (_, offer) = self
                    .worktree
                    .as_ref()
                    .filter(|(n, _)| *n == asked)
                    .ok_or("Open New Worktree again before creating a branch")?;
                let request = app.make_worktree(offer, &branch, agent.map(|i| i as usize))?;
                self.worktree = None;
                self.opened_workspace = Some(App::workspace_ask(request));
                self.replies.push(Reply {
                    serial,
                    revision: 0,
                    outcome: Outcome::Done,
                    correction: None,
                    refused: None,
                });
            }
        }
        Ok(())
    }
}

/// One connection's most recent typed character, in post-edit coordinates.
#[derive(Debug)]
struct Keystroke {
    id: ObjectId,
    revision: u64,
    serial: u64,
    end: u64,
}

impl Keystroke {
    fn continues(&self, app: &App, act: &Act, at: u64) -> bool {
        matches!(act.action,Action::Typed{after:Some(serial),..} if self.serial==serial)
            && self.id == act.target
            && self.end == at
            && app
                .state_buffer(self.id)
                .is_some_and(|buffer| buffer.revision() == self.revision)
    }
}

#[cfg(test)]
mod preview_tests {
    use super::*;
    use cellix_wire::preview::{Kind, Side};

    #[test]
    fn preview_a_1_106_link_receives_neither_the_kind_nor_the_side_tab() {
        let (_dir, core) = super::super::state_harness::two_files();
        let mut shell = core.app.state_shell();
        shell.tabs[0].preview = Some(Kind::Pdf);
        shell.preview = Some(Box::new(Side {
            id: 42,
            kind: Kind::Image,
            label: "plot.png".into(),
        }));
        for (minor, on) in [(106, false), (107, true)] {
            let link = Link::for_minor(1, 1, minor, cellix_wire::Link::Remote);
            assert_eq!(link.start().kinds.iter().any(|k| k == "Preview"), on);
            let offered = link.shell_of(&core.app, shell.clone());
            assert_eq!(offered.tabs[0].preview.is_some(), on);
            assert_eq!(offered.preview.is_some(), on);
            assert_eq!(offered.tabs.len(), shell.tabs.len());
            assert!(offered.tabs[1].preview.is_none());
        }
    }
}
