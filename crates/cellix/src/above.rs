//! The layer above every workspace: what covers many of them, and so belongs to none. It
//! covers the window's work area over whichever workspace is in front, with the bar at the
//! foot still under it, and has three tabs along its top: Workspaces, a card for each one
//! Cellix keeps on this machine, running or stopped; All projects, Compass's lanes for every
//! tracked project; and Notifications, what waits for the person in every workspace, what
//! needs them first. On the right, a way back to the workspace it was opened from, which
//! Escape is too. No left pane: each tab is its list. A press on a card, a project or a
//! notification puts the layer away and goes to that workspace.
//!
//! Laid out once by an ink that either draws or only notes where its controls are, so what's
//! pressed is what was drawn there, as Compass's surfaces are.

use std::path::{Path, PathBuf};
use std::time::Instant;

use cellix_render::{Bounds, Font, Grid, Icon, Measure, Rect, Rgb, Style};
use cellix_review::compass::Status;

use crate::agents::Urgency;
use crate::compass::Compass;
use crate::compass_view::{self, Around, Page as CompassPage};
use crate::hold::Activity;
use crate::inbox::{Kind, Listed};
use crate::theme::{Theme, mix};

pub(crate) mod machine_page;

/// A page's title.
const TITLE: u8 = 145;
/// Words that explain, smaller than a row's own.
const NOTE: u8 = 90;
/// Columns between the way back's words and the key that does it too.
const BACK_KEY_GAP: f32 = 1.0;
/// Columns either side of a tab's text.
const MARGIN: u16 = 4;
/// Columns kept clear inside a card, either side.
const INSET: u16 = 2;
/// Columns between two cards side by side: about as much as between two rows of them.
const CARD_GAP: u16 = 2;
/// The most agents a card lists before it counts the rest.
const AGENTS: usize = 3;
/// How far a card's panel reaches past its first and last rows, in rows, so its words have
/// air above and below them.
const CARD_PAD: f32 = 0.25;
/// The accent line under the tab in front, in rows.
const TAB_LINE: f32 = 0.08;

/// The layer's tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tab {
    Workspaces,
    Projects,
    Notifications,
    Machine,
}

impl Tab {
    pub const ALL: [Tab; 4] = [
        Tab::Workspaces,
        Tab::Projects,
        Tab::Notifications,
        Tab::Machine,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Tab::Workspaces => "Workspaces",
            Tab::Projects => "All projects",
            Tab::Notifications => "Notifications",
            Tab::Machine => "Machine",
        }
    }

    fn icon(self) -> (Icon, &'static str) {
        match self {
            Tab::Workspaces => (Icon::Workspaces, "⊞"),
            Tab::Projects => (Icon::Compass, "◈"),
            Tab::Notifications => (Icon::Bell, "◬"),
            Tab::Machine => (Icon::Gauge, "◔"),
        }
    }

    pub fn index(self) -> usize {
        match self {
            Tab::Workspaces => 0,
            Tab::Projects => 1,
            Tab::Notifications => 2,
            Tab::Machine => 3,
        }
    }
}

/// Which notifications show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    NeedsYou,
    Finished,
}

impl Filter {
    fn takes(self, kind: Kind) -> bool {
        match self {
            Filter::All => true,
            Filter::NeedsYou => kind.needs_you(),
            Filter::Finished => !kind.needs_you(),
        }
    }
}

/// The layer, while it's up.
pub struct Layer {
    pub tab: Tab,
    /// Rows scrolled past, a tab each.
    pub tops: [u16; 4],
    pub machine_page: machine_page::Page,
    pub filter: Filter,
    /// The one workspace Notifications shows, by its folder; every one when none.
    pub place: Option<PathBuf>,
    /// Whether the list of workspaces to show notifications from is open.
    pub choosing: bool,
    /// What All projects keeps while the layer is up: when the person had last looked at each
    /// project before it opened, and whether Manage is open.
    pub page: CompassPage,
    /// Whether All projects has been shown since the layer came up, which is looking.
    pub looked: bool,
    /// The folders on this machine with something running, stopped or open in a Cellix, as
    /// last read, and when.
    pub machine: Vec<(PathBuf, Activity)>,
    pub read_at: Option<Instant>,
    pub hover: Option<(u16, u16)>,
}

impl Layer {
    pub fn new(tab: Tab) -> Self {
        Self {
            tab,
            tops: [0; 4],
            machine_page: Default::default(),
            filter: Filter::All,
            place: None,
            choosing: false,
            page: CompassPage::all(Default::default()),
            looked: false,
            machine: Vec::new(),
            read_at: None,
            hover: None,
        }
    }

    pub fn top(&self) -> u16 {
        self.tops[self.tab.index()]
    }

    /// Scrolls the tab in front by `delta` rows, no further than its last row at the foot.
    pub fn scroll(&mut self, delta: isize, (rows, shown): (u16, u16)) {
        let most = rows.saturating_sub(shown.saturating_sub(1));
        let top = (self.top() as isize + delta).clamp(0, most as isize);
        self.tops[self.tab.index()] = top as u16;
    }
}

/// How a workspace is, by its agents: its dot's colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Asking,
    Working,
    Done,
    Idle,
    Stopped,
}

/// Whether Compass tracks a workspace, and how it stands if it's been read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tracked {
    No,
    Reading,
    Read(String, Status),
}

/// An agent on a workspace's card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentLine {
    pub name: String,
    pub urgency: Urgency,
    /// What it's doing, in a few words.
    pub words: String,
}

/// A workspace's card.
#[derive(Clone, Debug)]
pub struct Card {
    pub root: PathBuf,
    pub name: String,
    /// Its folder from home, and its branch.
    pub place: String,
    /// Its place among the workspaces open in this window; none for one that isn't.
    pub index: Option<usize>,
    /// The one the layer was opened from.
    pub here: bool,
    pub state: State,
    pub agents: Vec<AgentLine>,
    pub tracked: Tracked,
    /// What it last did, or how it was left.
    pub last: String,
    /// Its main button says Resume rather than Open: sessions wait to be resumed.
    pub resume: bool,
    /// What its Stop would end, as Quit's question would be bound to it: each session by an
    /// identity no other has had, jobs and helpers too, the server's other windows, and which
    /// server. None for one not open here, or from a server before 1.34 (claude-5's 9).
    pub stops: Option<String>,
}

/// What a card for a workspace open in this window is made from: the `App`'s own, or what
/// a workspace's server said of it in its `Summary`.
pub struct Open<'a> {
    pub root: &'a Path,
    pub rows: Vec<crate::agents::Row>,
    pub tile: crate::app::TileState,
    pub branch: Option<&'a str>,
    pub compass: &'a Compass,
    /// How many of its sessions stopped with the machine.
    pub stopped: usize,
    /// What its Stop would end (`Card::stops`).
    pub stops: Option<String>,
}

impl Card {
    /// A workspace open in this window: its name, folder and branch, its agents and what
    /// each is doing as the Agents list says it, how Compass has it, and what it last did.
    /// `index` is its place among the window's workspaces, and `here` whether the layer was
    /// opened from it.
    pub fn open(from: Open, index: usize, here: bool) -> Self {
        use crate::app::TileState;
        let since_words = |at: Instant| crate::inbox::age(at, Instant::now());
        let root = from.root.to_path_buf();
        let tops: Vec<&crate::agents::Row> = (from.rows.iter())
            .filter(|r| crate::agents::on_its_own(r, &from.rows))
            .collect();
        let agents = tops
            .iter()
            .map(|row| {
                // Hooks' words often start with the agent's own name, which the line says first.
                let detail = (row.detail.strip_prefix(row.name.as_str()))
                    .map_or(row.detail.as_str(), str::trim_start)
                    .to_string();
                let row = crate::agents::Row {
                    detail,
                    ..(*row).clone()
                };
                let words = match row.urgency {
                    Urgency::NeedsYou if row.tells() && !row.detail.is_empty() => {
                        row.detail.clone()
                    }
                    Urgency::NeedsYou => "needs you".to_string(),
                    Urgency::Working if row.tells() => row.detail.clone(),
                    Urgency::Working => "working".to_string(),
                    Urgency::Done => match row.since {
                        Some(at) if since_words(at) == "now" => "done just now".to_string(),
                        Some(at) => format!("done {} ago", since_words(at)),
                        None => "done".to_string(),
                    },
                    Urgency::Idle => "idle".to_string(),
                };
                AgentLine {
                    name: row.name,
                    urgency: row.urgency,
                    words,
                }
            })
            .collect();
        let since = |urgency: Urgency| {
            (tops.iter())
                .filter(|r| r.urgency == urgency)
                .filter_map(|r| r.since)
                .min()
        };
        let tile = from.tile;
        let state = match tile {
            TileState::NeedsYou => State::Asking,
            TileState::Working => State::Working,
            TileState::Done(_) => State::Done,
            TileState::Stopped(_) => State::Stopped,
            TileState::Idle | TileState::Nothing => State::Idle,
        };
        let last = match tile {
            TileState::NeedsYou => match since(Urgency::NeedsYou).map(since_words) {
                Some(words) if words != "now" => format!("Waiting {words}"),
                _ => "Waiting for you".to_string(),
            },
            TileState::Working => match since(Urgency::Working) {
                Some(at) => format!("Working for {}", since_words(at)),
                None => "Working".to_string(),
            },
            TileState::Done(at) => match since_words(at).as_str() {
                "now" => "Finished just now".to_string(),
                words => format!("Finished {words} ago"),
            },
            TileState::Stopped(n) => {
                let what = if n == 1 { "session" } else { "sessions" };
                format!("{n} {what} stopped with the machine")
            }
            TileState::Idle | TileState::Nothing => {
                let commit = from.compass.project_of(&root).and_then(|p| p.last_commit);
                match commit {
                    Some(at) => format!(
                        "Last commit {}",
                        compass_view::when_words(at, crate::compass::now_ms())
                    ),
                    None if !tops.is_empty() => "Its agents are idle".to_string(),
                    None => "Open, nothing running".to_string(),
                }
            }
        };
        Self {
            name: compass_view::folder_name(&root),
            place: tilde(&root, from.branch),
            index: Some(index),
            here,
            state,
            agents,
            tracked: tracked(from.compass, &root),
            last,
            resume: from.stopped > 0,
            stops: from.stops,
            root,
        }
    }

    /// A folder Cellix keeps on this machine that isn't open in this window: stopped with the
    /// machine, open in another Cellix, or open when the last one ended.
    pub fn away(root: &Path, activity: &Activity, compass: &Compass) -> Self {
        let name = compass_view::folder_name(root);
        let last = if !activity.stopped.is_empty() {
            format!(
                "Stopped with the machine: {}, kept to resume",
                activity.stopped.join(", ")
            )
        } else if !activity.running.is_empty() {
            format!("Running in another Cellix: {}", activity.running.join(", "))
        } else {
            "Open when Cellix last ended, nothing running".to_string()
        };
        let state = if activity.running.is_empty() {
            State::Stopped
        } else {
            State::Working
        };
        Self {
            root: root.to_path_buf(),
            place: tilde(root, None),
            name,
            index: None,
            here: false,
            state,
            agents: Vec::new(),
            tracked: tracked(compass, root),
            last,
            resume: !activity.stopped.is_empty(),
            stops: None,
        }
    }
}

/// How Compass has a folder, for its card.
pub fn tracked(compass: &Compass, root: &Path) -> Tracked {
    if compass.tracked(root).is_none() {
        return Tracked::No;
    }
    match compass.project_of(root) {
        Some(project) => Tracked::Read(
            compass_view::status_words(project.status, project),
            project.status,
        ),
        None => Tracked::Reading,
    }
}

/// A folder from the home folder, with its branch after it.
pub fn tilde(root: &Path, branch: Option<&str>) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let path = match home.as_deref().and_then(|h| root.strip_prefix(h).ok()) {
        Some(rest) => format!("~/{}", rest.display()),
        None => root.display().to_string(),
    };
    match branch {
        Some(branch) => format!("{path} · {branch}"),
        None => path,
    }
}

/// What the layer shows, from the workspaces around it.
pub struct Shown<'a> {
    pub desktop: bool,
    pub cards: &'a [Card],
    /// Whether `cards` are all there are: not till another tab than Machine was up.
    pub counted: bool,
    /// What waits, in every workspace, newest first.
    pub rows: &'a [Listed],
    /// Compass, as the workspace the layer was opened from has read it.
    pub compass: &'a Compass,
    /// That workspace's folder and name.
    pub here: &'a Path,
    pub back: &'a str,
    /// The workspaces Compass doesn't track.
    pub untracked: &'a [PathBuf],
    pub now: Instant,
    /// This machine's name, for Machine.
    pub machine_name: &'a str,
    /// What came of the last row's answer pressed here, where it didn't answer: said in
    /// Notifications' title, which never scrolls, in place of what it says, in the warning
    /// colour (#172; codex-106 on e5e830bc, 3; claude-1).
    pub said: Option<&'a str>,
}

/// What a press on the layer lands on.
#[derive(Clone, Debug, PartialEq)]
pub enum Hit {
    Tab(Tab),
    /// Back to the workspace it was opened from.
    Back,
    /// A card's main button, or the card: open the workspace, or resume it.
    Open(usize),
    /// A card's other button: stop an open workspace, or let go of one that isn't open. It
    /// names the card it was drawn on, which it acts on only while that's unchanged.
    Stop(CardRow),
    New,
    /// What a press on All projects lands on.
    Compass(compass_view::Hit),
    Filter(Filter),
    /// The list of workspaces to show notifications from, opened or shut.
    Chooser,
    Place(Option<PathBuf>),
    ClearFinished,
    /// A notification, by the row it was drawn on: go there and open it.
    Attend(Row),
    /// Allow (true) or Deny on Cellix's own question, answered on its row.
    Answer(Row, Answering),
    Dismiss(Row),
    Settings,
    StartAgent,
    /// A row of Machine's list, or the area of its picture that stands for one.
    Machine(machine_page::Key),
    /// Machine's picture by cores, or by memory.
    MachineBy(bool),
    /// Go to the tab of the session at this socket, in the workspace of this folder.
    GoTo(PathBuf, PathBuf),
    /// Ask whether to stop this job.
    AskStop(crate::machine::ProcId),
    /// The question's two answers.
    KeepRunning,
    StopJob,
    /// Every name of what the question would end.
    EveryName,
}

/// Allow or Deny on a row, with what the row was drawn from: the hash of the request's words
/// and offers (`Asked::shown`), and whether the row showed all of its words (#172).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Answering {
    pub allow: bool,
    pub shown: u64,
    pub whole: bool,
}

/// What a row's answer came to, as the status bar says it; nothing where it was answered and
/// its row goes (#172).
pub fn outcome_words(outcome: cellix_wire::ListOutcome) -> Option<&'static str> {
    use cellix_wire::ListOutcome as Out;
    match outcome {
        Out::Answered => None,
        Out::Changed => Some(CHANGED),
        Out::TooSoon => Some(JUST_MOVED),
        Out::NotWhole => Some(NOT_WHOLE),
        Out::Refused | Out::Unknown => Some(NOT_FROM_HERE),
    }
}

/// A row's answers, in the words of the request's card.
const ALLOW: &str = "Allow";
const DENY: &str = "Deny";

/// Stop answered for a job that's another's now, or no longer one to stop.
pub const JOB_CHANGED: &str = "Nothing was done: that job changed, and can't be stopped from here";
/// Stop answered after the job had ended.
pub const JOB_ENDED: &str = "Nothing was done: that job has ended";

/// Allow pressed on a row that didn't show all of what it allows.
pub const NOT_WHOLE: &str =
    "Nothing was done: not all of the request shows here. Go to its tab to read it all";
/// An answer this request doesn't take from a list.
pub const NOT_FROM_HERE: &str = "Nothing was done: answer that one in its tab";
/// A row's answer sent, and the link lost before what came of it (claude-1's words, #172).
pub const ANSWER_UNCONFIRMED: &str =
    "Couldn't confirm that your answer arrived. Go to its tab to see.";

impl Hit {
    /// Whether it's on one of the rows the layer lists: a notification or a card.
    pub fn on_row(&self) -> bool {
        matches!(
            self,
            Hit::Open(_)
                | Hit::Stop(_)
                | Hit::Attend(_)
                | Hit::Answer(..)
                | Hit::Dismiss(_)
                | Hit::Machine(_)
                | Hit::GoTo(..)
                | Hit::AskStop(_)
        )
    }

    /// Whether it approves, removes or stops something: it takes a press only on a row that
    /// has stood `DIALOG_ARM`.
    pub fn armed(&self) -> bool {
        matches!(self, Hit::Stop(_) | Hit::Answer(..) | Hit::Dismiss(_))
    }
}

/// A notification as a press on it names it: by its workspace and key, and by what it said
/// when it was drawn. A press acts on it only while it's there and says the same; a row added
/// or gone just before never takes a press meant for another (claude-5, for 0.39.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub root: PathBuf,
    pub key: String,
    /// Which time it was noted (`Waiting::occurrence`): a press lets go of that one alone.
    pub occurrence: u64,
    pub seen: u64,
}

impl Row {
    pub fn of(row: &Listed) -> Row {
        let item = &row.item;
        let seen = said_hash(&[
            &row.root.to_string_lossy(),
            &item.key,
            &format!("{:?}", item.kind),
            &item.title,
            &item.detail,
            if row.answerable { "answerable" } else { "" },
            &item.occurrence.to_string(),
            // What the row was drawn from, where it answers: other words are another row.
            &if row.asked.answers() {
                row.asked.shown().to_string()
            } else {
                String::new()
            },
        ]);
        Row {
            root: row.root.clone(),
            key: item.key.clone(),
            occurrence: item.occurrence,
            seen,
        }
    }

    /// The row in `rows` this names, as it is now: None if it's gone or says something else.
    pub fn in_list<'a>(&self, rows: &'a [Listed]) -> Option<&'a Listed> {
        (rows.iter()).find(|row| row.root == self.root && Row::of(row) == *self)
    }
}

/// A workspace's card as its Stop names it: by its folder, and by what Stop would do there
/// and who it would stop, as drawn: each session by its identity, jobs and helpers too, where
/// that's known, not only the agents its lines name (claude-5's 9). What an agent is doing
/// changes as it works, so it isn't part of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardRow {
    pub root: PathBuf,
    pub seen: u64,
}

impl CardRow {
    pub fn of(card: &Card) -> CardRow {
        let mut said: Vec<String> = vec![
            card.root.to_string_lossy().into_owned(),
            format!("{} {}", card.index.is_some(), card.resume),
        ];
        said.extend(card.agents.iter().map(|agent| agent.name.clone()));
        said.extend(card.stops.clone());
        let said: Vec<&str> = said.iter().map(String::as_str).collect();
        CardRow {
            root: card.root.clone(),
            seen: said_hash(&said),
        }
    }

    /// The card in `cards` this names, as it is now: None if it's gone or changed.
    pub fn in_cards<'a>(&self, cards: &'a [Card]) -> Option<&'a Card> {
        (cards.iter()).find(|card| card.root == self.root && CardRow::of(card) == *self)
    }
}

/// A hash of what a row says, the same in every process.
fn said_hash(parts: &[&str]) -> u64 {
    (parts.iter()).fold(0xcbf29ce484222325_u64, |hash, part| {
        (part.bytes().chain([0xff])).fold(hash, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        })
    })
}

/// Whether Notifications' rows answer what they list, with Allow and Deny. Not in 0.39.2: a
/// list can't yet prove on the wire which request the person saw, so its rows open the
/// request's own card instead, in the terminal and on Desktop's page alike, and the server
/// refuses an Answer from any list, an older window's too. Answering from the lists comes back
/// in 0.40, with the request's id, proof of the frame shown and the time it stood (claude-5,
/// with the person's yes).
pub const LISTS_ANSWER: bool = false;

/// What the person is told when a press names a row that's gone or changed.
pub const CHANGED: &str = "Nothing was done: that row changed just before the press";

/// What a window older than its server is told when it dismisses or clears notifications:
/// it names them by key alone, which can't say which of two under one key it showed, so
/// nothing is done (#107, 8). A workspace's message shows in each of its windows, so it names
/// none: it reads true in the one that asked and in the others. Short, for the narrowest
/// status line.
pub const OLDER_WINDOW: &str = "Nothing done: a window older than this Cellix asked; reopen it";

/// What Clear finished says when it left `left` finished notifications: ones that came since
/// the window drew, or weren't in view (#107, 8). Nothing when it left none.
pub fn cleared(left: usize) -> Option<String> {
    match left {
        0 => None,
        1 => Some("Cleared what was shown; 1 more stays, finished since or not in view".into()),
        n => Some(format!(
            "Cleared what was shown; {n} more stay, finished since or not in view"
        )),
    }
}

/// What the person is told when a press lands on a row that came under it too lately to have
/// been read.
pub const JUST_MOVED: &str =
    "Nothing was done: that row just moved there. Press again once you've read it";

/// A row of the layer, as what keeps which row stood where names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Named {
    Note(Row),
    Card(CardRow),
    /// A row of Machine's list, or what stands for one above it.
    Machine(machine_page::Key),
    /// The button on a row of Machine's list, where the row has one on the screen.
    MachineAct(machine_page::Key),
}

/// What one line of the screen shows of the layer's rows: each row on it by where it starts
/// and how wide it is, which row, and which of its lines. Cards stand side by side.
pub type Line = Vec<(u16, u16, Named, u16)>;

/// How a press on the layer's rows goes, against what the window showed (`rows_shown`).
#[derive(Debug, PartialEq, Eq)]
pub enum Pressed {
    /// Not on a row, or on the row the person saw, unchanged, standing long enough.
    Act,
    /// On a row that isn't what the window showed there: say `CHANGED`.
    Changed,
    /// On the row the window showed, come there too lately: say `JUST_MOVED`.
    JustMoved,
}

/// Whether a press at `(x, y)` may act: `fresh` is the layer laid out now, `shown` what the
/// window showed of it, and `armed` whether what the press would do approves, removes, stops
/// or starts something, which waits until the row has stood `arm`.
pub fn pressed(
    fresh: &Laid,
    shown: Option<(&Line, std::time::Instant)>,
    (x, y): (u16, u16),
    (now, arm, armed): (std::time::Instant, std::time::Duration, bool),
) -> Pressed {
    let on = |line: &Line| {
        (line.iter())
            .find(|(at, wide, ..)| x >= *at && x < at + wide)
            .cloned()
    };
    // Machine's areas grow and shrink with their numbers: there it's the key alone.
    let same = |a: &(u16, u16, Named, u16), b: &(u16, u16, Named, u16)| match (&a.2, &b.2) {
        (Named::Machine(a), Named::Machine(b)) => a == b,
        _ => a == b,
    };
    let now_there = fresh.lines().into_iter().find(|(at, _)| *at == y);
    let now_there = now_there.and_then(|(_, line)| on(&line));
    let was = shown.and_then(|(line, since)| Some((on(line)?, since)));
    match (now_there, was) {
        (None, None) => Pressed::Act,
        (Some(now_there), Some((was, since))) if same(&now_there, &was) => {
            if armed && !crate::rows_shown::stood(since, now, arm) {
                Pressed::JustMoved
            } else {
                Pressed::Act
            }
        }
        _ => Pressed::Changed,
    }
}

/// The ink a tab is laid out with: it draws where it has a grid, and notes where its controls
/// are either way.
struct Ink<'g> {
    grid: Option<&'g mut Grid>,
    theme: &'g Theme,
    measure: &'g dyn Measure,
    hover: Option<(u16, u16)>,
    /// The colour under what's drawn now.
    ground: Rgb,
    /// The rows a tab has on screen.
    area: Rect,
    top: u16,
    spots: Vec<(Rect, Hit)>,
    /// Each line a row shows on: its y, where the row starts and its width, which row, and
    /// which of its lines.
    marks: Vec<(u16, u16, u16, Named, u16)>,
}

/// The size of a pill's verb, of the words'.
const PILL_WORDS: u8 = 72;

/// What a notification wants of the person as a pill of its colour, its shape and its verb in
/// it (#127). Every pill is as wide as the widest verb's, so the titles after them line up,
/// and keeps more than 8 px of air before its shape and after its verb.
pub(crate) struct WantPill {
    want: cellix_components::want::Want,
    x: u16,
    left: f32,
    /// Columns it takes, the title starting a column after.
    pub(crate) cells: u16,
    wide: f32,
    /// What it says, its want's verb unless `saying` gave it another.
    verb: &'static str,
    /// How wide that verb is, where the pill is painted.
    verb_width: f32,
    in_cells: bool,
}

/// The pill of `want` from `left`, which may fall between columns, as the Agents list stands
/// it at its row's end, saying its want's verb.
pub(crate) fn want_pill_at(
    measure: &dyn Measure,
    left: f32,
    want: cellix_components::want::Want,
) -> WantPill {
    use cellix_components::want::Want;
    let x = left.floor() as u16;
    if measure.in_cells() {
        let most = Want::ALL.iter().map(|w| w.verb().len()).max().unwrap_or(0) as u16;
        return WantPill {
            want,
            x,
            left,
            cells: most + 2,
            wide: f32::from(most + 2),
            verb: want.verb(),
            verb_width: 0.0,
            in_cells: true,
        };
    }
    let verbs = (Want::ALL.iter())
        .map(|w| measure.width(w.verb(), font(PILL_WORDS, false)))
        .fold(0.0, f32::max);
    // Air, the shape, a gap, the verb, air.
    let wide = PILL_AIR + PILL_SHAPE + PILL_GAP + verbs + PILL_AIR;
    WantPill {
        want,
        x,
        left,
        // Up to the column its end falls in, from the one its start does.
        cells: (left + wide).ceil() as u16 - x,
        wide,
        verb: want.verb(),
        verb_width: measure.width(want.verb(), font(PILL_WORDS, false)),
        in_cells: false,
    }
}

/// What a Notifications row that would say APPROVE says while no row may Allow: nothing on
/// the list approves (claude-1 on ui-expert's review of #172's scenes, for 0.40).
const ASKS: &str = "ASKS";

/// How far under its row's top a pointed row's band starts: a twentieth of a row, 2.8 px at the
/// tour's 56 px rows, so a group's "you are here" pill over the first row stands 8 px off it
/// (claude-1, the person's 8 px). Its foot is on the next row's top.
const BAND_TOP: f32 = 0.05;

/// What a row that asks says on its second line while no row may Allow: where its Allow is,
/// beside the Go to Tab that takes the person there (claude-1, for 0.40).
const ALLOW_ON_CARD: &str = "Allow it on its card";

/// Columns of air either end of a pill, the shape's and the gap after it.
const PILL_AIR: f32 = 0.7;
const PILL_SHAPE: f32 = 1.0;
const PILL_GAP: f32 = 0.35;

/// The word a request's pill says: APPROVE where a row may Allow, else ASKS, as nothing in
/// the list approves (#154: the Agents list says what Notifications says).
pub(crate) fn approval_word() -> &'static str {
    if crate::app::row_allows() {
        cellix_components::want::Want::Approval.verb()
    } else {
        ASKS
    }
}

/// The pill a notification wanting `want` wears, from `left`, in the word `approval_word`
/// gives a request: Notifications' rows and the Agents list's both wear it (#154).
pub(crate) fn said_pill(
    measure: &dyn Measure,
    left: f32,
    want: cellix_components::want::Want,
) -> WantPill {
    let pill = want_pill_at(measure, left, want);
    if want == cellix_components::want::Want::Approval {
        pill.saying(approval_word(), measure)
    } else {
        pill
    }
}

impl WantPill {
    /// The cells its shape, a space and its verb take on the cell tier.
    pub(crate) fn said_cells(&self) -> f32 {
        self.verb.chars().count() as f32 + 2.0
    }

    /// The pill saying `verb` in its want's place, no wider: the pill keeps the width the
    /// longest verb needs, so titles stay in line.
    fn saying(self, verb: &'static str, measure: &dyn Measure) -> Self {
        let verb_width = if self.in_cells {
            0.0
        } else {
            measure.width(verb, font(PILL_WORDS, false))
        };
        Self {
            verb,
            verb_width,
            ..self
        }
    }

    /// How wide it is, in columns.
    pub(crate) fn width(&self) -> f32 {
        self.wide
    }

    pub(crate) fn draw(&self, grid: &mut Grid, y: u16, theme: &Theme, ground: Rgb) {
        let colour = self.want.colour(theme);
        let left = self.left;
        if self.in_cells {
            // A console's font: the shape's character and the verb, in its colour.
            let style = Style {
                fg: colour,
                bg: ground,
                bold: true,
                ..theme.text
            };
            let said = format!("{} {}", self.want.mark(), self.verb);
            grid.put_str(self.x, y, &said, style, self.x + self.cells);
            return;
        }
        // Tall enough that its words keep 8 px over and under them on the terminal's line.
        let bounds = Bounds::cells(left, f32::from(y) + 0.1, self.wide, 0.8);
        grid.panel(bounds, 50, Some(colour), None);
        let ink = self.want.ink(theme);
        // The shape as the tabs and Desktop draw it, a disc with its mark cut out, about the
        // verb's height (the ui-expert's review: an outline the capitals' size read apart).
        let side = 0.72;
        // The shape and the verb stand in the middle of the pill, which is as wide as the
        // longest verb needs: as much air before the shape as after this verb, not all the
        // spare room on the right (the ui-expert's review of 0.39: FAILED 15 and 40 px, DONE
        // 15 and 50).
        let gap = (PILL_SHAPE - side) / 2.0 + PILL_GAP;
        let own = self.verb_width.max(0.0);
        let start = left + (self.wide - (side + gap + own)) / 2.0;
        let middle = start + side / 2.0;
        grid.paint.push(cellix_render::Paint::Icon {
            bounds: Bounds::cells(
                middle - side,
                f32::from(y) + 0.5 - side / 2.0,
                side * 2.0,
                side,
            ),
            icon: self.want.mark_icon(),
            color: ink,
        });
        let words = start + side + gap;
        // Its cells keep the row's own ground: in the pill's colour, they painted a square
        // block over the round pill (the ui-expert's review of #127).
        let style = Style {
            fg: ink,
            bg: ground,
            bold: false,
            ..theme.text
        };
        grid.label_at(
            words,
            words.floor() as u16,
            y,
            self.verb,
            style,
            self.x + self.cells,
            PILL_WORDS,
        );
    }
}

/// The code font, at a note's size: a request's command (#172).
const CODE: Font = Font {
    mono: true,
    bold: false,
    italic: false,
    size: NOTE,
};

fn font(size: u8, bold: bool) -> Font {
    Font {
        size,
        bold,
        ..Font::default()
    }
}

impl Ink<'_> {
    fn y(&self, r: u16) -> Option<u16> {
        let y = (self.area.y + r).checked_sub(self.top)?;
        (y >= self.area.y && y < self.area.bottom()).then_some(y)
    }

    fn cells(&self) -> bool {
        self.measure.in_cells()
    }

    fn style(&self, fg: Rgb, bold: bool) -> Style {
        Style {
            fg,
            bg: self.ground,
            bold,
            italic: false,
            underline: false,
            painted: false,
        }
    }

    /// Notes a place `w` columns wide and `rows` tall from row `r` that takes a press, and
    /// says whether the pointer is on it.
    fn spot(&mut self, (x, r): (u16, u16), (w, rows): (u16, u16), hit: Hit) -> bool {
        let Some(top) = (0..rows).find_map(|i| self.y(r + i)) else {
            return false;
        };
        let bottom = ((r + rows).saturating_sub(self.top) + self.area.y).min(self.area.bottom());
        let rect = Rect::new(x, top, w, bottom.saturating_sub(top));
        let on = self.hover.is_some_and(|(hx, hy)| rect.contains(hx, hy));
        self.spots.push((rect, hit));
        on
    }

    /// Notes the lines a row takes on screen, and which row it is.
    fn mark(&mut self, (x, r): (u16, u16), (w, rows): (u16, u16), named: &Named) {
        for line in 0..rows {
            if let Some(y) = self.y(r + line) {
                self.marks.push((y, x, w, named.clone(), line));
            }
        }
    }

    /// The rows `from` to `to` of a tab on screen, in fractions, cut to what shows.
    fn rows(&self, from: f32, to: f32) -> Option<(f32, f32)> {
        let shift = f32::from(self.area.y) - f32::from(self.top);
        let (from, to) = (from + shift, to + shift);
        let from = from.max(f32::from(self.area.y));
        let to = to.min(f32::from(self.area.bottom()));
        (to > from).then_some((from, to))
    }

    /// A panel from column `x`, `w` wide, over rows `from` to `to` of the tab.
    fn panel(
        &mut self,
        (x, w): (f32, f32),
        (from, to): (f32, f32),
        look: (u8, Option<Rgb>, Option<Rgb>),
    ) {
        let Some((from, to)) = self.rows(from, to) else {
            return;
        };
        if let Some(grid) = self.grid.as_deref_mut() {
            grid.panel(Bounds::cells(x, from, w, to - from), look.0, look.1, look.2);
        }
    }

    /// Words from column `x` on row `r`, cut short at `right`; gives where they end.
    fn words(
        &mut self,
        (x, r): (u16, u16),
        text: &str,
        (fg, bold, size): (Rgb, bool, u8),
        right: u16,
    ) -> f32 {
        self.words_at((f32::from(x), x, r), text, (fg, bold, size), right)
    }

    /// The same, starting between columns.
    fn words_at(
        &mut self,
        (at, x, r): (f32, u16, u16),
        text: &str,
        (fg, bold, size): (Rgb, bool, u8),
        right: u16,
    ) -> f32 {
        let font = font(size, bold);
        let room = f32::from(right).max(at) - at;
        let shown = crate::context::elide_in(text, room, font, self.measure);
        let end = at + self.measure.width(&shown, font);
        let Some(y) = self.y(r) else {
            return end;
        };
        let style = self.style(fg, bold);
        if let Some(grid) = self.grid.as_deref_mut() {
            grid.label_at(at, x, y, &shown, style, right, size);
        }
        end
    }

    /// Words in the code font from `at` on row `r`, as far as `right`: in cells, as the
    /// cells draw them. Gives where they end.
    fn code_at(&mut self, (at, r): (f32, u16), text: &str, fg: Rgb, right: u16) -> f32 {
        if self.cells() {
            return self.words_at((at, at as u16, r), text, (fg, false, NOTE), right);
        }
        let end = at + self.measure.width(text, CODE);
        let Some(y) = self.y(r) else {
            return end;
        };
        if let Some(grid) = self.grid.as_deref_mut() {
            grid.text_run(
                (at, f32::from(y)),
                f32::from(right),
                text,
                (fg, false),
                CODE,
            );
        }
        end
    }

    /// Words whose right edge is at `right`.
    fn words_right(&mut self, (right, r): (u16, u16), text: &str, (fg, size): (Rgb, u8)) {
        let Some(y) = self.y(r) else {
            return;
        };
        let style = self.style(fg, false);
        if let Some(grid) = self.grid.as_deref_mut() {
            grid.label_right(right, y, text, style, size);
        }
    }

    /// A paragraph wrapped to the columns from `x` to `right`: the rows it took.
    fn para(&mut self, (x, r): (u16, u16), text: &str, (fg, size): (Rgb, u8), right: u16) -> u16 {
        let lines = crate::threads::wrap_in(
            text,
            f32::from(right.saturating_sub(x).max(4)),
            font(size, false),
            self.measure,
        );
        for (i, line) in lines.iter().enumerate() {
            self.words((x, r + i as u16), line, (fg, false, size), right);
        }
        lines.len().max(1) as u16
    }

    fn heading(&mut self, (x, r): (u16, u16), name: &str, right: u16) {
        let Some(y) = self.y(r) else {
            return;
        };
        let theme = self.theme;
        let ground = Theme {
            sidebar: Style {
                bg: self.ground,
                ..theme.sidebar
            },
            ..*theme
        };
        if let Some(grid) = self.grid.as_deref_mut() {
            crate::palette::section_heading(
                grid,
                (x, right, y),
                (&name.to_uppercase(), None),
                None,
                &ground,
            );
        }
    }

    fn button_width(&self, label: &str) -> u16 {
        crate::measures::button_cells(label, self.measure)
            .chars()
            .count() as u16
    }

    /// A button from column `x` on row `r`, the main one filled and the rest quiet; gives
    /// the column after it.
    fn button(&mut self, (x, r): (u16, u16), label: &str, primary: bool, hit: Hit) -> u16 {
        let cells = crate::measures::button_cells(label, self.measure);
        let width = cells.chars().count() as u16;
        let on = self.spot((x, r), (width, 1), hit);
        let theme = self.theme;
        let (fill, fg) = if primary {
            (theme.button, theme.button_text)
        } else {
            (theme.quiet_button(self.ground), theme.text.fg)
        };
        let fill = if on { theme.quiet_button(fill) } else { fill };
        let style = self.style(fg, false);
        if let (Some(y), Some(grid)) = (self.y(r), self.grid.as_deref_mut()) {
            grid.button(x, y, &cells, label, fill, style);
        }
        x + width
    }

    /// How wide a chip of `text` is, in columns.
    fn chip_width(&self, text: &str) -> f32 {
        let pad = if self.cells() { 1.0 } else { 0.7 };
        self.measure.width(text, font(NOTE, false)) + pad * 2.0
    }

    /// A chip of coloured words on their colour's wash; dashed and unwashed where it says
    /// what isn't so. Gives where it ends.
    fn chip(&mut self, (x, r): (f32, u16), text: &str, color: Rgb, dashed: bool) -> f32 {
        let pad = if self.cells() { 1.0 } else { 0.7 };
        let wide = self.measure.width(text, font(NOTE, false));
        let end = x + wide + pad * 2.0;
        let Some(y) = self.y(r) else {
            return end;
        };
        let style = Style {
            painted: true,
            ..self.style(color, false)
        };
        let ground = self.ground;
        let border = self.theme.border;
        let cell = x.ceil() as u16;
        if let Some(grid) = self.grid.as_deref_mut() {
            let chip = Bounds::cells(x, f32::from(y) + 0.08, wide + pad * 2.0, 0.84);
            if dashed {
                grid.dashed_panel(chip, 30, None, mix(border, color, 0.3));
            } else {
                grid.panel(chip, 30, Some(mix(ground, color, 0.16)), None);
            }
            let first = cell + if pad >= 1.0 { 1 } else { 0 };
            grid.put_str(first, y, text, style, end.ceil() as u16);
            grid.text_run(
                (x + pad, f32::from(y)),
                end,
                text,
                (color, false),
                font(NOTE, false),
            );
        }
        end
    }

    /// A still dot of `color` centred at column `x`.
    fn dot(&mut self, (x, r): (f32, u16), size: f32, color: Rgb) {
        let Some(y) = self.y(r) else {
            return;
        };
        let style = self.style(color, false);
        let across =
            crate::measures::rows_to_columns(self.measure) / self.measure.row_air().max(1.0);
        if let Some(grid) = self.grid.as_deref_mut() {
            grid.dot_in(
                (x - size * across / 2.0, x.floor() as u16),
                y,
                size,
                color,
                style,
            );
        }
    }
}

/// Where the layer's sheet is: the work area less a column of the frame either side.
fn sheet(area: Rect) -> Rect {
    if area.w > 8 {
        Rect::new(area.x + 1, area.y, area.w - 2, area.h)
    } else {
        area
    }
}

/// Draws the layer into `area`, and gives where its controls are and how many rows the tab in
/// front has; with no grid, only where they are.
pub fn draw(
    grid: Option<&mut Grid>,
    area: Rect,
    (layer, shown): (&Layer, &Shown),
    (theme, measure): (&Theme, &dyn Measure),
) -> Laid {
    let mut grid = grid;
    let sheet = sheet(area);
    if let Some(grid) = grid.as_deref_mut() {
        grid.fill(area, theme.activity);
        grid.fill(sheet, theme.text);
    }
    let mut spots = Vec::new();
    // The tabs along the top, and the way back.
    let row = Rect::new(sheet.x, sheet.y, sheet.w, 1.min(sheet.h));
    let mut ink = Ink {
        grid: grid.as_deref_mut(),
        theme,
        measure,
        hover: layer.hover,
        ground: theme.text.bg,
        area: row,
        top: 0,
        spots: Vec::new(),
        marks: Vec::new(),
    };
    tab_row(&mut ink, layer, shown);
    spots.append(&mut ink.spots);
    if let Some(grid) = grid.as_deref_mut()
        && !measure.in_cells()
    {
        let rule = Bounds::cells(
            f32::from(sheet.x),
            f32::from(sheet.y) + 1.0,
            f32::from(sheet.w),
            0.0,
        );
        grid.hairline(rule, theme.border);
    }
    let x = (sheet.x + MARGIN).min(sheet.right());
    let right = sheet.right().saturating_sub(MARGIN).max(x + 10);
    // Notifications' title is the layer's fixed part there: drawn where it stands unscrolled,
    // and never scrolled, as what came of a row's answer stands in it (codex-106 on e5e830bc,
    // 3; claude-1). What scrolls starts a row under it, measured from where it stood, so
    // nothing moves.
    let fixed = u16::from(layer.tab == Tab::Notifications).min(sheet.h.saturating_sub(2));
    if fixed > 0 {
        let mut ink = Ink {
            grid: grid.as_deref_mut(),
            theme,
            measure,
            hover: layer.hover,
            ground: theme.text.bg,
            area: Rect::new(sheet.x, sheet.y + 2, sheet.w, 1),
            top: 0,
            spots: Vec::new(),
            marks: Vec::new(),
        };
        notifications_title(&mut ink, (x, right), shown);
        spots.append(&mut ink.spots);
    }
    // The tab in front, a margin in from either side.
    let body = Rect::new(
        sheet.x,
        sheet.y + 2 + fixed,
        sheet.w,
        sheet.h.saturating_sub(2 + fixed),
    );
    let mut ink = Ink {
        grid: grid.as_deref_mut(),
        theme,
        measure,
        hover: layer.hover.filter(|(hx, hy)| body.contains(*hx, *hy)),
        ground: theme.text.bg,
        area: body,
        top: layer.top() + fixed,
        spots: Vec::new(),
        marks: Vec::new(),
    };
    let mut listed = machine_page::Listed::default();
    let rows = match layer.tab {
        Tab::Workspaces => workspaces(&mut ink, (x, right), shown.cards),
        Tab::Notifications => notifications(&mut ink, (x, right), layer, shown),
        Tab::Machine => {
            let page = &layer.machine_page;
            let (rows, at) = machine_page::draw(&mut ink, (x, right), page, shown.machine_name);
            listed = at;
            rows
        }
        Tab::Projects => {
            let column = Rect::new(x, body.y, right - x, body.h);
            let around = Around {
                here: shown.here,
                known: shown.cards.len(),
                preview: None,
                untracked: if shown.desktop && !layer.page.managing {
                    &[]
                } else {
                    shown.untracked
                },
            };
            let mut page = layer.page.clone();
            page.top = layer.top();
            let (found, rows) = compass_view::all(
                ink.grid.as_deref_mut(),
                column,
                (shown.compass, &page, &around),
                (ink.hover, theme, measure),
            );
            ink.spots.extend(
                found
                    .into_iter()
                    .map(|(rect, hit)| (rect, Hit::Compass(hit))),
            );
            rows
        }
    };
    spots.append(&mut ink.spots);
    let mut marks = std::mem::take(&mut ink.marks);
    if layer.tab == Tab::Machine
        && let Some(asked) = layer.machine_page.asked()
    {
        // The question stands over the page, and only its own buttons and the tabs act.
        spots.retain(|(rect, _)| rect.y == sheet.y);
        marks.clear();
        let mut ink = Ink {
            grid: grid.as_deref_mut(),
            theme,
            measure,
            hover: layer.hover,
            ground: theme.popup,
            area: body,
            top: 0,
            spots: Vec::new(),
            marks: Vec::new(),
        };
        machine_page::question(&mut ink, asked);
        spots.append(&mut ink.spots);
    }
    if let Some(grid) = grid
        && !measure.in_cells()
    {
        let bounds = Bounds::cells(
            f32::from(sheet.x),
            f32::from(sheet.y),
            f32::from(sheet.w),
            f32::from(sheet.h),
        );
        crate::app::sheet_edge(grid, bounds, theme.activity.bg, theme.border);
    }
    Laid {
        spots,
        rows,
        marks,
        list: listed.from,
        picked: listed.picked,
        machine_tops: listed.tops,
    }
}

/// The layer laid out: where its controls are, how many rows the tab in front has, and where
/// each row stands and what it shows, for what keeps which row stood where.
#[derive(Default)]
pub struct Laid {
    pub spots: Vec<(Rect, Hit)>,
    pub rows: u16,
    marks: Vec<(u16, u16, u16, Named, u16)>,
    /// The row of Machine's tab its list starts on.
    pub list: Option<u16>,
    pub machine_tops: Vec<u16>,
    /// The rows of the one picked in it, first and after the last.
    pub picked: Option<(u16, u16)>,
}

impl Laid {
    /// What each line of the screen shows of the rows, top down, for `RowsShown::drew`.
    pub fn lines(&self) -> Vec<(u16, Line)> {
        let mut lines: Vec<(u16, Line)> = Vec::new();
        for (y, x, w, named, line) in &self.marks {
            let entry = (*x, *w, named.clone(), *line);
            match lines.iter_mut().find(|(at, _)| at == y) {
                Some((_, on)) => on.push(entry),
                None => lines.push((*y, vec![entry])),
            }
        }
        lines.sort_by_key(|(y, _)| *y);
        lines
    }
}

/// What a tab says after its name: how many workspaces, what needs the person, or what waits;
/// with the colour it's said in.
fn tab_count(tab: Tab, shown: &Shown, theme: &Theme) -> Option<(String, Rgb)> {
    match tab {
        Tab::Machine => None,
        Tab::Workspaces => (shown.counted && !shown.cards.is_empty())
            .then(|| (shown.cards.len().to_string(), theme.secondary_words())),
        Tab::Projects => {
            let n = shown.compass.needs_count();
            (n > 0).then(|| {
                let said = if n == 1 {
                    "1 needs you".to_string()
                } else {
                    format!("{n} need you")
                };
                (said, theme.attention)
            })
        }
        Tab::Notifications => {
            let needs = shown.rows.iter().any(|r| r.item.kind.needs_you());
            let color = if needs { theme.attention } else { theme.news() };
            // The bell's number, so the two never differ.
            let count = crate::inbox::count(shown.rows);
            (count > 0).then(|| (count.to_string(), color))
        }
    }
}

/// The tabs, each its mark, its name and what it counts, and at the right the way back. Each
/// tab is as wide as what it holds and the same air either side, so the gaps between them are
/// even; what stands in the row is short enough to keep 8 px from the lines above and below.
fn tab_row(ink: &mut Ink, layer: &Layer, shown: &Shown) {
    let theme = ink.theme;
    let area = ink.area;
    let quiet = theme.secondary_words();
    let measure = ink.measure;
    let cells = measure.in_cells();
    let pad = if cells { 1.0 } else { 1.4 };
    // On cells every gap is a whole column, so words never run into each other.
    let (name_gap, count_gap) = if cells { (1.0, 1.0) } else { (0.6, 0.8) };
    let name_font = font(100, false);
    let note = font(NOTE, false);
    let button_font = font(crate::measures::BUTTON_TEXT, false);
    // The way back, sized first: the tabs give way to it.
    let full = format!("Back to {}", shown.back);
    let back_wide = |words: &str| {
        if cells {
            format!("[{words} · Esc]").chars().count() as f32
        } else {
            let room = crate::measures::BUTTON_ROOM;
            measure.width(words, button_font)
                + BACK_KEY_GAP
                + measure.width("Esc", note)
                + room * 2.0
        }
    };
    // Leave a gap after a count that calls for attention.
    let count_wide = |tab: Tab, count: &str| {
        let words = measure.width(count, note);
        match tab {
            Tab::Workspaces => words,
            _ if cells => words + 2.0,
            _ => words + 1.2,
        }
    };
    let tab_wide = |tab: Tab, named: bool| {
        let mut wide = pad + 2.0;
        if named {
            wide += name_gap + measure.width(tab.name(), name_font);
        }
        if let Some((count, _)) = tab_count(tab, shown, theme) {
            wide += count_gap + count_wide(tab, &count);
        }
        let wide = wide + pad;
        if cells { wide.ceil() } else { wide }
    };
    let room = f32::from(area.w.saturating_sub(2));
    let tabs = if shown.desktop {
        std::slice::from_ref(&layer.tab)
    } else {
        &Tab::ALL[..]
    };
    let tabs_full: f32 = tabs.iter().map(|t| tab_wide(*t, true)).sum();
    let (back, named_all) = if tabs_full + back_wide(&full) + 2.0 <= room {
        (full, true)
    } else if tabs_full + back_wide("Back") + 2.0 <= room {
        ("Back".to_string(), true)
    } else {
        ("Back".to_string(), false)
    };
    let y = area.y;
    let mut at = f32::from(area.x) + if cells { 1.0 } else { 0.5 };
    for &tab in tabs {
        let named = named_all || tab == layer.tab;
        let wide = tab_wide(tab, named);
        let (first, last) = (at.floor() as u16, (at + wide).ceil() as u16);
        let on = ink.spot((first, 0), (last - first, 1), Hit::Tab(tab));
        let chosen = tab == layer.tab;
        let color = if chosen || on { theme.text.fg } else { quiet };
        if let Some(grid) = ink.grid.as_deref_mut() {
            if cells {
                if chosen {
                    let style = Style {
                        bg: theme.tint,
                        ..theme.text
                    };
                    grid.fill(Rect::new(first, y, last - first, 1), style);
                }
            } else if chosen {
                let line = Bounds::cells(at, f32::from(y) + 1.0 - TAB_LINE, wide, TAB_LINE);
                grid.panel(line, 0, Some(theme.accent), None);
            } else if on {
                let chip = Bounds::cells(at + 0.3, f32::from(y) + 0.2, wide - 0.6, 0.6);
                grid.panel(chip, 22, Some(theme.row_hover), None);
            }
        }
        let ground = if chosen && cells {
            theme.tint
        } else {
            theme.text.bg
        };
        let saved = ink.ground;
        ink.ground = ground;
        let (icon, fallback) = tab.icon();
        let mut x = at + pad;
        if let Some(grid) = ink.grid.as_deref_mut() {
            let style = Style {
                fg: color,
                bg: ground,
                ..theme.text
            };
            let mark = if chosen && tab == Tab::Projects {
                theme.accent
            } else {
                color
            };
            grid.glyph(x, y, icon, mark, fallback, style);
        }
        x += 2.0;
        if named {
            x += name_gap;
            let cell = x.ceil() as u16;
            x = ink.words_at((x, cell, 0), tab.name(), (color, chosen, 100), last);
        }
        if let Some((count, tint)) = tab_count(tab, shown, theme) {
            let start = x + count_gap;
            let cell = start.ceil() as u16;
            // A short pill clipped the descender of “you”. Let the count
            // use the whole row, keeping its attention colour.
            let shade = if tab == Tab::Workspaces { quiet } else { tint };
            ink.words_at((start, cell, 0), &count, (shade, false, NOTE), last);
        }
        ink.ground = saved;
        at += wide;
    }
    // The way back, at the right: a quiet button that says the key too, a button as any other
    // in a row of tabs: the row's chip (`bar_chip`), a button's words and its air either side.
    let wide = back_wide(&back);
    let cols = wide.ceil() as u16;
    let start = area.right().saturating_sub(cols + 1);
    let on = ink.spot((start, 0), (cols, 1), Hit::Back);
    let ground = theme.text.bg;
    if let Some(grid) = ink.grid.as_deref_mut() {
        let fill = theme.secondary(ground, on);
        // The cells under the words keep the sheet's ground: they're more than the words'
        // pixels, and in the button's colour they showed past its round end as a square.
        let style = Style {
            fg: theme.text.fg,
            bg: ground,
            painted: true,
            ..theme.text
        };
        if cells {
            let style = Style {
                painted: false,
                ..style
            };
            grid.put_str(start, y, &format!("[{back} · Esc]"), style, area.right());
        } else {
            // It ends a column short of the sheet's edge, wherever its columns start, so its
            // words have the same air on both sides.
            let left = f32::from(area.right()) - 1.0 - wide;
            back_chip(grid, (left, y, wide), fill, measure, shown.desktop);
            let words_at = left + crate::measures::BUTTON_ROOM;
            let words_wide = measure.width(&back, button_font);
            let key_at = words_at + words_wide + BACK_KEY_GAP;
            let key_wide = measure.width("Esc", note);
            // The screen's text says what the button is, from its first column, as much of
            // it as its columns hold: the key only where it fits whole.
            let end = grid.put_str(start, y, &back, style, area.right());
            if end + 4 <= area.right() {
                grid.put_str(end + 1, y, "Esc", style, area.right());
            }
            grid.button_label(
                words_at + words_wide / 2.0,
                f32::from(y),
                &back,
                theme.text.fg,
                crate::measures::BUTTON_TEXT,
            );
            grid.button_label(key_at + key_wide / 2.0, f32::from(y), "Esc", quiet, NOTE);
        }
    }
}

/// The way back's chip, `wide` columns from `left` on the tab row `y`: the row's chip
/// (`bar_chip`), but the sheet's top edge is a line in the row's first pixels, so it stands in
/// the middle of what's left of the row under that line, and no taller than keeps `LINE_AIR`
/// from it and from the line under the row. Centred on the whole row it stood 7 px under the
/// sheet's edge and 8 over the line.
fn back_chip(
    grid: &mut Grid,
    (left, y, wide): (f32, u16, f32),
    fill: Rgb,
    measure: &dyn Measure,
    desktop: bool,
) {
    let Some((_, row_px)) = measure.cell_pixels() else {
        crate::measures::bar_chip(grid, (left, y, wide), (22, fill), measure);
        return;
    };
    let row = row_px as f32;
    let line = row / measure.row_air().max(1.0);
    let edge = crate::measures::line_pixels(measure);
    let clear = row - edge;
    let (share, _) = crate::measures::bar_chip_height(measure);
    // At Desktop's 54 px row the Esc capital starts 7 px below the fill.
    // Use the two spare pixels in a tall row while preserving both outer gaps.
    let extra = if desktop { 2.0 } else { 0.0 };
    let high = (share * line + extra).min(clear - 2.0 * crate::measures::LINE_AIR);
    let top = edge + (clear - high) / 2.0;
    // It's kept at its height in pixels (`inset`), standing in the middle of its bounds.
    let rows = high / line;
    let from = (top - (rows * row - high) / 2.0) / row;
    grid.paint.push(cellix_render::Paint::Panel {
        bounds: Bounds::cells(left, f32::from(y) + from, wide, rows),
        radius: 22,
        fill: Some(fill),
        border: None,
        shadow: false,
        dashed: false,
        inset: true,
    });
}

// ---------------------------------------------------------------------------------------
// Workspaces

/// The title of a tab, what it says beside it, and a button at the right if it has one.
fn title(
    ink: &mut Ink,
    (x, right): (u16, u16),
    (name, said): (&str, &str),
    button: Option<(&str, Hit)>,
) {
    let quiet = ink.theme.secondary_words();
    title_in(ink, (x, right), (name, said), button, quiet);
}

/// A layer page's title, with what it says after it in `said_fg`.
fn title_in(
    ink: &mut Ink,
    (x, right): (u16, u16),
    (name, said): (&str, &str),
    button: Option<(&str, Hit)>,
    said_fg: Rgb,
) {
    let theme = ink.theme;
    let end_room = button
        .as_ref()
        .map_or(0, |(label, _)| ink.button_width(label) + 2);
    let end = ink.words((x, 0), name, (theme.heading, true, TITLE), right);
    let after = (end + 2.0).ceil() as u16;
    ink.words(
        (after, 0),
        said,
        (said_fg, false, 100),
        right.saturating_sub(end_room),
    );
    if let Some((label, hit)) = button {
        let wide = ink.button_width(label);
        ink.button((right.saturating_sub(wide), 0), label, false, hit);
    }
}

fn state_colour(state: State, theme: &Theme) -> Rgb {
    match state {
        State::Asking => theme.attention,
        State::Working => theme.accent,
        State::Done => theme.git_added,
        State::Idle | State::Stopped => theme.disabled,
    }
}

fn urgency_colour(urgency: Urgency, theme: &Theme) -> Rgb {
    match urgency {
        Urgency::NeedsYou => theme.attention,
        Urgency::Working => theme.accent,
        Urgency::Done => theme.git_added,
        Urgency::Idle => theme.disabled,
    }
}

/// The rows a card's words take: its name, its folder, its agents, and its foot.
fn card_rows(card: &Card) -> u16 {
    let listed = card.agents.len().clamp(1, AGENTS) as u16;
    let more = u16::from(card.agents.len() > AGENTS);
    2 + listed + more + 1
}

/// Every workspace as a card, three or two to a row where there's room, and a card that
/// opens another.
fn workspaces(ink: &mut Ink, (x, right): (u16, u16), cards: &[Card]) -> u16 {
    title(
        ink,
        (x, right),
        (
            "Workspaces",
            "Every folder Cellix keeps on this machine, running or stopped",
        ),
        Some(("+ New Workspace", Hit::New)),
    );
    let mut r = 2;
    let width = right - x;
    let across: u16 = if width >= 120 {
        3
    } else if width >= 70 {
        2
    } else {
        1
    };
    // As even as whole columns allow: what's left of dividing the row goes a column each to
    // the first cards.
    let room = width - CARD_GAP * (across - 1);
    let (card_w, spare) = (room / across, room % across);
    let places: Vec<usize> = (0..=cards.len()).collect();
    for chunk in places.chunks(usize::from(across)) {
        let height = chunk
            .iter()
            .map(|i| cards.get(*i).map_or(4, card_rows))
            .max()
            .unwrap_or(4);
        for (column, index) in chunk.iter().enumerate() {
            let column = column as u16;
            let left = x + column * (card_w + CARD_GAP) + column.min(spare);
            let w = card_w + u16::from(column < spare);
            match cards.get(*index) {
                Some(card) => draw_card(ink, (left, r, w, height), card, *index),
                None => new_card(ink, (left, r, w, height)),
            }
        }
        r += height + 1;
    }
    r
}

/// The ground of a card where there are only cells: a little lighter than the sheet's.
fn card_ground(theme: &Theme) -> Rgb {
    mix(theme.text.bg, theme.text.fg, 0.05)
}

fn draw_card(ink: &mut Ink, (left, r, w, h): (u16, u16, u16, u16), card: &Card, index: usize) {
    let theme = ink.theme;
    let right = left + w;
    let on = ink.spot((left, r), (w, h), Hit::Open(index));
    ink.mark((left, r), (w, h), &Named::Card(CardRow::of(card)));
    let fill = card_ground(theme);
    let line = if card.here {
        mix(theme.text.bg, theme.accent, 0.55)
    } else if on {
        mix(theme.border, theme.text.fg, 0.25)
    } else {
        theme.border
    };
    let cells = ink.cells();
    if cells {
        if let Some(grid) = ink.grid.as_deref_mut() {
            for row in r..r + h {
                let y = (ink.area.y + row).checked_sub(ink.top);
                if let Some(y) = y.filter(|y| *y >= ink.area.y && *y < ink.area.bottom()) {
                    let style = Style {
                        bg: fill,
                        ..theme.text
                    };
                    grid.fill(Rect::new(left, y, w, 1), style);
                }
            }
        }
    } else {
        ink.panel(
            (f32::from(left), f32::from(w)),
            (f32::from(r) - CARD_PAD, f32::from(r + h) + CARD_PAD),
            (24, Some(fill), Some(line)),
        );
    }
    let saved = ink.ground;
    ink.ground = fill;
    let x = left + INSET;
    let inner = right.saturating_sub(INSET);
    let text = theme.text.fg;
    let quiet = theme.secondary_words();
    // Its dot and name, "you are here", and Compass's word on it at the right.
    ink.dot(
        (f32::from(x) + 0.5, r),
        crate::measures::WAIT_SPIN,
        state_colour(card.state, theme),
    );
    let (said, color, dashed) = match &card.tracked {
        Tracked::No => ("Not in Compass".to_string(), quiet, true),
        Tracked::Reading => ("Reading…".to_string(), quiet, true),
        Tracked::Read(words, status) => (
            words.clone(),
            compass_view::status_colour(*status, theme),
            false,
        ),
    };
    let chip_wide = ink.chip_width(&said);
    let chip_at = f32::from(inner) - chip_wide;
    let name_end = (chip_at - 1.0).max(f32::from(x + 4)) as u16;
    let end = ink.words((x + 2, r), &card.name, (text, true, 100), name_end);
    let here = "you are here";
    if card.here && end + 1.0 + ink.chip_width(here) < chip_at - 1.0 {
        ink.chip((end + 0.8, r), here, theme.accent, false);
    }
    ink.chip((chip_at, r), &said, color, dashed);
    // Where it is.
    ink.words((x, r + 1), &card.place, (quiet, false, NOTE), inner);
    // Its agents, each with what it's doing.
    let mut at = r + 2;
    if card.agents.is_empty() {
        ink.words((x, at), "No agents running", (quiet, false, NOTE), inner);
        at += 1;
    }
    for agent in card.agents.iter().take(AGENTS) {
        ink.dot(
            (f32::from(x) + 0.5, at),
            0.5,
            urgency_colour(agent.urgency, theme),
        );
        let end = ink.words((x + 2, at), &agent.name, (text, false, NOTE), inner);
        let words_at = end + 1.0;
        let said_color = if agent.urgency == Urgency::NeedsYou {
            theme.attention
        } else {
            quiet
        };
        let room = f32::from(inner).max(words_at) - words_at;
        let met = crate::clash::fit(&agent.words, room, font(NOTE, false), ink.measure);
        ink.words_at(
            (words_at, words_at.ceil() as u16, at),
            met.as_deref().unwrap_or(&agent.words),
            (said_color, false, NOTE),
            inner,
        );
        at += 1;
    }
    if card.agents.len() > AGENTS {
        let more = format!("and {} more", card.agents.len() - AGENTS);
        ink.words((x + 2, at), &more, (quiet, false, NOTE), inner);
    }
    // Its foot: what it last did, and its buttons.
    let foot = r + h - 1;
    // A workspace whose sessions stopped is closed, not stopped: there's nothing to stop.
    let (main, other) = match (card.index, card.resume) {
        (_, true) => ("Resume", "Close"),
        (Some(_), false) => ("Open", "Stop"),
        (None, false) => ("Open", "Close"),
    };
    let other_wide = ink.button_width(other);
    let main_wide = ink.button_width(main);
    let other_at = inner.saturating_sub(other_wide);
    let main_at = other_at.saturating_sub(main_wide + 1);
    ink.words(
        (x, foot),
        &card.last,
        (
            if card.state == State::Asking {
                theme.attention
            } else {
                quiet
            },
            false,
            NOTE,
        ),
        main_at.saturating_sub(1),
    );
    ink.button((main_at, foot), main, true, Hit::Open(index));
    ink.button((other_at, foot), other, false, Hit::Stop(CardRow::of(card)));
    ink.ground = saved;
}

/// The card that opens another workspace, where the next card would be.
fn new_card(ink: &mut Ink, (left, r, w, h): (u16, u16, u16, u16)) {
    let theme = ink.theme;
    let on = ink.spot((left, r), (w, h), Hit::New);
    let line = if on {
        theme.accent
    } else {
        mix(theme.border, theme.text.fg, 0.12)
    };
    if ink.cells() {
        let style = Style {
            fg: line,
            ..theme.text
        };
        if let Some(y) = ink.y(r)
            && let Some(grid) = ink.grid.as_deref_mut()
        {
            let dashes = "┄".repeat(usize::from(w));
            grid.put_str(left, y, &dashes, style, left + w);
        }
    } else {
        let Some((from, to)) = ink.rows(f32::from(r) - CARD_PAD, f32::from(r + h) + CARD_PAD)
        else {
            return;
        };
        if let Some(grid) = ink.grid.as_deref_mut() {
            let bounds = Bounds::cells(f32::from(left), from, f32::from(w), to - from);
            let fill = on.then_some(theme.page_hover);
            grid.dashed_panel(bounds, 24, fill, line);
        }
    }
    let middle = r + h / 2;
    let label = "+ New Workspace";
    let note = "Open a folder, or make a new one";
    let measure = ink.measure;
    let centre = |words: &str, size: u8| {
        let wide = measure.width(words, font(size, false));
        let at = f32::from(left) + (f32::from(w) - wide).max(0.0) / 2.0;
        (at, at.floor() as u16)
    };
    let (at, cell) = centre(label, 100);
    let row = middle.saturating_sub(1);
    let from = ink.grid.as_deref().map_or(0, Grid::painted_so_far);
    ink.words_at((at, cell, row), label, (theme.accent, true, 100), left + w);
    let (at, cell) = centre(note, NOTE);
    let quiet = theme.secondary_words();
    ink.words_at((at, cell, middle), note, (quiet, false, NOTE), left + w);
    // An odd number of rows has its middle in a row's middle: the two lines go down half a
    // row to stand either side of it.
    if h % 2 == 1
        && let Some(grid) = ink.grid.as_deref_mut()
    {
        grid.lift_since(from, -0.5);
    }
}

// ---------------------------------------------------------------------------------------
// Notifications

/// Whether a kind is one that needs the person rather than one that's only finished.
fn needs(kind: Kind) -> bool {
    kind.needs_you()
}

/// Notifications: what needs the person first, then finished turns, each grouped by
/// workspace; chips to show one or the other, and one workspace's; and Clear finished.
/// Notifications' title, in the layer's fixed part: what came of the last row's answer pressed
/// here stands in place of what it says, in the warning colour.
fn notifications_title(ink: &mut Ink, (x, right): (u16, u16), shown: &Shown) {
    let finished = (shown.rows.iter()).filter(|r| r.item.clears()).count();
    let clear = (finished > 0).then_some(("Clear finished", Hit::ClearFinished));
    let Some(said) = shown.said else {
        let what = "From every workspace, what needs you first";
        return title(ink, (x, right), ("Notifications", what), clear);
    };
    // Where the row is short, the warning keeps its room first: Clear finished gives way, then
    // the title, then the warning says itself shortly (codex-106 on a2c1443f, 3).
    let warning = ink.theme.warning();
    let room = f32::from(right.saturating_sub(x));
    let name = ink.measure.width("Notifications", font(TITLE, true)) + 2.0;
    let words = |text: &str| ink.measure.width(text, font(100, false));
    let button = (clear.as_ref()).map_or(0.0, |(label, _)| f32::from(ink.button_width(label) + 2));
    if name + words(said) + button <= room {
        title_in(ink, (x, right), ("Notifications", said), clear, warning);
    } else if name + words(said) <= room {
        title_in(ink, (x, right), ("Notifications", said), None, warning);
    } else {
        let short = if words(said) <= room {
            said
        } else {
            compact(said)
        };
        ink.words((x, 0), short, (warning, false, 100), right);
    }
}

/// What came of a row's answer in fewer words, for a title too narrow for it whole.
fn compact(said: &str) -> &str {
    match said {
        CHANGED => "Nothing done: it changed",
        JUST_MOVED => "Nothing done: press again",
        NOT_WHOLE | NOT_FROM_HERE => "Nothing done: see its tab",
        ANSWER_UNCONFIRMED => "Unconfirmed: see its tab",
        said => said,
    }
}

/// Notifications' page under its title (`notifications_title`), which is in the layer's fixed
/// part: its rows count from where the title stands.
fn notifications(ink: &mut Ink, (x, right): (u16, u16), layer: &Layer, shown: &Shown) -> u16 {
    let theme = ink.theme;
    let rows = shown.rows;
    let finished = rows.iter().filter(|r| !r.item.kind.needs_you()).count();
    if rows.is_empty() {
        return empty(ink, (x, right));
    }
    // The chips.
    let r = 2;
    let needing = rows.len() - finished;
    let mut at = f32::from(x);
    for (filter, name, count, color) in [
        (Filter::All, "All", rows.len(), theme.text.fg),
        (Filter::NeedsYou, "Needs you", needing, theme.attention),
        (Filter::Finished, "Finished", finished, theme.news()),
    ] {
        at = filter_chip(
            ink,
            (at, r),
            &format!("{name} {count}"),
            (color, layer.filter == filter),
            Hit::Filter(filter),
        ) + 1.0;
    }
    if let Some(y) = ink.y(r)
        && let Some(grid) = ink.grid.as_deref_mut()
    {
        let rule = Bounds::cells(at + 0.2, f32::from(y) + 0.2, 0.0, 0.6);
        grid.hairline(rule, theme.border);
    }
    at += 1.4;
    let place_name = layer
        .place
        .as_deref()
        .and_then(|root| rows.iter().find(|r| r.root == root))
        .map_or("Every workspace".to_string(), |r| r.place.clone());
    let chooser_at = at;
    filter_chip(
        ink,
        (at, r),
        &format!("{place_name} ▾"),
        (theme.text.fg, layer.choosing),
        Hit::Chooser,
    );

    // The rows, needs-you first, each section grouped by workspace in the order its newest
    // came.
    let mut r = r + 2;
    let picked: Vec<(usize, &Listed)> = rows
        .iter()
        .enumerate()
        .filter(|(_, row)| layer.filter.takes(row.item.kind))
        .filter(|(_, row)| layer.place.as_deref().is_none_or(|p| row.root == p))
        .collect();
    if picked.is_empty() {
        let said = match layer.filter {
            Filter::NeedsYou => "Nothing needs you here.",
            Filter::Finished => "Nothing finished here.",
            Filter::All => "Nothing waits here.",
        };
        ink.words((x, r), said, (theme.secondary_words(), false, 100), right);
        r += 1;
    }
    for (heading, section) in [("Needs you", true), ("Finished", false)] {
        let listed: Vec<&(usize, &Listed)> = picked
            .iter()
            .filter(|(_, row)| needs(row.item.kind) == section)
            .collect();
        if listed.is_empty() {
            continue;
        }
        ink.heading((x, r), heading, right);
        r += 1;
        let mut places: Vec<&Path> = Vec::new();
        for (_, row) in &listed {
            if !places.contains(&row.root.as_path()) {
                places.push(&row.root);
            }
        }
        for place in places {
            let group: Vec<&&(usize, &Listed)> =
                listed.iter().filter(|(_, row)| row.root == place).collect();
            let first = group[0].1;
            let end = ink.words((x, r), &first.place, (theme.text.fg, true, 100), right);
            if first.here {
                ink.chip((end + 0.8, r), "you are here", theme.accent, false);
            }
            r += 1;
            for (_, row) in group {
                // Desktop's page acts only on its own workspace's rows, and on Compass's,
                // which open by their folder (#172).
                let acts =
                    !shown.desktop || row.root == shown.here || row.item.kind == Kind::Compass;
                // Only the terminal's layer answers from its list: Desktop's page goes to the
                // tab (#172).
                // Nor while its list of workspaces is open over the rows: once it's shut, the
                // buttons stand their time again (codex-106 on 6aaa16f3, 4).
                let answers = !shown.desktop && !layer.choosing;
                notification(ink, (x, r, right), row, shown.now, (acts, answers));
                r += 2;
            }
            r += 1;
        }
    }
    if layer.choosing {
        chooser(ink, (chooser_at, 3), layer, rows);
    }
    r
}

/// A chip that picks what shows: filled when it's the one picked. Gives where it ends.
fn filter_chip(
    ink: &mut Ink,
    (x, r): (f32, u16),
    text: &str,
    (color, picked): (Rgb, bool),
    hit: Hit,
) -> f32 {
    let theme = ink.theme;
    let pad = 1.0;
    let wide = ink.measure.width(text, font(NOTE, false));
    let end = x + wide + pad * 2.0;
    let cell = x.floor() as u16;
    let on = ink.spot(
        (cell, r),
        ((end.ceil() as u16).saturating_sub(cell), 1),
        hit,
    );
    let Some(y) = ink.y(r) else {
        return end;
    };
    let ground = ink.ground;
    let fill = if picked {
        Some(mix(ground, color, 0.16))
    } else if on {
        Some(theme.row_hover)
    } else {
        None
    };
    let style = Style {
        fg: color,
        bg: ground,
        painted: true,
        ..theme.text
    };
    if let Some(grid) = ink.grid.as_deref_mut() {
        if ink.measure.in_cells() {
            let shown = if picked {
                format!("[{text}]")
            } else {
                format!(" {text} ")
            };
            let style = Style {
                painted: false,
                ..style
            };
            grid.put_str(cell, y, &shown, style, end.ceil() as u16 + 1);
        } else {
            let chip = Bounds::cells(x, f32::from(y) + 0.08, wide + pad * 2.0, 0.84);
            let border = (!picked).then_some(theme.border);
            grid.panel(chip, 40, fill, border);
            grid.put_str(cell + 1, y, text, style, end.ceil() as u16);
            grid.text_run(
                (x + pad, f32::from(y)),
                end,
                text,
                (color, false),
                font(NOTE, false),
            );
        }
    }
    end
}

/// One notification: its mark, what happened and where, how long ago; under the pointer, the
/// button that says what a press does, and an × to let it go.
///
/// A row that can't be acted on where it's drawn (`acts` false) takes no press, and says which
/// workspace it's in instead of its button: another workspace's on Desktop's page, which can't
/// yet go there, and whose key, pressed in this one, could name something else here (#172).
///
/// A row whose request it may answer (`answers`, and the request offering it) draws the request
/// on its second line, every hidden character as an escape, and Deny and Allow beside its
/// button under the pointer: Allow only where that line shows all of it (#172).
fn notification(
    ink: &mut Ink,
    (x, r, right): (u16, u16, u16),
    row: &Listed,
    now: Instant,
    (acts, answers): (bool, bool),
) {
    use cellix_render::{RegionKind, region};
    let start = ink.grid.as_deref().map_or(0, Grid::painted_so_far);
    let theme = ink.theme;
    let item = &row.item;
    let named = Row::of(row);
    let on = acts && ink.spot((x, r), (right - x, 2), Hit::Attend(named.clone()));
    ink.mark((x, r), (right - x, 2), &Named::Note(named.clone()));
    if on && let Some((from, to)) = ink.rows(f32::from(r) + BAND_TOP, f32::from(r) + 2.0) {
        let bounds = Bounds::cells(
            f32::from(x) - 1.0,
            from,
            f32::from(right - x) + 2.0,
            to - from,
        );
        if let Some(grid) = ink.grid.as_deref_mut() {
            grid.panel(bounds, 22, Some(theme.row_hover), None);
        }
    }
    let ground = if on { theme.row_hover } else { ink.ground };
    let saved = ink.ground;
    ink.ground = ground;
    // Off, as a release may ship it, this window draws neither the request nor Allow, whatever
    // its server offers; Deny still answers what the row was drawn from, as sent (claude-1).
    let allows = crate::app::row_allows();
    // What it wants of the person, in a pill of its colour: its shape and its verb (#127); off,
    // a request says it asks, as nothing here approves.
    let pill = said_pill(ink.measure, f32::from(x), item.want());
    if let Some(y) = ink.y(r)
        && let Some(grid) = ink.grid.as_deref_mut()
    {
        pill.draw(grid, y, theme, ground);
    }
    let text_x = x + pill.cells + 1;
    // The request it answers, as its card says it: its heading on the first line, and the
    // command on the second, in the code font, each drawn as it is, and whether it shows whole
    // there (claude-desk's #185; claude-1).
    let answering = acts && answers && row.asked.answers();
    let (heading, command) = match row.asked.words.as_slice() {
        [heading, command] if answering && allows => {
            (Some(heading.as_str()), Some(command.as_str()))
        }
        _ => (None, None),
    };
    let request = command.map(|command| {
        let room = f32::from(right.saturating_sub(text_x));
        cellix_components::whole::shown_whole(&[command], room, Some(1), ink.measure, CODE)
    });
    // Whole only as painted: every word within the room each line has, and both lines in
    // view (codex-106 on 6aaa16f3, 1). The heading's room is what the buttons leave it.
    let in_view = ink.y(r).is_some() && ink.y(r + 1).is_some();
    let buttons: u16 = [
        (row.asked.allow_once && allows, ALLOW),
        (row.asked.reject_once, DENY),
        (true, item.action()),
    ]
    .into_iter()
    .filter(|(offered, _)| *offered)
    .map(|(_, label)| ink.button_width(label) + 1)
    .sum();
    let heading_room = right.saturating_sub(2 + buttons + 1 + text_x);
    let heading_whole = heading.is_some_and(|heading| {
        let room = f32::from(heading_room);
        let font = font(100, false);
        cellix_components::whole::shown_whole(&[heading], room, Some(1), ink.measure, font).whole
    });
    let whole = in_view && heading_whole && request.as_ref().is_some_and(|drawn| drawn.whole);
    let shown = row.asked.shown();
    // At the end of the first line: how long ago, or under the pointer the button and the ×.
    let title_end = if on {
        // What Compass has for the person goes when it's answered there, so it has no ×: the
        // button's end is where the × would end.
        let lasting = item.kind == Kind::Compass;
        let close = right.saturating_sub(2);
        let on_close = !lasting && ink.spot((close, r), (3, 1), Hit::Dismiss(named.clone()));
        if !lasting
            && let Some(y) = ink.y(r)
            && let Some(grid) = ink.grid.as_deref_mut()
        {
            let quiet = Style {
                fg: if on_close {
                    theme.text.fg
                } else {
                    theme.gutter.fg
                },
                bg: ground,
                ..theme.text
            };
            grid.glyph(f32::from(close) + 0.5, y, Icon::Close, quiet.fg, "×", quiet);
        }
        // Allow, the accent as on its card, then Deny, each only as the request offers it
        // once, and Allow only where all of it shows; then its button, which goes to its tab,
        // where the card asks it whole (#172).
        let mut end = if lasting { right + 1 } else { close };
        let answer = |allow| Answering {
            allow,
            shown,
            whole,
        };
        if answering && row.asked.allow_once && allows && whole {
            let wide = ink.button_width(ALLOW);
            end = end.saturating_sub(wide + 1);
            ink.button(
                (end, r),
                ALLOW,
                true,
                Hit::Answer(named.clone(), answer(true)),
            );
        }
        if answering && row.asked.reject_once {
            let wide = ink.button_width(DENY);
            end = end.saturating_sub(wide + 1);
            ink.button(
                (end, r),
                DENY,
                false,
                Hit::Answer(named.clone(), answer(false)),
            );
        }
        let action = item.action();
        let wide = ink.button_width(action);
        let at = end.saturating_sub(wide + 1);
        ink.button((at, r), action, false, Hit::Attend(named.clone()));
        at.saturating_sub(1)
    } else {
        let age = crate::inbox::age(item.since, now);
        let when = if acts {
            age
        } else {
            format!("in {} · {age}", row.place)
        };
        ink.words_right((right, r), &when, (theme.secondary_words(), NOTE));
        let wide = ink.measure.width(&when, font(NOTE, false)).ceil() as u16;
        right.saturating_sub(wide + 2)
    };
    ink.words(
        (text_x, r),
        heading.unwrap_or(&item.title),
        (theme.text.fg, false, 100),
        title_end,
    );
    // Who or where, under it and nearer it than the next one is: what only says again who the
    // title names is left out.
    let repeats = item.title.starts_with(&item.detail);
    // Its cells keep the sheet's ground, the band painted over them: cells in its colour showed
    // as a strip where the band once stopped short of the row's foot.
    ink.ground = saved;
    // Its dim words read on the band under the pointer too: light, the quiet words' grey stood
    // 4.15 to 1 on it, so there the done words' darker one, 4.94 (ui-expert on #172's scenes).
    let dim = if on
        && cellix_components::theme::contrast(theme.secondary_words(), theme.row_hover) < 4.5
    {
        theme.done_words()
    } else {
        theme.secondary_words()
    };
    if let Some(drawn) = &request {
        // The command, its own words in the text's colour and what stands for a hidden
        // character, or a cut, in the warning colour, so neither passes for the other.
        let mut at = f32::from(text_x);
        for span in drawn.lines.iter().flat_map(|line| &line.spans) {
            let colour = match span.kind {
                cellix_components::whole::SpanKind::Text => theme.text.fg,
                _ => theme.warning(),
            };
            at = ink.code_at((at, r + 1), &span.text, colour, right);
        }
    } else if answering && !allows {
        // Off: where its Allow is, dim, as a detail is, with Go to Tab beside it.
        let from = ink.grid.as_deref().map_or(0, Grid::painted_so_far);
        ink.words((text_x, r + 1), ALLOW_ON_CARD, (dim, false, NOTE), right);
        if let Some(grid) = ink.grid.as_deref_mut() {
            grid.lift_since(from, 0.22);
        }
    } else if !item.detail.is_empty() && !repeats {
        let from = ink.grid.as_deref().map_or(0, Grid::painted_so_far);
        ink.words((text_x, r + 1), &item.detail, (dim, false, NOTE), right);
        if let Some(grid) = ink.grid.as_deref_mut() {
            grid.lift_since(from, 0.22);
        }
    }
    ink.ground = saved;
    if let Some((from, to)) = ink.rows(f32::from(r) + BAND_TOP, f32::from(r) + 2.0)
        && let Some(grid) = ink.grid.as_deref_mut()
    {
        let bounds = Bounds::cells(
            f32::from(x) - 1.,
            from,
            f32::from(right - x) + 2.,
            to - from,
        );
        grid.tag(
            start,
            RegionKind::ListRow,
            bounds,
            region::key(("inbox", &item.key, &item.title)),
            if on { region::HOVER } else { 0 },
            Some(&item.title),
        );
    }
}

/// The list of workspaces to show notifications from, under its chip, over the rows.
fn chooser(ink: &mut Ink, (x, r): (f32, u16), layer: &Layer, rows: &[Listed]) {
    let theme = ink.theme;
    let mut places: Vec<(&Path, &str)> = Vec::new();
    for row in rows {
        if !places.iter().any(|(root, _)| *root == row.root) {
            places.push((row.root.as_path(), row.place.as_str()));
        }
    }
    places.sort_by_key(|(_, name)| name.to_lowercase());
    let mut items: Vec<(Option<PathBuf>, String)> = vec![(None, "Every workspace".to_string())];
    items.extend(
        places
            .iter()
            .map(|(root, name)| (Some(root.to_path_buf()), name.to_string())),
    );
    let wide = items
        .iter()
        .map(|(_, name)| ink.measure.width(name, font(100, false)))
        .fold(0.0_f32, f32::max)
        + 5.0;
    let left = x.floor() as u16;
    let w = wide.ceil() as u16;
    let h = items.len() as u16;
    let ground = theme.popup;
    if !ink.cells() {
        // Match the top offset at the bottom so a long notification on the
        // next row still clears the menu's edge.
        let top = f32::from(r) + 0.08;
        ink.panel(
            (f32::from(left), f32::from(w)),
            (top, top + f32::from(h)),
            (18, Some(ground), Some(theme.popup_border)),
        );
    }
    let saved = ink.ground;
    ink.ground = ground;
    for (i, (place, name)) in items.into_iter().enumerate() {
        let row = r + i as u16;
        let picked = layer.place == place;
        let on = ink.spot((left, row), (w, 1), Hit::Place(place));
        if let Some(y) = ink.y(row)
            && let Some(grid) = ink.grid.as_deref_mut()
        {
            let style = Style {
                bg: ground,
                ..theme.text
            };
            grid.fill(Rect::new(left, y, w, 1), style);
            if on && !ink.measure.in_cells() {
                let band = Bounds::cells(
                    f32::from(left) + 0.3,
                    f32::from(y) + 0.05,
                    f32::from(w) - 0.6,
                    0.9,
                );
                grid.panel(band, 18, Some(theme.popup_hover), None);
            }
            if picked {
                grid.glyph_in(
                    (f32::from(left) + 0.6, left + 1),
                    y,
                    (Icon::Check, theme.accent),
                    "✓",
                    style,
                );
            }
        }
        ink.words(
            (left + 3, row),
            &name,
            (theme.text.fg, picked, 100),
            left + w,
        );
    }
    ink.ground = saved;
}

/// With nothing waiting anywhere: what would show here, and what to do meanwhile.
fn empty(ink: &mut Ink, (x, right): (u16, u16)) -> u16 {
    let theme = ink.theme;
    let quiet = theme.secondary_words();
    let mut r = 2;
    if let Some(y) = ink.y(r)
        && let Some(grid) = ink.grid.as_deref_mut()
    {
        let style = Style {
            fg: theme.gutter.fg,
            ..theme.text
        };
        grid.glyph(f32::from(x), y, Icon::Bell, theme.gutter.fg, "◬", style);
    }
    ink.words(
        (x + 3, r),
        "Nothing is waiting for you",
        (theme.text.fg, true, 100),
        right,
    );
    r += 2;
    r += ink.para(
        (x, r),
        "These show here as they happen, in any workspace:",
        (quiet, 100),
        right,
    );
    r += 1;
    for kind in [
        Kind::Permission,
        Kind::Question,
        Kind::Plan,
        Kind::Reply,
        Kind::TestFailed,
        Kind::Finished,
        Kind::Context,
        Kind::Clash,
        Kind::Compass,
    ] {
        let words = match kind {
            Kind::Permission => "An agent asks permission to run something",
            Kind::Question => "An agent asks you a question",
            Kind::Plan => "A plan is ready for you to review",
            Kind::Reply => "An agent answers one of your comments",
            Kind::TestFailed => "A test run fails",
            Kind::Finished => "An agent finishes its turn",
            Kind::Context => "An agent's context nears compaction",
            Kind::Clash => "Two agents want the same port",
            Kind::Compass => "A tracked project has a decision for you in Compass",
        };
        if let Some(y) = ink.y(r)
            && let Some(grid) = ink.grid.as_deref_mut()
        {
            let mark = Rect::new(x, y, 2, 1);
            crate::toolbar::draw_icon(
                grid,
                (kind.icon(), crate::dock::ACTION_ICON * 0.8),
                mark,
                kind.colour(theme),
                theme.text,
            );
        }
        ink.words((x + 4, r), words, (quiet, false, 100), right);
        r += 1;
    }
    r += 1;
    r += ink.para(
        (x, r),
        "While Cellix isn't the window in front, these reach your terminal as notifications too, through tmux and SSH.",
        (quiet, NOTE),
        right,
    );
    r += 1;
    let after = ink.button((x, r), "Notification Settings", false, Hit::Settings);
    ink.button(
        (after + crate::measures::BUTTON_GAP, r),
        "Start an Agent",
        false,
        Hit::StartAgent,
    );
    r + 2
}
